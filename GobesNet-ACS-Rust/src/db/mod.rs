use anyhow::Result;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, ErrorCode, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};

mod insights;
mod mikrotik;
pub use mikrotik::*;

const INIT_SQL: &str = include_str!("../../migrations/001_init.sql");
const DEVICE_COLUMNS: &str = "id, oui, manufacturer, product_class, model_name, serial_number, \
    software_version, hardware_version, data_model, vendor_profile, \
    connection_request_url, connection_request_user, connection_request_pass, \
    ip_address, last_inform, inform_events, tags, \
    rx_power, tx_power, temperature, pon_mode, wlan_ssid, wlan_password, \
    pppoe_username, pppoe_ip, wan_mac, vlan_id, active_devices, uptime_seconds, \
    rx_updated_at, rx_source_path";
/// Riwayat tugas: SATU angka 500 untuk retensi per kelas
/// (get_params rutin vs perintah manual), listing, dan paging.
/// Dulu komentar bilang 500 tetapi kode memangkas 200 dan
/// listing 100/200, sehingga angka antarhalaman beda.
pub const TASK_HISTORY_LIMIT: i64 = 500;
const ONLINE_WINDOW_SQL: &str = "last_inform != '' AND julianday(last_inform) >= julianday('now','-10 minutes') AND julianday(last_inform) <= julianday('now','+1 minute')";
// Kategori vendor eksklusif: manufacturer menang atas vendor_profile, satu
// perangkat tepat satu chip, jumlah semua chip vendor = total perangkat.
// (Sebelumnya ZICG berprofil CIOT terhitung dua kali, chip > total.)
const VENDOR_KEY_SQL: &str = "CASE \
    WHEN lower(manufacturer) LIKE '%zicg%' OR lower(id) LIKE '%zicg%' THEN 'zicg' \
    WHEN lower(manufacturer) LIKE '%huawei%' THEN 'huawei' \
    WHEN lower(manufacturer) LIKE '%zte%' THEN 'zte' \
    WHEN lower(manufacturer) LIKE '%nokia%' THEN 'nokia' \
    WHEN lower(manufacturer) LIKE '%fiberhome%' OR lower(manufacturer) LIKE '%fiber home%' THEN 'fiberhome' \
    WHEN lower(manufacturer) LIKE '%ciot%' THEN 'ciot' \
    WHEN lower(vendor_profile) LIKE '%huawei%' THEN 'huawei' \
    WHEN lower(vendor_profile) LIKE '%zte%' THEN 'zte' \
    WHEN lower(vendor_profile) LIKE '%nokia%' THEN 'nokia' \
    WHEN lower(vendor_profile) LIKE '%fiberhome%' THEN 'fiberhome' \
    WHEN lower(vendor_profile) LIKE '%zicg%' THEN 'zicg' \
    WHEN lower(vendor_profile) LIKE '%ciot%' THEN 'ciot' \
    ELSE 'other' END";
// Kategori vendor bersama Dashboard + chip/filter Perangkat: kunci yang sama
// dengan hasil VENDOR_KEY_SQL, label sama dengan chip di web/js/pages/devices.js.
// Jangan buat pengelompokan vendor lain (mis. kata pertama manufacturer mentah
// seperti AZVG) — itu membuat Dashboard beda angka dari chip Perangkat.
const VENDOR_CATEGORIES: &[(&str, &str)] = &[
    ("zte", "ZTE"),
    ("ciot", "CIOT"),
    ("huawei", "Huawei"),
    ("zicg", "ZICG"),
    ("nokia", "Nokia"),
    ("fiberhome", "FiberHome"),
    ("other", "Lainnya"),
];

fn vendor_category_label(key: &str) -> &str {
    VENDOR_CATEGORIES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, label)| *label)
        .unwrap_or("Lainnya")
}

/// Distribusi vendor Dashboard: GROUP BY kategori eksklusif yang sama persis
/// dengan chip/filter Perangkat (VENDOR_KEY_SQL), tanpa penggabungan
/// "enam terbanyak + Lainnya" yang akan mengaburkan kategori 'other'.
/// Jumlah semua baris = total perangkat; tiap baris = angka chip-nya
/// (chip tanpa pencarian aktif).
fn vendor_distribution(conn: &Connection) -> Result<Vec<VendorStat>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT ({VENDOR_KEY_SQL}) AS vendor_key, COUNT(*) FROM devices GROUP BY vendor_key"
    ))?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut vendors: Vec<VendorStat> = Vec::new();
    for row in rows {
        let (key, count) = row?;
        if count > 0 {
            vendors.push(VendorStat { name: vendor_category_label(&key).to_string(), count });
        }
    }
    vendors.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    Ok(vendors)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RxThresholds {
    pub optimal: f64,
    pub good: f64,
    pub alarm: f64,
}

impl Default for RxThresholds {
    fn default() -> Self {
        Self {
            optimal: -20.0,
            good: -24.0,
            alarm: -27.0,
        }
    }
}

fn rx_thresholds_from_conn(conn: &Connection) -> Result<RxThresholds> {
    let read = |key: &str| -> Option<f64> {
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
    };
    let defaults = RxThresholds::default();
    let optimal = read("rx_optimal_threshold").unwrap_or(defaults.optimal);
    let good = read("rx_good_threshold").unwrap_or(defaults.good);
    let alarm = read("rx_alarm_threshold").unwrap_or(defaults.alarm);
    if optimal > good && good > alarm {
        Ok(RxThresholds { optimal, good, alarm })
    } else {
        Ok(defaults)
    }
}

/// Konteks bersama perbandingan RX modem vs OLT (crate::rx_compare):
/// ambang, jam sekarang, patokan polling tiap OLT, dan histori RX dua
/// sumber yang dimuat sekali untuk satu atau banyak perangkat/ONU agar
/// daftar perangkat/ONU tidak query histori satu per satu.
struct RxCompareCtx {
    thresholds: RxThresholds,
    now_unix: i64,
    /// olt_id -> (nama OLT, poll_secs ternormalisasi)
    olts: HashMap<i64, (String, i64)>,
    modem_history: HashMap<String, Vec<crate::rx_compare::HistorySample>>,
    olt_history: HashMap<(i64, String), Vec<crate::rx_compare::HistorySample>>,
}

pub fn rfc3339_unix(ts: &str) -> Option<i64> {
    OffsetDateTime::parse(ts.trim(), &Rfc3339)
        .ok()
        .map(|dt| dt.unix_timestamp())
}

pub fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// Nama ONU di OLT tidak sama dengan akun PPPoE modem pasangannya
/// (mis. OLT "MDM6-UKUN-AP" vs PPPoE "MDM1-UKUN-AP"). Perbandingan
/// ternormalisasi: huruf besar/kecil, pemisah -/_/. dan @domain tidak
/// dihitung beda. Nama ONU yang sebenarnya serial/MAC modem bukan
/// "nama beda" (itu pengenal, bukan nama akun), jadi tidak diperingatkan.
/// Hasil true hanya berarti nama terbukti beda; tidak mengarang bahwa
/// keduanya pelanggan yang sama atau berbeda.
pub fn onu_name_mismatch(onu_name: &str, pppoe: &str, serial: &str, wan_mac: &str, onu_mac: &str) -> bool {
    let norm = |v: &str| v.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    let acct = |v: &str| norm(v.split('@').next().unwrap_or(v));
    let (on, pp) = (acct(onu_name), acct(pppoe));
    if on.is_empty() || pp.is_empty() || on == pp {
        return false;
    }
    // Nama ONU = serial/MAC: pengenal perangkat, bukan nama akun.
    ![norm(serial), norm(wan_mac), norm(onu_mac)].iter().any(|id| !id.is_empty() && *id == on)
}

/// Teks peringatan jujur untuk nama beda; kosong bila nama sama.
pub fn onu_name_warning(onu_name: &str, pppoe: &str, mismatch: bool) -> String {
    if mismatch {
        format!("Nama OLT {} dan PPPoE {} memang bisa beda karena database nama OLT terpisah dari akun/inform ACS; pasangan ini dinilai dari serial/MAC/PPPoE/manual, bukan dari nama saja", onu_name.trim(), pppoe.trim())
    } else {
        String::new()
    }
}

/// Jam manusia WIB dari RFC3339 UTC: "26/12/2026 11.37 WIB".
/// Backend yang mengonversi agar permukaan tidak menampilkan jam
/// UTC mentah seolah jam lokal (terbaca mundur 7 jam/terbalik).
pub fn format_wib_human(ts: &str) -> Option<String> {
    let dt = OffsetDateTime::parse(ts.trim(), &Rfc3339).ok()?
        + time::Duration::hours(7);
    Some(format!("{:02}/{:02}/{} {:02}.{:02} WIB",
        dt.day(), u8::from(dt.month()), dt.year(), dt.hour(), dt.minute()))
}

pub fn rfc3339_age_secs(ts: &str) -> Option<i64> {
    // Sampel jauh di masa depan (>5 menit) bukan umur 0: kembalikan
    // None agar semua label basi/segar jujur, bukan segar palsu.
    OffsetDateTime::parse(ts, &Rfc3339).ok().and_then(|dt| {
        let age = (OffsetDateTime::now_utc() - dt).whole_seconds();
        if age < -300 { None } else { Some(age.max(0)) }
    })
}

/// Satu-satunya clamp jeda cek OLT (60-86400 detik): scheduler, API,
/// kesegaran/basi, audit, dan UI semua memakai angka hasil clamp ini,
/// bukan nilai mentah lama di DB yang bisa di luar rentang.
pub fn normalize_olt_poll_secs(poll_secs: i64) -> i64 {
    poll_secs.clamp(60, 86400)
}

/// Data OLT basi bila belum pernah berhasil dibaca atau umurnya sudah
/// melewati jeda cek berkala OLT itu sendiri (bukan patokan 1 jam tetap).
pub fn olt_cache_stale(age_secs: Option<i64>, poll_secs: i64) -> bool {
    age_secs.map(|age| age >= normalize_olt_poll_secs(poll_secs)).unwrap_or(true)
}

/// Label BASI data OLT untuk tampilan: satu definisi dengan
/// kesegaran rx_compare (segar sampai max(15 menit, 2x jeda cek)).
/// Beda dari `olt_cache_stale` yang adalah patokan jadwal polling
/// jatuh tempo; memakai patokan jadwal untuk label membuat kartu
/// SmartOLT bilang BASI padahal baris RX-nya masih segar.
pub fn olt_data_stale(age_secs: Option<i64>, poll_secs: i64) -> bool {
    let limit = crate::rx_compare::OLT_FRESH_MIN_SECS
        .max(2 * normalize_olt_poll_secs(poll_secs));
    age_secs.map(|age| age > limit).unwrap_or(true)
}

// ---------------------------------------------------------------------------
// Resolver pasangan modem <-> ONU: SATU sumber kebenaran untuk semua
// permukaan (Perangkat, detail modem, SmartOLT, detail ONU, Pusat,
// Dasbor, Briefing, Cindy). Sebelumnya ada tiga implementasi beda
// arah: modem->ONU bisa bilang "belum cocok" (ambigu satu-ke-banyak)
// sementara ONU->modem memasangkannya, sehingga angka antarhalaman
// bertentangan (temuan audit live 0.3.20: TMP5-PAYUNG/PNG-PAKADE).
// Aturan simetris di sini:
// - Mapping manual menang. Banyak ONU manual ke satu modem: semua
//   ONU tampil berpasangan, sisi modem memakai ONU pertama menurut
//   urutan tetap (OLT, PON, idx); modem DAN semua ONU itu ditandai
//   ambigu (perlu mapping manual), bukan hanya sisi modem.
// - Manual menunjuk modem yang sudah hilang: ONU tidak dialihkan ke
//   tebakan otomatis.
// - Otomatis kuat (MAC/serial) lalu lemah (nama = PPPoE tanpa
//   @domain): pasangan hanya diterima bila kedua sisi sama-sama
//   tunggal pada kekuatan itu. Ambigu di satu sisi = ambigu di
//   kedua sisi, tidak ditebak, ditandai perlu mapping manual.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct MatchDevice {
    pub id: String,
    pub wan_mac: String,
    pub serial: String,
    pub pppoe: String,
}

#[derive(Debug, Clone)]
pub struct MatchOnu {
    pub olt_id: i64,
    pub idx: String,
    pub name: String,
    pub mac: String,
    pub pon_port: i64,
}

#[derive(Debug, Clone)]
pub struct OnuDevicePair {
    pub device_id: String,
    pub olt_id: i64,
    pub idx: String,
    /// "manual" | "serial" | "mac" | "pppoe" | "core_name"
    /// ("mac_serial"/"name" lama hanya dibaca dari data lama).
    pub basis: &'static str,
}

/// Calon pasangan yang dipertimbangkan resolver, termasuk yang tidak
/// dipasangkan karena ambigu/sudah berpasangan lebih kuat/dibatalkan.
/// Dipakai daftar belum cocok dan API kanonis Billing agar alasan
/// tidak ditebak dari nama saja.
#[derive(Debug, Clone, Serialize)]
pub struct PairCandidate {
    pub device_id: String,
    pub olt_id: i64,
    pub idx: String,
    pub basis: &'static str,
    pub strength: u8,
    pub status: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct PairResolution {
    pub by_device: HashMap<String, OnuDevicePair>,
    pub by_onu: HashMap<(i64, String), OnuDevicePair>,
    pub ambiguous_devices: HashSet<String>,
    pub ambiguous_onus: HashSet<(i64, String)>,
    pub candidates_by_device: HashMap<String, Vec<PairCandidate>>,
    pub candidates_by_onu: HashMap<(i64, String), Vec<PairCandidate>>,
}

impl PairResolution {
    /// Ambigu dari sisi modem: modemnya sendiri ambigu ATAU ONU
    /// pasangannya ambigu. Satu definisi untuk semua permukaan,
    /// supaya label ambigu tidak hilang di satu sisi saja.
    pub fn device_ambiguous(&self, device_id: &str) -> bool {
        self.ambiguous_devices.contains(device_id)
            || self.by_device.get(device_id)
                .map(|pair| self.ambiguous_onus
                    .contains(&(pair.olt_id, pair.idx.clone())))
                .unwrap_or(false)
    }
    /// Ambigu dari sisi ONU: ONU-nya sendiri ambigu ATAU modem
    /// pasangannya ambigu.
    pub fn onu_ambiguous(&self, olt_id: i64, idx: &str) -> bool {
        self.ambiguous_onus.contains(&(olt_id, idx.to_string()))
            || self.by_onu.get(&(olt_id, idx.to_string()))
                .map(|pair| self.ambiguous_devices.contains(&pair.device_id))
                .unwrap_or(false)
    }
}

/// Label ambigu bahasa biasa; kosong bila tidak ambigu.
pub fn ambiguous_label(ambiguous: bool) -> &'static str {
    if ambiguous { "Pasangan ambigu, perlu mapping manual" } else { "" }
}

fn match_norm(v: &str) -> String {
    v.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase()
}

fn match_norm_acct(v: &str) -> String {
    match_norm(v.split('@').next().unwrap_or(v))
}

/// Nama inti untuk menyamakan nama OLT vs PPPoE yang hanya beda
/// awalan wilayah/angka dan tanda baca/domain, mis.
/// MDM6-UKUN-AP = @MDM1-UKUN-AP -> UKUNAP, CMG3-IKAH = CMG2-IKAH
/// -> IKAH, TMP5-ROFIQ -> ROFIQ, PNG-PAKADE -> PAKADE.
/// Awalan hanya dibuang bila bentuknya kode wilayah pendek
/// (2-5 huruf, boleh diikuti angka) dan sisa nama cukup panjang;
/// hasil ini hanya dipakai bila unik satu lawan satu.
fn mac_adjacent(a: &str, b: &str) -> bool {
    if a.len() != 12 || b.len() != 12 || a == b { return false; }
    if a[..10] != b[..10] { return false; }
    let (Ok(x), Ok(y)) = (u8::from_str_radix(&a[10..], 16), u8::from_str_radix(&b[10..], 16)) else {
        return false;
    };
    x.abs_diff(y) == 1
}

pub fn core_name_key(v: &str) -> String {
    let acct = v.trim().trim_start_matches('@').split('@').next().unwrap_or(v);
    let tokens: Vec<String> = acct
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_uppercase())
        .collect();
    if tokens.len() >= 2 {
        let first = &tokens[0];
        let letters = first.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        let rest_digits = first[letters..].chars().all(|c| c.is_ascii_digit());
        let remainder: String = tokens[1..].concat();
        if (2..=5).contains(&letters) && rest_digits && remainder.len() >= 3 {
            return remainder;
        }
    }
    match_norm(acct)
}

/// Token nama inti sesudah awalan wilayah dibuang.
fn core_tokens(v: &str) -> Vec<String> {
    let acct = v.trim().trim_start_matches('@').split('@').next().unwrap_or(v);
    let tokens: Vec<String> = acct.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty()).map(|t| t.to_uppercase()).collect();
    if tokens.len() >= 2 {
        let first=&tokens[0]; let letters=first.chars().take_while(|c|c.is_ascii_alphabetic()).count();
        let rest_digits=first[letters..].chars().all(|c|c.is_ascii_digit());
        if (2..=5).contains(&letters) && rest_digits && tokens[1..].concat().len()>=3 {
            return tokens[1..].to_vec();
        }
    }
    tokens
}
/// Nama OLT terpotong batas kolom, mis. NUS-IIS-SUSAN-5G vs
/// @NUS-IIS-SUSANTI-5G: tiap token sama atau satu token adalah
/// awalan token lain (>=4 huruf), minimal satu terpotong, token
/// lain persis sama. Hanya dipakai unik satu lawan satu.
#[allow(dead_code)]
pub fn core_truncated_match(a:&str,b:&str)->bool{
    core_truncated_tokens_match(&core_tokens(a),&core_tokens(b))
}
fn core_truncated_tokens_match(ta:&[String],tb:&[String])->bool{
    // Kasus IIS asli: modem @NUS-IIS-SUSANTI (atau .../-5G, domain
    // sesudah @ dibuang) vs OLT NUS-IIS-SUSAN-5G. Selain token
    // terpotong, sufiks band 5G/2G hanya ada di nama OLT; tanpa
    // kelonggaran ini jumlah token beda dan pasangan unik tidak
    // pernah terbentuk (modem+ONU tampil dobel di Briefing).
    // Sufiks ekstra hanya token band di ujung, bukan nama bebas.
    let band = |t:&String| matches!(t.as_str(), "2G"|"5G"|"24G"|"58G");
    let (ta,tb):(&[String],&[String]) = if ta.len()==tb.len()+1 && band(ta.last().unwrap()) {
        (&ta[..ta.len()-1], tb)
    } else if tb.len()==ta.len()+1 && band(tb.last().unwrap()) {
        (ta, &tb[..tb.len()-1])
    } else { (ta,tb) };
    if ta.len()<2||ta.len()!=tb.len(){return false;}
    let mut truncated=false;
    for (x,y) in ta.iter().zip(tb.iter()){
        if x==y{continue;}
        let (short,long)=if x.len()<y.len(){(x,y)}else{(y,x)};
        if short.len()>=4 && long.starts_with(short.as_str()){truncated=true;}
        else{return false;}
    }
    truncated
}

pub fn resolve_onu_device_pairs(
    devices: &[MatchDevice],
    onus: &[MatchOnu],
    manual: &HashMap<(i64, String), String>,
) -> PairResolution {
    resolve_onu_device_pairs_excluding(devices, onus, manual, &HashMap::new(), &HashSet::new())
}

pub fn resolve_onu_device_pairs_excluding(
    devices: &[MatchDevice],
    onus: &[MatchOnu],
    manual: &HashMap<(i64, String), String>,
    manual_identity: &HashMap<String, String>,
    excluded: &HashSet<(i64, String, String)>,
) -> PairResolution {
    let mut out = PairResolution::default();
    let device_ids: HashSet<&str> = devices.iter().map(|d| d.id.as_str()).collect();
    let mut sorted_onus: Vec<&MatchOnu> = onus.iter().collect();
    sorted_onus.sort_by(|a, b| (a.olt_id, a.pon_port, &a.idx).cmp(&(b.olt_id, b.pon_port, &b.idx)));

    // --- Manual ---
    let mut manual_per_device: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    let mut blocked_onus: HashSet<(i64, String)> = HashSet::new();
    for onu in &sorted_onus {
        let key = (onu.olt_id, onu.idx.clone());
        // Pin manual menempel ke identitas ONU (SN/MAC), bukan slot:
        // ONU pindah PON/idx tetap berpasangan. Slot hanya cadangan
        // untuk mapping lama yang belum punya identitas tersimpan.
        let identity = match_norm(&onu.mac);
        let device_id = manual_identity.get(&identity)
            .filter(|_| identity.len() >= 6)
            .or_else(|| manual.get(&key));
        let Some(device_id) = device_id else { continue };
        if !device_ids.contains(device_id.as_str()) {
            // Mapping manual menunjuk modem yang sudah hilang:
            // bukan "belum cocok biasa" — perlu mapping manual
            // diperbaiki, jadi ditandai ambigu/needs_check.
            blocked_onus.insert(key.clone());
            out.ambiguous_onus.insert(key);
            continue;
        }
        let pair = OnuDevicePair {
            device_id: device_id.clone(),
            olt_id: onu.olt_id,
            idx: onu.idx.clone(),
            basis: "manual",
        };
        manual_per_device.entry(device_id.clone()).or_default()
            .push((onu.olt_id, onu.idx.clone()));
        out.by_device.entry(device_id.clone()).or_insert_with(|| pair.clone());
        out.by_onu.insert(key, pair);
    }
    for (device_id, onu_keys) in manual_per_device {
        if onu_keys.len() > 1 {
            out.ambiguous_devices.insert(device_id);
            for key in onu_keys {
                out.ambiguous_onus.insert(key);
            }
        }
    }

    // --- Otomatis kuat lalu lemah, simetris ---
    let free_devices: Vec<&MatchDevice> = devices
        .iter()
        .filter(|d| !out.by_device.contains_key(&d.id))
        .collect();
    let free_onus: Vec<&MatchOnu> = sorted_onus
        .iter()
        .copied()
        .filter(|o| {
            let key = (o.olt_id, o.idx.clone());
            !out.by_onu.contains_key(&key) && !blocked_onus.contains(&key)
        })
        .collect();
    // Tepi identitas berurutan aman: serial persis > MAC persis >
    // PPPoE persis > nama inti unik. Kunci dihitung sekali per
    // modem/ONU. Pasangan hanya diterima bila unik satu lawan satu
    // pada kekuatan itu; ambigu tidak turun menebak ke nama inti.
    let dev_keys: Vec<(String, String, String, String, String, String)> = free_devices
        .iter()
        .map(|d| (
            match_norm(&d.wan_mac), match_norm(&d.serial),
            match_norm(&d.pppoe), match_norm_acct(&d.pppoe),
            match_norm(&d.id), core_name_key(&d.pppoe),
        ))
        .collect();
    // Token inti dihitung sekali per modem/ONU: dulu
    // core_truncated_match mengalokasi Vec<String> untuk SETIAP
    // pasangan (229x227) pada tiap hitung snapshot.
    let dev_core_tokens: Vec<Vec<String>> = free_devices
        .iter().map(|d| core_tokens(&d.pppoe)).collect();
    // (kekuatan, basis, indeks modem, indeks ONU, dibatalkan manual)
    let mut edges: Vec<(u8, &'static str, usize, usize, bool)> = Vec::new();
    for (oi, onu) in free_onus.iter().enumerate() {
        let (om, on, on_acct, on_core) = (
            match_norm(&onu.mac), match_norm(&onu.name),
            match_norm_acct(&onu.name), core_name_key(&onu.name),
        );
        let onu_core_tokens = core_tokens(&onu.name);
        for (di, dev) in free_devices.iter().enumerate() {
            let (m, sn, pp, pp_acct, idn, pp_core) = &dev_keys[di];
            let (m, sn, pp, pp_acct, idn, pp_core) = (
                m.as_str(), sn.as_str(), pp.as_str(),
                pp_acct.as_str(), idn.as_str(), pp_core.as_str(),
            );
            let (strength, basis) = if (!sn.is_empty()
                && ((!om.is_empty() && om == sn) || (!on.is_empty() && on == sn)))
            {
                (6, "serial")
            } else if (!om.is_empty() && (om == m || idn.ends_with(om.as_str())))
                || (!on.is_empty() && on == m)
            {
                (5, "mac")
            } else if (mac_adjacent(&om, m) || mac_adjacent(&on, m))
                && ((!on_acct.is_empty() && (on_acct == pp_acct || on == pp))
                    || (on_core.len() >= 3 && on_core == pp_core)
                    || core_truncated_tokens_match(&onu_core_tokens, &dev_core_tokens[di]))
            {
                // PON MAC modem dan WAN MAC bisa beda satu angka
                // terakhir, TETAPI hanya bila nama ikut mendukung.
                // MAC±1 sendirian pernah memasangkan nama yang
                // sama sekali beda (pasangan mencurigakan); itu
                // tidak ditebak, biar manual/ambigu.
                (4, "mac_adjacent")
            } else if !on_acct.is_empty() && (on_acct == pp_acct || on == pp) {
                (3, "pppoe")
            } else if on_core.len() >= 3 && on_core == pp_core {
                (2, "core_name")
            } else if core_truncated_tokens_match(&onu_core_tokens, &dev_core_tokens[di]) {
                // MAC PON di OLT memang sering beda dari MAC WAN
                // modem (bukan bukti beda pelanggan); memblokir
                // nama terpotong unik karena MAC beda membuat IIS
                // tidak pernah berpasangan. Identitas kuat tetap
                // menang lebih dulu: serial/MAC persis modem lain
                // berpasangan di kekuatan 6/5 dan sisi itu terkunci
                // sebelum kekuatan 1 dinilai. Sama seperti
                // core_name yang juga tidak diblokir MAC beda.
                (1, "core_prefix")
            } else {
                (0, "")
            };
            if strength > 0 {
                let cancelled = excluded.contains(&(
                    onu.olt_id, onu.idx.clone(), dev.id.clone(),
                ));
                edges.push((strength, basis, di, oi, cancelled));
            }
        }
    }
    let mut taken_devices: HashSet<usize> = HashSet::new();
    let mut taken_onus: HashSet<usize> = HashSet::new();
    for strength in [6u8, 5, 4, 3, 2, 1] {
        let level: Vec<&(u8, &'static str, usize, usize, bool)> = edges
            .iter()
            .filter(|e| e.0 == strength && !e.4
                && !taken_devices.contains(&e.2) && !taken_onus.contains(&e.3))
            .collect();
        let mut per_device: HashMap<usize, usize> = HashMap::new();
        let mut per_onu: HashMap<usize, usize> = HashMap::new();
        for e in &level {
            *per_device.entry(e.2).or_default() += 1;
            *per_onu.entry(e.3).or_default() += 1;
        }
        for e in &level {
            let (di, oi) = (e.2, e.3);
            if per_device[&di] == 1 && per_onu[&oi] == 1 {
                let dev = free_devices[di];
                let onu = free_onus[oi];
                let pair = OnuDevicePair {
                    device_id: dev.id.clone(),
                    olt_id: onu.olt_id,
                    idx: onu.idx.clone(),
                    basis: e.1,
                };
                out.by_device.insert(dev.id.clone(), pair.clone());
                out.by_onu.insert((onu.olt_id, onu.idx.clone()), pair);
                taken_devices.insert(di);
                taken_onus.insert(oi);
            } else {
                out.ambiguous_devices.insert(free_devices[di].id.clone());
                out.ambiguous_onus.insert((free_onus[oi].olt_id, free_onus[oi].idx.clone()));
                taken_devices.insert(di);
                taken_onus.insert(oi);
            }
        }
    }

    // --- Identitas dobel yang terpasang ke dua pihak ---
    // Satu ONU fisik bisa muncul sebagai dua baris ONU (idx/PON
    // berbeda) dengan MAC atau nama yang sama, lalu masing-masing
    // terpasang ke modem berbeda (kasus UKUN-AP/PNG-PAKADE sama-sama
    // memakai RX OLT yang sama). Pasangannya tidak ditebak ulang,
    // tetapi kedua modem dan kedua baris ONU wajib berlabel ambigu
    // + perlu mapping manual, bukan tampil seolah pasti benar.
    // Hal yang sama untuk satu modem fisik (MAC/serial sama) yang
    // tercatat dua kali dan terpasang ke ONU berbeda.
    let mut onu_groups: HashMap<String, Vec<&MatchOnu>> = HashMap::new();
    for onu in onus {
        let mac = match_norm(&onu.mac);
        if mac.len() >= 12 && mac.chars().any(|c| c != '0') {
            onu_groups.entry(format!("mac:{mac}")).or_default().push(onu);
        }
        let name = match_norm_acct(&onu.name);
        if name.len() >= 4 {
            onu_groups.entry(format!("name:{name}")).or_default().push(onu);
        }
    }
    for group in onu_groups.values() {
        let mut keys: Vec<(i64, String)> = group.iter()
            .map(|o| (o.olt_id, o.idx.clone())).collect();
        keys.sort();
        keys.dedup();
        if keys.len() < 2 {
            continue;
        }
        let paired_devices: HashSet<&str> = keys.iter()
            .filter_map(|k| out.by_onu.get(k))
            .map(|pair| pair.device_id.as_str())
            .collect();
        // Satu baris terpasang + baris dobel lain belum cocok pun
        // ambigu: baris belum cocok itu bukan belum cocok biasa
        // (identitas/namanya sama dengan yang sudah terpasang),
        // dan modem pasangannya ikut berlabel ambigu.
        if !paired_devices.is_empty() {
            for device_id in paired_devices {
                out.ambiguous_devices.insert(device_id.to_string());
            }
            for key in keys {
                out.ambiguous_onus.insert(key);
            }
        }
    }
    let mut device_groups: HashMap<String, Vec<&MatchDevice>> = HashMap::new();
    for dev in devices {
        let mac = match_norm(&dev.wan_mac);
        if mac.len() >= 12 && mac.chars().any(|c| c != '0') {
            device_groups.entry(format!("mac:{mac}")).or_default().push(dev);
        }
        let serial = match_norm(&dev.serial);
        if !serial.is_empty() {
            device_groups.entry(format!("serial:{serial}")).or_default().push(dev);
        }
        // Akun PPPoE dobel di dua modem juga identitas ambigu,
        // sama seperti MAC/serial dobel.
        let acct = match_norm_acct(&dev.pppoe);
        if acct.len() >= 3 {
            device_groups.entry(format!("pppoe:{acct}")).or_default().push(dev);
        }
    }
    for group in device_groups.values() {
        let mut ids: Vec<&str> = group.iter().map(|d| d.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() < 2 {
            continue;
        }
        let paired_onus: HashSet<(i64, String)> = ids.iter()
            .filter_map(|id| out.by_device.get(*id))
            .map(|pair| (pair.olt_id, pair.idx.clone()))
            .collect();
        if !paired_onus.is_empty() {
            for id in ids {
                out.ambiguous_devices.insert(id.to_string());
            }
            for key in paired_onus {
                out.ambiguous_onus.insert(key);
            }
        }
    }

    // Calon + alasan untuk daftar belum cocok/API Billing. Status
    // dihitung sesudah pasangan/ambigu final, bukan dari nama saja.
    let basis_reason = |basis: &str| match basis {
        "manual" => "mapping manual",
        "serial" => "nomor seri persis sama",
        "mac" => "MAC persis sama",
        "mac_adjacent" => "MAC PON/WAN beda satu angka terakhir",
        "pppoe" => "nama OLT sama persis dengan akun PPPoE",
        "core_name" => "nama inti sama sesudah awalan wilayah/angka dan tanda baca disamakan",
        "core_prefix" => "nama OLT terpotong tetapi token intinya unik sama (mis. SUSAN = SUSANTI)",
        _ => "identitas sama",
    };
    let mut push_candidate = |out: &mut PairResolution, cand: PairCandidate| {
        out.candidates_by_device.entry(cand.device_id.clone())
            .or_default().push(cand.clone());
        out.candidates_by_onu.entry((cand.olt_id, cand.idx.clone()))
            .or_default().push(cand);
    };
    for pair in out.by_onu.values().cloned().collect::<Vec<_>>() {
        if pair.basis == "manual" {
            push_candidate(&mut out, PairCandidate {
                device_id: pair.device_id.clone(), olt_id: pair.olt_id,
                idx: pair.idx.clone(), basis: "manual", strength: 7,
                status: "matched".into(),
                reason: "Terpasang dari mapping manual".into(),
            });
        }
    }
    for (strength, basis, di, oi, cancelled) in &edges {
        let dev = free_devices[*di];
        let onu = free_onus[*oi];
        let paired_same = out.by_onu.get(&(onu.olt_id, onu.idx.clone()))
            .map(|pair| pair.device_id == dev.id).unwrap_or(false);
        let ambiguous = out.device_ambiguous(&dev.id)
            || out.onu_ambiguous(onu.olt_id, &onu.idx);
        let (status, reason) = if paired_same {
            ("matched", format!("Terpasang otomatis unik: {}", basis_reason(basis)))
        } else if *cancelled {
            ("cancelled", format!("Calon dari {}, tetapi pasangan ini pernah dibatalkan manual", basis_reason(basis)))
        } else if out.by_device.contains_key(&dev.id) || out.by_onu.contains_key(&(onu.olt_id, onu.idx.clone())) {
            ("already_paired", format!("Calon dari {}, tetapi salah satu sisi sudah berpasangan dengan identitas/manual yang lebih kuat", basis_reason(basis)))
        } else if ambiguous {
            ("ambiguous", format!("Ambigu dari {}: calon tidak unik satu lawan satu, perlu mapping manual", basis_reason(basis)))
        } else {
            ("unmatched", format!("Calon dari {} belum dipasangkan", basis_reason(basis)))
        };
        push_candidate(&mut out, PairCandidate {
            device_id: dev.id.clone(), olt_id: onu.olt_id,
            idx: onu.idx.clone(), basis, strength: *strength,
            status: status.into(), reason,
        });
    }
    for list in out.candidates_by_device.values_mut()
        .chain(out.candidates_by_onu.values_mut()) {
        list.sort_by(|a, b| b.strength.cmp(&a.strength)
            .then_with(|| a.device_id.cmp(&b.device_id))
            .then_with(|| a.idx.cmp(&b.idx)));
        list.dedup_by(|a, b| a.device_id == b.device_id
            && a.olt_id == b.olt_id && a.idx == b.idx && a.basis == b.basis);
    }

    out
}

/// Cek berkala OLT jatuh tempo tepat saat umur cek terakhir mencapai
/// jedanya (300 detik = mulai lagi pada detik ke-300, bukan 301 dan
/// bukan menunggu siklus 60 detik berikutnya). last_poll_at dicatat
/// saat polling MULAI, jadi jeda dihitung mulai-ke-mulai dan durasi
/// walk SNMP tidak menggeser jadwal berikutnya.
pub fn olt_poll_due(last_poll_at: &str, poll_secs: i64) -> bool {
    match rfc3339_age_secs(last_poll_at) {
        Some(age) => age >= normalize_olt_poll_secs(poll_secs),
        None => true,
    }
}

/// Script provision bawaan `bootstrap` yang dikelola aplikasi: jeda
/// informnya mengikuti pengaturan periodic_inform_interval, bukan
/// terkunci 60 detik saat pengaturan sudah diganti (mis. 300).
fn bootstrap_provision_script(seconds: i64) -> String {
    format!("// Bootstrap provision: set PeriodicInformInterval = {seconds}s\ndeclare(\"InternetGatewayDevice.ManagementServer.PeriodicInformEnable\", null, {{value: true}});\ndeclare(\"InternetGatewayDevice.ManagementServer.PeriodicInformInterval\", null, {{value: {seconds}}});")
}

/// Samakan provision bawaan bootstrap dengan jeda inform pengaturan.
/// Hanya script yang persis bentuk bawaan (angka berapa pun) yang
/// diperbarui; script bootstrap hasil edit pengguna tidak disentuh.
fn sync_bootstrap_provision_conn(conn: &Connection) -> Result<usize> {
    let seconds: i64 = conn
        .query_row("SELECT value FROM settings WHERE key='periodic_inform_interval'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|n| (30..=86400).contains(n))
        .unwrap_or(60);
    let script: Option<String> = conn
        .query_row("SELECT script FROM provisions WHERE id='bootstrap'", [], |r| r.get(0))
        .ok();
    let Some(script) = script else { return Ok(0) };
    // Bentuk bawaan dikenali dari awalan komentar + angka jedanya;
    // isi selain angka harus persis sama dengan templat bawaan.
    // Seed lama menyimpan "\n" literal (bukan newline); bentuk itu
    // tetap dikenali sebagai templat bawaan dan ditulis ulang rapi.
    let normalized = script.replace("\\n", "\n");
    let managed = normalized
        .strip_prefix("// Bootstrap provision: set PeriodicInformInterval = ")
        .and_then(|rest| rest.split_once('s'))
        .and_then(|(num, _)| num.trim().parse::<i64>().ok())
        .map(|old| normalized == bootstrap_provision_script(old))
        .unwrap_or(false);
    if !managed || script == bootstrap_provision_script(seconds) {
        return Ok(0);
    }
    Ok(conn.execute(
        "UPDATE provisions SET script=?1, updated_at=?2 WHERE id='bootstrap'",
        params![bootstrap_provision_script(seconds), now_rfc3339()],
    )?)
}

/// Satu-satunya definisi antrean tugas untuk Dasbor, Pusat/TV, ACS,
/// Pengaturan, dan Briefing: menunggu + berjalan adalah antrean aktif,
/// gagal adalah riwayat gagal (bukan ikut antrean aktif).
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct TaskQueueCounts {
    pub pending_tasks: i64,
    pub running_tasks: i64,
    pub failed_tasks: i64,
    pub done_tasks: i64,
    pub cancelled_tasks: i64,
}

impl TaskQueueCounts {
    pub fn queue_tasks(&self) -> i64 { self.pending_tasks + self.running_tasks }
}

pub fn task_queue_counts_conn(conn: &Connection) -> Result<TaskQueueCounts> {
    let (pending_tasks, running_tasks, failed_tasks, done_tasks, cancelled_tasks): (i64, i64, i64, i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(status='pending'),0), COALESCE(SUM(status='running'),0), COALESCE(SUM(status='failed'),0), COALESCE(SUM(status='done'),0), COALESCE(SUM(status IN ('cancelled','canceled')),0) FROM tasks",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    Ok(TaskQueueCounts { pending_tasks, running_tasks, failed_tasks, done_tasks, cancelled_tasks })
}

pub fn is_recent_rfc3339(ts: &str, max_age_seconds: i64) -> bool {
    OffsetDateTime::parse(ts, &Rfc3339)
        .ok()
        .map(|dt| { let age = (OffsetDateTime::now_utc() - dt).whole_seconds(); age <= max_age_seconds && age >= -60 })
        .unwrap_or(false)
}

/// Ambang tugas "running" dianggap macet (detik). Sesi CWMP yang
/// sehat selesai jauh di bawah ini; lewat ambang ini tugas dibersihkan
/// aman tanpa mengirim perintah baru ke modem.
pub const TASK_RUNNING_STALE_SECS: i64 = 300;
/// Jendela inform modem dianggap melapor (detik), sama seperti definisi
/// lama di semua permukaan.
pub const ONLINE_INFORM_WINDOW_SECS: i64 = 600;
/// Masa tenggang sesudah ACS restart sebelum modem tanpa bukti
/// PPPoE/ONU boleh dinyatakan offline terbukti (detik).
pub const RESTART_GRACE_SECS: i64 = 1800;

pub const ONLINE_STATE_ONLINE: &str = "online";
pub const ONLINE_STATE_BELUM: &str = "belum_melapor_sejak_restart";
pub const ONLINE_STATE_OFFLINE: &str = "offline";

/// Keadaan online satu modem beserta alasan bahasa biasa dan bukti
/// pendukungnya. Satu definisi untuk stats/insights/daftar/detail/
/// briefing/Cindy/badge: online + belum_melapor + offline = total.
#[derive(Debug, Clone, Serialize)]
pub struct OnlineInfo {
    pub state: String,
    pub label: String,
    pub reason: String,
    pub evidence: Vec<String>,
}

impl OnlineInfo {
    pub fn is_online(&self) -> bool { self.state == ONLINE_STATE_ONLINE }
    pub fn is_belum(&self) -> bool { self.state == ONLINE_STATE_BELUM }
    pub fn is_offline(&self) -> bool { self.state == ONLINE_STATE_OFFLINE }
}

/// Klasifikasi murni keadaan online.
///
/// - Inform dalam jendela 10 menit = online (melapor ke ACS).
/// - Inform basi tetapi ada bukti segar PPPoE aktif / ONU online:
///   modem terbukti hidup. Bila inform terakhir sebelum ACS restart,
///   keadaannya "belum melapor sejak restart" (bukan offline, bukan
///   online melapor); bila inform sesudah restart tetapi basi, online
///   berdasarkan bukti itu dengan alasan jujur.
/// - Tanpa bukti: offline terbukti hanya bila inform sudah lewat
///   jendela DAN (inform sesudah restart, atau sudah lewat masa
///   tenggang restart, atau modem sudah lama tidak melapor sebelum
///   restart). Di dalam masa tenggang, modem yang sebelum restart
///   masih melapor dinyatakan belum melapor sejak restart, bukan
///   offline massal sesaat sesudah update/restart.
pub fn classify_online(
    last_inform: &str,
    now_unix: i64,
    process_started_unix: i64,
    pppoe_active: bool,
    onu_online: bool,
) -> OnlineInfo {
    let mut evidence: Vec<String> = Vec::new();
    if pppoe_active { evidence.push("PPPoE aktif di MikroTik".to_string()); }
    if onu_online { evidence.push("ONU online di SmartOLT".to_string()); }
    let inform_unix = rfc3339_unix(last_inform);
    let inform_age = inform_unix.map(|t| now_unix - t);
    let inform_recent = inform_age
        .map(|age| (-60..=ONLINE_INFORM_WINDOW_SECS).contains(&age))
        .unwrap_or(false);
    if inform_recent {
        let before_restart = inform_unix
            .map(|t| t < process_started_unix).unwrap_or(false);
        return OnlineInfo {
            state: ONLINE_STATE_ONLINE.to_string(),
            label: "Online".to_string(),
            reason: if before_restart {
                "Inform terakhir sebelum ACS restart masih dalam jendela 10 menit".to_string()
            } else {
                "Melapor ke ACS dalam 10 menit terakhir".to_string()
            },
            evidence,
        };
    }
    let inform_before_restart = match inform_unix {
        Some(t) => t < process_started_unix,
        None => true,
    };
    if !evidence.is_empty() {
        // Bukti ONU/PPPoE hidup + inform belum terlalu lama:
        // online, bukan "belum melapor" berkepanjangan sesudah
        // restart (51 modem tertahan padahal ONU online).
        if inform_age.map(|age| (-60..=1800).contains(&age)).unwrap_or(false) {
            return OnlineInfo {
                state: ONLINE_STATE_ONLINE.to_string(),
                label: "Online".to_string(),
                reason: format!(
                    "Inform terakhir dalam 30 menit dan {} menunjukkan modem hidup",
                    evidence.join(" dan ")),
                evidence,
            };
        }
        if inform_before_restart {
            return OnlineInfo {
                state: ONLINE_STATE_BELUM.to_string(),
                label: "Belum melapor sejak ACS restart".to_string(),
                reason: format!(
                    "Belum ada inform sejak ACS restart, tetapi {} menunjukkan modem hidup; bukan offline terbukti",
                    evidence.join(" dan ")),
                evidence,
            };
        }
        return OnlineInfo {
            state: ONLINE_STATE_ONLINE.to_string(),
            label: "Online".to_string(),
            reason: format!(
                "Inform ACS sudah lewat 10 menit, tetapi {} menunjukkan modem hidup",
                evidence.join(" dan ")),
            evidence,
        };
    }
    let process_age = now_unix - process_started_unix;
    let was_reporting_before_restart = inform_unix
        .map(|t| t >= process_started_unix - RESTART_GRACE_SECS)
        .unwrap_or(false);
    if inform_before_restart
        && was_reporting_before_restart
        && process_age < RESTART_GRACE_SECS
    {
        return OnlineInfo {
            state: ONLINE_STATE_BELUM.to_string(),
            label: "Belum melapor sejak ACS restart".to_string(),
            reason: "ACS baru restart dan inform berikutnya belum masuk; bukti PPPoE/ONU belum terbaca, jadi belum terbukti offline".to_string(),
            evidence,
        };
    }
    OnlineInfo {
        state: ONLINE_STATE_OFFLINE.to_string(),
        label: "Offline".to_string(),
        reason: if inform_unix.is_none() {
            "Belum pernah melapor ke ACS dan tidak ada bukti PPPoE/ONU online".to_string()
        } else {
            "Tidak melapor ke ACS lebih dari 10 menit dan tidak ada bukti PPPoE/ONU online".to_string()
        },
        evidence,
    }
}

/// Bukti hidup per modem dari sumber segar: sesi PPPoE aktif MikroTik
/// (daftar pengguna aktif poll terakhir, dicek <= 3 menit lalu) dan
/// ONU pasangan resolver yang online pada data OLT segar. Pasangan
/// ambigu tidak ditebak jadi bukti modem tertentu.
pub fn online_evidence_conn(
    conn: &Connection,
    now_unix: i64,
) -> HashMap<String, (bool, bool)> {
    let mut out: HashMap<String, (bool, bool)> = HashMap::new();
    // --- PPPoE aktif ---
    let mut pppoe_active_keys: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT top_users_json, ppp_checked_at FROM mikrotiks WHERE enabled <> 0",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (raw, checked_at) in rows.flatten() {
                // Poll MikroTik tiap 5 detik; data sesi ditahan maks
                // 2 menit saat poll gagal sesaat. Lewat 3 menit daftar
                // ini bukan bukti sekarang.
                if checked_at <= 0 || now_unix - checked_at > 180
                    || checked_at - now_unix > 60 {
                    continue;
                }
                if let Ok(users) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
                    for u in users {
                        let kind = u["kind"].as_str().unwrap_or("");
                        if kind != "pppoe" && kind != "campuran" { continue; }
                        if let Some(name) = u["username"].as_str() {
                            let key = match_norm_acct(name);
                            if !key.is_empty() { pppoe_active_keys.insert(key); }
                        }
                    }
                }
            }
        }
    }
    if pppoe_active_keys.is_empty() {
        // Cadangan: catatan pemakaian per pengguna yang baru terlihat
        // pada poll MikroTik terakhir (last_seen_at segar).
        if let Ok(mut stmt) = conn.prepare(
            "SELECT username FROM mikrotik_user_usage              WHERE kind IN ('pppoe','campuran') AND last_seen_at >= ?1                AND last_seen_at <= ?2",
        ) {
            if let Ok(rows) = stmt.query_map(
                params![now_unix - 180, now_unix + 60],
                |r| r.get::<_, String>(0),
            ) {
                for name in rows.flatten() {
                    let key = match_norm_acct(&name);
                    if !key.is_empty() { pppoe_active_keys.insert(key); }
                }
            }
        }
    }
    // --- Perangkat + ONU pasangan ---
    let devices: Vec<MatchDevice> = {
        let mut v = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, wan_mac, serial_number, pppoe_username FROM devices",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok(MatchDevice {
                id: r.get(0)?, wan_mac: r.get(1)?,
                serial: r.get(2)?, pppoe: r.get(3)?,
            })) {
                v.extend(rows.flatten());
            }
        }
        v
    };
    for d in &devices {
        let key = match_norm_acct(&d.pppoe);
        if !key.is_empty() && pppoe_active_keys.contains(&key) {
            out.entry(d.id.clone()).or_default().0 = true;
        }
    }
    // ONU online segar per kunci (olt_id, idx).
    let mut onu_online_keys: HashSet<(i64, String)> = HashSet::new();
    let mut match_onus: Vec<MatchOnu> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT o.olt_id, o.idx, o.name, o.mac, o.pon_port, o.status,                 COALESCE(t.last_success_at,''), COALESCE(t.poll_secs,300)          FROM olt_onus o LEFT JOIN olts t ON t.id = o.olt_id",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((
            r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?, r.get::<_, String>(5)?,
            r.get::<_, String>(6)?, r.get::<_, i64>(7)?,
        ))) {
            for (olt_id, idx, name, mac, pon_port, status, last_success, poll_secs)
                in rows.flatten()
            {
                if status == "online"
                    && !olt_data_stale(rfc3339_age_secs(&last_success), poll_secs)
                {
                    onu_online_keys.insert((olt_id, idx.clone()));
                }
                match_onus.push(MatchOnu { olt_id, idx, name, mac, pon_port });
            }
        }
    }
    if !match_onus.is_empty() && !devices.is_empty() {
        let manual: HashMap<(i64, String), String> = {
            let mut map = HashMap::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT olt_id, idx, device_id FROM onu_device_map",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| Ok((
                    r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))) {
                    for (olt_id, idx, device_id) in rows.flatten() {
                        map.insert((olt_id, idx), device_id);
                    }
                }
            }
            map
        };
        let resolution = resolve_onu_device_pairs(&devices, &match_onus, &manual);
        for (key, pair) in &resolution.by_onu {
            if onu_online_keys.contains(key)
                && !resolution.device_ambiguous(&pair.device_id)
            {
                out.entry(pair.device_id.clone()).or_default().1 = true;
            }
        }
    }
    out
}

/// Keadaan online semua modem + hitungannya, dari satu bacaan bukti.
/// Mengembalikan (per modem, online, belum_melapor, offline).
pub fn online_states_conn(
    conn: &Connection,
    now_unix: i64,
    process_started_unix: i64,
) -> (HashMap<String, OnlineInfo>, i64, i64, i64) {
    let evidence = online_evidence_conn(conn, now_unix);
    let mut map: HashMap<String, OnlineInfo> = HashMap::new();
    let (mut online, mut belum, mut offline) = (0i64, 0i64, 0i64);
    if let Ok(mut stmt) = conn.prepare("SELECT id, last_inform FROM devices") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (id, last_inform) in rows.flatten() {
                let (pppoe, onu) = evidence.get(&id).copied().unwrap_or_default();
                let info = classify_online(
                    &last_inform, now_unix, process_started_unix, pppoe, onu);
                match info.state.as_str() {
                    ONLINE_STATE_ONLINE => online += 1,
                    ONLINE_STATE_BELUM => belum += 1,
                    _ => offline += 1,
                }
                map.insert(id, info);
            }
        }
    }
    (map, online, belum, offline)
}

struct PoolInner {
    path: String,
    idle: Mutex<Vec<Connection>>,
    available: Condvar,
    total: AtomicUsize,
    max: usize,
    /// Satu antrean penulis untuk jalur panas inform + backup.
    /// SQLite WAL hanya mengizinkan satu penulis; enam koneksi pool
    /// yang berebut menulis membuat transaksi deferred gagal
    /// "database is locked" saat naik dari baca ke tulis (busy
    /// handler tidak berlaku untuk upgrade snapshot). Mengantre di
    /// mutex proses jauh lebih murah daripada gagal + modem retry.
    write_lock: Mutex<()>,
    /// Cache pengaturan TTL pendek: get_all_settings dipanggil
    /// 2x per inform + tiap scheduler; tanpa cache 227 inform
    /// bersamaan membaca tabel settings ratusan kali/detik.
    /// save_settings membatalkan cache seketika; penulisan langsung
    /// lain (flag migrasi) terbaca maks 2 detik kemudian.
    settings_cache: RwLock<Option<(std::time::Instant, HashMap<String, String>)>>,
    /// Cache snapshot kanonis TTL pendek khusus NBI/Billing yang
    /// polling listing: snapshot penuh memuat semua modem+ONU+
    /// resolver, tidak boleh dihitung ulang tiap request.
    canonical_cache: RwLock<Option<(std::time::Instant, serde_json::Value)>>,
    locked_retries: AtomicU64,
    locked_failures: AtomicU64,
}

struct PooledConn {
    pool: Arc<PoolInner>,
    conn: Option<Connection>,
}

impl Deref for PooledConn {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("sqlite connection already returned")
    }
}

impl DerefMut for PooledConn {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.conn.as_mut().expect("sqlite connection already returned")
    }
}

impl Drop for PooledConn {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            match self.pool.idle.lock() {
                Ok(mut idle) => idle.push(conn),
                Err(_) => { self.pool.total.fetch_sub(1, Ordering::SeqCst); }
            }
            self.pool.available.notify_one();
        }
    }
}

#[derive(Clone)]
pub struct Db {
    inner: Arc<PoolInner>,
    /// Waktu proses ACS ini mulai (unix). Patokan keadaan
    /// "belum melapor sejak restart": modem yang inform terakhirnya
    /// sebelum waktu ini belum terbukti offline hanya karena ACS
    /// baru naik (audit live 0.3.24: online jatuh 218 -> 140 dalam
    /// 5 menit sesudah update padahal PPPoE/ONU tetap online).
    started_unix: i64,
}

fn open_connection(path: &str) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA busy_timeout = 10000;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA cache_size = -2048;
         PRAGMA temp_store = MEMORY;
         PRAGMA wal_autocheckpoint = 1000;
         PRAGMA journal_size_limit = 16777216;",
    )?;
    Ok(conn)
}

/// Error SQLite sibuk/terkunci yang layak dicoba lagi.
fn is_sqlite_busy(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause.downcast_ref::<rusqlite::Error>()
            .and_then(|e| e.sqlite_error_code())
            .map(|code| matches!(code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked))
            .unwrap_or(false)
    }) || err.to_string().contains("database is locked")
        || err.to_string().contains("database table is locked")
}

/// Jeda retry locked: naik bertahap + jitter dari id modem agar
/// 227 modem tidak bangun dan berebut pada milidetik yang sama.
fn busy_retry_delay(attempt: u32, seed: &str) -> std::time::Duration {
    let base = (25u64 << attempt.min(4)).min(400);
    let hash = seed.bytes().fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
    let jitter = (hash.wrapping_add(attempt as u64 * 17)) % 50;
    std::time::Duration::from_millis(base + jitter)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub id: String,
    pub oui: String,
    pub manufacturer: String,
    pub product_class: String,
    pub model_name: String,
    pub serial_number: String,
    pub software_version: String,
    pub hardware_version: String,
    pub data_model: String,
    pub vendor_profile: String,
    pub connection_request_url: String,
    pub connection_request_user: String,
    pub connection_request_pass: String,
    pub ip_address: String,
    pub last_inform: String,
    pub inform_events: String,
    pub tags: Vec<String>,
    pub rx_power: Option<f64>,
    #[serde(default)]
    pub rx_updated_at: String,
    #[serde(default)]
    pub rx_source_path: String,
    pub tx_power: Option<f64>,
    pub temperature: Option<f64>,
    pub pon_mode: String,
    pub wlan_ssid: String,
    #[serde(default)]
    pub wlan_ssids: Vec<String>,
    pub wlan_password: String,
    pub pppoe_username: String,
    pub pppoe_ip: String,
    pub wan_mac: String,
    pub vlan_id: String,
    pub active_devices: i64,
    pub uptime_seconds: i64,
    /// Keadaan online tiga nilai dari backend (satu definisi untuk
    /// stats/insights/daftar/detail): "online" |
    /// "belum_melapor_sejak_restart" | "offline".
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub online_state: String,
    #[serde(default)]
    pub online_label: String,
    #[serde(default)]
    pub online_reason: String,
    #[serde(default)]
    pub online_evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamRecord {
    pub path: String,
    pub value: String,
    pub param_type: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub device_id: String,
    pub task_type: String,
    #[serde(default)]
    pub task_type_label: String,
    pub payload: String,
    pub status: String,
    #[serde(default)]
    pub status_label: String,
    pub result: String,
    #[serde(default)]
    pub result_label: String,
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    /// Tugas "running" yang sudah melewati ambang macet: ditandai
    /// jujur dan dibersihkan aman (lihat reset_stale_running_tasks),
    /// bukan tampil berjalan selamanya.
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub running_age_secs: Option<i64>,
}

impl TaskRecord {
    /// Isi label bahasa biasa dari kode mentahnya; kode mentah
    /// tetap ada untuk rincian teknis/filter.
    pub fn fill_labels(&mut self) {
        self.task_type_label = task_type_label(&self.task_type);
        self.status_label = task_status_label(&self.status);
        self.result_label = task_result_label(&self.result);
        if self.status == "running" {
            self.running_age_secs = rfc3339_age_secs(&self.updated_at);
            self.stale = self.running_age_secs
                .map(|age| age > TASK_RUNNING_STALE_SECS).unwrap_or(false);
            if self.stale {
                self.status_label =
                    "Berjalan terlalu lama (macet, sedang dibersihkan)".to_string();
            }
        } else {
            self.running_age_secs = None;
            self.stale = false;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaultRecord {
    pub id: String,
    pub device_id: String,
    pub channel: String,
    pub code: String,
    pub message: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditLogRecord {
    pub id: i64,
    pub actor: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub role_label: String,
    pub action: String,
    #[serde(default)]
    pub action_label: String,
    pub target: String,
    pub detail: String,
    #[serde(default)]
    pub detail_label: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RxHistoryRecord {
    pub rx_power: f64,
    pub tx_power: Option<f64>,
    pub temperature: Option<f64>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetRecord {
    #[serde(rename = "_id")]
    pub id: String,
    pub channel: String,
    pub weight: i64,
    pub precondition: String,
    pub events: serde_json::Value,
    pub configurations: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptRecord {
    #[serde(rename = "_id")]
    pub id: String,
    pub script: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcsFileRecord {
    #[serde(rename = "_id")]
    pub id: String,
    pub file_type: String,
    pub oui: String,
    pub product_class: String,
    pub version: String,
    pub size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardStats {
    pub total_devices: i64,
    pub online_devices: i64,
    pub offline_devices: i64,
    #[serde(default)]
    pub belum_melapor_devices: i64,
    #[serde(default)]
    pub process_started_at: String,
    pub high_rx_devices: i64,
    pub total_faults: i64,
    pub pending_tasks: i64,
    pub running_tasks: i64,
    pub failed_tasks: i64,
    pub rx_excellent: i64,
    pub rx_good: i64,
    pub rx_warning: i64,
    pub rx_critical: i64,
    pub rx_unknown: i64,
    pub rx_thresholds: RxThresholds,
    pub vendors: Vec<VendorStat>,
    pub critical_devices: Vec<DeviceRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorStat {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemHealth {
    pub db_bytes: u64,
    pub wal_bytes: u64,
    pub shm_bytes: u64,
    pub total_devices: i64,
    pub online_devices: i64,
    pub offline_devices: i64,
    #[serde(default)]
    pub belum_melapor_devices: i64,
    #[serde(default)]
    pub process_started_at: String,
    pub critical_devices: i64,
    pub pending_tasks: i64,
    pub running_tasks: i64,
    pub failed_tasks: i64,
    pub total_faults: i64,
    pub last_inform: String,
    pub duplicate_serial_groups: i64,
    pub new_devices_24h: i64,
    pub rx_worsening_24h: i64,
    pub firmware_inventory: Vec<VendorStat>,
    /// Penjelasan cakupan inventaris firmware di atas: hitungan
    /// versi SEMUA modem tanpa pengelompokan model, jadi beda
    /// dari daftar firmware lama Pusat yang per pabrikan+model.
    #[serde(default)]
    pub firmware_inventory_note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlarmCandidate {
    pub device_id: String,
    pub kind: String,
    pub serial_number: String,
    pub model_name: String,
    pub pppoe_username: String,
    pub rx_power: Option<f64>,
    pub last_inform: String,
    // Asal alarm SmartOLT (0/'' untuk alarm modem ACS biasa).
    pub olt_id: i64,
    pub olt_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DeviceListQuery {
    pub q: Option<String>,
    pub status: Option<String>,
    pub vendor: Option<String>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: u32,
    pub limit: u32,
    pub total_pages: u32,
    pub pending_tasks: i64,
    pub running_tasks: i64,
    pub failed_tasks: i64,
    pub done_tasks: i64,
    pub cancelled_tasks: i64,
}

impl<T> Paged<T> {
    fn new(items: Vec<T>, total: i64, requested_page: u32, limit: u32) -> Self {
        let total_pages = if total <= 0 {
            0
        } else {
            ((total as u64 + limit as u64 - 1) / limit as u64) as u32
        };
        let page = if total_pages == 0 {
            1
        } else {
            requested_page.max(1).min(total_pages)
        };
        Self {
            items,
            total,
            page,
            limit,
            total_pages,
            pending_tasks: 0,
            running_tasks: 0,
            failed_tasks: 0,
            done_tasks: 0,
            cancelled_tasks: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceListPage {
    #[serde(flatten)]
    pub page: Paged<DeviceRecord>,
    pub counts: HashMap<String, i64>,
    pub thresholds: RxThresholds,
}

fn map_device_row(r: &rusqlite::Row) -> rusqlite::Result<DeviceRecord> {
    let tags_str: String = r.get(16)?;
    let tags: Vec<String> = serde_json::from_str(&tags_str).unwrap_or_default();
    Ok(DeviceRecord {
        id: r.get(0)?,
        oui: r.get(1)?,
        manufacturer: r.get(2)?,
        product_class: r.get(3)?,
        model_name: r.get(4)?,
        serial_number: r.get(5)?,
        software_version: r.get(6)?,
        hardware_version: r.get(7)?,
        data_model: r.get(8)?,
        vendor_profile: r.get(9)?,
        connection_request_url: r.get(10)?,
        connection_request_user: r.get(11)?,
        connection_request_pass: r.get(12)?,
        ip_address: r.get(13)?,
        last_inform: r.get(14)?,
        inform_events: r.get(15)?,
        tags,
        rx_power: r.get(17)?,
        tx_power: r.get(18)?,
        temperature: r.get::<_, Option<f64>>(19)?.and_then(crate::vendor::sane_temperature_c),
        pon_mode: r.get(20)?,
        wlan_ssid: r.get(21)?,
        wlan_ssids: Vec::new(),
        wlan_password: r.get(22)?,
        pppoe_username: r.get(23)?,
        pppoe_ip: r.get(24)?,
        wan_mac: r.get(25)?,
        vlan_id: r.get(26)?,
        active_devices: r.get(27)?,
        uptime_seconds: r.get(28)?,
        rx_updated_at: r.get(29)?,
        rx_source_path: r.get(30)?,
        online: false,
        online_state: String::new(),
        online_label: String::new(),
        online_reason: String::new(),
        online_evidence: Vec::new(),
    })
}


/// Label peran aktor audit yang terbaca manusia: admin utama tampil
/// "Admin utama" (bukan "admin" mentah), peran lain diterjemahkan.
pub fn audit_role_label(actor: &str, role: &str, main_admin: &str) -> String {
    if !main_admin.trim().is_empty() && actor.eq_ignore_ascii_case(main_admin.trim()) {
        return "Admin utama".to_string();
    }
    match role {
        "admin" => "Admin".to_string(),
        "teknisi" => "Teknisi".to_string(),
        "viewer" => "Hanya lihat".to_string(),
        "" => "Admin".to_string(),
        other => other.to_string(),
    }
}

/// Label aksi audit dalam bahasa biasa. Kode mentah (mis.
/// "mikrotik_delete") tidak boleh tampil di permukaan biasa;
/// kode yang belum dikenal dirapikan, bukan ditampilkan mentah.
pub fn audit_action_label(action: &str) -> String {
    let label = match action {
        "login" => "Login panel",
        "logout" => "Logout panel",
        "login_failed" => "Login gagal",
        "login_locked" => "Login dikunci sementara",
        "reboot" => "Reboot modem",
        "wifi_change" => "Ganti WiFi modem",
        "factory_reset" => "Reset pabrik modem",
        "push_firmware" => "Kirim firmware ke modem",
        "delete_device" => "Hapus modem",
        "bulk_delete_devices" => "Hapus banyak modem",
        "restore_deleted_device" => "Pulihkan pendaftaran modem",
        "delete_object" => "Hapus objek di modem",
        "add_wan" => "Tambah WAN modem",
        "save_settings" => "Ubah pengaturan",
        "save_user" => "Simpan pengguna panel",
        "delete_user" => "Hapus pengguna panel",
        "download_backup" => "Unduh cadangan data",
        "export_devices_csv" => "Unduh daftar modem (CSV)",
        "export_olt_csv" => "Unduh daftar ONU (CSV)",
        "daily_report_csv" => "Unduh laporan harian",
        "device_note" => "Ubah catatan modem",
        "device_odp" => "Ubah data ODP modem",
        "device_cr_creds" => "Ubah kredensial Connection Request",
        "olt_create" => "Tambah OLT",
        "olt_update" => "Ubah OLT",
        "olt_delete" => "Hapus OLT",
        "olt_poll" | "olt_poll_all" | "olt_test" => "Baca ulang SmartOLT",
        "onu_map" => "Cocokkan ONU ke modem",
        "onu_auto_map" => "Cocokkan otomatis ONU ke modem",
        "onu_unmap" => "Lepas cocokkan ONU",
        "odp_location" => "Ubah lokasi ODP",
        "mikrotik_create" => "Tambah MikroTik",
        "mikrotik_update" => "Ubah MikroTik",
        "mikrotik_delete" => "Hapus MikroTik",
        "mikrotik_backup" => "Buat cadangan konfigurasi MikroTik",
        "mikrotik_backup_download" => "Unduh cadangan konfigurasi MikroTik",
        "update_acs_dimulai" => "Pembaruan ACS dimulai",
        "update_acs" => "Pembaruan ACS terpasang",
        "update_acs_gagal" => "Pembaruan ACS gagal",
        "clear_faults" => "Bersihkan daftar gangguan",
        "task_cancel" => "Batalkan perintah",
        "task_retry" => "Antrekan ulang perintah",
        "alarm_webhook_test" => "Tes alarm webhook",
        "briefing_settings" => "Ubah pengaturan briefing WhatsApp",
        "briefing_technician_add" => "Tambah penerima briefing",
        "briefing_technician_delete" => "Hapus penerima briefing",
        "briefing_wa_connect" => "Hubungkan WhatsApp briefing",
        "briefing_wa_disconnect" => "Putuskan WhatsApp briefing",
        "briefing_test" => "Tes briefing WhatsApp",
        "import_genieacs" => "Impor dari GenieACS",
        "bulk_set_superuser" => "Atur akun superuser banyak modem",
        "bulk_set_regular_user" => "Atur akun pengguna banyak modem",
        "bulk_set_wan_user" => "Atur akun WAN banyak modem",
        "bulk_inform_interval" => "Atur jeda inform banyak modem",
        "bulk_set_acs_url" => "Atur alamat ACS banyak modem",
        "acs_save_preset" => "Simpan preset ACS",
        "acs_delete_preset" => "Hapus preset ACS",
        "acs_save_provision" => "Simpan provision ACS",
        "acs_delete_provision" => "Hapus provision ACS",
        "acs_save_vparam" => "Simpan parameter virtual ACS",
        "acs_delete_vparam" => "Hapus parameter virtual ACS",
        "acs_delete_file" => "Hapus berkas ACS",
        "cindy_reboot" => "Reboot modem via Cindy",
        "cindy_refresh_device" => "Refresh modem via Cindy",
        "cindy_olt_poll" => "Baca ulang OLT via Cindy",
        "cindy_mikrotik_poll" => "Baca ulang MikroTik via Cindy",
        _ => return humanize_code(action),
    };
    label.to_string()
}

/// Rapikan kode tak dikenal jadi kata biasa ("foo_bar" -> "Foo bar")
/// supaya tidak ada kode mentah bergaris bawah di permukaan biasa.
pub fn humanize_code(code: &str) -> String {
    let text = code.trim().replace('_', " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Detail audit untuk permukaan biasa: path folder server
/// (mis. /opt/.../update-backups/...) tidak ditampilkan; cukup
/// disebut cadangan tersimpan di server. Berlaku juga untuk
/// baris audit lama yang detailnya sudah terlanjur berisi path.
pub fn audit_detail_label(detail: &str) -> String {
    let mut out = String::with_capacity(detail.len());
    for token in detail.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end();
        let suffix = &token[trimmed.len()..];
        // Token path absolut Unix: diawali / dan punya / berikutnya,
        // atau persis folder sistem yang dikenal.
        let core = trimmed.trim_matches(|c| matches!(c, '(' | ')' | ',' | ';' | '"'));
        let is_path = core.starts_with('/')
            && (core[1..].contains('/')
                || matches!(core, "/opt" | "/root" | "/home" | "/var" | "/etc"
                    | "/tmp" | "/usr" | "/srv" | "/data"));
        if is_path {
            out.push_str("folder cadangan di server");
            out.push_str(suffix);
        } else {
            out.push_str(token);
        }
    }
    // Frasa lama "backup di folder cadangan di server" dirapikan.
    out.replace("backup di folder cadangan di server",
                "cadangan tersimpan di server")
        .replace("Backup binary+DB di folder cadangan di server",
                 "Cadangan binary+DB tersimpan di server")
}

/// Label jenis perintah (task) dalam bahasa biasa.
pub fn task_type_label(task_type: &str) -> String {
    let label = match task_type {
        "get_params" | "refresh" => "Baca data modem",
        "set_params" => "Ubah pengaturan modem",
        "reboot" => "Reboot modem",
        "factory_reset" => "Reset pabrik modem",
        "add_object" => "Tambah objek di modem",
        "delete_object" => "Hapus objek di modem",
        "download" => "Unduh firmware ke modem",
        "summon" => "Panggil modem melapor",
        _ => return humanize_code(task_type),
    };
    label.to_string()
}

/// Label status perintah dalam bahasa biasa.
pub fn task_status_label(status: &str) -> String {
    let label = match status {
        "pending" => "Menunggu modem melapor",
        "running" => "Sedang dijalankan",
        "done" => "Selesai",
        "failed" => "Gagal",
        "skipped" => "Dilewati (tidak didukung)",
        "cancelled" => "Dibatalkan",
        _ => return humanize_code(status),
    };
    label.to_string()
}

/// Hasil perintah dalam bahasa biasa, termasuk hasil lama berbahasa
/// Inggris/kode mentah yang sudah tersimpan di database.
pub fn task_result_label(result: &str) -> String {
    let text = result.trim();
    if text.is_empty() {
        return String::new();
    }
    // "Updated 12 parameters" (hasil lama)
    if let Some(rest) = text.strip_prefix("Updated ") {
        if let Some(n) = rest.strip_suffix(" parameters") {
            return format!("{n} parameter modem diperbarui");
        }
    }
    if let Some(rest) = text.strip_suffix(" parameter modem diperbarui") {
        let _ = rest;
        return text.to_string();
    }
    let label = match text {
        "Command accepted by CPE" => "Perintah diterima modem",
        "Unsupported task type" => "Jenis perintah tidak didukung",
        "Task get_params tanpa path valid" =>
            "Perintah baca data modem tanpa alamat parameter yang valid",
        "Task add_object tanpa object_name valid" =>
            "Perintah tambah objek tanpa nama objek yang valid",
        "Task delete_object tanpa object_name valid" =>
            "Perintah hapus objek tanpa nama objek yang valid",
        "Task download tanpa URL http/https valid" =>
            "Perintah unduh firmware tanpa alamat unduhan yang valid",
        "Skipped: tidak ada parameter yang bisa dikirim" =>
            "Dilewati: tidak ada parameter yang bisa dikirim",
        "Skipped: subtree opsional tidak didukung model ONT ini" =>
            "Dilewati: bagian data opsional tidak didukung model modem ini",
        "ok" => "Berhasil",
        _ => "",
    };
    if !label.is_empty() {
        return label.to_string();
    }
    if let Some(rest) = text.strip_prefix("Applied (status=") {
        let status = rest.trim_end_matches(')');
        return if status == "1" {
            "Pengaturan diterapkan ke modem (berlaku sesudah modem restart)".to_string()
        } else if status == "0" {
            "Pengaturan diterapkan ke modem".to_string()
        } else {
            "Pengaturan gagal diterapkan ke modem".to_string()
        };
    }
    if let Some(rest) = text.strip_prefix("Applied (status=") {
        let _ = rest;
    }
    if text.starts_with("Object deleted") {
        return "Objek di modem dihapus".to_string();
    }
    if let Some(rest) = text.strip_prefix("Object created: instance=") {
        let n = rest.split_whitespace().next().unwrap_or("");
        return format!("Objek baru dibuat di modem (nomor {n})");
    }
    if text.starts_with("Download started") {
        return "Unduhan firmware dimulai di modem".to_string();
    }
    if text.starts_with("AddObject gagal") {
        return "Gagal membuat objek baru di modem".to_string();
    }
    if let Some(rest) = text.strip_prefix("Skipped: ") {
        return format!("Dilewati: {rest}");
    }
    // Hasil lain (mis. pesan fault modem) ditampilkan apa adanya
    // sesudah path server disaring.
    audit_detail_label(text)
}

fn like_pattern(q:&str)->String{let e=q.replace('\\',"\\\\").replace('%',"\\%").replace('_',"\\_");format!("%{e}%")}

/// Kunci pencarian ternormalisasi di SQL: huruf/angka saja, huruf
/// kecil. "TMP5-ROFIQ" ketemu walau tersimpan "TMP5 ROFIQ",
/// "TMP5_ROFIQ", "TMP5ROFIQ", atau "TMP5-ROFIQ@domain" — backend
/// sendiri yang menormalisasi, frontend tidak perlu memperlebar
/// jadi beberapa permintaan berat per potongan kata.
pub fn search_norm_key(v: &str) -> String {
    v.chars().filter(|c| c.is_alphanumeric())
        .collect::<String>().to_lowercase()
}


/// Token pencarian ternormalisasi: "TMP5-ROFIQ" -> ["tmp5","rofiq"],
/// "ROFIQ TMP5" sama, "TMP5ROFIQ" satu token, "nama@domain" memakai
/// bagian lokalnya. Semua token wajib ketemu (di bidang mana pun).
pub fn search_tokens(search: &str) -> Vec<String> {
    let raw = search.trim().to_lowercase();
    if raw.is_empty() { return Vec::new(); }
    let local = match raw.split_once('@') {
        Some((local, _domain)) if !local.is_empty() => local.to_string(),
        _ => raw,
    };
    let mut tokens: Vec<String> = local
        .split(|c: char| !c.is_alphanumeric())
        .map(search_norm_key)
        .filter(|t| t.len() >= 2)
        .collect();
    if tokens.is_empty() {
        let key = search_norm_key(&local);
        if !key.is_empty() { tokens.push(key); }
    }
    tokens.truncate(4);
    tokens
}

/// Apakah semua token ada di salah satu bidang ternormalisasi.
/// Bidang sudah dinormalisasi pemanggil (huruf/angka saja), jadi
/// "TMP5 ROFIQ", "TMP5_ROFIQ", "TMP5ROFIQ", "TMP5-ROFIQ@domain"
/// semuanya ketemu dari kata kunci varian tanda apa pun.
pub fn search_fields_match(fields_norm: &[String], tokens: &[String]) -> bool {
    !tokens.is_empty() && tokens.iter().all(|token| {
        fields_norm.iter().any(|f| f.contains(token.as_str())
            // Nama tersimpan terpotong: cari SUSANTI ketemu SUSAN.
            || (token.len()>=6 && f.contains(&token[..token.len()-2])))
    })
}

/// ID modem yang cocok dengan kata kunci, dihitung di Rust dari
/// baris identitas saja (227 modem + baris SSID semua slot + nama
/// ONU/ODP). Bentuk lama: klausa SQL per token dengan 11 LIKE
/// ternormalisasi + 3 EXISTS berkorelasi (SSID parameter, ONU yang
/// memindai 229 baris + mapping per modem, ODP) diulang di query
/// total, query item, dan query chip — pencarian ROFIQ/TMP5-ROFIQ
/// timeout di data asli. Bentuk ini membaca tiap tabel sekali.
pub fn device_search_ids_conn(
    conn: &Connection,
    search: &str,
) -> Result<Option<HashSet<String>>> {
    let tokens = search_tokens(search);
    if tokens.is_empty() { return Ok(None); }
    // Bidang identitas per modem (ternormalisasi).
    let mut fields: HashMap<String, Vec<String>> = HashMap::new();
    let mut match_devices: Vec<MatchDevice> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, serial_number, model_name, manufacturer, \
                    pppoe_username, wlan_ssid, pppoe_ip, ip_address, \
                    vendor_profile, wan_mac, tags \
             FROM devices")?;
        let rows = stmt.query_map([], |r| {
            let mut vals = Vec::with_capacity(11);
            for i in 0..11 { vals.push(r.get::<_, String>(i)?); }
            Ok(vals)
        })?;
        for row in rows {
            let vals = row?;
            match_devices.push(MatchDevice {
                id: vals[0].clone(), wan_mac: vals[9].clone(),
                serial: vals[1].clone(), pppoe: vals[4].clone(),
            });
            fields.insert(
                vals[0].clone(),
                vals.iter().map(|v| search_norm_key(v)).collect(),
            );
        }
    }
    // SSID semua slot: hanya baris SSID (indeks parsial), sekali baca.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT device_id, value FROM device_parameters \
         WHERE path LIKE '%.WLANConfiguration.%.SSID'",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (device_id, value) in rows.flatten() {
                if let Some(list) = fields.get_mut(&device_id) {
                    list.push(search_norm_key(&value));
                }
            }
        }
    }
    // Nama ODP.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT device_id, odp_name FROM device_odp",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (device_id, name) in rows.flatten() {
                if let Some(list) = fields.get_mut(&device_id) {
                    list.push(search_norm_key(&name));
                }
            }
        }
    }
    // Nama tampil ONU SmartOLT hanya cadangan bila identitas/SSID/
    // ODP modem tidak ada yang cocok: resolver ONU tidak dijalankan
    // untuk pencarian yang sudah ketemu (mis. ROFIQ di PPPoE),
    // agar pencarian nama tidak timeout di data asli.
    let identity_matched = fields.values()
        .any(|list| search_fields_match(list, &tokens));
    if !identity_matched {
        let mut match_onus: Vec<MatchOnu> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT olt_id, idx, name, mac, pon_port FROM olt_onus",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok(MatchOnu {
                olt_id: r.get(0)?, idx: r.get(1)?, name: r.get(2)?,
                mac: r.get(3)?, pon_port: r.get(4)?,
            })) {
                match_onus.extend(rows.flatten());
            }
        }
        if !match_onus.is_empty() {
            let manual: HashMap<(i64, String), String> = {
                let mut map = HashMap::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT olt_id, idx, device_id FROM onu_device_map",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((
                        r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))) {
                        for (olt_id, idx, device_id) in rows.flatten() {
                            map.insert((olt_id, idx), device_id);
                        }
                    }
                }
                map
            };
            let resolution =
                resolve_onu_device_pairs(&match_devices, &match_onus, &manual);
            let onu_name: HashMap<(i64, String), String> = match_onus
                .iter()
                .map(|o| ((o.olt_id, o.idx.clone()), o.name.clone()))
                .collect();
            for (key, pair) in &resolution.by_onu {
                if let (Some(name), Some(list)) = (
                    onu_name.get(key),
                    fields.get_mut(&pair.device_id),
                ) {
                    list.push(search_norm_key(name));
                }
            }
        }
    }
    let matched: HashSet<String> = fields
        .into_iter()
        .filter(|(_, list)| search_fields_match(list, &tokens))
        .map(|(id, _)| id)
        .collect();
    Ok(Some(matched))
}

/// Klausa `devices.id IN (...)` untuk himpunan ID hasil pencarian/
/// saringan keadaan. Himpunan kosong = tidak ada yang cocok (0=1),
/// bukan tanpa saringan.
fn id_in_clause(ids: &HashSet<String>) -> (String, Vec<SqlValue>) {
    if ids.is_empty() {
        return ("(0 = 1)".to_string(), Vec::new());
    }
    let mut sorted: Vec<&String> = ids.iter().collect();
    sorted.sort();
    let placeholders = vec!["?"; sorted.len()].join(",");
    (
        format!("(devices.id IN ({placeholders}))"),
        sorted.into_iter().map(|id| SqlValue::Text(id.clone())).collect(),
    )
}

fn vendor_key_of(manufacturer: &str, id: &str, vendor_profile: &str) -> &'static str {
    // Cerminan VENDOR_KEY_SQL untuk hitungan chip di Rust.
    let m = manufacturer.to_lowercase();
    let idl = id.to_lowercase();
    let vp = vendor_profile.to_lowercase();
    if m.contains("zicg") || idl.contains("zicg") { return "zicg"; }
    if m.contains("huawei") { return "huawei"; }
    if m.contains("zte") { return "zte"; }
    if m.contains("nokia") { return "nokia"; }
    if m.contains("fiberhome") || m.contains("fiber home") { return "fiberhome"; }
    if m.contains("ciot") { return "ciot"; }
    if vp.contains("huawei") { return "huawei"; }
    if vp.contains("zte") { return "zte"; }
    if vp.contains("nokia") { return "nokia"; }
    if vp.contains("fiberhome") { return "fiberhome"; }
    if vp.contains("zicg") { return "zicg"; }
    if vp.contains("ciot") { return "ciot"; }
    "other"
}

/// Chip saringan daftar perangkat dari satu bacaan baris ringan +
/// keadaan online backend yang sama dengan stats/insights. Angka
/// online/offline/belum_melapor di chip = angka snapshot, bukan
/// hitungan SQL terpisah yang bisa beda definisi.
fn device_filter_counts(
    conn: &Connection,
    thresholds: RxThresholds,
    matched: Option<&HashSet<String>>,
    states: &HashMap<String, OnlineInfo>,
    crit_ids: &HashSet<String>,
) -> Result<HashMap<String, i64>> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for key in ["all", "online", "offline", "belum_melapor_sejak_restart",
                "crit", "incomplete"] {
        counts.insert(key.to_string(), 0);
    }
    for (key, _) in VENDOR_CATEGORIES {
        counts.insert((*key).to_string(), 0);
    }
    let mut stmt = conn.prepare(
        "SELECT id, rx_power, pppoe_username, wlan_ssid, manufacturer, \
                vendor_profile FROM devices")?;
    let rows = stmt.query_map([], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?,
        r.get::<_, String>(2)?, r.get::<_, String>(3)?,
        r.get::<_, String>(4)?, r.get::<_, String>(5)?,
    )))?;
    for row in rows {
        let (id, rx, pppoe, ssid, manufacturer, profile) = row?;
        if let Some(ids) = matched {
            if !ids.contains(&id) { continue; }
        }
        *counts.get_mut("all").unwrap() += 1;
        match states.get(&id).map(|i| i.state.as_str()) {
            Some(ONLINE_STATE_ONLINE) => *counts.get_mut("online").unwrap() += 1,
            Some(ONLINE_STATE_BELUM) => {
                *counts.get_mut("belum_melapor_sejak_restart").unwrap() += 1
            }
            _ => *counts.get_mut("offline").unwrap() += 1,
        }
        // Kritis dari RX utama: modem ATAU OLT pasangannya
        // (IIS modem -26,02 tetapi OLT -27,44 wajib terhitung).
        if crit_ids.contains(&id)
            || rx.map(|v| v <= thresholds.alarm).unwrap_or(false) {
            *counts.get_mut("crit").unwrap() += 1;
        }
        if rx.is_none() || pppoe.is_empty() || ssid.is_empty() {
            *counts.get_mut("incomplete").unwrap() += 1;
        }
        let vendor = vendor_key_of(&manufacturer, &id, &profile);
        *counts.get_mut(vendor).unwrap() += 1;
    }
    Ok(counts)
}

fn fill_wlan_ssids(conn: &Connection, devices: &mut [DeviceRecord]) -> Result<()> {
    if devices.is_empty() { return Ok(()); }
    // Satu query untuk semua modem (dulu satu query per modem:
    // daftar 200 modem = 200 query parameter).
    let placeholders = (1..=devices.len())
        .map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT device_id, path, value FROM device_parameters \
         WHERE device_id IN ({placeholders}) \
           AND (path LIKE '%.WLANConfiguration.%.SSID' \
                OR path LIKE '%.WLANConfiguration.%.Enable') \
         ORDER BY device_id, path ASC");
    let mut by_device: HashMap<String, std::collections::BTreeMap<i64, (String, String)>> =
        HashMap::new();
    {
        let mut stmt = conn.prepare(&sql)?;
        let values: Vec<SqlValue> = devices.iter()
            .map(|d| SqlValue::Text(d.id.clone())).collect();
        let rows = stmt.query_map(params_from_iter(values), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in rows {
            let (device_id, path, value) = row?;
            let Some(pos) = path.find(".WLANConfiguration.") else { continue };
            let rest = &path[pos + ".WLANConfiguration.".len()..];
            let Some((idx, leaf)) = rest.split_once('.') else { continue };
            let Ok(idx) = idx.parse::<i64>() else { continue };
            if !(1..=16).contains(&idx) { continue; }
            let entry = by_device.entry(device_id).or_default()
                .entry(idx).or_default();
            if leaf == "SSID" { entry.0 = value.clone(); }
            if leaf == "Enable" { entry.1 = value; }
        }
    }
    for device in devices.iter_mut() {
        let slots = by_device.remove(&device.id).unwrap_or_default();
        // Isi celah slot (mis. WLAN4 HG8145V5 tanpa SSID/Enable di antara
        // WLAN3 dan WLAN5) supaya daftar backend sama dengan tab WLAN:
        // semua slot 1..=tertinggi tampil, yang hilang = Belum terbaca.
        let max_idx = slots.keys().max().copied().unwrap_or(0);
        let mut seen_ssid: HashSet<(String, String)> = HashSet::new();
        device.wlan_ssids = (1..=max_idx).filter_map(|idx| {
            match slots.get(&idx) {
                Some((ssid, enable)) => {
                    let status = if enable == "1" || enable.eq_ignore_ascii_case("true") { "Aktif" } else if enable.is_empty() { "Belum terbaca" } else { "Nonaktif" };
                    let name = if ssid.trim().is_empty() { "(kosong)" } else { ssid.trim() };
                    // Dedup nama+status sama persis (slot pertama yang
                    // dipertahankan): nama sama berulang tampil seperti
                    // SSID dobel. Nama sama status beda tetap tampil,
                    // slot kosong/belum terbaca tetap tampil per slot.
                    if name != "(kosong)"
                        && !seen_ssid.insert((name.to_string(), status.to_string()))
                    {
                        return None;
                    }
                    Some(format!("WLAN{idx}: {name} ({status})"))
                }
                None => Some(format!("WLAN{idx}: (kosong) (Belum terbaca)")),
            }
        }).collect();
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelUser {
    pub username: String,
    #[serde(default)] pub display_name: String,
    #[serde(default)] pub title: String,
    pub role: String,
    #[serde(skip_serializing)] pub password_hash: String,
    pub enabled: bool, pub created_at: String, pub updated_at: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct StatusHistoryRecord { pub status: String, pub started_at: String, pub ended_at: String, pub uptime_seconds: i64, pub duration_seconds: i64 }
/// Satu OLT fisik (multi-OLT 0.2.0). Community tidak pernah diserialisasi
/// ke API/log: skip_serializing adalah pengaman terakhir selain pemetaan
/// JSON manual di lapisan API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OltRecord {
    pub id: i64, pub name: String, pub host: String, pub port: i64,
    #[serde(skip_serializing)] pub community: String,
    pub profile: String, pub polling_enabled: bool, pub poll_secs: i64,
    pub rx_weak_threshold: f64, pub last_poll_at: String,
    pub last_success_at: String, pub last_error: String,
    pub created_at: String, pub updated_at: String,
}
impl OltRecord { pub fn community_set(&self) -> bool { !self.community.is_empty() } }
/// Masukan CRUD OLT; community None/kosong pada update = pertahankan lama.
#[derive(Debug, Clone)]
pub struct OltInput {
    pub name: String, pub host: String, pub port: i64,
    pub community: Option<String>, pub profile: String,
    pub polling_enabled: bool, pub poll_secs: i64, pub rx_weak_threshold: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OltOnuRecord { #[serde(default)] pub olt_id: i64, #[serde(default)] pub olt_name: String, pub idx: String, pub name: String, pub mac: String, pub pon_port: i64, pub status: String, pub rx_power: Option<f64>, pub tx_power: Option<f64>, pub distance_m: Option<i64>, pub last_seen: String }
#[derive(Debug, Clone, Serialize)]
pub struct OltHistoryRecord { pub olt_id: i64, pub idx: String, pub status: String, pub rx_power: Option<f64>, pub tx_power: Option<f64>, pub distance_m: Option<i64>, pub created_at: String }

/// Teknisi penerima Briefing Harian WhatsApp. Nomor tersimpan ternormalisasi
/// bentuk internasional tanpa '+' (628...), unik antar teknisi.
#[derive(Debug, Clone, Serialize)]
pub struct BriefingTechnician { pub id: i64, pub name: String, pub role: String, pub phone: String, pub enabled: bool }
/// Satu baris riwayat kirim briefing. kind: harian|test,
/// status: mengirim|terkirim|gagal. slot = jam kirim "HH:MM" WIB.
#[derive(Debug, Clone, Serialize)]
pub struct BriefingLogRecord { pub id: i64, pub sent_at: String, pub phone: String, pub name: String, pub status: String, pub detail: String, pub kind: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingOnuSummary { pub total: i64, pub online: i64, pub offline: i64, pub rx_weak: i64 }
/// Ringkasan data nyata untuk isi pesan briefing (daftar maks 10 baris).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingSnapshot {
    pub total_devices: i64, pub online_devices: i64,
    #[serde(default)]
    pub belum_melapor_devices: i64,
    #[serde(default)]
    pub belum_melapor_names: Vec<String>,
    pub offline_names: Vec<String>,
    pub rx_weak_count: i64, pub rx_critical_count: i64,
    pub rx_list: Vec<(String, f64)>,
    pub onu: Option<BriefingOnuSummary>,
    pub total_faults: i64, pub pending_tasks: i64, pub running_tasks: i64, pub failed_tasks: i64,
}
/// Satu port PON pada laporan berkala: angka cache ONU OLT asal,
/// kesegaran mengikuti polling OLT itu (bukan patokan tetap).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingPonSummary {
    pub port: i64, pub total: i64, pub online: i64, pub offline: i64,
    pub rx_weak: i64, pub stale: bool, pub age_secs: Option<i64>,
}
/// Satu OLT pada laporan berkala. `has_cache` false = belum pernah ada
/// hasil polling tersimpan; angka ONU-nya bukan 0 pasti.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingOltSummary {
    pub name: String, pub polling_enabled: bool, pub has_cache: bool,
    pub stale: bool, pub age_secs: Option<i64>, pub has_error: bool,
    pub total: i64, pub online: i64, pub offline: i64, pub rx_weak: i64,
    pub pons: Vec<BriefingPonSummary>,
}
/// Data lengkap laporan berkala 1 jam: modem + OLT/PON + MikroTik
/// (JSON `mikrotik_summary`, totals null bila basi) + gangguan.
/// Tidak memuat nomor WhatsApp, kata sandi, atau community SNMP.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingReportData {
    pub base: BriefingSnapshot,
    pub faults_last_hour: i64,
    pub modem_last_inform_age_secs: Option<i64>,
    pub olts: Vec<BriefingOltSummary>,
    /// Null bila ringkasan MikroTik gagal dibaca (dinyatakan jujur di
    /// laporan, bukan menggagalkan seluruh laporan).
    pub mikrotik: Option<serde_json::Value>,
}
/// Snapshot metrik satu jam untuk pembanding "perubahan dari laporan
/// sebelumnya". Hanya angka hitungan, tanpa nama/nomor/rahasia.
/// slot = awal jam WIB "HH:00"; captured_unix = waktu tangkap nyata.
#[derive(Debug, Clone, Serialize)]
pub struct BriefingHourlySnapshot {
    pub date: String, pub slot: String,
    pub captured_at: String, pub captured_unix: i64,
    pub metrics: serde_json::Value,
}
const BRIEFING_HOURLY_TABLE_SQL: &str =
    "CREATE TABLE IF NOT EXISTS briefing_hourly_snapshots (
        date TEXT NOT NULL, slot TEXT NOT NULL,
        captured_at TEXT NOT NULL DEFAULT '',
        captured_unix INTEGER NOT NULL DEFAULT 0,
        metrics_json TEXT NOT NULL DEFAULT '{}',
        PRIMARY KEY (date, slot)
     );
     CREATE INDEX IF NOT EXISTS idx_briefing_hourly_captured
        ON briefing_hourly_snapshots(captured_unix DESC);";
fn map_olt_row(r: &rusqlite::Row) -> rusqlite::Result<OltRecord> {
    Ok(OltRecord { id: r.get(0)?, name: r.get(1)?, host: r.get(2)?, port: r.get(3)?,
        community: r.get(4)?, profile: r.get(5)?, polling_enabled: r.get::<_, i64>(6)? != 0,
        poll_secs: r.get(7)?, rx_weak_threshold: r.get(8)?, last_poll_at: r.get(9)?,
        last_success_at: r.get(10)?, last_error: r.get(11)?, created_at: r.get(12)?, updated_at: r.get(13)? })
}
const OLT_COLUMNS: &str = "id,name,host,port,community,profile,polling_enabled,poll_secs,rx_weak_threshold,last_poll_at,last_success_at,last_error,created_at,updated_at";

/// Migrasi multi-OLT idempoten: buat tabel olts, pindahkan setting olt_*
/// lama menjadi OLT pertama (host/community/polling/interval/error tidak
/// hilang), beri olt_id pada cache ONU + histori lama, dan ubah PK
/// olt_onus menjadi (olt_id, idx) agar idx sama boleh ada di OLT berbeda.
/// Penanda settings.olts_migrated memastikan OLT yang sengaja dihapus
/// admin tidak bangkit lagi dari setting lama pada restart berikutnya.
fn migrate_multi_olt(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS olts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL DEFAULT '', host TEXT NOT NULL DEFAULT '',
            port INTEGER NOT NULL DEFAULT 161, community TEXT NOT NULL DEFAULT '',
            profile TEXT NOT NULL DEFAULT 'HSGQ_E04ID_50224',
            polling_enabled INTEGER NOT NULL DEFAULT 0,
            poll_secs INTEGER NOT NULL DEFAULT 300,
            rx_weak_threshold REAL NOT NULL DEFAULT -24.0,
            last_poll_at TEXT NOT NULL DEFAULT '', last_success_at TEXT NOT NULL DEFAULT '',
            last_error TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT '');")?;
    let setting = |key: &str| -> String {
        tx.query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get::<_, String>(0)).unwrap_or_default()
    };
    let count = |table: &str| -> i64 {
        tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap_or(0)
    };
    let insert_legacy = |tx: &rusqlite::Transaction| -> Result<i64> {
        let host = setting("olt_host");
        let host = if host.trim().is_empty() { "10.243.48.8".to_string() } else { host.trim().to_string() };
        let port = setting("olt_port").trim().parse::<i64>().unwrap_or(161).clamp(1, 65535);
        let poll_secs = normalize_olt_poll_secs(setting("olt_poll_secs").trim().parse::<i64>().unwrap_or(300));
        // Ambang lemah SmartOLT = ambang lemah Dasbor (rx_good_threshold,
        // bawaan -24 dBm), bukan ambang kritis (rx_alarm_threshold -27).
        let threshold = setting("rx_good_threshold").trim().parse::<f64>().ok()
            .filter(|v| v.is_finite()).unwrap_or(-24.0);
        let now = now_rfc3339();
        tx.execute(
            "INSERT INTO olts(name,host,port,community,profile,polling_enabled,poll_secs,rx_weak_threshold,last_poll_at,last_success_at,last_error,created_at,updated_at)
             VALUES('OLT Utama',?1,?2,?3,'HSGQ_E04ID_50224',?4,?5,?6,?7,?8,?9,?10,?10)",
            params![host, port, setting("olt_community"),
                (setting("olt_enabled") == "true") as i64, poll_secs, threshold,
                setting("olt_last_poll_at"), setting("olt_last_success_at"), setting("olt_last_error"), now])?;
        Ok(tx.last_insert_rowid())
    };
    if setting("olts_migrated") != "true" {
        if count("olts") == 0 { insert_legacy(&tx)?; }
        tx.execute("INSERT INTO settings(key,value) VALUES('olts_migrated','true')
                    ON CONFLICT(key) DO UPDATE SET value='true'", [])?;
    }
    // 0.3.3: samakan ambang lemah SmartOLT dengan Dasbor sekali saja.
    // OLT lama mewarisi ambang kritis -27 sehingga ONU -26 dBm tidak
    // disebut lemah di SmartOLT padahal modemnya lemah di Dasbor.
    // Hanya nilai warisan lama (sama dengan ambang kritis) yang digeser
    // ke ambang lemah Dasbor; nilai custom lain tidak disentuh, dan
    // penanda membuat perubahan manual sesudah ini tidak ditimpa lagi.
    if setting("rx_weak_unified_033") != "true" {
        let good = setting("rx_good_threshold").trim().parse::<f64>().ok()
            .filter(|v| v.is_finite()).unwrap_or(-24.0);
        let alarm = setting("rx_alarm_threshold").trim().parse::<f64>().ok()
            .filter(|v| v.is_finite()).unwrap_or(-27.0);
        tx.execute("UPDATE olts SET rx_weak_threshold=?1 WHERE ABS(rx_weak_threshold-?2)<0.001",
            params![good, alarm])?;
        tx.execute("INSERT INTO settings(key,value) VALUES('rx_weak_unified_033','true')
                    ON CONFLICT(key) DO UPDATE SET value='true'", [])?;
    }
    // Cache lama tanpa pemilik (mis. semua OLT terhapus manual di DB)
    // tetap tidak boleh hilang: buatkan OLT penampung dari setting lama.
    if count("olts") == 0 && (count("olt_onus") > 0 || count("olt_history") > 0) {
        insert_legacy(&tx)?;
    }
    let first_id: Option<i64> = tx.query_row("SELECT MIN(id) FROM olts", [], |r| r.get(0)).ok().flatten();
    // olt_onus: bangun ulang bila belum ada olt_id atau PK masih idx saja.
    let (has_olt_id, pk_cols): (bool, Vec<String>) = {
        let mut stmt = tx.prepare("SELECT name, pk FROM pragma_table_info('olt_onus') ORDER BY pk")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        let mut has = false; let mut pk = Vec::new();
        for row in rows { let (name, pk_pos) = row?; if name == "olt_id" { has = true; } if pk_pos > 0 { pk.push(name); } }
        (has, pk)
    };
    if pk_cols != ["olt_id", "idx"] {
        let owner = first_id.unwrap_or(0);
        let olt_expr = if has_olt_id { format!("COALESCE(NULLIF(olt_id,0),{owner})") } else { owner.to_string() };
        tx.execute_batch(&format!(
            "CREATE TABLE olt_onus_new (
                olt_id INTEGER NOT NULL DEFAULT 0, idx TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '', mac TEXT NOT NULL DEFAULT '',
                pon_port INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'offline',
                rx_power REAL, tx_power REAL, distance_m INTEGER,
                last_seen TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx));
             INSERT OR IGNORE INTO olt_onus_new(olt_id,idx,name,mac,pon_port,status,rx_power,tx_power,distance_m,last_seen)
                SELECT {olt_expr},idx,name,mac,pon_port,status,rx_power,tx_power,distance_m,last_seen FROM olt_onus;
             DROP TABLE olt_onus;
             ALTER TABLE olt_onus_new RENAME TO olt_onus;"))?;
    } else if let Some(owner) = first_id {
        tx.execute("UPDATE olt_onus SET olt_id=?1 WHERE olt_id=0", params![owner])?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS onu_device_map (
            olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx));
         CREATE TABLE IF NOT EXISTS onu_device_map_exclusions (
            olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (olt_id, idx, device_id));
         CREATE TABLE IF NOT EXISTS onu_auto_mapping_log (
            olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL,
            basis TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1,
            first_seen_at TEXT NOT NULL DEFAULT '', last_seen_at TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (olt_id, idx, device_id, basis));
         CREATE INDEX IF NOT EXISTS idx_olt_onus_mac ON olt_onus(mac);
         CREATE INDEX IF NOT EXISTS idx_olt_onus_port ON olt_onus(olt_id, pon_port);")?;
    // olt_history cukup ditambah kolom (PK id tidak berubah).
    let hist_has: bool = tx.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('olt_history') WHERE name='olt_id'", [], |r| r.get::<_, i64>(0))
        .map(|n| n > 0).unwrap_or(false);
    if !hist_has {
        tx.execute("ALTER TABLE olt_history ADD COLUMN olt_id INTEGER NOT NULL DEFAULT 0", [])?;
    }
    if let Some(owner) = first_id {
        tx.execute("UPDATE olt_history SET olt_id=?1 WHERE olt_id=0", params![owner])?;
    }
    tx.execute("CREATE INDEX IF NOT EXISTS idx_olt_history_idx ON olt_history(olt_id, idx, id DESC)", [])?;
    tx.commit()?;
    Ok(())
}
#[derive(Debug, Clone, Serialize, Default)]
pub struct DeviceOdp { pub odp_name: String, pub odp_distance_m: Option<i64> }

pub fn hash_panel_password(password: &str) -> String {
    use sha2::{Digest, Sha256};
    let salt = uuid::Uuid::new_v4().simple().to_string();
    let mut digest = Sha256::digest(format!("{salt}:{password}").as_bytes()).to_vec();
    for _ in 1..20000 { digest = Sha256::digest(&digest).to_vec(); }
    format!("s256$20000${salt}${}", digest.iter().map(|b| format!("{b:02x}")).collect::<String>())
}
pub fn verify_panel_password(password: &str, stored: &str) -> bool {
    use sha2::{Digest, Sha256};
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 4 || parts[0] != "s256" { return false; }
    let Ok(iterations) = parts[1].parse::<u32>() else { return false };
    if iterations == 0 || iterations > 200000 { return false; }
    let mut digest = Sha256::digest(format!("{}:{}", parts[2], password).as_bytes()).to_vec();
    for _ in 1..iterations { digest = Sha256::digest(&digest).to_vec(); }
    let hex = digest.iter().map(|b| format!("{b:02x}")).collect::<String>();
    hex.len() == parts[3].len() && hex.bytes().zip(parts[3].bytes()).fold(0u8, |a,(x,y)| a | (x ^ y)) == 0
}

pub fn data_counts_conn(conn: &Connection) -> serde_json::Value {
    let count = |sql: &str| -> Option<i64> {
        conn.query_row(sql, [], |r| r.get::<_, i64>(0)).ok()
    };
    serde_json::json!({
        "devices": count("SELECT COUNT(*) FROM devices"),
        "olt_onus": count("SELECT COUNT(*) FROM olt_onus"),
        "olts": count("SELECT COUNT(*) FROM olts"),
        "settings": count(
            "SELECT COUNT(*) FROM settings WHERE key != 'update_verification'"),
        // Admin utama tersimpan di settings, bukan panel_users:
        // hitung juga agar laporan update tidak "pengguna 0".
        "panel_users": Some(count("SELECT COUNT(*) FROM panel_users").map(|n| n + 1).unwrap_or(1)),
        "onu_device_map": count("SELECT COUNT(*) FROM onu_device_map"),
        "mikrotiks": count("SELECT COUNT(*) FROM mikrotiks"),
    })
}

/// Jumlah data inti dari berkas database cadangan update
/// (dibaca read-only; berkas tidak diubah). Dipakai membuktikan
/// data tidak hilang sesudah Update walau versi lama belum
/// mencatat jumlah sebelum update.
pub fn data_counts_from_file(path: &std::path::Path) -> Option<serde_json::Value> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).ok()?;
    Some(data_counts_conn(&conn))
}


fn clean_running_tasks_conn(
    conn: &Connection,
    cutoff: Option<&str>,
    fail_reason: &str,
) -> Result<usize> {
    let now = now_rfc3339();
    let cutoff_sql = " AND (?2 = '' OR updated_at < ?2)";
    let skipped = conn.execute(
        &format!(
            "UPDATE tasks SET status = 'skipped', \
             result = 'Dilewati sementara: modem tidak menjawab bacaan data otomatis (timeout); dicoba lagi sesudah jeda mundur, bukan diulang terus', \
             updated_at = ?1 \
             WHERE status = 'running' AND task_type = 'get_params' \
               AND payload LIKE '%\"auto\":true%'{cutoff_sql}"),
        params![now, cutoff.unwrap_or("")],
    )?;
    let requeue = conn.execute(
        &format!(
            "UPDATE tasks SET status = 'pending', updated_at = ?1 \
             WHERE status = 'running' AND task_type IN \
               ('get_params','refresh','get_parameter_values'){cutoff_sql}"),
        params![now, cutoff.unwrap_or("")],
    )?;
    let failed = conn.execute(
        &format!(
            "UPDATE tasks SET status = 'failed', result = ?3, updated_at = ?1 \
             WHERE status = 'running' AND task_type NOT IN \
               ('get_params','refresh','get_parameter_values'){cutoff_sql}"),
        params![now, cutoff.unwrap_or(""), fail_reason],
    )?;
    Ok(skipped + requeue + failed)
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let conn = open_connection(path)?;
        conn.execute_batch(INIT_SQL)?;
        // Jam sampel RX asli (0.3.29): last_inform bisa jauh lebih
        // baru daripada bacaan redaman terakhir, jadi umur RX
        // tidak boleh memakai jam inform.
        for (col, ddl) in [
            ("rx_updated_at", "ALTER TABLE devices ADD COLUMN rx_updated_at TEXT NOT NULL DEFAULT ''"),
            ("rx_source_path", "ALTER TABLE devices ADD COLUMN rx_source_path TEXT NOT NULL DEFAULT ''"),
        ] {
            let has: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('devices') WHERE name=?1",
                params![col], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
            if !has { conn.execute(ddl, [])?; }
        }
        // Backfill 0.3.29 (jam sampel RX + tugas opsional skipped)
        // TIDAK lagi di Db::open: dulu jalan tiap restart sebelum
        // listener terikat dan memindai device_parameters/tasks
        // 500 MB. Sekarang sekali jalan berflag di latar sesudah
        // panel menjawab (run_deferred_maintenance).
        // Indeks pencarian/histori (0.3.24): SSID semua slot dicari
        // tanpa memindai seluruh device_parameters per modem, dan
        // sampel RX terakhir per modem/ONU diambil lewat indeks
        // (device_id/olt_id+idx, id DESC) bukan window scan histori
        // 2 hari. Indeks parsial SSID hanya memuat baris SSID.
        // Indeks snapshot/pencarian (0.3.25): riwayat status diurutkan
        // dari yang terbaru tanpa memindai+mengurutkan seluruh tabel,
        // riwayat reboot/WiFi hanya membaca tugas set_params/reboot
        // terbaru (bukan LIKE payload seluruh tasks), hitungan
        // fault/task memakai indeks status+waktu, grafik sinyal 30
        // hari memakai indeks penutup rx_history, dan audit per aksi
        // tidak memindai audit_log.
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_status_history_started \
                ON device_status_history(started_at DESC, id DESC); \
             CREATE INDEX IF NOT EXISTS idx_tasks_type_created \
                ON tasks(task_type, created_at DESC, id DESC); \
             CREATE INDEX IF NOT EXISTS idx_tasks_status_updated \
                ON tasks(status, updated_at); \
             CREATE INDEX IF NOT EXISTS idx_tasks_status_created \
                ON tasks(status, created_at); \
             CREATE INDEX IF NOT EXISTS idx_rx_history_created_cover \
                ON rx_history(created_at, device_id, rx_power, id); \
             CREATE INDEX IF NOT EXISTS idx_audit_log_action_id \
                ON audit_log(action, id DESC); \
             CREATE INDEX IF NOT EXISTS idx_tasks_device_created \
                ON tasks(device_id, created_at DESC, id DESC); \
             CREATE INDEX IF NOT EXISTS idx_tasks_device_type_status \
                ON tasks(device_id, task_type, status, updated_at DESC);",
        )?;
        let _ = conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_olt_history_created \
             ON olt_history(olt_id, idx, created_at DESC, id DESC)", []);
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_device_params_ssid                ON device_parameters(device_id, value)                WHERE path LIKE '%.WLANConfiguration.%.SSID';              CREATE INDEX IF NOT EXISTS idx_rx_history_device_id                ON rx_history(device_id, id DESC);              CREATE INDEX IF NOT EXISTS idx_faults_created_id                ON faults(created_at DESC, id DESC);",
        )?;
        // Subjudul bawaan lama ("Pure Rust ACS Server") mengulang kata
        // ACS pada nama brand sehingga sidebar diam-diam menggantinya
        // dengan teks lain; samakan dengan subjudul bawaan sekarang.
        // Subjudul custom pengguna tidak disentuh.
        conn.execute(
            "UPDATE settings SET value='Panel pengelola modem pelanggan' WHERE key='brand_subtitle' AND value='Pure Rust ACS Server'",
            [],
        )?;
        // Provision bootstrap bawaan mengikuti jeda inform pengaturan
        // (DB lama bisa menyimpan 60 padahal pengaturan sudah 300).
        sync_bootstrap_provision_conn(&conn)?;
        let has_role: bool = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('audit_log') WHERE name='role'", [], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
        if !has_role { conn.execute("ALTER TABLE audit_log ADD COLUMN role TEXT NOT NULL DEFAULT 'admin'", [])?; }
        // Nama orang + jabatan pengguna panel (0.3.0): kolom terpisah dari
        // username login. DB lama cukup ditambah kolom ber-default kosong,
        // baris pengguna lama tidak berubah/hilang.
        for (column, ddl) in [
            ("display_name", "ALTER TABLE panel_users ADD COLUMN display_name TEXT NOT NULL DEFAULT ''"),
            ("title", "ALTER TABLE panel_users ADD COLUMN title TEXT NOT NULL DEFAULT ''"),
        ] {
            let has_column: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('panel_users') WHERE name=?1",
                params![column], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
            if !has_column { conn.execute(ddl, [])?; }
        }
        conn.execute_batch("CREATE TABLE IF NOT EXISTS deleted_devices (id TEXT PRIMARY KEY, deleted_at TEXT NOT NULL); CREATE TABLE IF NOT EXISTS onu_device_map (olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx));")?;
        // Briefing Harian WhatsApp teknisi. Indeks unik parsial adalah
        // pengaman anti dobel: satu nomor hanya boleh menerima satu
        // briefing harian per tanggal + jam (slot), walau proses restart.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS briefing_technicians (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL DEFAULT '',
                role TEXT NOT NULL DEFAULT '',
                phone TEXT NOT NULL UNIQUE,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE IF NOT EXISTS briefing_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                date TEXT NOT NULL DEFAULT '',
                slot TEXT NOT NULL DEFAULT '',
                phone TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL DEFAULT 'harian',
                status TEXT NOT NULL DEFAULT 'mengirim',
                detail TEXT NOT NULL DEFAULT '',
                sent_at TEXT NOT NULL DEFAULT ''
             );
             CREATE UNIQUE INDEX IF NOT EXISTS idx_briefing_log_harian_unik
                ON briefing_log(date, slot, phone) WHERE kind = 'harian';
             CREATE INDEX IF NOT EXISTS idx_briefing_log_id ON briefing_log(id DESC);",
        )?;
        // Snapshot metrik per jam (pembanding perubahan jam
        // sebelumnya). PK tanggal+slot membuat tangkapan pertama
        // menang: restart dalam jam yang sama tidak menimpa/dobel.
        conn.execute_batch(BRIEFING_HOURLY_TABLE_SQL)?;
        let has_briefing_role: bool = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('briefing_technicians') WHERE name='role'", [], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false);
        if !has_briefing_role { conn.execute("ALTER TABLE briefing_technicians ADD COLUMN role TEXT NOT NULL DEFAULT ''", [])?; }
        migrate_multi_olt(&conn)?;
        conn.execute_batch(mikrotik::MIKROTIK_TABLES_SQL)?;
        // Baseline modem baru: fleet lama hasil migrasi/import massal tidak
        // dihitung sebagai modem baru 24 jam sesudah upgrade.
        conn.execute("INSERT OR IGNORE INTO settings(key,value) VALUES('devices_baseline_at',datetime('now'))", [])?;
        let max = std::env::var("DB_POOL_SIZE")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(12);
        Ok(Self {
            started_unix: OffsetDateTime::now_utc().unix_timestamp(),
            inner: Arc::new(PoolInner {
                path: path.to_string(),
                idle: Mutex::new(vec![conn]),
                available: Condvar::new(),
                total: AtomicUsize::new(1),
                max,
                write_lock: Mutex::new(()),
                settings_cache: RwLock::new(None),
                canonical_cache: RwLock::new(None),
                locked_retries: AtomicU64::new(0),
                locked_failures: AtomicU64::new(0),
            }),
        })
    }

    pub fn db_path(&self) -> String { self.inner.path.clone() }

    /// Maintenance sekali jalan berflag, dipanggil di latar sesudah
    /// listener terikat. Backfill jam sampel RX modem lama (jam
    /// parameter RX terakhir = jam sampel asli) dan tugas opsional
    /// lama failed -> skipped. Flag membuat restart berikutnya
    /// tidak memindai ulang database besar.
    pub fn run_deferred_maintenance(&self) {
        let settings = self.get_all_settings().unwrap_or_default();
        if settings.get("deferred_maintenance_0333").map(|v| v == "true").unwrap_or(false) {
            return;
        }
        let conn = self.conn();
        let _ = conn.execute(
            "UPDATE devices SET rx_updated_at = COALESCE((\
               SELECT MAX(p.updated_at) FROM device_parameters p \
               WHERE p.device_id = devices.id AND (\
                 lower(p.path) LIKE '%.rxpower' OR lower(p.path) LIKE '%.opticalpower' \
                 OR lower(p.path) LIKE '%.opticalsignallevel' \
                 OR p.path IN ('VirtualParameters.RXPower','VirtualParameters.redaman'))), '') \
             WHERE rx_power IS NOT NULL AND trim(rx_updated_at) = ''", []);
        let _ = conn.execute(
            "UPDATE tasks SET status='skipped' WHERE status='failed' \
             AND result LIKE 'Dilewati: bagian data opsional%'", []);
        drop(conn);
        let mut flag = HashMap::new();
        flag.insert("deferred_maintenance_0333".to_string(), "true".to_string());
        let _ = self.save_settings(&flag);
    }

    fn write_guard(&self) -> MutexGuard<'_, ()> {
        // Mutex keracunan (thread panik saat menulis) tidak boleh
        // mematikan semua inform berikutnya; ambil alih antreannya.
        self.inner.write_lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (retry karena terkunci, gagal akhir karena terkunci) sejak start.
    pub fn sqlite_lock_stats(&self) -> (u64, u64) {
        (self.inner.locked_retries.load(Ordering::Relaxed),
         self.inner.locked_failures.load(Ordering::Relaxed))
    }

    pub fn process_started_unix(&self) -> i64 { self.started_unix }

    pub fn process_started_at(&self) -> String {
        OffsetDateTime::from_unix_timestamp(self.started_unix)
            .map(|dt| dt.format(&Rfc3339).unwrap_or_default())
            .unwrap_or_default()
    }

    /// Keadaan online semua modem sekarang (satu definisi backend).
    pub fn online_states(&self)
        -> (HashMap<String, OnlineInfo>, i64, i64, i64)
    {
        let conn = self.conn();
        online_states_conn(
            &conn,
            OffsetDateTime::now_utc().unix_timestamp(),
            self.started_unix,
        )
    }

    /// Isi field online* pada baris perangkat dari keadaan backend.
    pub fn fill_online_info(&self, devices: &mut [DeviceRecord]) {
        if devices.is_empty() { return; }
        let (states, _, _, _) = self.online_states();
        for d in devices.iter_mut() {
            if let Some(info) = states.get(&d.id) {
                d.online = info.is_online();
                d.online_state = info.state.clone();
                d.online_label = info.label.clone();
                d.online_reason = info.reason.clone();
                d.online_evidence = info.evidence.clone();
            }
        }
    }

    /// Salinan database konsisten untuk backup sebelum update.
    pub fn backup_db_to(&self, dest: &std::path::Path) -> Result<()> {
        self.backup_database(dest.to_str()
            .ok_or_else(|| anyhow::anyhow!("Path backup tidak valid"))?)
    }

    fn conn(&self) -> PooledConn {
        loop {
            let mut idle = self.inner.idle.lock().expect("sqlite pool mutex");
            if let Some(conn) = idle.pop() {
                return PooledConn {
                    pool: self.inner.clone(),
                    conn: Some(conn),
                };
            }
            if self.inner.total.load(Ordering::SeqCst) < self.inner.max {
                self.inner.total.fetch_add(1, Ordering::SeqCst);
                drop(idle);
                match open_connection(&self.inner.path) {
                    Ok(conn) => {
                        return PooledConn {
                            pool: self.inner.clone(),
                            conn: Some(conn),
                        };
                    }
                    Err(err) => {
                        self.inner.total.fetch_sub(1, Ordering::SeqCst);
                        panic!("failed to open sqlite connection: {err}");
                    }
                }
            }
            // Tunggu terbatas: fungsi yang memegang koneksi lalu
            // memanggil fungsi lain yang butuh koneksi kedua (insights
            // -> mikrotik_summary) tidak boleh buntu selamanya bila
            // semua koneksi pool sedang dipegang pemanggil bersarang
            // (temuan audit 0.3.20: Briefing/TV macet >1 menit).
            // Lewat 3 detik, buka koneksi limpahan sementara; pool
            // hanya tumbuh saat benar-benar macet.
            let (guard, timeout) = self.inner.available
                .wait_timeout(idle, std::time::Duration::from_secs(3))
                .expect("sqlite pool wait");
            if timeout.timed_out() {
                drop(guard);
                self.inner.total.fetch_add(1, Ordering::SeqCst);
                match open_connection(&self.inner.path) {
                    Ok(conn) => return PooledConn { pool: self.inner.clone(), conn: Some(conn) },
                    Err(err) => {
                        self.inner.total.fetch_sub(1, Ordering::SeqCst);
                        panic!("failed to open sqlite overflow connection: {err}");
                    }
                }
            }
        }
    }

    pub fn upsert_device_inform(
        &self,
        dev: &DeviceRecord,
        param_map: &HashMap<String, (String, String)>,
    ) -> Result<()> {
        self.upsert_device_inform_with_prune(dev, param_map, &[])
    }

    /// Upsert device + parameters in one transaction, first removing cached
    /// parameters under refreshed subtrees that the CPE no longer returned
    /// (e.g. disconnected WiFi clients / removed DHCP hosts).
    pub fn upsert_device_inform_with_prune(
        &self,
        dev: &DeviceRecord,
        param_map: &HashMap<String, (String, String)>,
        prune_prefixes: &[String],
    ) -> Result<()> {
        // Antre satu penulis + retry terbatas berjitter bila penulis
        // lain di luar antrean ini (mis. tugas panel) masih memegang
        // kunci. Inform tidak dibuang pada locked pertama; jeda
        // tidur (bukan spin) agar CPU STB tidak terbakar.
        const MAX_ATTEMPTS: u32 = 10;
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let result = {
                let _guard = self.write_guard();
                self.upsert_device_inform_once(dev, param_map, prune_prefixes)
            };
            match result {
                Ok(()) => return Ok(()),
                Err(e) if is_sqlite_busy(&e) && attempt < MAX_ATTEMPTS => {
                    self.inner.locked_retries.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(busy_retry_delay(attempt, &dev.id));
                }
                Err(e) => {
                    if is_sqlite_busy(&e) {
                        self.inner.locked_failures.fetch_add(1, Ordering::Relaxed);
                    }
                    return Err(e);
                }
            }
        }
    }

    fn upsert_device_inform_once(
        &self,
        dev: &DeviceRecord,
        param_map: &HashMap<String, (String, String)>,
        prune_prefixes: &[String],
    ) -> Result<()> {
        let mut conn = self.conn();
        // IMMEDIATE: ambil kunci tulis di awal transaksi supaya
        // busy_timeout benar-benar menunggu. Deferred (bawaan)
        // membaca dulu lalu gagal seketika saat upgrade ke tulis.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for prefix in prune_prefixes {
            let p = prefix.trim();
            if p.is_empty() {
                continue;
            }
            let stale: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT path FROM device_parameters
                     WHERE device_id = ?1 AND substr(path, 1, length(?2)) = ?2",
                )?;
                let rows = stmt.query_map(params![dev.id, p], |r| r.get::<_, String>(0))?;
                let mut out = Vec::new();
                for row in rows {
                    let path = row?;
                    if !param_map.contains_key(&path) {
                        out.push(path);
                    }
                }
                out
            };
            for path in stale {
                tx.execute(
                    "DELETE FROM device_parameters WHERE device_id = ?1 AND path = ?2",
                    params![dev.id, path],
                )?;
            }
        }
        let now = if dev.last_inform.is_empty() {
            now_rfc3339()
        } else {
            dev.last_inform.clone()
        };
        let tags_json = serde_json::to_string(&dev.tags).unwrap_or_else(|_| "[]".to_string());
        // Sampel RX hanya dianggap baru bila parameter RX benar
        // ikut dalam kiriman ini, bukan hasil gabungan cache lama.
        let rx_in_payload = param_map.keys().any(|k| {
            let low = k.to_lowercase();
            low.ends_with(".rxpower") || low.ends_with(".rx_power")
                || low.ends_with(".opticalpower") || low.ends_with(".opticalsignallevel")
                || k == "VirtualParameters.RXPower" || k == "VirtualParameters.redaman"
        });
        let existing_rx: Option<f64> = tx.query_row(
            "SELECT rx_power FROM devices WHERE id=?1", params![dev.id],
            |r| r.get(0)).ok().flatten();
        let rx_changed = match (dev.rx_power, existing_rx) {
            (Some(a), Some(b)) => (a-b).abs() > 0.001,
            (Some(_), None) => true,
            _ => false,
        };
        let rx_fresh_sample = rx_in_payload || rx_changed;
        let rx_updated_at = if dev.rx_power.is_some() && rx_fresh_sample {
            now_rfc3339()
        } else if dev.rx_power.is_some() && !dev.rx_updated_at.trim().is_empty() {
            dev.rx_updated_at.clone()
        } else if dev.rx_power.is_some() {
            // Modem lama: jam parameter RX tersimpan = jam sampel.
            tx.query_row(
                "SELECT COALESCE(MAX(updated_at),'') FROM device_parameters \
                 WHERE device_id=?1 AND (lower(path) LIKE '%.rxpower' \
                   OR lower(path) LIKE '%.opticalpower' \
                   OR lower(path) LIKE '%.opticalsignallevel')",
                params![dev.id], |r| r.get::<_, String>(0)).unwrap_or_default()
        } else {
            String::new()
        };

        tx.execute(
            r#"INSERT INTO devices (
                id, oui, manufacturer, product_class, model_name, serial_number,
                software_version, hardware_version, data_model, vendor_profile,
                connection_request_url, connection_request_user, connection_request_pass,
                ip_address, last_inform, inform_events, tags,
                rx_power, tx_power, temperature, pon_mode, wlan_ssid, wlan_password,
                pppoe_username, pppoe_ip, wan_mac, vlan_id, active_devices, uptime_seconds, updated_at,
                rx_updated_at, rx_source_path
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10,
                ?11, ?12, ?13,
                ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?23,
                ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32
            )
            ON CONFLICT(id) DO UPDATE SET
                oui = COALESCE(NULLIF(excluded.oui, ''), devices.oui),
                manufacturer = COALESCE(NULLIF(excluded.manufacturer, ''), devices.manufacturer),
                product_class = COALESCE(NULLIF(excluded.product_class, ''), devices.product_class),
                model_name = COALESCE(NULLIF(excluded.model_name, ''), devices.model_name),
                software_version = COALESCE(NULLIF(excluded.software_version, ''), devices.software_version),
                hardware_version = COALESCE(NULLIF(excluded.hardware_version, ''), devices.hardware_version),
                data_model = excluded.data_model,
                vendor_profile = excluded.vendor_profile,
                connection_request_url = COALESCE(NULLIF(excluded.connection_request_url, ''), devices.connection_request_url),
                connection_request_user = COALESCE(NULLIF(excluded.connection_request_user, ''), devices.connection_request_user),
                connection_request_pass = COALESCE(NULLIF(excluded.connection_request_pass, ''), devices.connection_request_pass),
                ip_address = COALESCE(NULLIF(excluded.ip_address, ''), devices.ip_address),
                last_inform = excluded.last_inform,
                inform_events = excluded.inform_events,
                rx_power = COALESCE(excluded.rx_power, devices.rx_power),
                rx_updated_at = CASE WHEN excluded.rx_updated_at != '' THEN excluded.rx_updated_at ELSE devices.rx_updated_at END,
                rx_source_path = CASE WHEN excluded.rx_source_path != '' THEN excluded.rx_source_path ELSE devices.rx_source_path END,
                tx_power = COALESCE(excluded.tx_power, devices.tx_power),
                temperature = COALESCE(excluded.temperature, devices.temperature),
                pon_mode = COALESCE(NULLIF(excluded.pon_mode, ''), devices.pon_mode),
                wlan_ssid = COALESCE(NULLIF(excluded.wlan_ssid, ''), devices.wlan_ssid),
                wlan_password = COALESCE(NULLIF(excluded.wlan_password, ''), devices.wlan_password),
                pppoe_username = COALESCE(NULLIF(excluded.pppoe_username, ''), devices.pppoe_username),
                pppoe_ip = COALESCE(NULLIF(excluded.pppoe_ip, ''), devices.pppoe_ip),
                wan_mac = COALESCE(NULLIF(excluded.wan_mac, ''), devices.wan_mac),
                vlan_id = COALESCE(NULLIF(excluded.vlan_id, ''), devices.vlan_id),
                active_devices = excluded.active_devices,
                uptime_seconds = CASE WHEN excluded.uptime_seconds > 0 THEN excluded.uptime_seconds ELSE devices.uptime_seconds END,
                updated_at = excluded.updated_at"#,
            params![
                dev.id, dev.oui, dev.manufacturer, dev.product_class, dev.model_name, dev.serial_number,
                dev.software_version, dev.hardware_version, dev.data_model, dev.vendor_profile,
                dev.connection_request_url, dev.connection_request_user, dev.connection_request_pass,
                dev.ip_address, now, dev.inform_events, tags_json,
                dev.rx_power, dev.tx_power, dev.temperature, dev.pon_mode, dev.wlan_ssid, dev.wlan_password,
                dev.pppoe_username, dev.pppoe_ip, dev.wan_mac, dev.vlan_id, dev.active_devices, dev.uptime_seconds, now_rfc3339(),
                rx_updated_at, dev.rx_source_path
            ],
        )?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO device_parameters (device_id, path, value, param_type, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(device_id, path) DO UPDATE SET
                   value = excluded.value,
                   param_type = excluded.param_type,
                   updated_at = excluded.updated_at
                 WHERE device_parameters.value != excluded.value
                    OR device_parameters.param_type != excluded.param_type",
            )?;
            let upd = now_rfc3339();
            for (path, (val, ptype)) in param_map {
                stmt.execute(params![dev.id, path, val, ptype, upd])?;
            }
        }
        if let Some(rx) = dev.rx_power.filter(|v| v.is_finite()).filter(|_| rx_fresh_sample) {
            let last: Option<(f64, String)> = tx.query_row(
                "SELECT rx_power, created_at FROM rx_history WHERE device_id = ?1 ORDER BY id DESC LIMIT 1",
                params![dev.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ).ok();
            let should_insert = match last {
                None => true,
                Some((prev_rx, prev_at)) => {
                    (rx - prev_rx).abs() >= 0.5
                        || OffsetDateTime::parse(&prev_at, &Rfc3339)
                            .map(|dt| (OffsetDateTime::now_utc() - dt).whole_minutes() >= 5)
                            .unwrap_or(true)
                }
            };
            if should_insert {
                tx.execute(
                    "INSERT INTO rx_history (device_id, rx_power, tx_power, temperature, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![dev.id, rx, dev.tx_power, dev.temperature, now_rfc3339()],
                )?;
                tx.execute(
                    "DELETE FROM rx_history WHERE created_at < datetime('now', '-30 days')",
                    [],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_device_params_map(&self, device_id: &str) -> Result<HashMap<String, String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT path, value FROM device_parameters WHERE device_id = ?1")?;
        let mut map = HashMap::new();
        let rows = stmt.query_map(params![device_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            map.insert(k, v);
        }
        Ok(map)
    }

    pub fn get_device_params_list(&self, device_id: &str) -> Result<Vec<ParamRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT path, value, param_type, updated_at FROM device_parameters WHERE device_id = ?1 ORDER BY path ASC",
        )?;
        let rows = stmt.query_map(params![device_id], |r| {
            Ok(ParamRecord {
                path: r.get(0)?,
                value: r.get(1)?,
                param_type: r.get(2)?,
                updated_at: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Parameter banyak perangkat dalam SATU query (NBI listing
    /// Billing): dulu get_device_params_list per perangkat = N+1
    /// query sinkron di worker async untuk 227 modem.
    pub fn get_params_for_devices(
        &self,
        device_ids: &[String],
    ) -> Result<HashMap<String, Vec<ParamRecord>>> {
        let mut out: HashMap<String, Vec<ParamRecord>> = HashMap::new();
        if device_ids.is_empty() { return Ok(out); }
        let conn = self.conn();
        // Chunk agar jumlah placeholder SQLite tidak terlampaui.
        for chunk in device_ids.chunks(400) {
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT device_id, path, value, param_type, updated_at \
                 FROM device_parameters WHERE device_id IN ({marks}) \
                 ORDER BY device_id ASC, path ASC");
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, ParamRecord {
                    path: r.get(1)?, value: r.get(2)?,
                    param_type: r.get(3)?, updated_at: r.get(4)?,
                }))
            })?;
            for row in rows {
                let (id, rec) = row?;
                out.entry(id).or_default().push(rec);
            }
        }
        Ok(out)
    }

    pub fn get_device_params_page(
        &self,
        device_id: &str,
        search: Option<&str>,
        page: Option<u32>,
        limit: Option<u32>,
    ) -> Result<Paged<ParamRecord>> {
        let conn = self.conn();
        let limit = limit.unwrap_or(100).clamp(1, 500);
        let requested_page = page.unwrap_or(1).max(1);
        let q = search.unwrap_or("").trim().to_lowercase();
        // Nilai parameter rahasia tidak ikut dicari: mencegah oracle
        // password WiFi lewat total hasil untuk viewer/teknisi.
        let secret_guard = "lower(path) NOT LIKE '%password%' AND lower(path) NOT LIKE '%keypassphrase%' \
            AND lower(path) NOT LIKE '%presharedkey%' AND lower(path) NOT LIKE '%wpakey%' \
            AND lower(path) NOT LIKE '%sharedsecret%' AND lower(path) NOT LIKE '%authkey%'";
        let where_sql = if q.is_empty() {
            "device_id = ?1".to_string()
        } else {
            format!("device_id = ?1 AND (lower(path) LIKE ?2 ESCAPE '\\' OR ({secret_guard} AND lower(value) LIKE ?2 ESCAPE '\\'))")
        };
        let count_sql = format!("SELECT COUNT(*) FROM device_parameters WHERE {where_sql}");
        let total: i64 = if q.is_empty() {
            conn.query_row(&count_sql, params![device_id], |r| r.get(0))?
        } else {
            conn.query_row(&count_sql, params![device_id, like_pattern(&q)], |r| r.get(0))?
        };
        let total_pages = if total <= 0 {
            0
        } else {
            ((total as u64 + limit as u64 - 1) / limit as u64) as u32
        };
        let page = if total_pages == 0 {
            1
        } else {
            requested_page.min(total_pages)
        };
        let offset = ((page - 1) as i64) * limit as i64;
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<ParamRecord> {
            Ok(ParamRecord {
                path: r.get(0)?,
                value: r.get(1)?,
                param_type: r.get(2)?,
                updated_at: r.get(3)?,
            })
        };
        let mut items = Vec::new();
        if q.is_empty() {
            let sql = "SELECT path, value, param_type, updated_at FROM device_parameters \
                       WHERE device_id = ?1 ORDER BY path ASC LIMIT ?2 OFFSET ?3";
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params![device_id, limit as i64, offset], map_row)?;
            for row in rows {
                items.push(row?);
            }
        } else {
            let sql = format!("SELECT path, value, param_type, updated_at FROM device_parameters \
                       WHERE {where_sql} ORDER BY path ASC LIMIT ?3 OFFSET ?4");
            let mut stmt = conn.prepare(&sql)?;
            let pat = like_pattern(&q);
            let rows = stmt.query_map(params![device_id, pat, limit as i64, offset], map_row)?;
            for row in rows {
                items.push(row?);
            }
        }
        Ok(Paged::new(items, total, page, limit))
    }

    pub fn list_devices(&self, search: Option<&str>) -> Result<Vec<DeviceRecord>> {
        let conn = self.conn();
        let matched = device_search_ids_conn(&conn, search.unwrap_or(""))?;
        let (where_sql, values) = match &matched {
            None => (String::new(), Vec::new()),
            Some(ids) => {
                let (clause, vals) = id_in_clause(ids);
                (format!(" WHERE {clause}"), vals)
            }
        };
        let sql = format!(
            "SELECT {DEVICE_COLUMNS} FROM devices{where_sql} \
             ORDER BY lower(CASE WHEN pppoe_username != '' THEN pppoe_username ELSE serial_number END) ASC, id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), map_device_row)?;
        let mut out = Vec::new();
        for r in rows { out.push(r?); }
        fill_wlan_ssids(&conn, &mut out)?;
        drop(stmt);
        drop(conn);
        self.fill_online_info(&mut out);
        Ok(out)
    }

    pub fn list_devices_page(&self, query: &DeviceListQuery) -> Result<DeviceListPage> {
        let crit_ids = {
            let conn = self.conn();
            let thresholds = rx_thresholds_from_conn(&conn)
                .unwrap_or(RxThresholds { optimal: -24.0, good: -26.0, alarm: -27.0 });
            drop(conn);
            self.critical_device_ids(thresholds.alarm)
        };
        let conn = self.conn();
        let search = query.q.as_deref().unwrap_or("").trim().to_lowercase();
        let status = query.status.as_deref().unwrap_or("").trim().to_lowercase();
        let vendor = query.vendor.as_deref().unwrap_or("").trim().to_lowercase();
        let limit = query.limit.unwrap_or(25).clamp(1, 200);
        let requested_page = query.page.unwrap_or(1).max(1);
        let thresholds = rx_thresholds_from_conn(&conn)?;

        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<SqlValue> = Vec::new();

        let matched = device_search_ids_conn(&conn, &search)?;
        if let Some(ids) = &matched {
            let (clause, vals) = id_in_clause(ids);
            clauses.push(clause);
            values.extend(vals);
        }
        // Keadaan online backend yang sama dengan stats/insights:
        // saringan online/offline/belum_melapor tidak lagi memakai
        // jendela inform saja (offline massal sesudah restart).
        let (states, _, _, _) = online_states_conn(
            &conn,
            OffsetDateTime::now_utc().unix_timestamp(),
            self.started_unix,
        );
        let state_filter = match status.as_str() {
            "online" => Some(ONLINE_STATE_ONLINE),
            "offline" => Some(ONLINE_STATE_OFFLINE),
            "belum_melapor_sejak_restart" | "belum_melapor" => Some(ONLINE_STATE_BELUM),
            _ => None,
        };
        if let Some(want) = state_filter {
            let ids: HashSet<String> = states.iter()
                .filter(|(_, info)| info.state == want)
                .map(|(id, _)| id.clone()).collect();
            let (clause, vals) = id_in_clause(&ids);
            clauses.push(clause);
            values.extend(vals);
        }

        match status.as_str() {
            "crit" | "critical" => {
                // RX modem kritis ATAU RX OLT pasangan kritis.
                let (clause, vals) = id_in_clause(&crit_ids);
                clauses.push(format!(
                    "((rx_power IS NOT NULL AND rx_power <= ?) OR {clause})"));
                values.push(SqlValue::Real(thresholds.alarm));
                values.extend(vals);
            }
            "incomplete" => clauses.push("(rx_power IS NULL OR pppoe_username = '' OR wlan_ssid = '')".to_string()),
            _ => {}
        }

        if !vendor.is_empty() {
            // Filter memakai kategori eksklusif yang sama dengan chip hitungan.
            clauses.push(format!("(({VENDOR_KEY_SQL}) = ?)"));
            values.push(SqlValue::Text(vendor.clone()));
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };

        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM devices{where_sql}"),
            params_from_iter(values.clone()),
            |r| r.get(0),
        )?;
        let total_pages = if total <= 0 {
            0
        } else {
            ((total as u64 + limit as u64 - 1) / limit as u64) as u32
        };
        let page = if total_pages == 0 {
            1
        } else {
            requested_page.min(total_pages)
        };

        let sort = query.sort.as_deref().unwrap_or("pppoe_asc");
        let order_dir = if query
            .order
            .as_deref()
            .map(|v| v.eq_ignore_ascii_case("desc"))
            .unwrap_or(false)
        {
            "DESC"
        } else {
            "ASC"
        };
        let pppoe_order = "lower(CASE WHEN pppoe_username != '' THEN pppoe_username ELSE serial_number END)";
        let order_sql = match sort {
            "serial_asc" | "serial" => {
                format!("lower(serial_number) {order_dir}, lower(id) ASC")
            }
            "online_first" | "online" => {
                let online_ids: Vec<String> = states.iter()
                    .filter(|(_, info)| info.is_online())
                    .map(|(id, _)| format!("'{}'", id.replace('\'', "''")))
                    .collect();
                if online_ids.is_empty() {
                    format!("{pppoe_order} ASC, id ASC")
                } else {
                    format!(
                        "CASE WHEN devices.id IN ({}) THEN 0 ELSE 1 END ASC, {pppoe_order} ASC, id ASC",
                        online_ids.join(","))
                }
            }
            "rx_worst" | "rx" => {
                "CASE WHEN rx_power IS NULL THEN 1 ELSE 0 END ASC, rx_power ASC, id ASC".to_string()
            }
            "inform_desc" | "inform" => {
                "CASE WHEN julianday(last_inform) IS NULL THEN 1 ELSE 0 END ASC, julianday(last_inform) DESC, id ASC"
                    .to_string()
            }
            _ => format!("{pppoe_order} ASC, id ASC"),
        };

        let offset = ((page - 1) as i64) * limit as i64;
        let mut item_values = values;
        item_values.push(SqlValue::Integer(limit as i64));
        item_values.push(SqlValue::Integer(offset));
        let sql = format!(
            "SELECT {DEVICE_COLUMNS} FROM devices{where_sql} ORDER BY {order_sql} LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(item_values), map_device_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }

        fill_wlan_ssids(&conn, &mut items)?;
        for item in items.iter_mut() {
            if let Some(info) = states.get(&item.id) {
                item.online = info.is_online();
                item.online_state = info.state.clone();
                item.online_label = info.label.clone();
                item.online_reason = info.reason.clone();
                item.online_evidence = info.evidence.clone();
            }
        }
        let counts = device_filter_counts(&conn, thresholds, matched.as_ref(), &states, &crit_ids)?;
        Ok(DeviceListPage {
            page: Paged::new(items, total, page, limit),
            counts,
            thresholds,
        })
    }

    pub fn get_device(&self, id: &str) -> Result<Option<DeviceRecord>> {
        let conn = self.conn();
        let sql = format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE id = ?1");
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query_map(params![id], map_device_row)?;
        let mut found = match rows.next() {
            Some(row) => Some(row?),
            None => None,
        };
        drop(rows);
        if let Some(device) = found.as_mut() {
            let mut one = vec![device.clone()];
            fill_wlan_ssids(&conn, &mut one)?;
            drop(stmt);
            drop(conn);
            self.fill_online_info(&mut one);
            *device = one.remove(0);
        }
        Ok(found)
    }

    pub fn delete_device_params_prefix(&self, device_id: &str, prefix: &str) -> Result<usize> {
        let conn = self.conn();
        let deleted = conn.execute(
            "DELETE FROM device_parameters
             WHERE device_id = ?1 AND substr(path, 1, length(?2)) = ?2",
            params![device_id, prefix],
        )?;
        Ok(deleted)
    }

    pub fn checkpoint_wal(&self) -> Result<(i64, i64, i64)> {
        let conn = self.conn();
        let result = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(result)
    }

    /// Checkpoint berkala: PASSIVE tidak menunggu/mengunci penulis
    /// inform (TRUNCATE tiap 30 detik ikut berebut kunci tulis).
    /// Hanya jalan bila WAL sudah cukup besar.
    pub fn checkpoint_wal_passive(&self) -> Result<Option<(i64, i64, i64)>> {
        let wal = std::fs::metadata(format!("{}-wal", self.inner.path))
            .map(|m| m.len()).unwrap_or(0);
        if wal < 4 * 1024 * 1024 { return Ok(None); }
        let conn = self.conn();
        let result = conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(Some(result))
    }

    pub fn update_device_cr_creds(&self, device_id: &str, user: &str, pass: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute(
            "UPDATE devices SET connection_request_user = ?1, connection_request_pass = ?2 WHERE id = ?3",
            params![user, pass, device_id],
        )?)
    }

    /// Pembersihan tugas "running" yatim saat ACS start. Tugas baca
    /// (get_params/refresh) aman diantrekan ulang; tugas yang mengubah
    /// modem (set_params/reboot/factory_reset/download/dll) TIDAK
    /// diulang otomatis — mungkin sudah diterima modem sebelum ACS
    /// restart — jadi ditandai gagal/timeout jujur. Tidak ada perintah
    /// modem yang dikirim pembersihan ini.
    pub fn reset_running_tasks(&self) -> Result<usize> {
        let conn = self.conn();
        clean_running_tasks_conn(&conn, None,
            "ACS restart saat perintah berjalan; hasil aslinya tidak diketahui, perintah tidak diulang otomatis")
    }

    pub fn enqueue_task(&self, device_id: &str, task_type: &str, payload: &serde_json::Value) -> Result<String> {
        let conn = self.conn();
        let exists: i64 = conn.query_row("SELECT COUNT(*) FROM devices WHERE id=?1", params![device_id], |r| r.get(0))?;
        if exists == 0 { anyhow::bail!("Perangkat tidak ditemukan"); }
        // Backoff bacaan otomatis: timeout/gagal berulang pada modem
        // atau model yang sama tidak boleh spam antrean. Manual
        // (tanpa auto:true) tetap jalan atas perintah operator.
        if task_type == "get_params" && payload["auto"].as_bool() == Some(true) {
            let payload_text = payload.to_string();
            let failures: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT updated_at FROM tasks WHERE device_id=?1 AND task_type='get_params' \
                     AND payload=?2 AND status IN ('failed','skipped') \
                     AND updated_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-1 day') \
                     ORDER BY updated_at DESC LIMIT 10")?;
                let rows = stmt.query_map(params![device_id, payload_text], |r| r.get::<_, String>(0))?;
                rows.flatten().collect()
            };
            if let Some(last) = failures.first() {
                let delay = (300i64 << failures.len().saturating_sub(1).min(4)).min(3600);
                if is_recent_rfc3339(last, delay) {
                    if let Ok(id) = conn.query_row(
                        "SELECT id FROM tasks WHERE device_id=?1 AND task_type='get_params' AND payload=?2 ORDER BY updated_at DESC LIMIT 1",
                        params![device_id, payload_text], |r| r.get::<_, String>(0)) {
                        return Ok(id);
                    }
                }
            }
            // Model yang sama gagal di banyak modem: jeda model 1 jam.
            let model: String = conn.query_row(
                "SELECT model_name FROM devices WHERE id=?1", params![device_id],
                |r| r.get(0)).unwrap_or_default();
            if !model.trim().is_empty() {
                let model_failures: i64 = conn.query_row(
                    "SELECT COUNT(DISTINCT t.device_id) FROM tasks t JOIN devices d ON d.id=t.device_id \
                     WHERE d.model_name=?1 AND t.task_type='get_params' \
                       AND t.payload LIKE '%\"auto\":true%' \
                       AND t.status IN ('failed','skipped') \
                       AND t.updated_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-1 hour')",
                    params![model], |r| r.get(0)).unwrap_or(0);
                if model_failures >= 5 {
                    if let Ok(id) = conn.query_row(
                        "SELECT id FROM tasks WHERE device_id=?1 AND task_type='get_params' ORDER BY updated_at DESC LIMIT 1",
                        params![device_id], |r| r.get::<_, String>(0)) {
                        return Ok(id);
                    }
                }
            }
        }
        // Dedupe identical read tasks already queued/running for this device.
        // Auto-refresh on every Inform previously created paired duplicates.
        if matches!(task_type, "get_params" | "set_params" | "reboot") {
            let existing = conn
                .query_row(
                    "SELECT id FROM tasks WHERE device_id = ?1 AND task_type = ?3 \
                     AND payload = ?2 AND status IN ('pending','running') \
                     ORDER BY created_at ASC LIMIT 1",
                    params![device_id, payload.to_string(), task_type],
                    |r| r.get(0),
                );
            let existing = match existing {
                Ok(id) => Some(id),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.into()),
            };
            if let Some(id) = existing {
                return Ok(id);
            }
        }
        let tid = uuid::Uuid::new_v4().to_string();
        let now = now_rfc3339();
        conn.execute(
            "INSERT INTO tasks (id, device_id, task_type, payload, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?5)",
            params![tid, device_id, task_type, payload.to_string(), now],
        )?;
        Ok(tid)
    }

    pub fn pop_next_pending_task(&self, device_id: &str) -> Result<Option<TaskRecord>> {
        let conn = self.conn();
        // Atomic claim: concurrent Inform sessions cannot take the same task.
        let task = conn
            .query_row(
                "UPDATE tasks SET status = 'running', updated_at = ?2 \
                 WHERE id = (SELECT id FROM tasks WHERE device_id = ?1 AND status = 'pending' \
                             ORDER BY created_at ASC LIMIT 1) AND status = 'pending' \
                 RETURNING id, device_id, task_type, payload, status, result, created_at",
                params![device_id, now_rfc3339()],
                |r| {
                    Ok(TaskRecord {
                        id: r.get(0)?,
                        device_id: r.get(1)?,
                        task_type: r.get(2)?,
                        payload: r.get(3)?,
                        status: r.get(4)?,
                        result: r.get(5)?,
                        created_at: r.get(6)?,
                    ..Default::default()
                    })
                },
            );
        match task {
            Ok(mut t) => { t.fill_labels(); Ok(Some(t)) }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Tugas "running" lebih lama dari ambang = macet. Dibersihkan
    /// aman seperti reset_running_tasks: baca -> antre ulang,
    /// mengubah modem -> gagal/timeout jujur tanpa pengulangan.
    pub fn reset_stale_running_tasks(&self, max_age_secs: i64) -> Result<usize> {
        let conn = self.conn();
        let cutoff = (OffsetDateTime::now_utc() - time::Duration::seconds(max_age_secs))
            .format(&Rfc3339)
            .unwrap_or_default();
        clean_running_tasks_conn(&conn, Some(&cutoff),
            "Perintah berjalan terlalu lama tanpa hasil (timeout); hasil aslinya tidak diketahui, perintah tidak diulang otomatis")
    }

    pub fn finish_task(&self, task_id: &str, status: &str, result: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "UPDATE tasks SET status = ?1, result = ?2, updated_at = ?3 WHERE id = ?4 AND status IN ('pending','running')",
            params![status, result, now_rfc3339(), task_id],
        )?;
        // Auto-prune riwayat selesai, dipisah per kelas: spam
        // get_params rutin tidak boleh menghapus riwayat perintah
        // manual (reboot/set_params) dari 500 terbaru.
        for class in ["task_type='get_params'", "task_type<>'get_params'"] {
            let _ = conn.execute(&format!(
                "DELETE FROM tasks WHERE status IN ('done','failed') AND {class} AND id NOT IN (
                    SELECT id FROM tasks WHERE status IN ('done','failed') AND {class}
                    ORDER BY updated_at DESC, id DESC LIMIT {TASK_HISTORY_LIMIT})"), []);
        }
        Ok(())
    }

    pub fn list_tasks(&self, device_id: Option<&str>) -> Result<Vec<TaskRecord>> {
        let conn = self.conn();
        let mut out = Vec::new();
        if let Some(did) = device_id {
            let mut stmt = conn.prepare(
                "SELECT id, device_id, task_type, payload, status, result, created_at, updated_at
                 FROM tasks WHERE device_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 500",
            )?;
            let rows = stmt.query_map(params![did], |r| {
                Ok(TaskRecord {
                    id: r.get(0)?,
                    device_id: r.get(1)?,
                    task_type: r.get(2)?,
                    payload: r.get(3)?,
                    status: r.get(4)?,
                    result: r.get(5)?,
                    created_at: r.get(6)?,
                    updated_at: r.get(7)?,
                ..Default::default()
                })
            })?;
            for r in rows {
                let mut task = r?;
                task.fill_labels();
                out.push(task);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, device_id, task_type, payload, status, result, created_at, updated_at
                 FROM tasks ORDER BY created_at DESC, id DESC LIMIT 500",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(TaskRecord {
                    id: r.get(0)?,
                    device_id: r.get(1)?,
                    task_type: r.get(2)?,
                    payload: r.get(3)?,
                    status: r.get(4)?,
                    result: r.get(5)?,
                    created_at: r.get(6)?,
                    updated_at: r.get(7)?,
                ..Default::default()
                })
            })?;
            for r in rows {
                let mut task = r?;
                task.fill_labels();
                out.push(task);
            }
        }
        Ok(out)
    }

    pub fn list_tasks_page(
        &self,
        device_id: Option<&str>,
        page: Option<u32>,
        limit: Option<u32>,
    ) -> Result<Paged<TaskRecord>> {
        let conn = self.conn();
        let limit = limit.unwrap_or(25).clamp(1, TASK_HISTORY_LIMIT as u32);
        let requested_page = page.unwrap_or(1).max(1);
        let total: i64 = if let Some(did) = device_id {
            conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE device_id = ?1",
                params![did],
                |r| r.get(0),
            )?
        } else {
            conn.query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))?
        };
        let total_pages = if total <= 0 {
            0
        } else {
            ((total as u64 + limit as u64 - 1) / limit as u64) as u32
        };
        let page = if total_pages == 0 {
            1
        } else {
            requested_page.min(total_pages)
        };
        let offset = ((page - 1) as i64) * limit as i64;
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<TaskRecord> {
            Ok(TaskRecord {
                id: r.get(0)?,
                device_id: r.get(1)?,
                task_type: r.get(2)?,
                payload: r.get(3)?,
                status: r.get(4)?,
                result: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
            ..Default::default()
            })
        };
        let mut items = Vec::new();
        if let Some(did) = device_id {
            let mut stmt = conn.prepare(
                "SELECT id, device_id, task_type, payload, status, result, created_at, updated_at
                 FROM tasks WHERE device_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3",
            )?;
            let rows = stmt.query_map(params![did, limit as i64, offset], map_row)?;
            for row in rows {
                let mut task = row?;
                task.fill_labels();
                items.push(task);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, device_id, task_type, payload, status, result, created_at, updated_at
                 FROM tasks ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2",
            )?;
            let rows = stmt.query_map(params![limit as i64, offset], map_row)?;
            for row in rows {
                let mut task = row?;
                task.fill_labels();
                items.push(task);
            }
        }
        let mut paged = Paged::new(items, total, page, limit);
        // Rincian status dihitung dari tabel + saringan yang sama dengan
        // total daftar ini, satu sumber: menunggu+berjalan+selesai+gagal+
        // dibatalkan harus sama persis dengan badge/total riwayat.
        let queue = if let Some(did) = device_id {
            let (pending_tasks, running_tasks, failed_tasks, done_tasks, cancelled_tasks): (i64, i64, i64, i64, i64) = conn.query_row(
                "SELECT COALESCE(SUM(status='pending'),0), COALESCE(SUM(status='running'),0), COALESCE(SUM(status='failed'),0), COALESCE(SUM(status='done'),0), COALESCE(SUM(status IN ('cancelled','canceled')),0) FROM tasks WHERE device_id = ?1",
                params![did], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
            TaskQueueCounts { pending_tasks, running_tasks, failed_tasks, done_tasks, cancelled_tasks }
        } else {
            task_queue_counts_conn(&conn)?
        };
        paged.pending_tasks = queue.pending_tasks;
        paged.running_tasks = queue.running_tasks;
        paged.failed_tasks = queue.failed_tasks;
        paged.done_tasks = queue.done_tasks;
        paged.cancelled_tasks = queue.cancelled_tasks;
        Ok(paged)
    }

    pub fn record_fault(&self, device_id: &str, channel: &str, code: &str, message: &str, detail: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO faults (id, device_id, channel, code, message, detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![uuid::Uuid::new_v4().to_string(), device_id, channel, code, message, detail, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_faults(&self) -> Result<Vec<FaultRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, device_id, channel, code, message, substr(detail,1,4000), created_at FROM faults ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FaultRecord {
                id: r.get(0)?,
                device_id: r.get(1)?,
                channel: r.get(2)?,
                code: r.get(3)?,
                message: r.get(4)?,
                detail: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_faults_page_search(&self, page: Option<u32>, limit: Option<u32>, search: Option<&str>) -> Result<Paged<FaultRecord>> {
        let conn = self.conn();
        let limit = limit.unwrap_or(25).clamp(1, 200);
        let requested_page = page.unwrap_or(1).max(1);
        let q = search.unwrap_or("").trim().to_lowercase();
        let pattern = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM faults WHERE ?1 = '' OR lower(device_id) LIKE ?2 ESCAPE '\\' OR lower(code) LIKE ?2 ESCAPE '\\' OR lower(message) LIKE ?2 ESCAPE '\\' OR lower(channel) LIKE ?2 ESCAPE '\\'",
            params![q, pattern], |r| r.get(0))?;
        let total_pages = if total <= 0 {
            0
        } else {
            ((total as u64 + limit as u64 - 1) / limit as u64) as u32
        };
        let page = if total_pages == 0 {
            1
        } else {
            requested_page.min(total_pages)
        };
        let offset = ((page - 1) as i64) * limit as i64;
        let mut stmt = conn.prepare(
            "SELECT id, device_id, channel, code, message, substr(detail,1,4000), created_at
             FROM faults WHERE ?3 = '' OR lower(device_id) LIKE ?4 ESCAPE '\\' OR lower(code) LIKE ?4 ESCAPE '\\' OR lower(message) LIKE ?4 ESCAPE '\\' OR lower(channel) LIKE ?4 ESCAPE '\\'
             ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset, q, pattern], |r| {
            Ok(FaultRecord {
                id: r.get(0)?,
                device_id: r.get(1)?,
                channel: r.get(2)?,
                code: r.get(3)?,
                message: r.get(4)?,
                detail: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(Paged::new(items, total, page, limit))
    }


    pub fn cancel_task(&self, task_id: &str) -> Result<bool> {
        let conn = self.conn();
        let changed = conn.execute(
            "UPDATE tasks SET status='cancelled', result='Dibatalkan oleh admin', updated_at=?1 WHERE id=?2 AND status='pending'",
            params![now_rfc3339(), task_id])?;
        Ok(changed > 0)
    }

    pub fn retry_task(&self, task_id: &str) -> Result<bool> {
        let conn = self.conn();
        let changed = conn.execute(
            "UPDATE tasks SET status='pending', result='', updated_at=?1 WHERE id=?2 AND status IN ('failed','cancelled')",
            params![now_rfc3339(), task_id])?;
        Ok(changed > 0)
    }

    pub fn system_health(&self) -> Result<SystemHealth> {
        let stats = self.stats()?;
        let conn = self.conn();
        let queue = task_queue_counts_conn(&conn)?;
        let (last_inform, duplicate_serial_groups, new_devices_24h, rx_worsening_24h): (String, i64, i64, i64) = conn.query_row(
            "SELECT COALESCE((SELECT MAX(last_inform) FROM devices WHERE last_inform != ''), ''),              (SELECT COUNT(*) FROM (SELECT lower(serial_number) sn FROM devices WHERE trim(serial_number) != '' GROUP BY sn HAVING COUNT(*) > 1)),              (SELECT COUNT(*) FROM devices WHERE julianday(created_at) >= julianday('now','-1 day') AND julianday(created_at) >= julianday(COALESCE((SELECT value FROM settings WHERE key='devices_baseline_at'),''))),              (SELECT COUNT(*) FROM (SELECT device_id, MIN(rx_power) mn, MAX(rx_power) mx FROM rx_history WHERE julianday(created_at) >= julianday('now','-1 day') GROUP BY device_id HAVING mx - mn >= 2.0 AND (SELECT rx_power FROM rx_history h2 WHERE h2.device_id = rx_history.device_id ORDER BY h2.id DESC LIMIT 1) <= mn + 0.5))",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        let mut firmware_inventory = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT CASE WHEN trim(software_version)='' THEN 'Belum terbaca' ELSE software_version END v, COUNT(*) c FROM devices GROUP BY v ORDER BY c DESC, v ASC LIMIT 12")?;
            let rows = stmt.query_map([], |r| Ok(VendorStat { name: r.get(0)?, count: r.get(1)? }))?;
            for row in rows { firmware_inventory.push(row?); }
        }
        let size = |suffix: &str| std::fs::metadata(format!("{}{}", self.inner.path, suffix)).map(|m| m.len()).unwrap_or(0);
        Ok(SystemHealth {
            db_bytes: size(""), wal_bytes: size("-wal"), shm_bytes: size("-shm"),
            total_devices: stats.total_devices, online_devices: stats.online_devices,
            offline_devices: stats.offline_devices,
            belum_melapor_devices: stats.belum_melapor_devices,
            process_started_at: stats.process_started_at.clone(),
            critical_devices: stats.high_rx_devices,
            pending_tasks: queue.pending_tasks, running_tasks: queue.running_tasks, failed_tasks: queue.failed_tasks,
            total_faults: stats.total_faults, last_inform, duplicate_serial_groups, new_devices_24h, rx_worsening_24h, firmware_inventory,
            firmware_inventory_note: "Inventaris ini menghitung versi firmware semua modem tanpa pengelompokan model (versi sama dari model berbeda digabung). Daftar Firmware lama di Pusat Kendali mengelompokkan per pabrikan+model+perangkat keras, jadi angkanya memang bisa beda.".into(),
        })
    }

    /// Kandidat refresh RX ringan fleet: modem ONLINE (inform
    /// <=10 menit) yang RX-nya basi (>30 menit, sama dengan patokan
    /// segar rx_compare), belum terbaca, atau jam sampelnya masa
    /// depan/tidak terbaca. Dulu RX bisa basi 17 jam-6 hari walau
    /// modem online karena hanya detail yang dibuka yang refresh.
    /// Tertua dulu, dibatasi anggaran per siklus, dan modem yang
    /// sudah punya tugas RX otomatis menunggu/berjalan dilewati
    /// (anti spam antrean). Mengembalikan (id, oui, manufacturer,
    /// model) untuk jalur RX profil vendor.
    pub fn rx_refresh_candidates(
        &self,
        budget: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let budget = budget.clamp(1, 100) as i64;
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT d.id, d.oui, d.manufacturer, d.model_name FROM devices d \
             WHERE d.last_inform != '' \
               AND julianday(d.last_inform) >= julianday('now','-10 minutes') \
               AND julianday(d.last_inform) <= julianday('now','+1 minute') \
               AND (d.rx_power IS NULL OR d.rx_updated_at = '' \
                    OR julianday(d.rx_updated_at) IS NULL \
                    OR julianday(d.rx_updated_at) < julianday('now','-30 minutes') \
                    OR julianday(d.rx_updated_at) > julianday('now','+5 minutes')) \
               AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.device_id = d.id \
                    AND t.task_type = 'get_params' \
                    AND t.status IN ('pending','running') \
                    AND t.payload LIKE '%\"rx_auto\":true%') \
             ORDER BY CASE WHEN d.rx_updated_at = '' THEN 0 ELSE 1 END, \
                      d.rx_updated_at ASC, d.id ASC LIMIT ?1")?;
        let rows = stmt.query_map(params![budget], |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?;
        let mut out = Vec::new();
        for row in rows { out.push(row?); }
        Ok(out)
    }

    pub fn alarm_candidates(&self) -> Result<Vec<AlarmCandidate>> {
        // Kumpulkan baris dulu dan lepaskan koneksi sebelum menilai
        // rx_compare (yang memakai koneksi pool sendiri), agar tidak
        // deadlock bila DB_POOL_SIZE=1.
        let (states, _, _, _) = self.online_states();
        let (thresholds, device_rows, olt_onus) = {
            let conn = self.conn();
            let thresholds = rx_thresholds_from_conn(&conn)?;
            let device_rows: Vec<(String, String, String, String, Option<f64>, String, i64)> = {
                let mut stmt = conn.prepare(
                    "SELECT id, serial_number, model_name, pppoe_username, rx_power, last_inform, \
                     CASE WHEN last_inform = '' OR julianday(last_inform) IS NULL OR julianday(last_inform) < julianday('now','-10 minutes') OR julianday(last_inform) > julianday('now','+1 minute') THEN 1 ELSE 0 END \
                     FROM devices ORDER BY id ASC")?;
                let rows = stmt.query_map([], |r| Ok((
                    r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?, r.get::<_, Option<f64>>(4)?, r.get::<_, String>(5)?, r.get::<_, i64>(6)?,
                )))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            };
            // Alarm SmartOLT per OLT gabung webhook yang sama: ONU offline /
            // RX lemah (ambang milik OLT asal), hanya bila polling OLT itu
            // aktif dan cache-nya segar (umur <= jeda cek OLT itu) agar cache basi tidak
            // mengalarmkan terus. Kunci cooldown memuat olt_id supaya idx
            // sama di OLT berbeda tidak saling menahan alarm.
            let mut olt_onus: Vec<(OltRecord, Vec<OltOnuRecord>)> = Vec::new();
            {
                let olts: Vec<OltRecord> = {
                    let mut stmt = conn.prepare(&format!("SELECT {OLT_COLUMNS} FROM olts ORDER BY id"))?;
                    let rows = stmt.query_map([], map_olt_row)?;
                    rows.collect::<std::result::Result<Vec<_>,_>>()?
                };
                for olt in olts.into_iter().filter(|o| o.polling_enabled && !olt_cache_stale(rfc3339_age_secs(&o.last_success_at), o.poll_secs)) {
                    let onus: Vec<OltOnuRecord> = {
                        let mut stmt = conn.prepare(
                            "SELECT olt_id,idx,name,mac,pon_port,status,rx_power,tx_power,distance_m,last_seen
                             FROM olt_onus WHERE olt_id=?1 ORDER BY pon_port,idx")?;
                        let rows = stmt.query_map(params![olt.id], |r| Ok(OltOnuRecord{
                            olt_id:r.get(0)?,olt_name:olt.name.clone(),idx:r.get(1)?,name:r.get(2)?,mac:r.get(3)?,
                            pon_port:r.get(4)?,status:r.get(5)?,rx_power:r.get(6)?,tx_power:r.get(7)?,
                            distance_m:r.get(8)?,last_seen:r.get(9)?}))?;
                        rows.collect::<std::result::Result<Vec<_>,_>>()?
                    };
                    olt_onus.push((olt, onus));
                }
            }
            (thresholds, device_rows, olt_onus)
        };

        // Gating konfirmasi RX (disetujui Imam): alarm kritis/lemah
        // hanya bila terkonfirmasi dua sumber segar sama-sama di bawah
        // ambang, atau satu sumber segar dua sampel berturut-turut.
        // Satu bacaan lemah/kritis = belum terkonfirmasi, tanpa alarm.
        // Alarm offline tidak berubah.
        let critical_devices: Vec<DeviceRecord> = {
            let mut devs = Vec::new();
            for (device_id, _, _, _, rx_power, _, _) in &device_rows {
                if rx_power.map(|rx| rx <= thresholds.alarm).unwrap_or(false) {
                    if let Some(dev) = self.get_device(device_id)? {
                        devs.push(dev);
                    }
                }
            }
            devs
        };
        let critical_compare = self.rx_compare_bulk_devices(&critical_devices)?;
        let weak_onus: Vec<OltOnuRecord> = olt_onus
            .iter()
            .flat_map(|(olt, onus)| {
                onus.iter()
                    .filter(|o| o.rx_power.map(|rx| rx <= olt.rx_weak_threshold).unwrap_or(false))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        let weak_compare = self.rx_compare_bulk_onus(&weak_onus)?;

        let mut out = Vec::new();
        for (device_id, serial_number, model_name, pppoe_username, rx_power, last_inform, _offline_inform) in device_rows {
            // Alarm offline hanya untuk offline TERBUKTI: modem belum
            // melapor sejak restart (PPPoE/ONU online) tidak dialarmkan.
            let proven_offline = states.get(&device_id)
                .map(|i| i.is_offline()).unwrap_or(_offline_inform != 0);
            if proven_offline {
                out.push(AlarmCandidate { device_id: device_id.clone(), kind: "offline".into(), serial_number: serial_number.clone(), model_name: model_name.clone(), pppoe_username: pppoe_username.clone(), rx_power, last_inform: last_inform.clone(), olt_id: 0, olt_name: String::new() });
            }
            if rx_power.map(|rx| rx <= thresholds.alarm).unwrap_or(false)
                && critical_compare
                    .get(&device_id)
                    .map(|c| c.critical_confirmed_internal)
                    .unwrap_or(false)
            {
                out.push(AlarmCandidate { device_id, kind: "rx_critical".into(), serial_number, model_name, pppoe_username, rx_power, last_inform, olt_id: 0, olt_name: String::new() });
            }
        }
        for (olt, onus) in &olt_onus {
            for o in onus {
                let base = AlarmCandidate { device_id: format!("olt:{}:{}", olt.id, o.idx), kind: String::new(),
                    serial_number: o.mac.clone(),
                    model_name: format!("SmartOLT {} PON {}", olt.name, o.pon_port),
                    pppoe_username: o.name.clone(), rx_power: o.rx_power, last_inform: o.last_seen.clone(),
                    olt_id: olt.id, olt_name: olt.name.clone() };
                if o.status != "online" {
                    out.push(AlarmCandidate { kind: "olt_offline".into(), ..base.clone() });
                }
                if o.rx_power.map(|rx| rx <= olt.rx_weak_threshold).unwrap_or(false)
                    && weak_compare
                        .get(&format!("{}:{}", olt.id, o.idx))
                        .map(|c| c.weak_confirmed_internal)
                        .unwrap_or(false)
                {
                    out.push(AlarmCandidate { kind: "olt_rx_weak".into(), ..base });
                }
            }
        }
        // Pulih = state dibersihkan, alarm berikutnya tidak tertahan cooldown lama.
        {
            let conn = self.conn();
            let active: std::collections::HashSet<(String,String)> = out.iter().map(|c| (c.device_id.clone(), c.kind.clone())).collect();
            let stale: Vec<(String,String)> = {
                let mut stmt = conn.prepare("SELECT device_id, kind FROM alarm_state")?;
                let rows = stmt.query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?)))?;
                rows.collect::<std::result::Result<Vec<_>,_>>()?.into_iter().filter(|k| !active.contains(k)).collect()
            };
            for (device_id, kind) in stale {
                let _ = conn.execute("DELETE FROM alarm_state WHERE device_id=?1 AND kind=?2", params![device_id, kind]);
            }
        }
        Ok(out)
    }

    pub fn claim_alarm(&self, device_id: &str, kind: &str, cooldown_secs: i64) -> Result<bool> {
        let conn = self.conn();
        let now = OffsetDateTime::now_utc();
        let cutoff = (now - time::Duration::seconds(cooldown_secs.clamp(300, 86400))).format(&Rfc3339).unwrap_or_default();
        let now_s = now.format(&Rfc3339).unwrap_or_default();
        let changed = conn.execute(
            "INSERT INTO alarm_state(device_id,kind,last_sent_at) VALUES(?1,?2,?3) \
             ON CONFLICT(device_id,kind) DO UPDATE SET last_sent_at=excluded.last_sent_at WHERE alarm_state.last_sent_at <= ?4",
            params![device_id, kind, now_s, cutoff])?;
        Ok(changed > 0)
    }

    pub fn release_alarm(&self, device_id: &str, kind: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM alarm_state WHERE device_id=?1 AND kind=?2", params![device_id, kind])?)
    }

    pub fn clear_faults(&self) -> Result<usize> {
        let conn = self.conn();
        let n = conn.execute("DELETE FROM faults", [])?;
        Ok(n)
    }

    /// Hapus perangkat tuntas dalam satu transaksi: semua tabel anak
    /// (termasuk yang tanpa FK) ikut dibersihkan dan tombstone dicatat
    /// agar Inform berikutnya tidak menghidupkan perangkat yang sengaja
    /// dihapus admin. Mengembalikan jumlah perangkat yang benar terhapus.
    pub fn delete_device(&self, id: &str) -> Result<usize> {
        self.delete_devices_bulk(&[id.to_string()])
    }

    pub fn delete_devices_bulk(&self, ids: &[String]) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("CREATE TABLE IF NOT EXISTS deleted_devices (id TEXT PRIMARY KEY, deleted_at TEXT NOT NULL)", [])?;
        let mut deleted = 0usize;
        for id in ids {
            let n = tx.execute("DELETE FROM devices WHERE id = ?1", params![id])?;
            if n == 0 { continue; }
            deleted += n;
            for table in ["device_parameters", "tasks", "faults", "rx_history",
                          "alarm_state", "device_notes", "device_odp", "device_status_history"] {
                tx.execute(&format!("DELETE FROM {table} WHERE device_id = ?1"), params![id])?;
            }
            tx.execute("DELETE FROM onu_device_map WHERE device_id = ?1", params![id])?;
            tx.execute("INSERT INTO deleted_devices(id, deleted_at) VALUES(?1, ?2)
                        ON CONFLICT(id) DO UPDATE SET deleted_at = excluded.deleted_at",
                       params![id, now_rfc3339()])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    pub fn is_deleted_device(&self, id: &str) -> bool {
        let conn = self.conn();
        conn.query_row("SELECT 1 FROM deleted_devices WHERE id = ?1", params![id], |_| Ok(()))
            .is_ok()
    }

    pub fn list_deleted_devices(&self) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let _ = conn.execute("CREATE TABLE IF NOT EXISTS deleted_devices (id TEXT PRIMARY KEY, deleted_at TEXT NOT NULL)", []);
        let mut stmt = conn.prepare("SELECT id, deleted_at FROM deleted_devices ORDER BY deleted_at DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut out = Vec::new();
        for r in rows { out.push(r?); }
        Ok(out)
    }

    pub fn restore_deleted_device(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM deleted_devices WHERE id = ?1", params![id])?)
    }

    pub fn update_device_tags(&self, device_id: &str, tags: &[String]) -> Result<usize> {
        let conn = self.conn();
        let json = serde_json::to_string(tags)?;
        Ok(conn.execute(
            "UPDATE devices SET tags = ?1, updated_at = ?2 WHERE id = ?3",
            params![json, now_rfc3339(), device_id],
        )?)
    }

    pub fn delete_task(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM tasks WHERE id = ?1", params![id])?)
    }

    pub fn delete_fault(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM faults WHERE id = ?1", params![id])?)
    }

    // --- GenieACS Core Objects: Presets, Provisions, Virtual Parameters, Files ---

    pub fn list_presets(&self) -> Result<Vec<PresetRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, channel, weight, precondition, events, configurations FROM presets ORDER BY weight DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let ev_s: String = r.get(4)?;
            let cfg_s: String = r.get(5)?;
            Ok(PresetRecord {
                id: r.get(0)?,
                channel: r.get(1)?,
                weight: r.get(2)?,
                precondition: r.get(3)?,
                events: serde_json::from_str(&ev_s).unwrap_or_else(|_| serde_json::json!({})),
                configurations: serde_json::from_str(&cfg_s).unwrap_or_else(|_| serde_json::json!([])),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_preset(&self, p: &PresetRecord) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO presets (id, channel, weight, precondition, events, configurations, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               channel=excluded.channel, weight=excluded.weight, precondition=excluded.precondition,
               events=excluded.events, configurations=excluded.configurations, updated_at=excluded.updated_at",
            params![
                p.id,
                p.channel,
                p.weight,
                p.precondition,
                p.events.to_string(),
                p.configurations.to_string(),
                now_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn delete_preset(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM presets WHERE id = ?1", params![id])?)
    }

    pub fn list_provisions(&self) -> Result<Vec<ScriptRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, script FROM provisions ORDER BY id ASC")?;
        let rows = stmt.query_map([], |r| Ok(ScriptRecord { id: r.get(0)?, script: r.get(1)? }))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_provision(&self, id: &str, script: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO provisions (id, script, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET script=excluded.script, updated_at=excluded.updated_at",
            params![id, script, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn delete_provision(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM provisions WHERE id = ?1", params![id])?)
    }

    pub fn list_virtual_parameters(&self) -> Result<Vec<ScriptRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, script FROM virtual_parameters ORDER BY id ASC")?;
        let rows = stmt.query_map([], |r| Ok(ScriptRecord { id: r.get(0)?, script: r.get(1)? }))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_virtual_parameter(&self, id: &str, script: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO virtual_parameters (id, script, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET script=excluded.script, updated_at=excluded.updated_at",
            params![id, script, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn delete_virtual_parameter(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM virtual_parameters WHERE id = ?1", params![id])?)
    }

    pub fn list_acs_files(&self) -> Result<Vec<AcsFileRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, file_type, oui, product_class, version, size FROM acs_files ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AcsFileRecord {
                id: r.get(0)?,
                file_type: r.get(1)?,
                oui: r.get(2)?,
                product_class: r.get(3)?,
                version: r.get(4)?,
                size: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_acs_file(&self, f: &AcsFileRecord) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO acs_files (id, file_type, oui, product_class, version, size, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               file_type=excluded.file_type, oui=excluded.oui, product_class=excluded.product_class,
               version=excluded.version, size=excluded.size, updated_at=excluded.updated_at",
            params![f.id, f.file_type, f.oui, f.product_class, f.version, f.size, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn delete_acs_file(&self, id: &str) -> Result<usize> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM acs_files WHERE id = ?1", params![id])?)
    }

    pub fn get_all_settings(&self) -> Result<HashMap<String, String>> {
        if let Ok(cache) = self.inner.settings_cache.read() {
            if let Some((at, map)) = cache.as_ref() {
                if at.elapsed() < std::time::Duration::from_secs(2) {
                    return Ok(map.clone());
                }
            }
        }
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let mut map = HashMap::new();
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            let (k, v) = r?;
            map.insert(k, v);
        }
        if let Ok(mut cache) = self.inner.settings_cache.write() {
            *cache = Some((std::time::Instant::now(), map.clone()));
        }
        Ok(map)
    }

    fn invalidate_settings_cache(&self) {
        if let Ok(mut cache) = self.inner.settings_cache.write() {
            *cache = None;
        }
    }

    pub fn save_settings(&self, items: &HashMap<String, String>) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;
            for (k, v) in items {
                stmt.execute(params![k, v])?;
            }
        }
        tx.commit()?;
        self.invalidate_settings_cache();
        // Jeda inform berubah: provision bootstrap bawaan ikut angka
        // pengaturan yang sama, tidak tertinggal di angka lama.
        sync_bootstrap_provision_conn(&conn)?;
        Ok(())
    }

    /// Ambang lemah Dasbor berubah: OLT yang ambangnya mengikuti ambang
    /// lama ikut bergeser, supaya SmartOLT dan Dasbor tetap sama.
    /// Ambang custom yang memang berbeda tidak disentuh.
    pub fn sync_olt_weak_threshold(&self, old: f64, new: f64) -> Result<usize> {
        if (old - new).abs() < 0.001 { return Ok(0); }
        let conn = self.conn();
        Ok(conn.execute(
            "UPDATE olts SET rx_weak_threshold=?2 WHERE ABS(rx_weak_threshold-?1)<0.001",
            params![old, new])?)
    }
    pub fn get_rx_thresholds(&self) -> Result<RxThresholds> {
        let conn = self.conn();
        rx_thresholds_from_conn(&conn)
    }

    pub fn add_audit_log(&self, actor: &str, action: &str, target: &str, detail: &str) -> Result<()> {
        self.add_audit_log_role(actor, "admin", action, target, detail)
    }
    pub fn add_audit_log_role(&self, actor: &str, role: &str, action: &str, target: &str, detail: &str) -> Result<()> {
        let conn = self.conn();
        // Anti log ganda (mis. olt_update tercatat dua kali di detik yang
        // sama karena klik dobel/retry): aksi persis sama
        // (aktor/peran/aksi/target/detail) dalam 3 detik terakhir tidak
        // dicatat lagi. Satu INSERT..SELECT atomik agar dua permintaan
        // bersamaan tidak sama-sama lolos cek. Login gagal/terkunci adalah
        // kejadian nyata berulang (hitung keamanan), tidak didedup.
        conn.execute(
            "INSERT INTO audit_log (actor, role, action, target, detail, created_at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6
             WHERE ?3 IN ('login_failed', 'login_locked')
                OR NOT EXISTS (
                    SELECT 1 FROM audit_log
                    WHERE actor=?1 AND role=?2 AND action=?3 AND target=?4 AND detail=?5
                      AND created_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-3 seconds'))",
            params![actor, role, action, target, detail, now_rfc3339()],
        )?;
        conn.execute(
            "DELETE FROM audit_log WHERE id NOT IN (SELECT id FROM audit_log ORDER BY id DESC LIMIT 5000)",
            [],
        )?;
        Ok(())
    }

    pub fn list_audit_log_page(&self, page: Option<u32>, limit: Option<u32>) -> Result<Paged<AuditLogRecord>> {
        let conn = self.conn();
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let requested_page = page.unwrap_or(1).max(1);
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))?;
        let total_pages = if total <= 0 { 0 } else { ((total as u64 + limit as u64 - 1) / limit as u64) as u32 };
        let page = if total_pages == 0 { 1 } else { requested_page.min(total_pages) };
        let offset = ((page - 1) as i64) * limit as i64;
        let mut stmt = conn.prepare(
            "SELECT id, actor, role, action, target, detail, created_at FROM audit_log ORDER BY id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset], |r| Ok(AuditLogRecord {
            id: r.get(0)?, actor: r.get(1)?, role: r.get(2)?, role_label: String::new(), action: r.get(3)?, target: r.get(4)?, detail: r.get(5)?, created_at: r.get(6)?, ..Default::default()
        }))?;
        let mut items = Vec::new();
        for row in rows { items.push(row?); }
        let main_admin = self.get_all_settings().ok()
            .and_then(|s| s.get("admin_user").cloned()).unwrap_or_default();
        for item in &mut items {
            item.role_label = audit_role_label(&item.actor, &item.role, &main_admin);
            item.action_label = audit_action_label(&item.action);
            // Detail permukaan biasa tanpa path folder server,
            // termasuk baris lama; detail_label = bentuk tampilnya.
            item.detail_label = audit_detail_label(&item.detail);
            item.detail = item.detail_label.clone();
        }
        Ok(Paged::new(items, total, page, limit))
    }

    pub fn list_rx_history(&self, device_id: &str, limit: Option<u32>) -> Result<Vec<RxHistoryRecord>> {
        let conn = self.conn();
        let limit = limit.unwrap_or(288).clamp(1, 1000);
        let mut stmt = conn.prepare(
            "SELECT rx_power, tx_power, temperature, created_at FROM rx_history WHERE device_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![device_id, limit as i64], |r| Ok(RxHistoryRecord {
            rx_power: r.get(0)?, tx_power: r.get(1)?,
            temperature: r.get::<_, Option<f64>>(2)?.and_then(crate::vendor::sane_temperature_c),
            created_at: r.get(3)?,
        }))?;
        let mut items = Vec::new();
        for row in rows { items.push(row?); }
        items.reverse();
        Ok(items)
    }

    /// Backup online bertahap (SQLite Backup API), bukan VACUUM
    /// INTO: VACUUM memegang database selama menyalin ratusan MB
    /// sehingga inform modem ikut terkunci. Backup API menyalin
    /// per potongan halaman dan tidur sebentar antar potongan,
    /// penulis inform tetap jalan di sela-selanya dan CPU tidak
    /// spin. Hasil tetap salinan konsisten satu titik waktu.
    pub fn backup_database(&self, dest: &str) -> Result<()> {
        if std::path::Path::new(dest).exists() {
            anyhow::bail!("Berkas tujuan backup sudah ada: {dest}");
        }
        let src = self.conn();
        let mut dst = Connection::open(dest)?;
        dst.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA synchronous = NORMAL;")?;
        let result = (|| -> Result<()> {
            let backup = rusqlite::backup::Backup::new(&src, &mut dst)?;
            loop {
                match backup.step(128)? {
                    rusqlite::backup::StepResult::Done => break,
                    rusqlite::backup::StepResult::More => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    rusqlite::backup::StepResult::Busy
                    | rusqlite::backup::StepResult::Locked => {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                    _ => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
            }
            Ok(())
        })();
        drop(dst);
        if result.is_err() {
            // Jangan tinggalkan backup setengah jadi yang dikira utuh.
            let _ = std::fs::remove_file(dest);
            let _ = std::fs::remove_file(format!("{dest}-wal"));
            let _ = std::fs::remove_file(format!("{dest}-shm"));
            let _ = std::fs::remove_file(format!("{dest}-journal"));
        }
        result
    }



    pub fn device_note(&self, device_id: &str) -> Result<String> {
        let conn = self.conn();
        match conn.query_row("SELECT note FROM device_notes WHERE device_id=?1", params![device_id], |r| r.get(0)) {
            Ok(v) => Ok(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(String::new()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save_device_note(&self, device_id: &str, note: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute("INSERT INTO device_notes(device_id,note,updated_at) VALUES(?1,?2,?3) ON CONFLICT(device_id) DO UPDATE SET note=excluded.note, updated_at=excluded.updated_at",
            params![device_id, note.chars().take(2000).collect::<String>(), now_rfc3339()])?;
        Ok(())
    }

    pub fn scheduled_backup(&self, retention_days: i64) -> Result<Option<String>> {
        let db_path = std::path::Path::new(&self.inner.path);
        let dir = db_path.parent().map(|p| p.join("backups")).unwrap_or_else(|| std::path::PathBuf::from("backups"));
        std::fs::create_dir_all(&dir)?;
        let now = std::time::SystemTime::now();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with("gobesnet-acs-") {
                    if let Ok(m) = e.metadata() {
                        if let Ok(modified) = m.modified() {
                            if now.duration_since(modified).map(|d| d.as_secs() < 86400).unwrap_or(false) {
                                return Ok(None);
                            }
                        }
                    }
                }
            }
        }
        let stamp = now_rfc3339().replace(':', "").replace('-', "");
        let dest = dir.join(format!("gobesnet-acs-{stamp}.db"));
        self.backup_database(dest.to_str().ok_or_else(|| anyhow::anyhow!("Path backup tidak valid"))?)?;
        let cutoff = now - std::time::Duration::from_secs((retention_days.clamp(1, 90) as u64) * 86400);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with("gobesnet-acs-") {
                    if let Ok(m) = e.metadata() {
                        if m.modified().map(|t| t < cutoff).unwrap_or(false) { let _ = std::fs::remove_file(e.path()); }
                    }
                }
            }
        }
        Ok(Some(dest.to_string_lossy().to_string()))
    }

    pub fn list_panel_users(&self) -> Result<Vec<PanelUser>> {
        let conn=self.conn();
        let mut stmt=conn.prepare("SELECT username,display_name,title,role,password_hash,enabled,created_at,updated_at FROM panel_users ORDER BY lower(username)")?;
        let rows=stmt.query_map([],|r|Ok(PanelUser{username:r.get(0)?,display_name:r.get(1)?,title:r.get(2)?,role:r.get(3)?,password_hash:r.get(4)?,enabled:r.get::<_,i64>(5)?!=0,created_at:r.get(6)?,updated_at:r.get(7)?}))?;
        let mut out=Vec::new(); for r in rows{out.push(r?);} Ok(out)
    }
    pub fn panel_user(&self, username:&str)->Result<Option<PanelUser>>{
        let conn=self.conn();
        match conn.query_row("SELECT username,display_name,title,role,password_hash,enabled,created_at,updated_at FROM panel_users WHERE lower(username)=lower(?1)",params![username],|r|Ok(PanelUser{username:r.get(0)?,display_name:r.get(1)?,title:r.get(2)?,role:r.get(3)?,password_hash:r.get(4)?,enabled:r.get::<_,i64>(5)?!=0,created_at:r.get(6)?,updated_at:r.get(7)?})) {
            Ok(u) => Ok(Some(u)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn upsert_panel_user(&self, username:&str, display_name:&str, title:&str, role:&str, password:Option<&str>, enabled:bool)->Result<bool>{
        // Username unik tanpa peduli huruf besar/kecil: pakai ejaan baris
        // lama agar "Budi" lalu "budi" tidak membuat dua akun.
        let canonical = self.panel_user(username)?.map(|u| u.username);
        let conn=self.conn(); let now=now_rfc3339();
        if let Some(pw)=password.filter(|v|!v.is_empty()){
            let name = canonical.as_deref().unwrap_or(username);
            conn.execute("INSERT INTO panel_users(username,display_name,title,role,password_hash,enabled,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?7) ON CONFLICT(username) DO UPDATE SET display_name=excluded.display_name,title=excluded.title,role=excluded.role,password_hash=excluded.password_hash,enabled=excluded.enabled,updated_at=excluded.updated_at",
            params![name,display_name,title,role,hash_panel_password(pw),enabled as i64,now])?;
            Ok(true)
        } else {
            // Password kosong saat edit = pertahankan hash lama, kolom lain
            // (nama orang, jabatan, hak akses, status) tetap diperbarui.
            let Some(name) = canonical else { return Ok(false) };
            Ok(conn.execute("UPDATE panel_users SET display_name=?2,title=?3,role=?4,enabled=?5,updated_at=?6 WHERE username=?1",params![name,display_name,title,role,enabled as i64,now])? > 0)
        }
    }
    pub fn delete_panel_user(&self, username:&str)->Result<usize>{
        // lower() di kedua sisi: username lama beda huruf besar/kecil tetap
        // terhapus, dan karakter khusus aman karena parameter terikat.
        let conn=self.conn(); Ok(conn.execute("DELETE FROM panel_users WHERE lower(username)=lower(?1)",params![username])?)
    }
    pub fn record_status_snapshot(&self)->Result<usize>{
        let (states, _, _, _) = self.online_states();
        let mut conn=self.conn(); let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate)?; let now=now_rfc3339();
        let devices:Vec<(String,String,i64)>={let mut stmt=tx.prepare("SELECT id,last_inform,uptime_seconds FROM devices")?;
            let rows=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?; let mut v=Vec::new(); for r in rows{v.push(r?);} v};
        let mut changed=0usize;
        for (id,last,uptime) in devices {
            // Belum melapor sejak restart bukan transisi offline:
            // periode berjalan dibiarkan, tidak dicatat offline massal
            // sesudah ACS restart/update.
            let state = states.get(&id).map(|i| i.state.as_str())
                .unwrap_or(if is_recent_rfc3339(&last,600){"online"}else{"offline"});
            if state == ONLINE_STATE_BELUM { continue; }
            let status=if state==ONLINE_STATE_ONLINE{"online"}else{"offline"};
            let current:Option<(i64,String,String,i64)>=tx.query_row("SELECT id,status,started_at,uptime_seconds FROM device_status_history WHERE device_id=?1 AND ended_at='' ORDER BY id DESC LIMIT 1",params![id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).ok();
            // Waktu boot modem diperkirakan dari inform terakhir dikurangi
            // lama menyala (uptime). Periode "online sejak" tidak boleh
            // mulai sebelum modem menyala: bila mulai lebih dulu jauh
            // (toleransi 5 menit untuk jam modem/inform), modem pasti
            // reboot di tengah periode itu, jadi periode dimulai ulang
            // di perkiraan waktu boot (inform terakhir dikurangi uptime,
            // toleransi 90 detik), bukan di waktu snapshot menyadarinya.
            // Dengan begitu online-sejak dan uptime selalu selaras.
            let boot_at: Option<OffsetDateTime> = if status=="online" && uptime>0 {
                OffsetDateTime::parse(&last, &Rfc3339).ok()
                    .map(|dt| dt - time::Duration::seconds(uptime))
            } else { None };
            let started_before_boot = match (&current, boot_at) {
                (Some((_,cur,started,_)), Some(boot)) if cur=="online" => {
                    OffsetDateTime::parse(started, &Rfc3339)
                        .map(|s| s < boot - time::Duration::seconds(90))
                        .unwrap_or(false)
                }
                _ => false,
            };
            let rebooted = status=="online" && uptime>0
                && (started_before_boot
                    || matches!(&current, Some((_,cur,_,prev)) if cur=="online" && *prev>uptime+120));
            // Periode online baru sesudah reboot dimulai di waktu boot
            // (dibatasi tidak melebihi sekarang); transisi lain di sekarang.
            let period_start = if rebooted {
                boot_at
                    .filter(|b| *b <= OffsetDateTime::now_utc())
                    .and_then(|b| b.format(&Rfc3339).ok())
                    .unwrap_or_else(|| now.clone())
            } else { now.clone() };
            match current {
                Some((_,cur,_,_)) if cur==status && !rebooted=>{ tx.execute("UPDATE device_status_history SET uptime_seconds=?2 WHERE device_id=?1 AND ended_at=''",params![id,uptime])?; }
                Some((hid,_,_,_))=>{ tx.execute("UPDATE device_status_history SET ended_at=?2 WHERE id=?1",params![hid,period_start])?;
                    tx.execute("INSERT INTO device_status_history(device_id,status,started_at,uptime_seconds) VALUES(?1,?2,?3,?4)",params![id,status,period_start,uptime])?; changed+=1; }
                None=>{ tx.execute("INSERT INTO device_status_history(device_id,status,started_at,uptime_seconds) VALUES(?1,?2,?3,?4)",params![id,status,period_start,uptime])?; changed+=1; }
            }
        }
        tx.execute("DELETE FROM device_status_history WHERE ended_at!='' AND julianday(ended_at)<julianday('now','-90 days')",[])?;
        tx.commit()?; Ok(changed)
    }
    pub fn status_history(&self, device_id:&str, limit:Option<u32>)->Result<Vec<StatusHistoryRecord>>{
        let conn=self.conn(); let limit=limit.unwrap_or(100).clamp(1,500);
        let mut stmt=conn.prepare("SELECT status,started_at,ended_at,uptime_seconds FROM device_status_history WHERE device_id=?1 ORDER BY id DESC LIMIT ?2")?;
        let rows=stmt.query_map(params![device_id,limit as i64],|r|Ok(StatusHistoryRecord{status:r.get(0)?,started_at:r.get(1)?,ended_at:r.get(2)?,uptime_seconds:r.get(3)?,duration_seconds:0}))?;
        let mut out=Vec::new(); for r in rows{out.push(r?);}
        // Durasi periode = selesai - mulai (periode berjalan: sekarang -
        // mulai), BUKAN uptime modem: periode lama yang ditutup reboot
        // uptime-nya berhenti di snapshot terakhir dan menyesatkan.
        let now=OffsetDateTime::now_utc();
        for rec in &mut out {
            let start=OffsetDateTime::parse(&rec.started_at,&Rfc3339).ok();
            let end=if rec.ended_at.is_empty(){Some(now)}else{OffsetDateTime::parse(&rec.ended_at,&Rfc3339).ok()};
            rec.duration_seconds=match(start,end){(Some(s),Some(e))=>(((e-s).as_seconds_f64()).round() as i64).max(0),_=>0};
        }
        Ok(out)
    }
    pub fn list_olts(&self)->Result<Vec<OltRecord>>{
        let conn=self.conn();
        let mut stmt=conn.prepare(&format!("SELECT {OLT_COLUMNS} FROM olts ORDER BY id"))?;
        let rows=stmt.query_map([],map_olt_row)?;
        let mut out=Vec::new(); for r in rows{out.push(r?);} Ok(out)
    }
    pub fn get_olt(&self, id:i64)->Result<Option<OltRecord>>{
        let conn=self.conn();
        match conn.query_row(&format!("SELECT {OLT_COLUMNS} FROM olts WHERE id=?1"),params![id],map_olt_row) {
            Ok(o) => Ok(Some(o)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn create_olt(&self, input:&OltInput)->Result<OltRecord>{
        let conn=self.conn(); let now=now_rfc3339();
        conn.execute("INSERT INTO olts(name,host,port,community,profile,polling_enabled,poll_secs,rx_weak_threshold,created_at,updated_at)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![input.name,input.host,input.port,input.community.clone().unwrap_or_default(),input.profile,
                input.polling_enabled as i64,normalize_olt_poll_secs(input.poll_secs),input.rx_weak_threshold,now])?;
        let id=conn.last_insert_rowid();
        drop(conn);
        self.get_olt(id)?.ok_or_else(|| anyhow::anyhow!("OLT baru tidak terbaca"))
    }
    /// Community kosong/None = pertahankan yang tersimpan (form tersamar).
    pub fn update_olt(&self, id:i64, input:&OltInput)->Result<Option<OltRecord>>{
        let conn=self.conn();
        let changed=conn.execute("UPDATE olts SET name=?2,host=?3,port=?4,
            community=CASE WHEN ?5='' THEN community ELSE ?5 END,
            profile=?6,polling_enabled=?7,poll_secs=?8,rx_weak_threshold=?9,updated_at=?10 WHERE id=?1",
            params![id,input.name,input.host,input.port,input.community.clone().unwrap_or_default(),input.profile,
                input.polling_enabled as i64,normalize_olt_poll_secs(input.poll_secs),input.rx_weak_threshold,now_rfc3339()])?;
        drop(conn);
        if changed==0 { Ok(None) } else { self.get_olt(id) }
    }
    /// Hapus OLT beserta cache ONU + histori miliknya saja.
    pub fn delete_olt(&self, id:i64)->Result<bool>{
        let mut conn=self.conn(); let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM olt_onus WHERE olt_id=?1",params![id])?;
        tx.execute("DELETE FROM olt_history WHERE olt_id=?1",params![id])?;
        tx.execute("DELETE FROM onu_device_map WHERE olt_id=?1",params![id])?;
        let changed=tx.execute("DELETE FROM olts WHERE id=?1",params![id])?;
        tx.commit()?; Ok(changed>0)
    }
    /// Catat awal polling: jeda berkala dihitung dari waktu MULAI ini,
    /// sehingga polling berikutnya mulai tepat poll_secs sesudahnya
    /// walau walk SNMP kali ini makan waktu puluhan detik.
    pub fn mark_olt_poll_started(&self, id:i64)->Result<()>{
        let conn=self.conn(); let now=now_rfc3339();
        conn.execute("UPDATE olts SET last_poll_at=?2,updated_at=?2 WHERE id=?1",params![id,now])?;
        Ok(())
    }
    pub fn set_olt_poll_result(&self, id:i64, success:bool, error:&str)->Result<()>{
        // last_poll_at tidak ditimpa di sini: itu waktu mulai polling
        // (mark_olt_poll_started), patokan jadwal berkala berikutnya.
        let conn=self.conn(); let now=now_rfc3339();
        if success {
            conn.execute("UPDATE olts SET last_success_at=?2,last_error='',updated_at=?2 WHERE id=?1",params![id,now])?;
        } else {
            conn.execute("UPDATE olts SET last_error=?2,updated_at=?3 WHERE id=?1",params![id,error,now])?;
        }
        Ok(())
    }
    /// Ganti cache ONU satu OLT saja; OLT lain tidak disentuh.
    pub fn replace_olt_onus(&self, olt_id:i64, onus:&[OltOnuRecord])->Result<()>{
        let mut conn=self.conn(); let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM olt_onus WHERE olt_id=?1",params![olt_id])?;
        {let mut stmt=tx.prepare("INSERT INTO olt_onus(olt_id,idx,name,mac,pon_port,status,rx_power,tx_power,distance_m,last_seen) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)")?;
        for o in onus{stmt.execute(params![olt_id,o.idx,o.name,o.mac,o.pon_port,o.status,o.rx_power,o.tx_power,o.distance_m,o.last_seen])?;}}
        // Histori RX/TX OLT per ONU: sampel bila status berubah, RX/TX
        // berubah >=0,5 dB, atau sampel terakhir lebih dari 5 menit.
        for o in onus {
            let last: Option<(String,Option<f64>,Option<f64>,String)> = tx.query_row(
                "SELECT status,rx_power,tx_power,created_at FROM olt_history WHERE olt_id=?1 AND idx=?2 ORDER BY id DESC LIMIT 1",
                params![olt_id,o.idx], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).ok();
            let changed = match &last {
                None => true,
                Some((st,rx,txp,at)) => st != &o.status
                    || (rx.is_some() != o.rx_power.is_some())
                    || (txp.is_some() != o.tx_power.is_some())
                    || rx.zip(o.rx_power).map(|(a,b)| (a-b).abs() >= 0.5).unwrap_or(false)
                    || txp.zip(o.tx_power).map(|(a,b)| (a-b).abs() >= 0.5).unwrap_or(false)
                    || !is_recent_rfc3339(at, 300),
            };
            if changed {
                tx.execute("INSERT INTO olt_history(olt_id,idx,status,rx_power,tx_power,distance_m,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![olt_id,o.idx,o.status,o.rx_power,o.tx_power,o.distance_m,o.last_seen])?;
            }
        }
        tx.execute("DELETE FROM olt_history WHERE julianday(created_at) < julianday('now','-30 days')",[])?;
        tx.commit()?; Ok(())
    }
    pub fn olt_history(&self, olt_id:i64, idx:&str, limit:Option<u32>)->Result<Vec<OltHistoryRecord>>{
        let conn=self.conn(); let limit=limit.unwrap_or(100).clamp(1,500);
        let mut stmt=conn.prepare("SELECT olt_id,idx,status,rx_power,tx_power,distance_m,created_at FROM olt_history WHERE olt_id=?1 AND idx=?2 ORDER BY id DESC LIMIT ?3")?;
        let rows=stmt.query_map(params![olt_id,idx,limit as i64],|r|Ok(OltHistoryRecord{olt_id:r.get(0)?,idx:r.get(1)?,status:r.get(2)?,rx_power:r.get(3)?,tx_power:r.get(4)?,distance_m:r.get(5)?,created_at:r.get(6)?}))?;
        let mut out=Vec::new(); for r in rows{out.push(r?);} Ok(out)
    }
    /// Cocokkan ONU OLT ke modem ACS via MAC/serial/nama ternormalisasi.
    pub fn save_onu_device_map(&self, olt_id:i64, idx:&str, device_id:Option<&str>)->Result<bool>{
        let conn=self.conn();
        let onu_ok:bool=conn.query_row("SELECT COUNT(*) FROM olt_onus WHERE olt_id=?1 AND idx=?2",params![olt_id,idx],|r|r.get::<_,i64>(0)).map(|n|n>0)?;
        if !onu_ok { return Ok(false); }
        conn.execute_batch("CREATE TABLE IF NOT EXISTS onu_device_map (olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT '', onu_identity TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx)); CREATE TABLE IF NOT EXISTS onu_device_map_exclusions (olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx, device_id));")?;
        match device_id {
            Some(id) if !id.trim().is_empty() => {
                let dev_ok:bool=conn.query_row("SELECT COUNT(*) FROM devices WHERE id=?1",params![id],|r|r.get::<_,i64>(0)).map(|n|n>0)?;
                if !dev_ok { return Ok(false); }
                conn.execute("DELETE FROM onu_device_map_exclusions WHERE olt_id=?1 AND idx=?2 AND device_id=?3",params![olt_id,idx,id])?;
                let _ = conn.execute("ALTER TABLE onu_device_map ADD COLUMN onu_identity TEXT NOT NULL DEFAULT ''",[]);
                let identity: String = conn.query_row(
                    "SELECT mac FROM olt_onus WHERE olt_id=?1 AND idx=?2",
                    params![olt_id,idx], |r| r.get(0)).unwrap_or_default();
                let identity: String = identity.chars()
                    .filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
                conn.execute("INSERT INTO onu_device_map(olt_id,idx,device_id,updated_at,onu_identity) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(olt_id,idx) DO UPDATE SET device_id=excluded.device_id,updated_at=excluded.updated_at,onu_identity=excluded.onu_identity",params![olt_id,idx,id,now_rfc3339(),identity])?;
            }
            _ => {
                // Lepas mapping membatalkan pasangan yang sedang tampil,
                // termasuk pasangan otomatis unik, agar tidak langsung
                // terpasang lagi pada snapshot berikutnya. Mapping
                // manual ke modem lain tetap bisa dibuat sesudahnya.
                let current: Option<String> = conn.query_row(
                    "SELECT device_id FROM onu_device_map WHERE olt_id=?1 AND idx=?2",
                    params![olt_id,idx], |r| r.get(0)).ok();
                let current = match current {
                    Some(id) => Some(id),
                    None => self.pair_resolution()?.by_onu
                        .get(&(olt_id, idx.to_string()))
                        .map(|pair| pair.device_id.clone()),
                };
                if let Some(id) = current {
                    conn.execute("INSERT INTO onu_device_map_exclusions(olt_id,idx,device_id,reason,updated_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(olt_id,idx,device_id) DO UPDATE SET reason=excluded.reason,updated_at=excluded.updated_at",
                        params![olt_id,idx,id,"Pasangan dibatalkan manual",now_rfc3339()])?;
                }
                conn.execute("DELETE FROM onu_device_map WHERE olt_id=?1 AND idx=?2",params![olt_id,idx])?;
            }
        }
        Ok(true)
    }

    /// Resolusi pasangan modem<->ONU sekali muat untuk semua
    /// permukaan (satu sumber kebenaran, lihat
    /// `resolve_onu_device_pairs`).
    /// Modem kritis dari RX utama (OLT pembanding utama +
    /// laporan modem): filter/chip kritis tidak lagi 0 padahal
    /// OLT menunjukkan kritis.
    pub fn critical_device_ids(&self, alarm: f64) -> HashSet<String> {
        let mut out = HashSet::new();
        if let Ok(resolution) = self.pair_resolution() {
            if let Ok(onus) = self.list_olt_onus(None) {
                for onu in onus {
                    if onu.rx_power.map(|rx| rx <= alarm).unwrap_or(false) {
                        if let Some(pair) = resolution.by_onu.get(&(onu.olt_id, onu.idx.clone())) {
                            if !resolution.ambiguous_devices.contains(&pair.device_id) {
                                out.insert(pair.device_id.clone());
                            }
                        }
                    }
                }
            }
        }
        out
    }

    pub fn pair_resolution(&self) -> Result<PairResolution> {
        let devices: Vec<MatchDevice> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT id, wan_mac, serial_number, pppoe_username FROM devices")?;
            let rows = stmt.query_map([], |r| Ok(MatchDevice {
                id: r.get(0)?, wan_mac: r.get(1)?,
                serial: r.get(2)?, pppoe: r.get(3)?,
            }))?;
            let mut out = Vec::new();
            for row in rows { out.push(row?); }
            out
        };
        let onus: Vec<MatchOnu> = self.list_olt_onus(None)?.iter().map(|o| MatchOnu {
            olt_id: o.olt_id, idx: o.idx.clone(), name: o.name.clone(),
            mac: o.mac.clone(), pon_port: o.pon_port,
        }).collect();
        let manual: HashMap<(i64, String), String> = {
            let conn = self.conn();
            let mut map = HashMap::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT olt_id, idx, device_id FROM onu_device_map") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                }) {
                    for row in rows.flatten() {
                        map.insert((row.0, row.1), row.2);
                    }
                }
            }
            map
        };
        let excluded: HashSet<(i64, String, String)> = {
            let conn = self.conn();
            let mut set = HashSet::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT olt_id, idx, device_id FROM onu_device_map_exclusions") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                }) {
                    for row in rows.flatten() { set.insert(row); }
                }
            }
            set
        };
        let manual_identity: HashMap<String, String> = {
            let conn = self.conn();
            let mut map = HashMap::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT onu_identity, device_id FROM onu_device_map WHERE onu_identity <> ''") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                }) {
                    for row in rows.flatten() { map.insert(row.0, row.1); }
                }
            }
            map
        };
        Ok(resolve_onu_device_pairs_excluding(&devices, &onus, &manual, &manual_identity, &excluded))
    }

    /// Catat pasangan otomatis unik yang baru terlihat ke audit log
    /// sekali saja. Tabel log mencegah spam audit tiap snapshot;
    /// pasangan yang hilang ditandai tidak aktif, bukan dihapus.
    pub fn sync_auto_mapping_audit(&self, resolution: &PairResolution) -> Result<usize> {
        let conn = self.conn();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS onu_auto_mapping_log (olt_id INTEGER NOT NULL, idx TEXT NOT NULL, device_id TEXT NOT NULL, basis TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1, first_seen_at TEXT NOT NULL DEFAULT '', last_seen_at TEXT NOT NULL DEFAULT '', PRIMARY KEY (olt_id, idx, device_id, basis));")?;
        let now = now_rfc3339();
        let mut inserted = 0usize;
        let mut active_keys: HashSet<(i64, String, String, String)> = HashSet::new();
        for pair in resolution.by_onu.values() {
            if pair.basis == "manual" { continue; }
            active_keys.insert((pair.olt_id, pair.idx.clone(), pair.device_id.clone(), pair.basis.to_string()));
            let changed = conn.execute(
                "INSERT OR IGNORE INTO onu_auto_mapping_log(olt_id,idx,device_id,basis,active,first_seen_at,last_seen_at) VALUES(?1,?2,?3,?4,1,?5,?5)",
                params![pair.olt_id, pair.idx, pair.device_id, pair.basis, now])?;
            if changed > 0 {
                inserted += 1;
                let _ = self.add_audit_log_role("system", "admin", "onu_auto_map",
                    &format!("{}:{}", pair.olt_id, pair.idx),
                    &format!("ONU dipasangkan otomatis unik ke modem {} dari {}", pair.device_id, pair.basis));
            } else {
                conn.execute("UPDATE onu_auto_mapping_log SET active=1,last_seen_at=?5 WHERE olt_id=?1 AND idx=?2 AND device_id=?3 AND basis=?4",
                    params![pair.olt_id, pair.idx, pair.device_id, pair.basis, now])?;
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            "SELECT olt_id,idx,device_id,basis FROM onu_auto_mapping_log WHERE active<>0") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((
                r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
                r.get::<_, String>(2)?, r.get::<_, String>(3)?))) {
                for row in rows.flatten() {
                    if !active_keys.contains(&row) {
                        conn.execute("UPDATE onu_auto_mapping_log SET active=0,last_seen_at=?5 WHERE olt_id=?1 AND idx=?2 AND device_id=?3 AND basis=?4",
                            params![row.0, row.1, row.2, row.3, now])?;
                    }
                }
            }
        }
        Ok(inserted)
    }

    /// Snapshot identitas kanonis OLT vs ACS untuk panel dan Billing.
    /// Satu resolver, RX modem/OLT tidak dicampur, status
    /// matched/ambiguous/unmatched dan calon+alasan ikut dikirim.
    pub fn canonical_identity_snapshot(&self) -> Result<serde_json::Value> {
        let devices = self.list_devices(None)?;
        let onus = self.list_olt_onus(None)?;
        let resolution = self.pair_resolution()?;
        let _ = self.sync_auto_mapping_audit(&resolution);
        let onu_by_key: HashMap<(i64, String), &OltOnuRecord> = onus.iter()
            .map(|o| ((o.olt_id, o.idx.clone()), o)).collect();
        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        let mut items = Vec::new();
        for dev in &devices {
            let pair = resolution.by_device.get(&dev.id);
            let onu = pair.and_then(|p| onu_by_key.get(&(p.olt_id, p.idx.clone())).copied());
            let ambiguous = resolution.device_ambiguous(&dev.id);
            let status = if ambiguous { "ambiguous" }
                else if pair.is_some() { "matched" } else { "unmatched" };
            let candidates = resolution.candidates_by_device.get(&dev.id)
                .cloned().unwrap_or_default();
            items.push(serde_json::json!({
                "device_id": dev.id,
                "acs_name": if dev.pppoe_username.trim().is_empty() { dev.id.clone() } else { dev.pppoe_username.clone() },
                "olt_name": onu.map(|o| o.olt_name.clone()),
                "onu_name": onu.map(|o| o.name.clone()),
                "onu_idx": onu.map(|o| o.idx.clone()),
                "olt_id": onu.map(|o| o.olt_id),
                "pon_port": onu.map(|o| o.pon_port),
                "serial_number": dev.serial_number,
                "mac_address": dev.wan_mac,
                "onu_mac": onu.map(|o| o.mac.clone()),
                "pppoe_username": dev.pppoe_username,
                "rx_modem_dbm": dev.rx_power.map(round2),
                "rx_modem_at": if dev.rx_power.is_some() && !dev.rx_updated_at.is_empty() { Some(dev.rx_updated_at.clone()) } else { None },
                "rx_source_path": if dev.rx_source_path.is_empty() { None } else { Some(dev.rx_source_path.clone()) },
                "rx_olt_dbm": onu.and_then(|o| o.rx_power).map(round2),
                "rx_olt_at": onu.and_then(|o| o.rx_power.map(|_| o.last_seen.clone())),
                "rx_diff_db": match (dev.rx_power, onu.and_then(|o| o.rx_power)) {
                    (Some(a), Some(b)) => Some(round2((a - b).abs())), _ => None },
                // OLT pembanding utama; belum berpasangan = belum
                // ada pembanding, angka modem tidak disamarkan.
                "rx_primary_dbm": onu.and_then(|o| o.rx_power).map(round2)
                    .or_else(|| dev.rx_power.map(round2)),
                "rx_primary_source": if onu.and_then(|o| o.rx_power).is_some() { "OLT" }
                    else if dev.rx_power.is_some() { "Modem (belum ada pembanding OLT)" }
                    else { "belum terbaca" },
                "rx_needs_check": match (dev.rx_power, onu.and_then(|o| o.rx_power)) {
                    (Some(a), Some(b)) => (a - b).abs() > 1.0, _ => ambiguous },
                "mapping_status": status,
                "match_basis": pair.map(|p| p.basis),
                "ambiguous": ambiguous,
                "candidates": candidates,
                "candidate_reason": candidates.first().map(|c| c.reason.clone())
                    .unwrap_or_else(|| "Tidak ada calon dari serial, MAC, PPPoE, atau nama inti; perlu mapping manual".into()),
                "acs_online_state": dev.online_state,
                "acs_last_inform": dev.last_inform,
                "onu_status": onu.map(|o| o.status.clone()),
            }));
        }
        let mut onu_only = Vec::new();
        for onu in &onus {
            let key = (onu.olt_id, onu.idx.clone());
            if resolution.by_onu.contains_key(&key) { continue; }
            let ambiguous = resolution.onu_ambiguous(onu.olt_id, &onu.idx);
            let candidates = resolution.candidates_by_onu.get(&key)
                .cloned().unwrap_or_default();
            onu_only.push(serde_json::json!({
                "device_id": null, "acs_name": null,
                "olt_name": onu.olt_name, "onu_name": onu.name,
                "onu_idx": onu.idx, "olt_id": onu.olt_id,
                "pon_port": onu.pon_port, "serial_number": null,
                "mac_address": null, "onu_mac": onu.mac,
                "pppoe_username": null, "rx_modem_dbm": null,
                "rx_modem_at": null, "rx_olt_dbm": onu.rx_power.map(round2),
                "rx_olt_at": onu.rx_power.map(|_| onu.last_seen.clone()),
                "rx_diff_db": null,
                "mapping_status": if ambiguous { "ambiguous" } else { "unmatched" },
                "match_basis": null, "ambiguous": ambiguous,
                "candidates": candidates,
                "candidate_reason": candidates.first().map(|c| c.reason.clone())
                    .unwrap_or_else(|| "Tidak ada calon dari serial, MAC, PPPoE, atau nama inti; perlu mapping manual".into()),
                "acs_online_state": null, "acs_last_inform": null,
                "onu_status": onu.status,
            }));
        }
        let matched_onu = resolution.by_onu.len();
        let matched_devices = resolution.by_device.len();
        Ok(serde_json::json!({
            "ok": true,
            "generated_at": now_rfc3339(),
            "source": "GobesNet-ACS-Rust canonical OLT-ACS resolver",
            "billing_api": {
                "status": "belum_terhubung",
                "label": "Billing belum terhubung ke API ACS; status isolir resmi belum diketahui dari ACS",
                "reconciliation_endpoint": "/gobesnet/reconciliation",
                "devices_endpoint": "/gobesnet/devices",
            },
            "reconciliation": {
                "acs_total": devices.len(),
                "onu_total": onus.len(),
                "matched_pairs": matched_onu,
                "matched_devices": matched_devices,
                "ambiguous_onu": resolution.ambiguous_onus.len(),
                "ambiguous_devices": resolution.ambiguous_devices.len(),
                "unmatched_onu": onus.len().saturating_sub(matched_onu),
                "unmatched_devices": devices.len().saturating_sub(matched_devices),
                "difference_onu_minus_acs": onus.len() as i64 - devices.len() as i64,
                "explanation": "Selisih total adalah ONU tanpa pasangan modem ACS dikurangi modem ACS tanpa pasangan ONU. Ambigu dihitung terpisah dan tidak dipasangkan menebak; RX modem dan RX OLT adalah dua bacaan berbeda dengan jam masing-masing."
            },
            "items": items,
            "onu_only": onu_only,
        }))
    }

    /// Snapshot kanonis dari cache TTL pendek (NBI/Billing polling).
    /// `generated_at` di dalam snapshot adalah jam hitung aslinya,
    /// jadi umur data tetap jujur. Panel memakai versi segar.
    pub fn canonical_identity_snapshot_cached(&self) -> Result<serde_json::Value> {
        const TTL: std::time::Duration = std::time::Duration::from_secs(10);
        if let Ok(cache) = self.inner.canonical_cache.read() {
            if let Some((at, value)) = &*cache {
                if at.elapsed() <= TTL { return Ok(value.clone()); }
            }
        }
        let value = self.canonical_identity_snapshot()?;
        if let Ok(mut cache) = self.inner.canonical_cache.write() {
            *cache = Some((std::time::Instant::now(), value.clone()));
        }
        Ok(value)
    }

    pub fn olt_device_match(&self, onu:&OltOnuRecord)->Result<Option<serde_json::Value>>{
        let resolution = self.pair_resolution()?;
        let Some(pair) = resolution.by_onu.get(&(onu.olt_id, onu.idx.clone())) else {
            return Ok(None);
        };
        let conn = self.conn();
        let Ok((id,pppoe,serial,model,last,wan_mac)) = conn.query_row(
            "SELECT id,pppoe_username,serial_number,model_name,last_inform,wan_mac FROM devices WHERE id=?1",
            params![pair.device_id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?)))
        else { return Ok(None) };
        let odp: DeviceOdp = conn.query_row(
            "SELECT odp_name,odp_distance_m FROM device_odp WHERE device_id=?1",
            params![id], |r|Ok(DeviceOdp{odp_name:r.get(0)?,odp_distance_m:r.get(1)?}))
            .unwrap_or_default();
        let mismatch = onu_name_mismatch(&onu.name, &pppoe, &serial, &wan_mac, &onu.mac);
        Ok(Some(serde_json::json!({"id":id,"pppoe_username":pppoe,"serial_number":serial,
            "model_name":model,"last_inform":last,"online":is_recent_rfc3339(&last,600),
            "odp_name":odp.odp_name,"odp_distance_m":odp.odp_distance_m,
            "manual":pair.basis=="manual","match_basis":pair.basis,
            "ambiguous":resolution.onu_ambiguous(onu.olt_id, &onu.idx),
            "ambiguous_label":ambiguous_label(resolution.onu_ambiguous(onu.olt_id, &onu.idx)),
            "needs_check":resolution.onu_ambiguous(onu.olt_id, &onu.idx),
            "name_mismatch":mismatch,
            "name_warning":onu_name_warning(&onu.name,&pppoe,mismatch)})))
    }
    /// Info pasangan banyak ONU sekaligus: resolver dimuat sekali,
    /// bukan per ONU (daftar 229 ONU sebelumnya memindai ulang
    /// semua modem/ONU 229 kali).
    pub fn olt_match_info_bulk(
        &self,
        onus: &[OltOnuRecord],
    ) -> Result<HashMap<(i64, String), serde_json::Value>> {
        let resolution = self.pair_resolution()?;
        let mut devices: HashMap<String, (String, String, String, String, String, String)> =
            HashMap::new();
        {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT d.id, d.pppoe_username, d.serial_number, d.model_name, \
                        d.last_inform, d.wan_mac, COALESCE(o.odp_name,''), o.odp_distance_m \
                 FROM devices d LEFT JOIN device_odp o ON o.device_id = d.id")?;
            let rows = stmt.query_map([], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                r.get::<_, String>(2)?, r.get::<_, String>(3)?,
                r.get::<_, String>(4)?, r.get::<_, String>(5)?,
                r.get::<_, String>(6)?, r.get::<_, Option<i64>>(7)?,
            )))?;
            for row in rows {
                let (id, pppoe, serial, model, last, wan_mac, odp_name, odp_dist) = row?;
                devices.insert(id.clone(), (pppoe, serial, model, last, wan_mac,
                    serde_json::json!({"odp_name": odp_name, "odp_distance_m": odp_dist})
                        .to_string()));
            }
        }
        let mut out = HashMap::new();
        for onu in onus {
            let key = (onu.olt_id, onu.idx.clone());
            let Some(pair) = resolution.by_onu.get(&key) else { continue };
            let Some((pppoe, serial, model, last, wan_mac, odp_json)) =
                devices.get(&pair.device_id) else { continue };
            let odp: serde_json::Value =
                serde_json::from_str(odp_json).unwrap_or_default();
            let mismatch = onu_name_mismatch(&onu.name, pppoe, serial, wan_mac, &onu.mac);
            let ambiguous = resolution.onu_ambiguous(key.0, &key.1);
            out.insert(key, serde_json::json!({
                "id": pair.device_id, "pppoe_username": pppoe,
                "serial_number": serial, "model_name": model,
                "last_inform": last, "online": is_recent_rfc3339(last, 600),
                "odp_name": odp["odp_name"], "odp_distance_m": odp["odp_distance_m"],
                "manual": pair.basis == "manual", "match_basis": pair.basis,
                "ambiguous": ambiguous,
                "ambiguous_label": ambiguous_label(ambiguous),
                "needs_check": ambiguous,
                "name_mismatch": mismatch,
                "name_warning": onu_name_warning(&onu.name, pppoe, mismatch),
            }));
        }
        Ok(out)
    }

    /// Cache ONU gabungan semua OLT, atau satu OLT bila olt_id diisi.
    /// Nama OLT asal ikut terbawa agar UI/detail/export bisa menyebutnya.
    pub fn list_olt_onus(&self, olt_id:Option<i64>)->Result<Vec<OltOnuRecord>>{
        let conn=self.conn();
        let mut stmt=conn.prepare(
            "SELECT o.olt_id,COALESCE(t.name,''),o.idx,o.name,o.mac,o.pon_port,o.status,o.rx_power,o.tx_power,o.distance_m,o.last_seen
             FROM olt_onus o LEFT JOIN olts t ON t.id=o.olt_id
             WHERE (?1 IS NULL OR o.olt_id=?1) ORDER BY t.name,o.pon_port,o.idx")?;
        let rows=stmt.query_map(params![olt_id],|r|Ok(OltOnuRecord{olt_id:r.get(0)?,olt_name:r.get(1)?,idx:r.get(2)?,name:r.get(3)?,mac:r.get(4)?,pon_port:r.get(5)?,status:r.get(6)?,rx_power:r.get(7)?,tx_power:r.get(8)?,distance_m:r.get(9)?,last_seen:r.get(10)?}))?;
        let mut out=Vec::new(); for r in rows{out.push(r?);} Ok(out)
    }
    pub fn olt_for_device(&self, mac:&str, serial:&str)->Result<Option<OltOnuRecord>>{
        let norm=|v:&str|v.chars().filter(|c|c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
        let (m,s)=(norm(mac),norm(serial));
        Ok(self.list_olt_onus(None)?.into_iter().find(|o|{let om=norm(&o.mac); (!m.is_empty()&&om==m)||(!s.is_empty()&&(om==s||norm(&o.name)==s))}))
    }
    /// Cocokkan modem -> ONU dengan aturan yang sama seperti
    /// olt_device_match (ONU -> modem): mapping manual menang, lalu
    /// MAC/serial, lalu nama ONU = PPPoE (termasuk bentuk dengan @domain
    /// dan pemisah -/_/. yang dinormalisasi). Tanpa ini detail modem
    /// bisa bilang "belum cocok" padahal SmartOLT/pencarian global
    /// menemukan ONU-nya (mis. nama ONU sama dengan akun PPPoE).
    pub fn olt_for_device_full(&self, dev:&DeviceRecord)->Result<Option<OltOnuRecord>>{
        let resolution = self.pair_resolution()?;
        let Some(pair) = resolution.by_device.get(&dev.id) else {
            return Ok(None);
        };
        Ok(self.list_olt_onus(None)?.into_iter()
            .find(|o| o.olt_id == pair.olt_id && o.idx == pair.idx))
    }
    /// Muat konteks rx_compare: ambang RX, patokan polling OLT, dan
    /// histori RX (terbaru dulu, maks 50 sampel per sumber, 2 hari
    /// terakhir; jendela bukti 24 jam ditegakkan logika murni) untuk
    /// perangkat dan OLT yang disebut saja.
    fn rx_compare_ctx(&self, device_ids: &[String], onu_keys: &[(i64, String)]) -> Result<RxCompareCtx> {
        let conn = self.conn();
        let thresholds = rx_thresholds_from_conn(&conn)?;
        let mut olts: HashMap<i64, (String, i64)> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT id,name,poll_secs FROM olts")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })?;
            for row in rows {
                let (id, name, poll_secs) = row?;
                olts.insert(id, (name, normalize_olt_poll_secs(poll_secs)));
            }
        }
        // Sampel terakhir per perangkat/ONU lewat indeks
        // (device_id, id DESC) / (olt_id, idx, id DESC), maks 50.
        // Bentuk lama window ROW_NUMBER + julianday(created_at)
        // memindai histori 2 hari seluruh fleet tiap daftar/detail.
        let cutoff = {
            let dt = OffsetDateTime::now_utc() - time::Duration::days(2);
            format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
                dt.year(), u8::from(dt.month()), dt.day(),
                dt.hour(), dt.minute(), dt.second())
        };
        let mut modem_history: HashMap<String, Vec<crate::rx_compare::HistorySample>> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT rx_power, created_at FROM rx_history \
                 WHERE device_id = ?1 AND created_at >= ?2 \
                 ORDER BY id DESC LIMIT 10")?;
            let mut seen: Vec<&String> = Vec::new();
            for id in device_ids {
                if id.is_empty() || seen.contains(&id) { continue; }
                seen.push(id);
                let rows = stmt.query_map(params![id, cutoff], |r| {
                    Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut samples = Vec::new();
                for row in rows {
                    let (rx, created_at) = row?;
                    samples.push(crate::rx_compare::HistorySample {
                        rx, at_unix: rfc3339_unix(&created_at),
                    });
                }
                if !samples.is_empty() {
                    modem_history.insert(id.clone(), samples);
                }
            }
        }
        let mut olt_history: HashMap<(i64, String), Vec<crate::rx_compare::HistorySample>> = HashMap::new();
        {
            // Hanya ONU yang disebut pemanggil (pasangan modem yang
            // ditampilkan / ONU lemah), per kunci terindeks maks 10
            // sampel. Bentuk lama membaca histori 2 hari SEMUA idx
            // pada OLT itu (229 ONU) tiap daftar/pencarian/detail.
            let mut stmt = conn.prepare(
                "SELECT rx_power, created_at FROM olt_history \
                 WHERE olt_id = ?1 AND idx = ?2 AND created_at >= ?3 \
                 ORDER BY id DESC LIMIT 10")?;
            let mut seen: Vec<&(i64, String)> = Vec::new();
            for key in onu_keys {
                if key.0 <= 0 || seen.contains(&key) { continue; }
                seen.push(key);
                let rows = stmt.query_map(params![key.0, key.1, cutoff], |r| {
                    Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut samples = Vec::new();
                for row in rows {
                    let (rx, created_at) = row?;
                    samples.push(crate::rx_compare::HistorySample {
                        rx, at_unix: rfc3339_unix(&created_at),
                    });
                }
                if !samples.is_empty() {
                    olt_history.insert(key.clone(), samples);
                }
            }
        }
        Ok(RxCompareCtx {
            thresholds,
            now_unix: OffsetDateTime::now_utc().unix_timestamp(),
            olts,
            modem_history,
            olt_history,
        })
    }

    /// Nilai satu pasangan (atau satu sisi tanpa pasangan) dengan
    /// konteks yang sudah dimuat. `modem` = (device_id, rx, last_inform).
    /// Jam data modem = rx_updated_at (sampel parameter RX
    /// terakhir benar-benar diterima), bukan last_inform.
    fn rx_compare_eval(
        &self,
        ctx: &RxCompareCtx,
        modem: Option<(&str, Option<f64>, &str)>,
        onu: Option<&OltOnuRecord>,
        matched: bool,
        match_basis: Option<String>,
        ambiguous: bool,
    ) -> crate::rx_compare::RxCompare {
        let modem_reading = modem.map(|(device_id, rx, last_inform)| crate::rx_compare::SourceReading {
            rx,
            at: rx.and_then(|_| {
                let at = last_inform.trim();
                (!at.is_empty()).then(|| at.to_string())
            }),
            at_unix: rx.and_then(|_| rfc3339_unix(last_inform)),
            history: ctx.modem_history.get(device_id).cloned().unwrap_or_default(),
        });
        let olt_reading = onu.map(|o| {
            let (olt_name, poll_secs) = ctx
                .olts
                .get(&o.olt_id)
                .map(|(name, poll)| (Some(name.clone()), *poll))
                .unwrap_or_else(|| {
                    let name = o.olt_name.trim();
                    ((!name.is_empty()).then(|| name.to_string()), 300)
                });
            crate::rx_compare::OltReading {
                reading: crate::rx_compare::SourceReading {
                    rx: o.rx_power,
                    at: o.rx_power.and_then(|_| {
                        let at = o.last_seen.trim();
                        (!at.is_empty()).then(|| at.to_string())
                    }),
                    at_unix: o.rx_power.and_then(|_| rfc3339_unix(&o.last_seen)),
                    history: ctx
                        .olt_history
                        .get(&(o.olt_id, o.idx.clone()))
                        .cloned()
                        .unwrap_or_default(),
                },
                olt_name,
                onu_name: {
                    let name = o.name.trim();
                    (!name.is_empty()).then(|| name.to_string())
                },
                pon_port: (o.pon_port > 0).then_some(o.pon_port),
                poll_secs,
            }
        });
        crate::rx_compare::evaluate(&crate::rx_compare::RxCompareInput {
            matched,
            match_basis,
            ambiguous,
            modem: modem_reading,
            olt: olt_reading,
            weak_threshold: ctx.thresholds.good,
            critical_threshold: ctx.thresholds.alarm,
            now_unix: ctx.now_unix,
        })
    }

    /// Perbandingan RX untuk satu modem dari resolver pasangan yang
    /// sama dengan semua permukaan lain.
    pub fn rx_compare_for_device(&self, dev: &DeviceRecord) -> Result<crate::rx_compare::RxCompare> {
        let resolution = self.pair_resolution()?;
        let pair = resolution.by_device.get(&dev.id);
        let onu = match pair {
            Some(pair) => self.list_olt_onus(None)?.into_iter()
                .find(|o| o.olt_id == pair.olt_id && o.idx == pair.idx),
            None => None,
        };
        let onu_keys: Vec<(i64, String)> = onu.as_ref()
            .filter(|o| o.rx_power.map(|rx| rx <= -24.0).unwrap_or(false)
                || dev.rx_power.map(|rx| rx <= -24.0).unwrap_or(false))
            .map(|o| vec![(o.olt_id, o.idx.clone())]).unwrap_or_default();
        let weak_ids: Vec<String> = if dev.rx_power
            .map(|rx| rx <= -24.0).unwrap_or(false)
            || onu.as_ref().and_then(|o| o.rx_power)
                .map(|rx| rx <= -24.0).unwrap_or(false)
        { vec![dev.id.clone()] } else { Vec::new() };
        let ctx = self.rx_compare_ctx(&weak_ids, &onu_keys)?;
        Ok(self.rx_compare_eval(
            &ctx,
            Some((dev.id.as_str(), dev.rx_power, dev.rx_updated_at.as_str())),
            onu.as_ref(),
            onu.is_some(),
            pair.map(|p| p.basis.to_string()),
            resolution.device_ambiguous(&dev.id),
        ))
    }

    /// Perbandingan RX untuk satu ONU dari resolver yang sama.
    pub fn rx_compare_for_onu(&self, onu: &OltOnuRecord) -> Result<crate::rx_compare::RxCompare> {
        let resolution = self.pair_resolution()?;
        let pair = resolution.by_onu.get(&(onu.olt_id, onu.idx.clone()));
        let dev = match pair {
            Some(pair) => self.get_device(&pair.device_id)?,
            None => None,
        };
        let weak = onu.rx_power.map(|rx| rx <= -24.0).unwrap_or(false)
            || dev.as_ref().and_then(|d| d.rx_power)
                .map(|rx| rx <= -24.0).unwrap_or(false);
        let device_ids: Vec<String> = if weak {
            dev.as_ref().map(|d| vec![d.id.clone()]).unwrap_or_default()
        } else { Vec::new() };
        let onu_keys: Vec<(i64, String)> = if weak {
            vec![(onu.olt_id, onu.idx.clone())]
        } else { Vec::new() };
        let ctx = self.rx_compare_ctx(&device_ids, &onu_keys)?;
        Ok(self.rx_compare_eval(
            &ctx,
            dev.as_ref().map(|d| (d.id.as_str(), d.rx_power, d.rx_updated_at.as_str())),
            Some(onu),
            dev.is_some(),
            if dev.is_some() { pair.map(|p| p.basis.to_string()) } else { None },
            resolution.onu_ambiguous(onu.olt_id, &onu.idx),
        ))
    }

    /// Bulk daftar perangkat: resolver dimuat SEKALI (sebelumnya tiap
    /// modem memindai ulang semua ONU + semua modem, lambat dan bisa
    /// beda arah), histori/ambang dimuat sekali bersama.
    pub fn rx_compare_bulk_devices(
        &self,
        devs: &[DeviceRecord],
    ) -> Result<HashMap<String, crate::rx_compare::RxCompare>> {
        let resolution = self.pair_resolution()?;
        let onus = self.list_olt_onus(None)?;
        let onu_by_key: HashMap<(i64, String), &OltOnuRecord> = onus.iter()
            .map(|o| ((o.olt_id, o.idx.clone()), o)).collect();
        // Histori hanya untuk sumber lemah yang butuh konfirmasi
        // dua bacaan berturut-turut; modem/ONU sehat tidak dibaca.
        let mut device_ids: Vec<String> = Vec::new();
        let mut onu_keys: Vec<(i64, String)> = Vec::new();
        for dev in devs {
            let onu = resolution.by_device.get(&dev.id)
                .and_then(|p| onu_by_key.get(&(p.olt_id, p.idx.clone())).copied());
            let weak = dev.rx_power.map(|rx| rx <= -24.0).unwrap_or(false)
                || onu.and_then(|o| o.rx_power)
                    .map(|rx| rx <= -24.0).unwrap_or(false);
            if weak {
                device_ids.push(dev.id.clone());
                if let Some(o) = onu { onu_keys.push((o.olt_id, o.idx.clone())); }
            }
        }
        let ctx = self.rx_compare_ctx(&device_ids, &onu_keys)?;
        let mut out = HashMap::with_capacity(devs.len());
        for dev in devs {
            let pair = resolution.by_device.get(&dev.id);
            let onu = pair.and_then(|p| onu_by_key.get(&(p.olt_id, p.idx.clone())).copied());
            out.insert(
                dev.id.clone(),
                self.rx_compare_eval(
                    &ctx,
                    Some((dev.id.as_str(), dev.rx_power, dev.rx_updated_at.as_str())),
                    onu,
                    onu.is_some(),
                    pair.map(|p| p.basis.to_string()),
                    resolution.device_ambiguous(&dev.id),
                ),
            );
        }
        Ok(out)
    }

    /// Bulk daftar ONU: resolver sekali, hasil per kunci "olt_id:idx".
    pub fn rx_compare_bulk_onus(
        &self,
        onus: &[OltOnuRecord],
    ) -> Result<HashMap<String, crate::rx_compare::RxCompare>> {
        let resolution = self.pair_resolution()?;
        let mut modems: HashMap<String, (Option<f64>, String)> = HashMap::new();
        {
            let conn = self.conn();
            let mut stmt = conn.prepare("SELECT id, rx_power, rx_updated_at FROM devices")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?, r.get::<_, String>(2)?))
            })?;
            for row in rows {
                let (id, rx, last_inform) = row?;
                modems.insert(id, (rx, last_inform));
            }
        }
        let mut device_ids: Vec<String> = Vec::new();
        let mut onu_keys: Vec<(i64, String)> = Vec::new();
        for onu in onus {
            let pair = resolution.by_onu.get(&(onu.olt_id, onu.idx.clone()));
            let modem_rx = pair.and_then(|p| modems.get(&p.device_id))
                .and_then(|(rx, _)| *rx);
            let weak = onu.rx_power.map(|rx| rx <= -24.0).unwrap_or(false)
                || modem_rx.map(|rx| rx <= -24.0).unwrap_or(false);
            if weak {
                onu_keys.push((onu.olt_id, onu.idx.clone()));
                if let Some(p) = pair { device_ids.push(p.device_id.clone()); }
            }
        }
        let ctx = self.rx_compare_ctx(&device_ids, &onu_keys)?;
        let mut out = HashMap::with_capacity(onus.len());
        for onu in onus {
            let pair = resolution.by_onu.get(&(onu.olt_id, onu.idx.clone()));
            let modem = pair.and_then(|p| {
                modems.get(&p.device_id)
                    .map(|(rx, last_inform)| (p.device_id.as_str(), *rx, last_inform.as_str()))
            });
            out.insert(
                format!("{}:{}", onu.olt_id, onu.idx),
                self.rx_compare_eval(
                    &ctx, modem, Some(onu), modem.is_some(),
                    if modem.is_some() { pair.map(|p| p.basis.to_string()) } else { None },
                    resolution.onu_ambiguous(onu.olt_id, &onu.idx),
                ),
            );
        }
        Ok(out)
    }

    pub fn device_odp(&self, device_id:&str)->Result<DeviceOdp>{
        let conn=self.conn();
        match conn.query_row("SELECT odp_name,odp_distance_m FROM device_odp WHERE device_id=?1",params![device_id],|r|Ok(DeviceOdp{odp_name:r.get(0)?,odp_distance_m:r.get(1)?})) {
            Ok(v) => Ok(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(DeviceOdp::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save_device_odp(&self, device_id:&str, name:&str, distance:Option<i64>)->Result<()>{
        let conn=self.conn(); conn.execute("INSERT INTO device_odp(device_id,odp_name,odp_distance_m,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(device_id) DO UPDATE SET odp_name=excluded.odp_name,odp_distance_m=excluded.odp_distance_m,updated_at=excluded.updated_at",
        params![device_id,name.chars().take(120).collect::<String>(),distance,now_rfc3339()])?; Ok(())
    }
    pub fn scheduled_report_csv(&self, retention_days:i64)->Result<Option<String>>{
        let db_path=std::path::Path::new(&self.inner.path);
        let dir=db_path.parent().map(|p|p.join("reports")).unwrap_or_else(||std::path::PathBuf::from("reports"));
        std::fs::create_dir_all(&dir)?;
        let now=std::time::SystemTime::now();
        if let Ok(entries)=std::fs::read_dir(&dir){for e in entries.flatten(){
            if e.file_name().to_string_lossy().starts_with("gobesnet-acs-laporan-"){
                if e.metadata().and_then(|m|m.modified()).map(|t|now.duration_since(t).map(|d|d.as_secs()<86400).unwrap_or(false)).unwrap_or(false){return Ok(None);}
            }}}
        let h=self.system_health()?;
        let esc=|v:&str|format!("\"{}\"",v.replace('"',"\"\""));
        let rows=[("tanggal_utc",now_rfc3339()),("total_perangkat",h.total_devices.to_string()),("online",h.online_devices.to_string()),
        ("offline",h.offline_devices.to_string()),("rx_kritis",h.critical_devices.to_string()),("task_pending",h.pending_tasks.to_string()),
        ("task_berjalan",h.running_tasks.to_string()),("task_gagal",h.failed_tasks.to_string()),("fault",h.total_faults.to_string()),("inform_terakhir",h.last_inform)];
        let mut csv=String::from("metrik,nilai\r\n");
        for (k,v) in rows{csv.push_str(&format!("{},{}\r\n",esc(k),esc(&v)));}
        let stamp=now_rfc3339().replace(':',"").replace('-',"");
        let dest=dir.join(format!("gobesnet-acs-laporan-{stamp}.csv"));
        std::fs::write(&dest,csv)?;
        let cutoff=now-std::time::Duration::from_secs((retention_days.clamp(1,365) as u64)*86400);
        if let Ok(entries)=std::fs::read_dir(&dir){for e in entries.flatten(){
            if e.file_name().to_string_lossy().starts_with("gobesnet-acs-laporan-"){
                if e.metadata().and_then(|m|m.modified()).map(|t|t<cutoff).unwrap_or(false){let _=std::fs::remove_file(e.path());}
            }}}
        Ok(Some(dest.to_string_lossy().to_string()))
    }


    pub fn briefing_technicians(&self) -> Result<Vec<BriefingTechnician>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, role, phone, enabled FROM briefing_technicians ORDER BY name ASC, id ASC")?;
        let rows = stmt.query_map([], |r| Ok(BriefingTechnician {
            id: r.get(0)?, name: r.get(1)?, role: r.get(2)?, phone: r.get(3)?,
            enabled: r.get::<_, i64>(4)? != 0,
        }))?;
        let mut out = Vec::new();
        for row in rows { out.push(row?); }
        Ok(out)
    }

    /// Tambah teknisi; None bila nomor sudah terdaftar (anti dobel).
    pub fn add_briefing_technician(&self, name: &str, role: &str, phone: &str, enabled: bool) -> Result<Option<BriefingTechnician>> {
        let conn = self.conn();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO briefing_technicians(name, role, phone, enabled, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![name, role, phone, enabled as i64, now_rfc3339()],
        )?;
        if changed == 0 { return Ok(None); }
        Ok(Some(BriefingTechnician {
            id: conn.last_insert_rowid(), name: name.to_string(), role: role.to_string(),
            phone: phone.to_string(), enabled,
        }))
    }

    pub fn delete_briefing_technician(&self, id: i64) -> Result<bool> {
        let conn = self.conn();
        Ok(conn.execute("DELETE FROM briefing_technicians WHERE id = ?1", params![id])? > 0)
    }

    /// Klaim satu kiriman sebelum benar-benar dikirim. Untuk kind harian
    /// indeks unik (date, slot, phone) membuat klaim kedua selalu None,
    /// termasuk sesudah restart. Mengembalikan id baris log.
    pub fn claim_briefing_log(&self, date: &str, slot: &str, phone: &str, name: &str, kind: &str) -> Result<Option<i64>> {
        let conn = self.conn();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO briefing_log(date, slot, phone, name, kind, status, detail, sent_at)
             VALUES(?1, ?2, ?3, ?4, ?5, 'mengirim', '', ?6)",
            params![date, slot, phone, name, kind, now_rfc3339()],
        )?;
        if changed == 0 { return Ok(None); }
        Ok(Some(conn.last_insert_rowid()))
    }

    pub fn finish_briefing_log(&self, id: i64, status: &str, detail: &str) -> Result<()> {
        let conn = self.conn();
        let detail: String = detail.chars().take(300).collect();
        conn.execute(
            "UPDATE briefing_log SET status = ?2, detail = ?3, sent_at = ?4 WHERE id = ?1",
            params![id, status, detail, now_rfc3339()],
        )?;
        // Riwayat dibatasi agar tabel tidak tumbuh tanpa batas.
        conn.execute(
            "DELETE FROM briefing_log WHERE id NOT IN (SELECT id FROM briefing_log ORDER BY id DESC LIMIT 1000)",
            [],
        )?;
        Ok(())
    }

    pub fn briefing_history(&self, limit: i64) -> Result<Vec<BriefingLogRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, sent_at, phone, name, status, detail, kind FROM briefing_log ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit.clamp(1, 200)], |r| Ok(BriefingLogRecord {
            id: r.get(0)?, sent_at: r.get(1)?, phone: r.get(2)?, name: r.get(3)?,
            status: r.get(4)?, detail: r.get(5)?, kind: r.get(6)?,
        }))?;
        let mut out = Vec::new();
        for row in rows { out.push(row?); }
        Ok(out)
    }

    /// Data nyata isi briefing: modem ACS (online memakai jendela yang sama
    /// dengan Dashboard), RX lemah/kritis menurut ambang pengaturan, cache
    /// ONU SmartOLT bila ada, fault, dan antrean perintah.
    pub fn briefing_snapshot(&self) -> Result<BriefingSnapshot> {
        let conn = self.conn();
        let thresholds = rx_thresholds_from_conn(&conn)?;
        // Definisi online yang sama dengan stats/insights/daftar:
        // belum melapor sejak restart tidak dihitung offline.
        let (states, online_devices, belum_melapor_devices, _offline) =
            online_states_conn(
                &conn,
                OffsetDateTime::now_utc().unix_timestamp(),
                self.started_unix,
            );
        let total_devices = states.len() as i64;
        let mut offline_names = Vec::new();
        let mut belum_melapor_names = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, CASE WHEN trim(pppoe_username) != '' THEN pppoe_username \
                         WHEN trim(serial_number) != '' THEN serial_number ELSE id END \
                 FROM devices ORDER BY last_inform ASC, id ASC")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, label) = row?;
                match states.get(&id).map(|i| i.state.as_str()) {
                    Some(ONLINE_STATE_OFFLINE) if offline_names.len() < 10 => {
                        offline_names.push(label)
                    }
                    Some(ONLINE_STATE_BELUM)
                        if belum_melapor_names.len() < 10 =>
                    {
                        belum_melapor_names.push(label)
                    }
                    _ => {}
                }
            }
        }
        let (rx_weak_count, rx_critical_count): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(CASE WHEN rx_power <= ?1 AND rx_power > ?2 THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN rx_power <= ?2 THEN 1 ELSE 0 END), 0) FROM devices",
            params![thresholds.good, thresholds.alarm],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut rx_list = Vec::new();
        {
            let label_sql = "CASE WHEN trim(pppoe_username) != '' THEN pppoe_username \
                             WHEN trim(serial_number) != '' THEN serial_number ELSE id END";
            let sql = format!(
                "SELECT {label_sql}, rx_power FROM devices \
                 WHERE rx_power IS NOT NULL AND rx_power <= ?1 \
                 ORDER BY rx_power ASC, id ASC LIMIT 10");
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![thresholds.good], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })?;
            for row in rows { rx_list.push(row?); }
        }
        // Cache SmartOLT: hanya ditampilkan bila pernah ada hasil polling.
        // RX lemah memakai ambang milik OLT asal ONU.
        let onu_row: (i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*), \
                    COALESCE(SUM(CASE WHEN o.status = 'online' THEN 1 ELSE 0 END), 0), \
                    COALESCE(SUM(CASE WHEN o.rx_power IS NOT NULL AND o.rx_power <= t.rx_weak_threshold THEN 1 ELSE 0 END), 0) \
             FROM olt_onus o LEFT JOIN olts t ON t.id = o.olt_id",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let onu = if onu_row.0 > 0 {
            Some(BriefingOnuSummary {
                total: onu_row.0, online: onu_row.1,
                offline: (onu_row.0 - onu_row.1).max(0), rx_weak: onu_row.2,
            })
        } else { None };
        let total_faults: i64 = conn.query_row("SELECT COUNT(*) FROM faults", [], |r| r.get(0))?;
        let queue = task_queue_counts_conn(&conn)?;
        Ok(BriefingSnapshot {
            total_devices, online_devices, belum_melapor_devices,
            belum_melapor_names, offline_names,
            rx_weak_count, rx_critical_count, rx_list, onu,
            total_faults, pending_tasks: queue.pending_tasks,
            running_tasks: queue.running_tasks, failed_tasks: queue.failed_tasks,
        })
    }

    /// Data laporan berkala rinci. MikroTik memakai `mikrotik_summary`
    /// yang sama dengan panel (totals null bila ada router aktif
    /// basi/offline, bukan jumlah sebagian); kegagalan membacanya
    /// menjadi None agar laporan tetap terbit dengan label jujur.
    pub fn briefing_report_data(&self) -> Result<BriefingReportData> {
        let base = self.briefing_snapshot()?;
        let (faults_last_hour, modem_last_inform_age_secs) = {
            let conn = self.conn();
            let faults: i64 = conn.query_row(
                "SELECT COUNT(*) FROM faults \
                 WHERE julianday(created_at) >= julianday('now','-1 hour') \
                   AND julianday(created_at) <= julianday('now','+1 minute')",
                [], |r| r.get(0))?;
            let last_inform: Option<String> = conn.query_row(
                "SELECT MAX(last_inform) FROM devices WHERE trim(last_inform) != ''",
                [], |r| r.get(0))?;
            (faults, last_inform.as_deref().and_then(rfc3339_age_secs))
        };
        let olt_records = self.list_olts().unwrap_or_default();
        // Agregat ONU per OLT+PON dari cache nyata; RX lemah memakai
        // ambang OLT asal, sama seperti briefing_snapshot/Pusat.
        type PonRow = (i64, i64, i64, i64, i64);
        let pon_rows: Vec<PonRow> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT o.olt_id, o.pon_port, COUNT(*), \
                        COALESCE(SUM(CASE WHEN o.status = 'online' THEN 1 ELSE 0 END), 0), \
                        COALESCE(SUM(CASE WHEN o.rx_power IS NOT NULL \
                            AND o.rx_power <= COALESCE(t.rx_weak_threshold, -24.0) \
                            THEN 1 ELSE 0 END), 0) \
                 FROM olt_onus o LEFT JOIN olts t ON t.id = o.olt_id \
                 GROUP BY o.olt_id, o.pon_port ORDER BY o.olt_id, o.pon_port")?;
            let rows = stmt.query_map([], |r| Ok((
                r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
            let mut out = Vec::new();
            for row in rows { out.push(row?); }
            out
        };
        let mut olts = Vec::new();
        for olt in &olt_records {
            let age_secs = rfc3339_age_secs(&olt.last_success_at);
            let stale = olt_cache_stale(age_secs, olt.poll_secs);
            let mut pons: Vec<BriefingPonSummary> = pon_rows.iter()
                .filter(|(olt_id, port, ..)| *olt_id == olt.id && *port > 0)
                .map(|(_, port, total, online, rx_weak)| BriefingPonSummary {
                    port: *port, total: *total, online: *online,
                    offline: (*total - *online).max(0), rx_weak: *rx_weak,
                    stale, age_secs,
                })
                .collect();
            // OLT 4 PON yang pernah berhasil dipolling: port kosong
            // tetap tampil 0, sama seperti kapasitas PON di Pusat.
            if olt.profile.contains("E04ID") && !olt.last_success_at.is_empty() {
                for port in 1..=4 {
                    if !pons.iter().any(|p| p.port == port) {
                        pons.push(BriefingPonSummary {
                            port, total: 0, online: 0, offline: 0,
                            rx_weak: 0, stale, age_secs,
                        });
                    }
                }
                pons.sort_by_key(|p| p.port);
            }
            let (total, online, rx_weak) = pon_rows.iter()
                .filter(|(olt_id, ..)| *olt_id == olt.id)
                .fold((0i64, 0i64, 0i64), |(t, o, w), row| {
                    (t + row.2, o + row.3, w + row.4)
                });
            olts.push(BriefingOltSummary {
                name: if olt.name.trim().is_empty() { "OLT".into() } else { olt.name.clone() },
                polling_enabled: olt.polling_enabled,
                has_cache: total > 0 || !olt.last_success_at.is_empty(),
                stale, age_secs,
                has_error: !olt.last_error.trim().is_empty(),
                total, online, offline: (total - online).max(0), rx_weak,
                pons,
            });
        }
        let mikrotik = match self.mikrotik_summary(false) {
            Ok(v) => Some(v),
            Err(e) => {
                tracing::warn!("Laporan berkala: ringkasan MikroTik gagal dibaca: {e}");
                None
            }
        };
        Ok(BriefingReportData {
            base, faults_last_hour, modem_last_inform_age_secs, olts, mikrotik,
        })
    }

    /// Snapshot jam ini sudah tertangkap? Cek murah tiap menit oleh
    /// penjadwal agar data rinci hanya dibangun sekali per jam.
    pub fn briefing_hourly_snapshot_exists(&self, date: &str, slot: &str) -> bool {
        let conn = self.conn();
        if conn.execute_batch(BRIEFING_HOURLY_TABLE_SQL).is_err() { return false; }
        conn.query_row(
            "SELECT COUNT(*) FROM briefing_hourly_snapshots WHERE date=?1 AND slot=?2",
            params![date, slot], |r| r.get::<_, i64>(0),
        ).map(|n| n > 0).unwrap_or(false)
    }

    /// Tangkap snapshot metrik jam ini. Tangkapan pertama menang
    /// (INSERT OR IGNORE pada PK tanggal+slot): restart atau cek
    /// ganda dalam jam yang sama tidak menimpa dan tidak dobel.
    /// Retensi 35 hari dibersihkan di sini. True = baru tertangkap.
    pub fn claim_briefing_hourly_snapshot(
        &self, date: &str, slot: &str, captured_unix: i64,
        metrics: &serde_json::Value,
    ) -> Result<bool> {
        let conn = self.conn();
        conn.execute_batch(BRIEFING_HOURLY_TABLE_SQL)?;
        let changed = conn.execute(
            "INSERT OR IGNORE INTO briefing_hourly_snapshots\
             (date, slot, captured_at, captured_unix, metrics_json) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![date, slot, now_rfc3339(), captured_unix,
                    serde_json::to_string(metrics).unwrap_or_else(|_| "{}".into())],
        )?;
        conn.execute(
            "DELETE FROM briefing_hourly_snapshots WHERE captured_unix < ?1",
            params![captured_unix - 35 * 86_400],
        )?;
        Ok(changed > 0)
    }

    fn map_hourly_snapshot(
        row: rusqlite::Result<(String, String, String, i64, String)>,
    ) -> Option<BriefingHourlySnapshot> {
        let (date, slot, captured_at, captured_unix, raw) = row.ok()?;
        Some(BriefingHourlySnapshot {
            date, slot, captured_at, captured_unix,
            metrics: serde_json::from_str(&raw)
                .unwrap_or_else(|_| serde_json::json!({})),
        })
    }

    /// Snapshot pembanding terakhir yang tertangkap sebelum batas
    /// waktu ini (dipakai agar snapshot jam berjalan yang baru saja
    /// tertangkap tidak dibandingkan dengan dirinya sendiri).
    pub fn briefing_hourly_snapshot_before(
        &self, before_unix: i64,
    ) -> Option<BriefingHourlySnapshot> {
        let conn = self.conn();
        conn.execute_batch(BRIEFING_HOURLY_TABLE_SQL).ok()?;
        Self::map_hourly_snapshot(conn.query_row(
            "SELECT date, slot, captured_at, captured_unix, metrics_json \
             FROM briefing_hourly_snapshots WHERE captured_unix < ?1 \
             ORDER BY captured_unix DESC LIMIT 1",
            params![before_unix],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ))
    }

    /// Snapshot per jam paling baru (untuk status di panel).
    pub fn latest_briefing_hourly_snapshot(&self) -> Option<BriefingHourlySnapshot> {
        let conn = self.conn();
        conn.execute_batch(BRIEFING_HOURLY_TABLE_SQL).ok()?;
        Self::map_hourly_snapshot(conn.query_row(
            "SELECT date, slot, captured_at, captured_unix, metrics_json \
             FROM briefing_hourly_snapshots \
             ORDER BY captured_unix DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ))
    }

    /// Jumlah data inti untuk verifikasi sesudah Update: modem,
    /// ONU, OLT, pengaturan, pengguna panel, mapping manual.
    /// Kunci catatan verifikasi sendiri tidak ikut dihitung agar
    /// sebelum/sesudah sebanding.
    pub fn data_counts(&self) -> Result<serde_json::Value> {
        let conn = self.conn();
        Ok(data_counts_conn(&conn))
    }

    pub fn stats(&self) -> Result<DashboardStats> {
        let conn = self.conn();
        Self::stats_conn(&conn, self.started_unix)
    }

    /// Statistik Dasbor dari koneksi yang sudah dipegang pemanggil
    /// (snapshot insights memakai koneksi yang sama, jadi angka
    /// Dasbor/Pusat/TV berasal dari satu bacaan yang sama).
    pub fn stats_conn(conn: &Connection, process_started_unix: i64)
        -> Result<DashboardStats>
    {
        let thresholds = rx_thresholds_from_conn(conn)?;
        // Satu definisi online backend (inform + bukti PPPoE/ONU +
        // masa tenggang restart); online+belum+offline = total.
        let (states, online_devices, belum_melapor_devices, offline_devices) =
            online_states_conn(
                conn,
                OffsetDateTime::now_utc().unix_timestamp(),
                process_started_unix,
            );
        let total_devices = states.len() as i64;
        let high_rx_devices: i64 = conn.query_row(
            "SELECT COUNT(*) FROM devices \
             WHERE rx_power IS NOT NULL AND rx_power <= ?1",
            params![thresholds.alarm], |r| r.get(0))?;

        let (rx_unknown, rx_excellent, rx_good, rx_warning, rx_critical): (i64, i64, i64, i64, i64) =
            conn.query_row(
                "SELECT
                    COALESCE(SUM(CASE WHEN rx_power IS NULL THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rx_power > ?1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rx_power <= ?1 AND rx_power > ?2 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rx_power <= ?2 AND rx_power > ?3 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rx_power <= ?3 THEN 1 ELSE 0 END), 0)
                 FROM devices",
                params![thresholds.optimal, thresholds.good, thresholds.alarm],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;

        let vendors = vendor_distribution(conn)?;

        // Daftar perhatian memakai definisi yang sama dengan Pusat/TV:
        // sinyal lemah = RX <= ambang baik (termasuk yang kritis).
        let mut critical_devices = Vec::new();
        {
            let sql = format!(
                "SELECT {DEVICE_COLUMNS} FROM devices \
                 WHERE rx_power IS NOT NULL AND rx_power <= ?1 ORDER BY rx_power ASC, id ASC LIMIT 8"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![thresholds.good], map_device_row)?;
            for row in rows {
                critical_devices.push(row?);
            }
        }

        let total_faults: i64 = conn.query_row("SELECT COUNT(*) FROM faults", [], |r| r.get(0))?;
        let queue = task_queue_counts_conn(&conn)?;

        // Baris perhatian membawa keadaan online yang sama.
        for d in critical_devices.iter_mut() {
            if let Some(info) = states.get(&d.id) {
                d.online = info.is_online();
                d.online_state = info.state.clone();
                d.online_label = info.label.clone();
                d.online_reason = info.reason.clone();
                d.online_evidence = info.evidence.clone();
            }
        }
        Ok(DashboardStats {
            total_devices,
            online_devices,
            offline_devices,
            belum_melapor_devices,
            process_started_at: OffsetDateTime::from_unix_timestamp(process_started_unix)
                .map(|dt| dt.format(&Rfc3339).unwrap_or_default())
                .unwrap_or_default(),
            high_rx_devices,
            total_faults,
            pending_tasks: queue.pending_tasks,
            running_tasks: queue.running_tasks,
            failed_tasks: queue.failed_tasks,
            rx_excellent,
            rx_good,
            rx_warning,
            rx_critical,
            rx_unknown,
            rx_thresholds: thresholds,
            vendors,
            critical_devices,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn match_dev(id: &str, mac: &str, serial: &str, pppoe: &str) -> MatchDevice {
        MatchDevice { id: id.into(), wan_mac: mac.into(), serial: serial.into(), pppoe: pppoe.into() }
    }
    fn match_onu(idx: &str, name: &str, mac: &str) -> MatchOnu {
        MatchOnu { olt_id: 1, idx: idx.into(), name: name.into(), mac: mac.into(), pon_port: 1 }
    }

    #[test]
    fn resolver_simetris_onu_dobel_ambigu_di_kedua_sisi() {
        // Kasus TMP5/PNG audit 0.3.20: dua ONU cocok ke modem yang
        // sama. Dulu sisi modem bilang belum cocok, sisi ONU
        // memasangkan; sekarang keduanya ambigu, tidak ditebak.
        let devices = vec![match_dev("d1", "AA:BB:CC:DD:EE:01", "SN1", "TMP5-PAYUNG")];
        let onus = vec![
            match_onu("1", "TMP5-PAYUNG", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "TMP5-PAYUNG", "AA:BB:CC:DD:EE:01"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.by_device.is_empty());
        assert!(r.by_onu.is_empty());
        assert!(r.ambiguous_devices.contains("d1"));
        assert_eq!(r.ambiguous_onus.len(), 2);
    }

    #[test]
    fn resolver_nama_domain_dan_manual_menang() {
        let devices = vec![
            match_dev("d1", "", "SN1", "PNG-PAKADE@gobes"),
            match_dev("d2", "AA:BB:CC:DD:EE:02", "SN2", "LAIN"),
        ];
        let onus = vec![
            match_onu("1", "PNG-PAKADE", "11:22:33:44:55:66"),
            match_onu("2", "NAMA-BEDA", "AA:BB:CC:DD:EE:02"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device["d1"].basis, "pppoe");
        assert_eq!(r.by_device["d2"].basis, "mac");
        assert_eq!(r.by_onu.len(), 2);
        // Manual ke modem hilang: tidak dialihkan ke tebakan otomatis.
        let mut manual = HashMap::new();
        manual.insert((1i64, "2".to_string()), "hilang".to_string());
        let r2 = resolve_onu_device_pairs(&devices, &onus, &manual);
        assert!(!r2.by_onu.contains_key(&(1, "2".to_string())));
        assert!(!r2.by_device.contains_key("d2"));
    }

    #[test]
    fn resolver_nama_inti_contoh_imam_unik_saja() {
        assert_eq!(core_name_key("MDM6-UKUN-AP"), core_name_key("@MDM1-UKUN-AP"));
        assert_eq!(core_name_key("CMG3-IKAH"), core_name_key("CMG2-IKAH"));
        assert_eq!(core_name_key("TMP5-ROFIQ"), "ROFIQ");
        assert_eq!(core_name_key("PNG-PAKADE"), "PAKADE");
        let devices = vec![
            match_dev("ukun", "", "SN-UKUN", "@MDM1-UKUN-AP"),
            match_dev("ikah", "", "SN-IKAH", "CMG2-IKAH@gobes"),
            match_dev("rofiq", "", "SN-ROFIQ", "TMP1_ROFIQ"),
            match_dev("susanti", "", "SN-SUS", "NUS-IIS-SUSANTI"),
        ];
        let onus = vec![
            match_onu("1", "MDM6-UKUN-AP", "11:11:11:11:11:01"),
            match_onu("2", "CMG3-IKAH", "11:11:11:11:11:02"),
            match_onu("3", "TMP5-ROFIQ", "11:11:11:11:11:03"),
            match_onu("4", "SUSANTI", "11:11:11:11:11:04"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device["ukun"].basis, "core_name");
        assert_eq!(r.by_device["ikah"].basis, "core_name");
        assert_eq!(r.by_device["rofiq"].basis, "core_name");
        // SUSANTI saja tidak cukup bukti untuk NUS-IIS-SUSANTI.
        assert!(!r.by_device.contains_key("susanti"));
        assert!(r.candidates_by_onu.get(&(1, "4".into())).map(|v| v.is_empty()).unwrap_or(true));
    }

    #[test]
    fn resolver_nama_terpotong_susan_susanti_unik_saja() {
        assert!(core_truncated_match("NUS-IIS-SUSAN-5G", "@NUS-IIS-SUSANTI-5G"));
        // Fixture persis IIS live: modem -26,02 tanpa sufiks band
        // (juga bentuk /-5G sesudah @) vs OLT -27,44 NUS-IIS-SUSAN-5G.
        assert!(core_truncated_match("NUS-IIS-SUSAN-5G", "@NUS-IIS-SUSANTI"));
        assert!(core_truncated_match("NUS-IIS-SUSAN-5G", "@NUS-IIS-SUSANTI/-5G"));
        assert!(core_truncated_match("NUS-IIS-SUSAN-5G", "NUS-IIS-SUSANTI@gobes"));
        // Sufiks ekstra bukan band tidak boleh dilonggarkan.
        assert!(!core_truncated_match("NUS-IIS-SUSAN-BARU", "@NUS-IIS-SUSANTI"));
        assert!(!core_truncated_match("SUSAN", "NUS-IIS-SUSANTI-5G"));
        // Unik: terpasang; ambigu dua calon: tidak ditebak.
        let devices = vec![match_dev("iis", "", "SN-IIS", "@NUS-IIS-SUSANTI")];
        let onus_iis = vec![match_onu("9", "NUS-IIS-SUSAN-5G", "11:11:11:11:11:10")];
        let r = resolve_onu_device_pairs(&devices, &onus_iis, &HashMap::new());
        assert_eq!(r.by_device["iis"].basis, "core_prefix");
        assert_eq!(r.by_onu.len(), 1);
        let devices = vec![
            match_dev("iis-a", "", "SN-A", "@NUS-IIS-SUSANTI"),
            match_dev("iis-b", "", "SN-B", "@NUS-IIS-SUSANTINA"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus_iis, &HashMap::new());
        assert!(r.by_onu.is_empty() && r.by_device.is_empty());
        assert!(r.onu_ambiguous(1, "9"));
        let devices = vec![match_dev("susanti", "", "SN-SUS", "@NUS-IIS-SUSANTI-5G")];
        let onus = vec![match_onu("1", "NUS-IIS-SUSAN-5G", "11:11:11:11:11:09")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device["susanti"].basis, "core_prefix");
        // Ambigu: dua modem nama sama terpotong -> manual.
        let devices = vec![
            match_dev("a", "", "SN-A", "@NUS-IIS-SUSANTI-5G"),
            match_dev("b", "", "SN-B", "@NUS-IIS-SUSANTINA-5G"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.by_onu.is_empty());
        assert!(r.onu_ambiguous(1, "1"));
        // Pencarian nama lengkap ketemu nama terpotong.
        assert!(search_fields_match(
            &["nusiissusan5g".to_string()],
            &search_tokens("IIS SUSANTI")));
    }

    #[test]
    fn resolver_serial_mac_pppoe_menang_dan_ambigu_tidak_ditebak() {
        // Serial menang walau nama inti menunjuk modem lain.
        let devices = vec![
            match_dev("serial", "AA:BB:CC:DD:EE:01", "HWTC12345678", "MDM1-LAIN"),
            match_dev("nama", "AA:BB:CC:DD:EE:02", "SN-LAIN", "MDM2-UKUN-AP"),
        ];
        let onus = vec![match_onu("1", "MDM6-UKUN-AP", "HWTC12345678")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_onu[&(1, "1".into())].device_id, "serial");
        assert_eq!(r.by_onu[&(1, "1".into())].basis, "serial");

        // MAC PON beda satu angka terakhir + nama mendukung.
        let devices = vec![match_dev("d1", "AA:BB:CC:DD:EE:10", "SN1", "MDM1-UKUN-AP")];
        let onus = vec![match_onu("1", "MDM6-UKUN-AP", "AA:BB:CC:DD:EE:11")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device["d1"].basis, "mac_adjacent");
        // MAC±1 sendirian, nama beda total: tidak ditebak.
        let devices = vec![match_dev("d1", "AA:BB:CC:DD:EE:10", "SN1", "GNP-APEH")];
        let onus = vec![match_onu("1", "TMP6-IIS-ASIAH", "AA:BB:CC:DD:EE:11")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.by_device.is_empty());

        // Nama inti ambigu: dua modem, tidak dipasangkan.
        let devices = vec![
            match_dev("d1", "", "SN1", "MDM1-UKUN-AP"),
            match_dev("d2", "", "SN2", "MDM2-UKUN-AP"),
        ];
        let onus = vec![match_onu("1", "MDM6-UKUN-AP", "11:22:33:44:55:66")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.by_onu.is_empty());
        assert!(r.onu_ambiguous(1, "1"));
        assert_eq!(r.candidates_by_onu[&(1, "1".into())].len(), 2);
        assert!(r.candidates_by_onu[&(1, "1".into())].iter()
            .all(|c| c.status == "ambiguous"));
    }

    #[test]
    fn resolver_pin_manual_identitas_bukan_slot_dan_batal() {
        let devices = vec![match_dev("d1", "", "SN1", "LAIN")];
        // ONU pindah slot idx 9, identitas MAC sama dengan pin manual.
        let onus = vec![match_onu("9", "ONU-PINDAH", "AA:BB:CC:DD:EE:99")];
        let mut identity = HashMap::new();
        identity.insert("AABBCCDDEE99".to_string(), "d1".to_string());
        let r = resolve_onu_device_pairs_excluding(
            &devices, &onus, &HashMap::new(), &identity, &HashSet::new());
        assert_eq!(r.by_onu[&(1, "9".into())].basis, "manual");

        // Pasangan otomatis yang dibatalkan tidak terpasang lagi.
        let devices = vec![match_dev("d1", "", "SN1", "MDM1-UKUN-AP")];
        let onus = vec![match_onu("1", "MDM6-UKUN-AP", "11:22:33:44:55:66")];
        let mut excluded = HashSet::new();
        excluded.insert((1i64, "1".to_string(), "d1".to_string()));
        let r = resolve_onu_device_pairs_excluding(
            &devices, &onus, &HashMap::new(), &HashMap::new(), &excluded);
        assert!(r.by_onu.is_empty());
        assert_eq!(r.candidates_by_onu[&(1, "1".into())][0].status, "cancelled");
    }

    #[test]
    fn resolver_satu_onu_dua_modem_ambigu_kedua_sisi() {
        // Satu ONU diperebutkan dua modem (MAC sama): tidak ada yang
        // dipasangkan, kedua modem + sisi ONU ambigu.
        let devices = vec![
            match_dev("d-ukun", "AA:BB:CC:DD:EE:01", "SN-UKUN", "UKUN-AP"),
            match_dev("d-png", "AA:BB:CC:DD:EE:01", "SN-PNG", "PNG-PAKADE"),
        ];
        let onus = vec![match_onu("1", "ONU-1", "AA:BB:CC:DD:EE:01")];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.by_device.is_empty(), "{:?}", r.by_device);
        assert!(r.by_onu.is_empty());
        assert!(r.device_ambiguous("d-ukun"));
        assert!(r.device_ambiguous("d-png"));
        assert!(r.onu_ambiguous(1, "1"));
        assert_eq!(ambiguous_label(true), "Pasangan ambigu, perlu mapping manual");
    }

    #[test]
    fn resolver_manual_banyak_onu_satu_modem_ambigu_kedua_sisi() {
        // Mapping manual banyak ONU -> satu modem: pasangan tetap
        // tampil, tetapi modem DAN semua ONU ambigu (sisi ONU juga).
        let devices = vec![match_dev("d1", "", "SN1", "PELANGGAN")];
        let onus = vec![
            match_onu("1", "ONU-A", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "ONU-B", "AA:BB:CC:DD:EE:02"),
        ];
        let mut manual = HashMap::new();
        manual.insert((1i64, "1".to_string()), "d1".to_string());
        manual.insert((1i64, "2".to_string()), "d1".to_string());
        let r = resolve_onu_device_pairs(&devices, &onus, &manual);
        assert_eq!(r.by_onu.len(), 2);
        assert!(r.device_ambiguous("d1"));
        assert!(r.onu_ambiguous(1, "1"), "sisi ONU pertama harus ambigu");
        assert!(r.onu_ambiguous(1, "2"), "sisi ONU kedua harus ambigu");
        assert_eq!(r.ambiguous_onus.len(), 2);
    }

    #[test]
    fn resolver_onu_dobel_terpasang_dua_modem_ambigu_kedua_sisi() {
        // Kasus UKUN-AP/PNG-PAKADE sama-sama memakai RX OLT yang
        // sama: satu ONU fisik muncul dua baris (MAC sama) dan
        // keduanya terpasang (manual) ke modem berbeda. Kedua modem
        // + kedua baris ONU wajib ambigu, bukan tampil pasti benar.
        let devices = vec![
            match_dev("d-ukun", "AA:BB:CC:DD:EE:01", "SN-UKUN", "UKUN-AP"),
            match_dev("d-png", "11:22:33:44:55:66", "SN-PNG", "PNG-PAKADE"),
        ];
        let onus = vec![
            match_onu("1", "UKUN-AP", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "PNG-PAKADE", "AA:BB:CC:DD:EE:01"),
        ];
        let mut manual = HashMap::new();
        manual.insert((1i64, "1".to_string()), "d-ukun".to_string());
        manual.insert((1i64, "2".to_string()), "d-png".to_string());
        let r = resolve_onu_device_pairs(&devices, &onus, &manual);
        assert_eq!(r.by_device.len(), 2);
        assert!(r.device_ambiguous("d-ukun"));
        assert!(r.device_ambiguous("d-png"));
        assert!(r.onu_ambiguous(1, "1"));
        assert!(r.onu_ambiguous(1, "2"));

        // Nama ONU dobel yang terpasang otomatis ke dua modem
        // berbeda (MAC masing-masing cocok) juga ambigu kedua sisi.
        let devices = vec![
            match_dev("d1", "AA:BB:CC:DD:EE:01", "SN1", "UKUN-AP"),
            match_dev("d2", "AA:BB:CC:DD:EE:02", "SN2", "PNG-PAKADE"),
        ];
        let onus = vec![
            match_onu("1", "ONU-SAMA", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "ONU-SAMA", "AA:BB:CC:DD:EE:02"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device.len(), 2);
        assert!(r.device_ambiguous("d1") && r.device_ambiguous("d2"));
        assert!(r.onu_ambiguous(1, "1") && r.onu_ambiguous(1, "2"));

        // Pasangan normal tidak ikut ambigu (tidak regresi).
        let devices = vec![
            match_dev("d1", "AA:BB:CC:DD:EE:01", "SN1", "SATU"),
            match_dev("d2", "AA:BB:CC:DD:EE:02", "SN2", "DUA"),
        ];
        let onus = vec![
            match_onu("1", "SATU", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "DUA", "AA:BB:CC:DD:EE:02"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert_eq!(r.by_device.len(), 2);
        assert!(r.ambiguous_devices.is_empty(), "{:?}", r.ambiguous_devices);
        assert!(r.ambiguous_onus.is_empty(), "{:?}", r.ambiguous_onus);
        assert!(!r.device_ambiguous("d1") && !r.onu_ambiguous(1, "1"));
    }

    #[test]
    fn label_audit_task_dan_path_server_bahasa_biasa() {
        assert_eq!(audit_action_label("mikrotik_delete"), "Hapus MikroTik");
        assert_eq!(audit_action_label("mikrotik_create"), "Tambah MikroTik");
        assert_eq!(audit_action_label("update_acs"), "Pembaruan ACS terpasang");
        assert_eq!(audit_action_label("kode_baru_xyz"), "Kode baru xyz");
        // Detail audit lama berisi path tidak tampil di permukaan biasa.
        let detail = audit_detail_label(
            "Update 0.3.21 -> 0.3.22 terpasang (SHA256 cocok), backup di /opt/gobesnet-acs/update-backups/backup-123");
        assert!(!detail.contains("/opt/"), "{detail}");
        assert!(detail.contains("cadangan tersimpan di server"), "{detail}");
        assert_eq!(task_type_label("get_params"), "Baca data modem");
        assert_eq!(task_type_label("set_params"), "Ubah pengaturan modem");
        assert_eq!(task_status_label("pending"), "Menunggu modem melapor");
        assert_eq!(task_status_label("done"), "Selesai");
        assert_eq!(task_result_label("Updated 12 parameters"),
            "12 parameter modem diperbarui");
        assert_eq!(task_result_label("12 parameter modem diperbarui"),
            "12 parameter modem diperbarui");
        assert_eq!(task_result_label("Applied (status=0)"),
            "Pengaturan diterapkan ke modem");
        assert_eq!(task_result_label("Command accepted by CPE"),
            "Perintah diterima modem");
        assert_eq!(task_result_label("Unsupported task type"),
            "Jenis perintah tidak didukung");
        assert!(!task_result_label("Object deleted (status=0)")
            .contains("status="));
    }

    #[test]
    fn label_basi_olt_satu_definisi_dengan_rx_compare() {
        // Poll 300 dtk: umur 6 menit belum BASI (segar s/d 15 menit),
        // umur 16 menit BASI. Jadwal polling tetap jatuh tempo 300.
        assert!(!olt_data_stale(Some(360), 300));
        assert!(olt_data_stale(Some(960), 300));
        assert!(olt_data_stale(None, 300));
        assert!(olt_cache_stale(Some(360), 300));
    }

    fn sample_device(id: &str) -> DeviceRecord {
        DeviceRecord {
            id: id.to_string(),
            oui: "949869".into(),
            manufacturer: "ZTE".into(),
            product_class: "F670L".into(),
            model_name: "F670L".into(),
            serial_number: "TEST".into(),
            software_version: String::new(),
            hardware_version: String::new(),
            data_model: "TR-098".into(),
            vendor_profile: "zte".into(),
            connection_request_url: String::new(),
            connection_request_user: String::new(),
            connection_request_pass: String::new(),
            ip_address: String::new(),
            last_inform: String::new(),
            inform_events: String::new(),
            tags: vec![],
            rx_power: None,
            rx_updated_at: now_rfc3339(),
            rx_source_path: String::new(),
            tx_power: None,
            temperature: None,
            pon_mode: String::new(),
            wlan_ssid: String::new(),
            wlan_ssids: Vec::new(),
            wlan_password: String::new(),
            pppoe_username: String::new(),
            pppoe_ip: String::new(),
            wan_mac: String::new(),
            vlan_id: String::new(),
            active_devices: 0,
            uptime_seconds: 0,
            online: false,
            online_state: String::new(),
            online_label: String::new(),
            online_reason: String::new(),
            online_evidence: Vec::new(),
        }
    }

    #[test]
    fn cache_settings_dibatalkan_saat_simpan_dan_maintenance_berflag() {
        let path = std::env::temp_dir().join(format!("rust-acs-cache-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut items = HashMap::new();
        items.insert("uji_cache".to_string(), "satu".to_string());
        db.save_settings(&items).unwrap();
        assert_eq!(db.get_all_settings().unwrap().get("uji_cache").map(|v| v.as_str()), Some("satu"));
        items.insert("uji_cache".to_string(), "dua".to_string());
        db.save_settings(&items).unwrap();
        // Cache tidak boleh menyajikan nilai lama sesudah simpan.
        assert_eq!(db.get_all_settings().unwrap().get("uji_cache").map(|v| v.as_str()), Some("dua"));

        // Maintenance latar: backfill jam RX + flag sekali jalan.
        let mut dev = sample_device("dev-maint");
        dev.rx_power = Some(-22.5);
        dev.rx_updated_at = String::new();
        let mut params = HashMap::new();
        params.insert(
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower".to_string(),
            ("12345".to_string(), "xsd:int".to_string()));
        db.upsert_device_inform(&dev, &params).unwrap();
        db.run_deferred_maintenance();
        let after = db.get_device("dev-maint").unwrap().unwrap();
        assert!(!after.rx_updated_at.trim().is_empty(), "jam sampel RX terisi backfill");
        assert_eq!(db.get_all_settings().unwrap()
            .get("deferred_maintenance_0333").map(|v| v.as_str()), Some("true"));
        // Jalan kedua: flag membuat maintenance tidak memindai ulang.
        db.run_deferred_maintenance();
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn enqueue_get_params_dedupes_and_running_tasks_reset() {
        let path = std::env::temp_dir().join(format!("rust-acs-dedup-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-1"), &HashMap::new()).unwrap();
        let payload = serde_json::json!({"paths":["InternetGatewayDevice.WANDevice.1."]});
        let first = db.enqueue_task("dev-1", "get_params", &payload).unwrap();
        let second = db.enqueue_task("dev-1", "get_params", &payload).unwrap();
        assert_eq!(first, second);
        assert_eq!(db.list_tasks(Some("dev-1")).unwrap().len(), 1);
        let popped = db.pop_next_pending_task("dev-1").unwrap().unwrap();
        assert_eq!(popped.id, first);
        assert_eq!(db.reset_running_tasks().unwrap(), 1);
        assert_eq!(db.list_tasks(Some("dev-1")).unwrap()[0].status, "pending");
        let _ = std::fs::remove_file(path);
    }


    #[test]
    fn kandidat_refresh_rx_fleet_basi_online_saja_beranggaran() {
        let path = std::env::temp_dir().join(format!("rust-acs-rxfleet-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let ts = |secs: i64| (OffsetDateTime::now_utc()
            + time::Duration::seconds(secs)).format(&Rfc3339).unwrap();
        let mk = |id: &str, inform: String, rx_at: String| {
            let mut dev = sample_device(id);
            dev.last_inform = inform.clone();
            dev.rx_power = Some(-25.0);
            dev.rx_updated_at = rx_at.clone();
            db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
            // Upsert inform menimpa jam dengan sekarang; fixture
            // memasang jam historis langsung.
            db.conn().execute(
                "UPDATE devices SET last_inform=?2, rx_updated_at=?3 WHERE id=?1",
                params![id, inform, rx_at]).unwrap();
        };
        // Online, RX basi 17 jam dan 6 hari: wajib kandidat.
        mk("basi-17j", ts(-60), ts(-17 * 3600));
        mk("basi-6h", ts(-60), ts(-6 * 24 * 3600));
        // Online, jam sampel masa depan: kandidat + umur tak diketahui.
        mk("masa-depan", ts(-60), ts(7200));
        assert_eq!(rfc3339_age_secs(&ts(7200)), None);
        assert!(rfc3339_age_secs(&ts(-60)).unwrap() >= 55);
        // Online RX segar: bukan kandidat. Offline RX basi: bukan
        // (tugas tidak akan jalan, jangan spam antrean).
        mk("segar", ts(-60), ts(-300));
        mk("offline", ts(-7200), ts(-6 * 24 * 3600));
        let ids: Vec<String> = db.rx_refresh_candidates(20).unwrap()
            .into_iter().map(|c| c.0).collect();
        assert!(ids.contains(&"basi-17j".to_string()), "{ids:?}");
        assert!(ids.contains(&"basi-6h".to_string()), "{ids:?}");
        assert!(ids.contains(&"masa-depan".to_string()), "{ids:?}");
        assert!(!ids.contains(&"segar".to_string()), "{ids:?}");
        assert!(!ids.contains(&"offline".to_string()), "{ids:?}");
        // Anggaran per siklus dihormati, tertua dulu.
        let one = db.rx_refresh_candidates(1).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].0, "basi-6h");
        // Sudah ada tugas RX auto menunggu: tidak diantrekan lagi.
        db.enqueue_task("basi-17j", "get_params", &serde_json::json!({
            "paths": ["InternetGatewayDevice.WANDevice.1."],
            "auto": true, "rx_auto": true })).unwrap();
        let ids: Vec<String> = db.rx_refresh_candidates(20).unwrap()
            .into_iter().map(|c| c.0).collect();
        assert!(!ids.contains(&"basi-17j".to_string()), "{ids:?}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn jam_wib_dan_riwayat_tugas_500_konsisten() {
        // 04.37 UTC = 11.37 WIB, tidak terbaca mundur/terbalik.
        assert_eq!(format_wib_human("2026-12-26T04:37:00Z").unwrap(),
            "26/12/2026 11.37 WIB");
        assert_eq!(TASK_HISTORY_LIMIT, 500);
        let path = std::env::temp_dir().join(format!("rust-acs-task500-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-500"), &HashMap::new()).unwrap();
        db.enqueue_task("dev-500", "reboot", &serde_json::json!({})).unwrap();
        // Paging meminta 9999 tetap dibatasi 500 yang sama dengan
        // retensi/listing, bukan 200 seperti dulu.
        let page = db.list_tasks_page(None, Some(1), Some(9999)).unwrap();
        assert_eq!(page.limit, 500);
        assert_eq!(db.list_tasks(None).unwrap().len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn task_cancel_retry_and_fault_search() {
        let path = std::env::temp_dir().join(format!("rust-acs-task-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-task"), &HashMap::new()).unwrap();
        let id = db.enqueue_task("dev-task", "reboot", &serde_json::json!({})).unwrap();
        assert!(db.cancel_task(&id).unwrap());
        assert!(!db.cancel_task(&id).unwrap());
        assert!(db.retry_task(&id).unwrap());
        assert_eq!(db.list_tasks(Some("dev-task")).unwrap()[0].status, "pending");
        // Badge/total riwayat = jumlah semua status (termasuk dibatalkan
        // dan selesai), bukan hanya antrean+gagal.
        let done_id = db.enqueue_task("dev-task", "refresh", &serde_json::json!({})).unwrap();
        db.finish_task(&done_id, "done", "ok").unwrap();
        let cancel_id = db.enqueue_task("dev-task", "summon", &serde_json::json!({})).unwrap();
        assert!(db.cancel_task(&cancel_id).unwrap());
        let page = db.list_tasks_page(None, Some(1), Some(25)).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(
            page.pending_tasks + page.running_tasks + page.done_tasks
                + page.failed_tasks + page.cancelled_tasks,
            page.total
        );
        assert_eq!((page.pending_tasks, page.done_tasks, page.cancelled_tasks), (1, 1, 1));
        db.record_fault("dev-task", "cwmp", "9005", "Invalid parameter", "").unwrap();
        assert_eq!(db.list_faults_page_search(Some(1), Some(25), Some("9005")).unwrap().total, 1);
        assert_eq!(db.list_faults_page_search(Some(1), Some(25), Some("%")).unwrap().total, 0);
        assert!(db.claim_alarm("dev-task", "offline", 3600).unwrap());
        assert!(!db.claim_alarm("dev-task", "offline", 3600).unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn prune_refreshed_subtree_removes_stale_clients_and_allows_zero() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-test-{}-{}.db",
            std::process::id(),
            now_rfc3339().replace(':', "-")
        ));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut dev = sample_device("dev-zte");
        dev.active_devices = 7;

        let mut initial = HashMap::new();
        initial.insert(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.AssociatedDevice.48.MACAddress".to_string(),
            ("c6:8c:96:6c:ec:32".to_string(), "xsd:string".to_string()),
        );
        initial.insert(
            "InternetGatewayDevice.LANDevice.1.Hosts.Host.52.IPAddress".to_string(),
            ("192.168.8.104".to_string(), "xsd:string".to_string()),
        );
        initial.insert(
            "InternetGatewayDevice.DeviceInfo.UpTime".to_string(),
            ("123".to_string(), "xsd:unsignedInt".to_string()),
        );
        db.upsert_device_inform(&dev, &initial).unwrap();

        let mut refreshed = HashMap::new();
        refreshed.insert(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.AssociatedDevice.43.MACAddress".to_string(),
            ("66:2d:ef:52:74:7b".to_string(), "xsd:string".to_string()),
        );
        refreshed.insert(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.TotalAssociations".to_string(),
            ("1".to_string(), "xsd:unsignedInt".to_string()),
        );
        dev.active_devices = 0;
        let prefixes = vec!["InternetGatewayDevice.LANDevice.1.WLANConfiguration.".to_string()];
        db.upsert_device_inform_with_prune(&dev, &refreshed, &prefixes)
            .unwrap();

        let params = db.get_device_params_map("dev-zte").unwrap();
        assert!(!params.contains_key(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.AssociatedDevice.48.MACAddress"
        ));
        assert!(params.contains_key(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.AssociatedDevice.43.MACAddress"
        ));
        assert!(params.contains_key(
            "InternetGatewayDevice.LANDevice.1.Hosts.Host.52.IPAddress"
        ));
        assert!(params.contains_key("InternetGatewayDevice.DeviceInfo.UpTime"));
        assert_eq!(db.get_device("dev-zte").unwrap().unwrap().active_devices, 0);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn audit_rx_history_search_all_ssid_and_incomplete_filter() {
        let path = std::env::temp_dir().join(format!("rust-acs-audit-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut dev = sample_device("dev-audit");
        dev.rx_power = Some(-22.0);
        dev.pppoe_username = "pelanggan".into();
        dev.wlan_ssid = "Rumah".into();
        let mut params = HashMap::new();
        for i in 1..=8 {
            params.insert(format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID"), (format!("SSID{i}"), "xsd:string".into()));
            params.insert(format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.Enable"), (if i % 2 == 0 { "0".into() } else { "1".into() }, "xsd:boolean".into()));
        }
        db.upsert_device_inform(&dev, &params).unwrap();
        dev.rx_power = Some(-23.0);
        db.upsert_device_inform(&dev, &params).unwrap();
        assert_eq!(db.list_rx_history("dev-audit", Some(10)).unwrap().len(), 2);
        let found = db.list_devices_page(&DeviceListQuery { q: Some("ssid8".into()), ..Default::default() }).unwrap();
        assert_eq!(found.page.total, 1);
        assert_eq!(found.page.items[0].wlan_ssids.len(), 8);
        let incomplete = db.list_devices_page(&DeviceListQuery { status: Some("incomplete".into()), ..Default::default() }).unwrap();
        assert_eq!(incomplete.page.total, 0);
        // Pencarian + filter/chip harus irisan (AND), bukan salah satu.
        let mut incomplete_dev = sample_device("dev-incomplete-search");
        incomplete_dev.serial_number = "SSID8-INCOMPLETE".into();
        db.upsert_device_inform(&incomplete_dev, &HashMap::new()).unwrap();
        let both = db.list_devices_page(&DeviceListQuery {
            q: Some("ssid8".into()), status: Some("incomplete".into()), ..Default::default()
        }).unwrap();
        assert_eq!(both.page.total, 1);
        assert_eq!(both.page.items[0].id, "dev-incomplete-search");
        assert_eq!(both.counts["all"], 2);
        assert_eq!(both.counts["incomplete"], 1);
        let vendor_both = db.list_devices_page(&DeviceListQuery {
            q: Some("ssid8".into()), vendor: Some("zte".into()), ..Default::default()
        }).unwrap();
        assert_eq!(vendor_both.page.total, 2);
        assert_eq!(vendor_both.counts["zte"], 2);
        db.add_audit_log("admin", "reboot", "dev-audit", "tes").unwrap();
        assert_eq!(db.list_audit_log_page(Some(1), Some(10)).unwrap().items[0].action, "reboot");
        let backup = std::env::temp_dir().join(format!("rust-acs-backup-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        db.backup_database(backup.to_str().unwrap()).unwrap();
        assert!(std::fs::metadata(&backup).unwrap().len() > 0);
        let _ = std::fs::remove_file(backup);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn wlan_ssids_fill_missing_slot_hg8145v5() {
        let path = std::env::temp_dir().join(format!("rust-acs-wlan-gap-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let dev = sample_device("dev-hg-gap");
        let mut params = HashMap::new();
        for i in [1, 2, 3, 5] {
            params.insert(format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID"), (format!("SSID{i}"), "xsd:string".into()));
            params.insert(format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.Enable"), ("1".into(), "xsd:boolean".into()));
        }
        db.upsert_device_inform(&dev, &params).unwrap();
        let found = db.get_device("dev-hg-gap").unwrap().unwrap();
        assert_eq!(found.wlan_ssids.len(), 5);
        assert!(found.wlan_ssids[3].contains("WLAN4"));
        assert!(found.wlan_ssids[3].contains("Belum terbaca"));
        assert!(found.wlan_ssids[4].contains("WLAN5"));
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn wlan_ssids_dedup_nama_status_sama_persis() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-wlan-dedup-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let dev = sample_device("dev-ssid-dedup");
        let mut params = HashMap::new();
        for (i, ssid, enable) in [
            (1, "Rumah", "1"), (2, "Rumah", "1"),
            (3, "Rumah", "0"), (4, "Lain", "1"),
        ] {
            params.insert(format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID"),
                (ssid.into(), "xsd:string".into()));
            params.insert(format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.Enable"),
                (enable.into(), "xsd:boolean".into()));
        }
        db.upsert_device_inform(&dev, &params).unwrap();
        let found = db.get_device("dev-ssid-dedup").unwrap().unwrap();
        assert_eq!(found.wlan_ssids, vec![
            "WLAN1: Rumah (Aktif)",
            "WLAN3: Rumah (Nonaktif)",
            "WLAN4: Lain (Aktif)",
        ]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn resolver_dobel_satu_terpasang_tetap_ambigu_kedua_sisi() {
        // PNG-KUSNADI/PNG-FAUZIAH: nama ONU dobel, satu terpasang
        // satu belum cocok — yang belum cocok tidak boleh tampil
        // seperti belum cocok biasa.
        let devices = vec![
            match_dev("d1", "AA:BB:CC:DD:EE:01", "SN1", "PNG-KUSNADI"),
            match_dev("d2", "", "SN2", "PNG-KUSNADI"),
        ];
        let onus = vec![
            match_onu("1", "PNG-KUSNADI", "AA:BB:CC:DD:EE:01"),
            match_onu("2", "PNG-KUSNADI", "11:22:33:44:55:66"),
        ];
        let r = resolve_onu_device_pairs(&devices, &onus, &HashMap::new());
        assert!(r.onu_ambiguous(1, "1"), "ONU terpasang ambigu");
        assert!(r.onu_ambiguous(1, "2"), "ONU dobel belum cocok tetap ambigu");
        assert!(r.device_ambiguous("d1") || r.device_ambiguous("d2"));
        // Akun PPPoE dobel di dua modem, satu terpasang.
        let devices2 = vec![
            match_dev("e1", "AA:BB:CC:DD:EE:09", "SNE1", "PNG-FAUZIAH"),
            match_dev("e2", "", "SNE2", "PNG-FAUZIAH@gobes"),
        ];
        let onus2 = vec![match_onu("9", "NAMA-LAIN", "AA:BB:CC:DD:EE:09")];
        let r2 = resolve_onu_device_pairs(&devices2, &onus2, &HashMap::new());
        assert!(r2.device_ambiguous("e1"));
        assert!(r2.device_ambiguous("e2"), "modem PPPoE dobel belum terpasang tetap ambigu");
        assert!(r2.onu_ambiguous(1, "9"));
        // Pasangan normal tidak ikut ambigu.
        let devices3 = vec![match_dev("f1", "AA:BB:CC:DD:EE:10", "SNF1", "NORMAL-SATU")];
        let onus3 = vec![match_onu("10", "NORMAL-SATU", "AA:BB:CC:DD:EE:10")];
        let r3 = resolve_onu_device_pairs(&devices3, &onus3, &HashMap::new());
        assert!(!r3.device_ambiguous("f1"));
        assert!(!r3.onu_ambiguous(1, "10"));
        // Manual ke modem hilang = ambigu/needs-check eksplisit.
        let mut manual = HashMap::new();
        manual.insert((1i64, "10".to_string()), "modem-hilang".to_string());
        let r4 = resolve_onu_device_pairs(&devices3, &onus3, &manual);
        assert!(r4.onu_ambiguous(1, "10"));
        assert!(r4.by_onu.is_empty());
    }

    #[test]
    fn pencarian_ternormalisasi_varian_tanda_hubung_ssid_serial_pppoe() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-search-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut dev = sample_device("dev-rofiq");
        dev.serial_number = "HWTC-1234-ABCD".into();
        dev.pppoe_username = "TMP5 ROFIQ".into();
        dev.wlan_ssid = "Keluarga Rofiq".into();
        let mut params = HashMap::new();
        params.insert(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID".into(),
            ("Rofiq-5G".into(), "xsd:string".into()));
        params.insert(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.Enable".into(),
            ("1".into(), "xsd:boolean".into()));
        db.upsert_device_inform(&dev, &params).unwrap();
        let mut other = sample_device("dev-lain");
        other.serial_number = "LAIN9999".into();
        other.pppoe_username = "SUSANTI".into();
        db.upsert_device_inform(&other, &HashMap::new()).unwrap();
        for q in ["TMP5-ROFIQ", "TMP5_ROFIQ", "TMP5ROFIQ", "ROFIQ TMP5",
                  "tmp5-rofiq@gobes", "HWTC1234ABCD", "Rofiq5G", "rofiq-5g"] {
            let page = db.list_devices_page(&DeviceListQuery {
                q: Some(q.to_string()), limit: Some(50), ..Default::default()
            }).unwrap();
            assert_eq!(page.page.total, 1, "q={q}");
            assert_eq!(page.page.items[0].id, "dev-rofiq", "q={q}");
            assert_eq!(page.counts["all"], 1, "counts q={q}");
            let found = db.list_devices(Some(q)).unwrap();
            assert_eq!(found.len(), 1, "list_devices q={q}");
        }
        let page = db.list_devices_page(&DeviceListQuery {
            q: Some("SUSANTI".into()), ..Default::default()
        }).unwrap();
        assert_eq!(page.page.total, 1);
        assert_eq!(page.page.items[0].id, "dev-lain");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn online_sesudah_restart_belum_melapor_bukan_offline_massal() {
        let now = 1_800_000_000i64;
        let started = now - 900;
        let fmt = |unix: i64| OffsetDateTime::from_unix_timestamp(unix)
            .unwrap().format(&Rfc3339).unwrap();
        // Inform baru sebelum restart + bukti hidup: online
        // (pulih cepat, tidak tertahan belum melapor).
        let info = classify_online(&fmt(started - 120), now, started, true, false);
        assert_eq!(info.state, ONLINE_STATE_ONLINE);
        let info = classify_online(&fmt(started - 120), now, started, false, true);
        assert_eq!(info.state, ONLINE_STATE_ONLINE);
        // Inform lama sebelum restart + bukti: belum melapor.
        let info = classify_online(&fmt(started - 3600), now, started, false, true);
        assert_eq!(info.state, ONLINE_STATE_BELUM);
        // Inform basi sesudah restart + bukti: online berdasarkan bukti.
        let info = classify_online(&fmt(now - 3600), now, started - 7200, true, false);
        assert_eq!(info.state, ONLINE_STATE_ONLINE);
        // Tanpa bukti, lewat tenggang: offline terbukti.
        let info = classify_online(&fmt(started - 120), now, started - 3600, false, false);
        assert_eq!(info.state, ONLINE_STATE_OFFLINE);
        // Sudah lama offline sebelum restart: tetap offline.
        let info = classify_online(&fmt(started - 86400), now, started, false, false);
        assert_eq!(info.state, ONLINE_STATE_OFFLINE);
        // Di dalam tenggang tanpa bukti: belum melapor.
        let info = classify_online(&fmt(now - 1000), now, now - 300, false, false);
        assert_eq!(info.state, ONLINE_STATE_BELUM);
    }

    #[test]
    fn tugas_running_macet_dibersihkan_aman() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-stale-task-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-task"), &HashMap::new()).unwrap();
        let reboot = db.enqueue_task("dev-task", "reboot",
            &serde_json::json!({})).unwrap();
        let read = db.enqueue_task("dev-task", "get_params",
            &serde_json::json!({"names": ["x"]})).unwrap();
        {
            let conn = db.conn();
            let old = OffsetDateTime::from_unix_timestamp(
                OffsetDateTime::now_utc().unix_timestamp() - 3600)
                .unwrap().format(&Rfc3339).unwrap();
            conn.execute(
                "UPDATE tasks SET status='running', updated_at=?1",
                params![old]).unwrap();
        }
        let tasks = db.list_tasks(Some("dev-task")).unwrap();
        assert!(tasks.iter().all(|t| t.stale
            && t.running_age_secs.unwrap_or(0) > TASK_RUNNING_STALE_SECS));
        assert_eq!(db.reset_stale_running_tasks(300).unwrap(), 2);
        let tasks = db.list_tasks(Some("dev-task")).unwrap();
        let reboot_task = tasks.iter().find(|t| t.id == reboot).unwrap();
        assert_eq!(reboot_task.status, "failed");
        assert!(reboot_task.result.contains("tidak diulang otomatis"));
        let read_task = tasks.iter().find(|t| t.id == read).unwrap();
        assert_eq!(read_task.status, "pending");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn data_counts_dan_baca_cadangan_readonly() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-counts-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-count"), &HashMap::new()).unwrap();
        let counts = db.data_counts().unwrap();
        assert_eq!(counts["devices"], 1);
        assert!(counts["settings"].as_i64().is_some());
        let from_file = data_counts_from_file(&path).unwrap();
        assert_eq!(from_file["devices"], 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn vendor_chips_are_exclusive_and_sum_to_total() {
        let path = std::env::temp_dir().join(format!("rust-acs-vendor-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut zicg = sample_device("ZICG-1");
        zicg.manufacturer = "ZICG".into();
        zicg.vendor_profile = "ciot".into();
        db.upsert_device_inform(&zicg, &HashMap::new()).unwrap();
        let mut hw = sample_device("HW-1");
        hw.manufacturer = "Huawei".into();
        hw.vendor_profile = "huawei".into();
        db.upsert_device_inform(&hw, &HashMap::new()).unwrap();
        // Kasus live: manufacturer mentah AZVG, profil ciot_xpon -> chip CIOT,
        // Dashboard tidak boleh menampilkan AZVG sebagai vendor tersendiri.
        let mut azvg = sample_device("AZVG-1");
        azvg.manufacturer = "AZVG".into();
        azvg.vendor_profile = "ciot_xpon".into();
        db.upsert_device_inform(&azvg, &HashMap::new()).unwrap();
        let mut unknown = sample_device("UNK-1");
        unknown.manufacturer = "Acme".into();
        unknown.vendor_profile = "generic".into();
        db.upsert_device_inform(&unknown, &HashMap::new()).unwrap();
        let page = db.list_devices_page(&DeviceListQuery::default()).unwrap();
        assert_eq!(page.counts["all"], 4);
        assert_eq!(page.counts["zicg"], 1);
        assert_eq!(page.counts["ciot"], 1);
        assert_eq!(page.counts["huawei"], 1);
        assert_eq!(page.counts["other"], 1);
        let sum: i64 = VENDOR_CATEGORIES.iter().map(|(k, _)| page.counts[*k]).sum();
        assert_eq!(sum, page.counts["all"]);
        let filtered = db.list_devices_page(&DeviceListQuery { vendor: Some("ciot".into()), ..Default::default() }).unwrap();
        assert_eq!(filtered.page.total, 1);
        assert_eq!(filtered.page.items[0].id, "AZVG-1");
        // Dashboard memakai pengelompokan yang sama: tiap baris = chip-nya,
        // total baris = total perangkat, tidak ada baris AZVG.
        let stats = db.stats().unwrap();
        assert_eq!(stats.total_devices, 4);
        assert!(stats.vendors.iter().all(|v| v.name != "AZVG"));
        assert_eq!(stats.vendors.iter().map(|v| v.count).sum::<i64>(), stats.total_devices);
        for (key, label) in VENDOR_CATEGORIES {
            let dash = stats.vendors.iter().find(|v| v.name == *label).map(|v| v.count).unwrap_or(0);
            assert_eq!(dash, page.counts[*key], "dashboard {label} != chip {key}");
        }
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn panel_users_status_history_olt_and_report() {
        let path = std::env::temp_dir().join(format!("rust-acs-0118-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_panel_user("teknisi1", "Budi Teknisi", "Teknisi Lapangan", "teknisi", Some("rahasia123"), true).unwrap();
        let user = db.panel_user("TEKNISI1").unwrap().unwrap();
        assert_eq!(user.role, "teknisi");
        assert_eq!(user.display_name, "Budi Teknisi");
        assert_eq!(user.title, "Teknisi Lapangan");
        assert!(user.password_hash.starts_with("s256$"));
        assert!(verify_panel_password("rahasia123", &user.password_hash));
        assert!(!verify_panel_password("salah", &user.password_hash));
        db.add_audit_log_role("teknisi1", "teknisi", "reboot", "dev", "").unwrap();
        let audit = db.list_audit_log_page(Some(1), Some(5)).unwrap();
        assert_eq!(audit.items[0].actor, "teknisi1");
        assert_eq!(audit.items[0].role, "teknisi");

        let mut dev = sample_device("dev-0118");
        dev.wan_mac = "AA:BB:CC:DD:EE:FF".into();
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        assert_eq!(db.record_status_snapshot().unwrap(), 1);
        assert_eq!(db.record_status_snapshot().unwrap(), 0);
        assert_eq!(db.status_history("dev-0118", Some(10)).unwrap()[0].status, "online");

        let olt_id = db.list_olts().unwrap()[0].id;
        db.replace_olt_onus(olt_id, &[OltOnuRecord {
            olt_id, olt_name: String::new(),
            idx: "16777472".into(), name: "ONU-1".into(), mac: "AA:BB:CC:DD:EE:FF".into(),
            pon_port: 1, status: "online".into(), rx_power: Some(-23.15), tx_power: Some(2.12),
            distance_m: Some(1234), last_seen: now_rfc3339(),
        }]).unwrap();
        let found = db.olt_for_device("aa-bb-cc-dd-ee-ff", "").unwrap().unwrap();
        assert_eq!(found.distance_m, Some(1234));
        assert_eq!(found.olt_id, olt_id);
        assert_eq!(found.olt_name, "OLT Utama");
        db.save_device_odp("dev-0118", "ODP-1", Some(80)).unwrap();
        assert_eq!(db.device_odp("dev-0118").unwrap().odp_distance_m, Some(80));
        let report = db.scheduled_report_csv(30).unwrap().unwrap();
        assert!(std::fs::read_to_string(&report).unwrap().contains("total_perangkat"));
        assert!(db.scheduled_report_csv(30).unwrap().is_none());
        let _ = std::fs::remove_file(report);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn olt_history_alarm_and_new_device_baseline() {
        let path = std::env::temp_dir().join(format!("rust-acs-0119-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // Fleet migrasi: baseline sesudah device dibuat tidak dihitung baru.
        let mut dev = sample_device("dev-0119");
        dev.wan_mac = "11:22:33:44:55:66".into();
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        assert_eq!(db.system_health().unwrap().new_devices_24h, 1);
        let mut m = HashMap::new();
        m.insert("devices_baseline_at".to_string(), "2999-01-01 00:00:00".into());
        db.save_settings(&m).unwrap();
        assert_eq!(db.system_health().unwrap().new_devices_24h, 0);

        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = |status: &str, rx: f64| OltOnuRecord {
            olt_id, olt_name: String::new(),
            idx: "16777472".into(), name: "ONU-LEMAH".into(), mac: "11:22:33:44:55:66".into(),
            pon_port: 1, status: status.into(), rx_power: Some(rx), tx_power: Some(2.0),
            distance_m: Some(900), last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(olt_id, &[onu("online", -20.0)]).unwrap();
        db.replace_olt_onus(olt_id, &[onu("online", -20.2)]).unwrap();
        assert_eq!(db.olt_history(olt_id, "16777472", Some(10)).unwrap().len(), 1);
        db.replace_olt_onus(olt_id, &[onu("offline", -29.0)]).unwrap();
        let hist = db.olt_history(olt_id, "16777472", Some(10)).unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].status, "offline");
        let matched = db.olt_device_match(&onu("offline", -29.0)).unwrap().unwrap();
        assert_eq!(matched["id"], "dev-0119");

        // Alarm OLT hanya bila polling OLT itu aktif + cache segar.
        assert!(db.alarm_candidates().unwrap().iter().all(|c| !c.kind.starts_with("olt_")));
        let olt = db.get_olt(olt_id).unwrap().unwrap();
        db.update_olt(olt_id, &OltInput { name: olt.name.clone(), host: olt.host.clone(), port: olt.port,
            community: None, profile: olt.profile.clone(), polling_enabled: true,
            poll_secs: olt.poll_secs, rx_weak_threshold: olt.rx_weak_threshold }).unwrap();
        db.set_olt_poll_result(olt_id, true, "").unwrap();
        let cands: Vec<_> = db.alarm_candidates().unwrap().into_iter()
            .filter(|c| c.kind.starts_with("olt_")).collect();
        let kinds: Vec<String> = cands.iter().map(|c| c.kind.clone()).collect();
        assert!(kinds.contains(&"olt_offline".to_string()));
        // Perilaku baru yang disetujui Imam: satu bacaan lemah OLT
        // (-29 sekali, modem pasangan RX-nya belum terbaca) = lemah
        // belum terkonfirmasi, jadi belum alarm olt_rx_weak.
        assert!(!kinds.contains(&"olt_rx_weak".to_string()),
            "satu bacaan lemah belum terkonfirmasi tidak boleh alarm: {kinds:?}");
        assert!(cands.iter().all(|c| c.olt_id == olt_id && c.olt_name == "OLT Utama"
            && c.device_id == format!("olt:{olt_id}:16777472")));
        // Sampel lemah kedua berturut-turut (polling berikutnya):
        // mundurkan sampel lemah pertama 10 menit, lalu polling lagi.
        {
            let conn = db.conn();
            let old = (OffsetDateTime::now_utc() - time::Duration::seconds(600))
                .format(&Rfc3339).unwrap();
            conn.execute(
                "UPDATE olt_history SET created_at=?1 WHERE olt_id=?2 AND idx='16777472' AND rx_power=-29.0",
                params![old, olt_id]).unwrap();
        }
        db.replace_olt_onus(olt_id, &[onu("offline", -29.4)]).unwrap();
        db.set_olt_poll_result(olt_id, true, "").unwrap();
        let kinds: Vec<String> = db.alarm_candidates().unwrap().into_iter()
            .filter(|c| c.kind.starts_with("olt_")).map(|c| c.kind).collect();
        assert!(kinds.contains(&"olt_offline".to_string()));
        assert!(kinds.contains(&"olt_rx_weak".to_string()),
            "dua sampel lemah berturut-turut harus alarm: {kinds:?}");
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn rx_compare_helper_dan_gating_alarm_kritis() {
        let path = std::env::temp_dir().join(format!("rust-acs-rxcompare-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // Ambang live Imam: lemah -26, kritis -27.
        let mut settings = HashMap::new();
        settings.insert("rx_good_threshold".to_string(), "-26".into());
        settings.insert("rx_alarm_threshold".to_string(), "-27".into());
        db.save_settings(&settings).unwrap();

        // Kasus SUSANTI: modem -27,45 vs OLT -25,6864, cocok via MAC.
        let mut dev = sample_device("dev-rx-susanti");
        dev.serial_number = "SN-SUSANTI".into();
        dev.wan_mac = "AA:BB:CC:DD:EE:10".into();
        dev.pppoe_username = "SUSANTI".into();
        dev.rx_power = Some(-27.45);
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();

        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "16777473".into(),
            name: "SUSANTI".into(), mac: "AA:BB:CC:DD:EE:10".into(),
            pon_port: 1, status: "online".into(), rx_power: Some(-25.6864),
            tx_power: Some(2.0), distance_m: Some(800), last_seen: now_rfc3339(),
        };
        let unmatched_onu = OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "16777474".into(),
            name: "ONU-TANPA-MODEM".into(), mac: "AA:BB:CC:DD:EE:99".into(),
            pon_port: 1, status: "online".into(), rx_power: Some(-26.5),
            tx_power: Some(2.0), distance_m: Some(900), last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(olt_id, &[onu.clone(), unmatched_onu.clone()]).unwrap();
        let olt = db.get_olt(olt_id).unwrap().unwrap();
        db.update_olt(olt_id, &OltInput { name: olt.name.clone(), host: olt.host.clone(), port: olt.port,
            community: None, profile: olt.profile.clone(), polling_enabled: true,
            poll_secs: olt.poll_secs, rx_weak_threshold: -26.0 }).unwrap();
        db.set_olt_poll_result(olt_id, true, "").unwrap();

        let cmp = db.rx_compare_for_device(&dev).unwrap();
        assert!(cmp.matched);
        assert_eq!(cmp.match_basis.as_deref(), Some("mac"));
        assert_eq!(cmp.status, "critical_unconfirmed");
        assert_eq!(cmp.diff_db, Some(1.76));
        assert!(cmp.needs_check);
        assert_eq!(cmp.weak_threshold, -26.0);
        assert_eq!(cmp.critical_threshold, -27.0);
        assert_eq!(cmp.olt_name.as_deref(), Some("OLT Utama"));
        assert_eq!(cmp.pon_port, Some(1));

        let cmp_onu = db.rx_compare_for_onu(&onu).unwrap();
        assert!(cmp_onu.matched);
        assert_eq!(cmp_onu.status, "critical_unconfirmed");
        assert_eq!(cmp_onu.modem_rx, Some(-27.45));

        // Bulk memberi hasil yang sama per kunci.
        let bulk_dev = db.rx_compare_bulk_devices(std::slice::from_ref(&dev)).unwrap();
        assert_eq!(bulk_dev["dev-rx-susanti"].status, "critical_unconfirmed");
        let bulk_onu = db.rx_compare_bulk_onus(&[onu.clone(), unmatched_onu.clone()]).unwrap();
        assert_eq!(bulk_onu[&format!("{olt_id}:16777473")].status, "critical_unconfirmed");
        let unmatched = &bulk_onu[&format!("{olt_id}:16777474")];
        assert!(!unmatched.matched);
        assert_eq!(unmatched.modem_rx, None);
        assert_eq!(unmatched.status, "weak_unconfirmed");

        // Kritis sekali belum terkonfirmasi: tidak ada alarm rx_critical
        // maupun olt_rx_weak, dan modem online tidak alarm offline.
        let kinds: Vec<String> = db.alarm_candidates().unwrap().into_iter().map(|c| c.kind).collect();
        assert!(!kinds.contains(&"rx_critical".to_string()), "{kinds:?}");
        assert!(!kinds.contains(&"olt_rx_weak".to_string()), "{kinds:?}");
        assert!(!kinds.contains(&"offline".to_string()), "{kinds:?}");

        // Sampel kritis kedua berturut-turut dari modem yang sama:
        // mundurkan sampel pertama 10 menit, inform lagi tetap kritis.
        {
            let conn = db.conn();
            let old = (OffsetDateTime::now_utc() - time::Duration::seconds(600))
                .format(&Rfc3339).unwrap();
            conn.execute(
                "UPDATE rx_history SET created_at=?1 WHERE device_id='dev-rx-susanti'",
                params![old]).unwrap();
        }
        dev.rx_power = Some(-27.6);
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        let cmp = db.rx_compare_for_device(&dev).unwrap();
        assert_eq!(cmp.modem_consecutive_weak, 2);
        assert_eq!(cmp.status, "critical_confirmed");
        let kinds: Vec<String> = db.alarm_candidates().unwrap().into_iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&"rx_critical".to_string()),
            "kritis dua sampel berturut-turut harus alarm: {kinds:?}");

        // Modem tanpa pasangan ONU: sisi OLT null, tidak ditebak.
        let mut lone = sample_device("dev-rx-lone");
        lone.serial_number = "SN-LONE".into();
        lone.wan_mac = "AA:BB:CC:DD:EE:77".into();
        lone.pppoe_username = "LONE".into();
        lone.rx_power = Some(-20.5);
        lone.last_inform = now_rfc3339();
        db.upsert_device_inform(&lone, &HashMap::new()).unwrap();
        let cmp = db.rx_compare_for_device(&lone).unwrap();
        assert!(!cmp.matched);
        assert_eq!(cmp.match_basis, None);
        assert_eq!(cmp.olt_rx, None);
        assert_eq!(cmp.diff_db, None);
        assert_eq!(cmp.status, "normal");
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn manual_banyak_onu_satu_modem_ambigu_needs_check_kedua_sisi_db() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-ambigu-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut dev = sample_device("dev-ambigu");
        dev.serial_number = "SN-AMBIGU".into();
        dev.wan_mac = "AA:BB:CC:DD:EE:20".into();
        dev.pppoe_username = "AMBIGU".into();
        dev.rx_power = Some(-20.5);
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        let olt_id = db.list_olts().unwrap()[0].id;
        let mk_onu = |idx: &str, mac: &str| OltOnuRecord {
            olt_id, olt_name: String::new(), idx: idx.into(),
            name: format!("ONU-{idx}"), mac: mac.into(), pon_port: 1,
            status: "online".into(), rx_power: Some(-20.6),
            tx_power: Some(2.0), distance_m: Some(500),
            last_seen: now_rfc3339(),
        };
        let onus = vec![
            mk_onu("16777481", "AA:BB:CC:DD:EE:21"),
            mk_onu("16777482", "AA:BB:CC:DD:EE:22"),
        ];
        db.replace_olt_onus(olt_id, &onus).unwrap();
        for onu in &onus {
            assert!(db.save_onu_device_map(
                olt_id, &onu.idx, Some("dev-ambigu")).unwrap());
        }
        // Sisi modem: ambigu + needs_check + label mapping manual,
        // walau selisih RX kecil.
        let cmp = db.rx_compare_for_device(&dev).unwrap();
        assert!(cmp.ambiguous, "{cmp:?}");
        assert!(cmp.needs_check, "{cmp:?}");
        assert!(cmp.label.contains("pasangan ambigu, perlu mapping manual"),
            "{}", cmp.label);
        // Sisi kedua ONU: sama-sama ambigu + needs_check.
        let bulk = db.rx_compare_bulk_onus(&onus).unwrap();
        for onu in &onus {
            let c = &bulk[&format!("{olt_id}:{}", onu.idx)];
            assert!(c.ambiguous, "{}: {c:?}", onu.idx);
            assert!(c.needs_check, "{}: {c:?}", onu.idx);
            let info = db.olt_device_match(onu).unwrap().unwrap();
            assert_eq!(info["ambiguous"], true, "{info}");
            assert_eq!(info["needs_check"], true, "{info}");
            assert_eq!(info["ambiguous_label"],
                "Pasangan ambigu, perlu mapping manual");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn multi_olt_migrasi_lama_crud_dan_isolasi() {
        // DB bentuk lama 0.1.x: setting olt_* + cache/histori tanpa olt_id.
        let path = std::env::temp_dir().join(format!("rust-acs-multiolt-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '');
                 INSERT INTO settings(key,value) VALUES
                   ('olt_enabled','true'),('olt_host','10.243.48.8'),('olt_port','161'),
                   ('olt_community','komunitas-rahasia'),('olt_poll_secs','240'),
                   ('olt_last_poll_at','2026-12-19T00:00:00Z'),('olt_last_error','timeout lama'),
                   ('rx_alarm_threshold','-26.5');
                 CREATE TABLE olt_onus (idx TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '',
                   mac TEXT NOT NULL DEFAULT '', pon_port INTEGER NOT NULL DEFAULT 0,
                   status TEXT NOT NULL DEFAULT 'offline', rx_power REAL, tx_power REAL,
                   distance_m INTEGER, last_seen TEXT NOT NULL DEFAULT '');
                 INSERT INTO olt_onus VALUES('16777472','ONU-LAMA','AA:BB:CC:DD:EE:01',1,'online',-23.0,2.0,700,'2026-12-19T00:00:00Z');
                 CREATE TABLE olt_history (id INTEGER PRIMARY KEY AUTOINCREMENT, idx TEXT NOT NULL,
                   status TEXT NOT NULL DEFAULT 'offline', rx_power REAL, tx_power REAL,
                   distance_m INTEGER, created_at TEXT NOT NULL DEFAULT '');
                 INSERT INTO olt_history(idx,status,rx_power,tx_power,distance_m,created_at)
                   VALUES('16777472','online',-23.0,2.0,700,'2026-12-19T00:00:00Z');").unwrap();
        }
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let olts = db.list_olts().unwrap();
        assert_eq!(olts.len(), 1, "setting lama harus jadi OLT pertama");
        let first = &olts[0];
        assert_eq!(first.host, "10.243.48.8");
        assert_eq!(first.port, 161);
        assert_eq!(first.community, "komunitas-rahasia", "community tidak boleh hilang");
        assert!(first.polling_enabled);
        assert_eq!(first.poll_secs, 240);
        assert_eq!(first.rx_weak_threshold, -24.0, "ambang lemah SmartOLT sama dengan Dasbor, bukan ambang kritis");
        assert_eq!(first.last_error, "timeout lama");
        assert_eq!(first.profile, "HSGQ_E04ID_50224");
        // Community tidak pernah ikut serialisasi.
        assert!(!serde_json::to_string(first).unwrap().contains("komunitas-rahasia"));
        let onus = db.list_olt_onus(None).unwrap();
        assert_eq!(onus.len(), 1);
        assert_eq!(onus[0].olt_id, first.id);
        assert_eq!(onus[0].olt_name, "OLT Utama");
        assert_eq!(db.olt_history(first.id, "16777472", Some(10)).unwrap().len(), 1);
        drop(db);
        // Idempoten: buka ulang tidak menggandakan OLT.
        let db = Db::open(path.to_str().unwrap()).unwrap();
        assert_eq!(db.list_olts().unwrap().len(), 1);

        // CRUD OLT kedua + idx ONU sama di dua OLT + isolasi replace/hapus.
        let second = db.create_olt(&OltInput { name: "OLT Cabang".into(), host: "10.0.0.9".into(), port: 1161,
            community: Some("rahasia-dua".into()), profile: "generic".into(), polling_enabled: false,
            poll_secs: 600, rx_weak_threshold: -25.0 }).unwrap();
        let onu = |olt_id: i64, name: &str, status: &str| OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "16777472".into(), name: name.into(),
            mac: "AA:BB:CC:DD:EE:02".into(), pon_port: 2, status: status.into(),
            rx_power: Some(-29.0), tx_power: Some(2.0), distance_m: Some(800), last_seen: now_rfc3339() };
        db.replace_olt_onus(second.id, &[onu(second.id, "ONU-CABANG", "offline")]).unwrap();
        assert_eq!(db.list_olt_onus(None).unwrap().len(), 2, "idx sama di OLT berbeda harus coexist");
        assert_eq!(db.list_olt_onus(Some(second.id)).unwrap()[0].olt_name, "OLT Cabang");
        // Update community kosong = pertahankan.
        let upd = db.update_olt(second.id, &OltInput { name: "OLT Cabang 2".into(), host: "10.0.0.9".into(), port: 1161,
            community: Some(String::new()), profile: "generic".into(), polling_enabled: false,
            poll_secs: 600, rx_weak_threshold: -25.0 }).unwrap().unwrap();
        assert_eq!(upd.community, "rahasia-dua");
        // Alarm: OLT kedua polling nonaktif -> tidak alarm walau offline+lemah;
        // OLT pertama sukses segar tetapi ONU-nya online -23 (ambang -26.5) -> bersih.
        db.set_olt_poll_result(first.id, true, "").unwrap();
        db.set_olt_poll_result(second.id, true, "").unwrap();
        assert!(db.alarm_candidates().unwrap().iter().all(|c| !c.kind.starts_with("olt_")));
        // Hapus OLT kedua hanya menghapus cache/historinya.
        assert!(db.delete_olt(second.id).unwrap());
        assert_eq!(db.list_olt_onus(None).unwrap().len(), 1);
        assert!(db.olt_history(second.id, "16777472", Some(10)).unwrap().is_empty());
        assert_eq!(db.list_olts().unwrap().len(), 1);
        // Hapus OLT terakhir lalu restart: tidak bangkit dari setting lama.
        assert!(db.delete_olt(first.id).unwrap());
        drop(db);
        let db = Db::open(path.to_str().unwrap()).unwrap();
        assert!(db.list_olts().unwrap().is_empty(), "OLT terhapus tidak boleh bangkit lagi");
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }


    #[test]
    fn panel_user_migrasi_db_lama_tambah_nama_jabatan() {
        // DB versi lama: panel_users belum punya display_name/title.
        let path = std::env::temp_dir().join(format!("rust-acs-user-migrasi-{}.db", uuid::Uuid::new_v4()));
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE panel_users (
                    username TEXT PRIMARY KEY,
                    role TEXT NOT NULL CHECK(role IN ('admin','teknisi','viewer')),
                    password_hash TEXT NOT NULL,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    created_at TEXT NOT NULL DEFAULT '',
                    updated_at TEXT NOT NULL DEFAULT '');
                 INSERT INTO panel_users(username,role,password_hash,enabled,created_at,updated_at)
                 VALUES('lama@contoh','teknisi','hash-lama',1,'2026-01-01','2026-01-02');",
            ).unwrap();
        }
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let user = db.panel_user("LAMA@CONTOH").unwrap().unwrap();
        assert_eq!(user.username, "lama@contoh");
        assert_eq!(user.display_name, "");
        assert_eq!(user.title, "");
        assert_eq!(user.password_hash, "hash-lama");
        // Buka ulang (migrasi idempoten) lalu hapus username berkarakter khusus.
        drop(db);
        let db = Db::open(path.to_str().unwrap()).unwrap();
        assert_eq!(db.list_panel_users().unwrap().len(), 1);
        assert_eq!(db.delete_panel_user("Lama@Contoh").unwrap(), 1);
        assert!(db.list_panel_users().unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn panel_user_case_insensitive_dan_enqueue_hantu_gagal() {
        let path = std::env::temp_dir().join(format!("rust-acs-test-{}.db", uuid::Uuid::new_v4()));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        assert!(db.upsert_panel_user("Budi", "Budi Santoso", "NOC", "teknisi", Some("rahasia123"), true).unwrap());
        assert!(db.upsert_panel_user("budi", "Budi Santoso", "Owner", "viewer", Some("rahasia456"), true).unwrap());
        assert_eq!(db.list_panel_users().unwrap().len(), 1);
        assert_eq!(db.panel_user("BUDI").unwrap().unwrap().role, "viewer");
        assert!(!db.upsert_panel_user("tidak-ada", "", "", "viewer", None, true).unwrap());
        let hash_before = db.panel_user("budi").unwrap().unwrap().password_hash;
        assert!(db.upsert_panel_user("BUDI", "Budi S.", "Teknisi", "teknisi", None, false).unwrap());
        let edited = db.panel_user("budi").unwrap().unwrap();
        assert_eq!(edited.display_name, "Budi S.");
        assert_eq!(edited.title, "Teknisi");
        assert!(!edited.enabled);
        assert_eq!(edited.password_hash, hash_before, "password kosong harus mempertahankan hash lama");
        assert_eq!(db.delete_panel_user("BUDI").unwrap(), 1);
        assert!(db.enqueue_task("hantu", "reboot", &serde_json::json!({})).is_err());
        assert_eq!(db.delete_task("tidak-ada").unwrap(), 0);
        assert_eq!(db.restore_deleted_device("tidak-ada").unwrap(), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn delete_device_tombstone_dan_orphan_bersih() {
        let path = std::env::temp_dir().join(format!("rust-acs-del-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-del"), &HashMap::new()).unwrap();
        db.save_device_note("dev-del", "catatan").unwrap();
        db.save_device_odp("dev-del", "ODP-1", Some(50)).unwrap();
        assert_eq!(db.delete_device("tidak-ada").unwrap(), 0);
        assert_eq!(db.delete_device("dev-del").unwrap(), 1);
        assert!(db.get_device("dev-del").unwrap().is_none());
        assert!(db.is_deleted_device("dev-del"));
        assert_eq!(db.device_note("dev-del").unwrap(), "");
        assert_eq!(db.device_odp("dev-del").unwrap().odp_name, "");
        assert_eq!(db.list_deleted_devices().unwrap().len(), 1);
        assert_eq!(db.restore_deleted_device("dev-del").unwrap(), 1);
        assert!(!db.is_deleted_device("dev-del"));
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn online_sejak_selaras_uptime_dan_ambang_olt_sama_dasbor_033() {
        let path = std::env::temp_dir().join(format!("rust-acs-033-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // OLT bawaan hasil migrasi memakai ambang lemah Dasbor -24.
        assert_eq!(db.list_olts().unwrap()[0].rx_weak_threshold, -24.0);
        let mut dev = sample_device("dev-033");
        dev.last_inform = now_rfc3339();
        dev.uptime_seconds = 3600;
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        assert_eq!(db.record_status_snapshot().unwrap(), 1);
        let hist = db.status_history("dev-033", Some(10)).unwrap();
        assert_eq!(hist.len(), 1);
        // Periode pertama = kapan ACS pertama mencatat (jujur), walau
        // modem sudah menyala 1 jam; label modem-menyala-sejak di UI
        // yang menyelaraskan dengan uptime.
        let started = OffsetDateTime::parse(&hist[0].started_at, &Rfc3339).unwrap();
        let age = (OffsetDateTime::now_utc() - started).whole_seconds();
        assert!((0..=120).contains(&age), "periode pertama harus mulai sekarang, dapat {age} detik");
        // Modem reboot: uptime turun ke 60 detik, periode dimulai ulang
        // di boot baru dan periode lama ditutup di titik yang sama.
        dev.last_inform = now_rfc3339();
        dev.uptime_seconds = 60;
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        assert_eq!(db.record_status_snapshot().unwrap(), 1);
        let hist = db.status_history("dev-033", Some(10)).unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].status, "online");
        assert_eq!(hist[0].uptime_seconds, 60);
        assert_eq!(hist[1].ended_at, hist[0].started_at);
        let started = OffsetDateTime::parse(&hist[0].started_at, &Rfc3339).unwrap();
        let age = (OffsetDateTime::now_utc() - started).whole_seconds();
        assert!((0..=180).contains(&age), "sesudah reboot online sejak harus ~60 detik lalu, dapat {age}");
        // Snapshot berikutnya tanpa reboot tidak membuat periode baru.
        assert_eq!(db.record_status_snapshot().unwrap(), 0);
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }
    #[test]
    fn durasi_periode_aktor_audit_dan_cari_at_034() {
        let path = std::env::temp_dir().join(format!("rust-acs-034-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mut dev = sample_device("dev-034");
        dev.pppoe_username = "budi.santoso".into();
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        // Pencarian dengan @domain menemukan akun tersimpan tanpa domain.
        let found = db.list_devices_page(&DeviceListQuery { q: Some("budi.santoso@gobes.net".into()), ..Default::default() }).unwrap();
        assert_eq!(found.page.total, 1);
        assert_eq!(db.list_devices(Some("budi.santoso@gobes.net")).unwrap().len(), 1);
        // Periode lama tertutup: durasi = selesai-mulai (2 jam), bukan uptime basi.
        let conn = db.conn();
        let start = (OffsetDateTime::now_utc() - time::Duration::hours(3)).format(&Rfc3339).unwrap();
        let end = (OffsetDateTime::now_utc() - time::Duration::hours(1)).format(&Rfc3339).unwrap();
        conn.execute("INSERT INTO device_status_history(device_id,status,started_at,ended_at,uptime_seconds) VALUES('dev-034','online',?1,?2,60)", params![start, end]).unwrap();
        drop(conn);
        let hist = db.status_history("dev-034", Some(10)).unwrap();
        assert!((hist[0].duration_seconds - 7200).abs() <= 2, "durasi periode lama harus 2 jam, dapat {}", hist[0].duration_seconds);
        // Aktor audit admin utama berlabel jelas.
        assert_eq!(audit_role_label("Cyber", "admin", "Cyber"), "Admin utama");
        assert_eq!(audit_role_label("budi", "teknisi", "Cyber"), "Teknisi");
        assert_eq!(audit_role_label("sari", "admin", "Cyber"), "Admin");
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn audit_dedup_detik_sama_dan_nama_olt_beda_035() {
        let path = std::env::temp_dir().join(format!("rust-acs-035dedup-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // olt_update persis sama dua kali beruntun = satu baris audit.
        db.add_audit_log_role("Cyber", "admin", "olt_update", "1:OLT Utama", "detail sama").unwrap();
        db.add_audit_log_role("Cyber", "admin", "olt_update", "1:OLT Utama", "detail sama").unwrap();
        assert_eq!(db.list_audit_log_page(Some(1), Some(10)).unwrap().total, 1);
        // Detail beda / aktor beda adalah kejadian lain, tetap tercatat.
        db.add_audit_log_role("Cyber", "admin", "olt_update", "1:OLT Utama", "detail lain").unwrap();
        db.add_audit_log_role("budi", "teknisi", "olt_update", "1:OLT Utama", "detail sama").unwrap();
        assert_eq!(db.list_audit_log_page(Some(1), Some(10)).unwrap().total, 3);
        // Login gagal berulang tidak didedup (hitung keamanan).
        db.add_audit_log_role("Cyber", "admin", "login_failed", "panel", "Login gagal dari 10.0.0.9").unwrap();
        db.add_audit_log_role("Cyber", "admin", "login_failed", "panel", "Login gagal dari 10.0.0.9").unwrap();
        assert_eq!(db.list_audit_log_page(Some(1), Some(10)).unwrap().total, 5);

        // Nama OLT MDM6-UKUN-AP cocok MAC dengan PPPoE MDM1-UKUN-AP:
        // cocoknya diakui lewat MAC/serial + peringatan nama beda,
        // tidak dikarang namanya sama.
        let mut dev = sample_device("dev-035nama");
        dev.pppoe_username = "MDM1-UKUN-AP".into();
        dev.serial_number = "SN035NAMA".into();
        dev.wan_mac = "AA:BB:CC:DD:EE:35".into();
        dev.last_inform = now_rfc3339();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "16777499".into(),
            name: "MDM6-UKUN-AP".into(), mac: "AA:BB:CC:DD:EE:35".into(),
            pon_port: 1, status: "online".into(), rx_power: Some(-23.0),
            tx_power: Some(2.0), distance_m: Some(500), last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(olt_id, std::slice::from_ref(&onu)).unwrap();
        let matched = db.olt_device_match(&onu).unwrap().unwrap();
        assert_eq!(matched["id"], "dev-035nama");
        assert_eq!(matched["match_basis"], "mac");
        assert_eq!(matched["name_mismatch"], true);
        let warning = matched["name_warning"].as_str().unwrap();
        assert!(warning.contains("MDM6-UKUN-AP") && warning.contains("MDM1-UKUN-AP"), "{warning}");
        // Nama sama (beda pemisah/@domain saja) dan nama=serial: tanpa peringatan.
        assert!(!onu_name_mismatch("MDM1_UKUN.AP@gobes.net", "MDM1-UKUN-AP", "SN035NAMA", "AA:BB:CC:DD:EE:35", "AA:BB:CC:DD:EE:35"));
        assert!(!onu_name_mismatch("SN035NAMA", "MDM1-UKUN-AP", "SN035NAMA", "AA:BB:CC:DD:EE:35", "AA:BB:CC:DD:EE:35"));
        assert!(onu_name_mismatch("MDM6-UKUN-AP", "MDM1-UKUN-AP", "SN035NAMA", "AA:BB:CC:DD:EE:35", "AA:BB:CC:DD:EE:35"));
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn jeda_olt_tepat_dan_clamp_konsisten() {
        assert_eq!(normalize_olt_poll_secs(30), 60);
        assert_eq!(normalize_olt_poll_secs(300), 300);
        assert_eq!(normalize_olt_poll_secs(999999), 86400);
        let ago = |secs: i64| (OffsetDateTime::now_utc() - time::Duration::seconds(secs)).format(&Rfc3339).unwrap();
        // 300 detik: belum due di 299, due tepat di 300 (bukan 301/360).
        assert!(!olt_poll_due(&ago(299), 300));
        assert!(olt_poll_due(&ago(300), 300));
        // Nilai lama di luar rentang ikut clamp yang sama.
        assert!(!olt_poll_due(&ago(59), 30));
        assert!(olt_poll_due(&ago(60), 30));
        assert!(!olt_cache_stale(Some(59), 30));
        assert!(olt_cache_stale(Some(60), 30));
        assert!(olt_poll_due("", 300));
    }

    #[test]
    fn provision_bootstrap_dan_subjudul_mengikuti_pengaturan() {
        let path = std::env::temp_dir().join(format!("rust-acs-bootstrap-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // Seed baru: subjudul sama dengan sidebar/login, inform 60.
        let settings = db.get_all_settings().unwrap();
        assert_eq!(settings["brand_subtitle"], "Panel pengelola modem pelanggan");
        let boot = db.list_provisions().unwrap().into_iter().find(|x| x.id == "bootstrap").unwrap();
        assert!(boot.script.contains("{value: 60}"), "{}", boot.script);
        // Pengaturan diganti 300: provision bawaan ikut 300, bukan 60.
        let mut items = HashMap::new();
        items.insert("periodic_inform_interval".to_string(), "300".to_string());
        db.save_settings(&items).unwrap();
        let boot = db.list_provisions().unwrap().into_iter().find(|x| x.id == "bootstrap").unwrap();
        assert!(boot.script.contains("{value: 300}"), "{}", boot.script);
        assert!(!boot.script.contains("{value: 60}"), "{}", boot.script);
        // Script bootstrap hasil edit pengguna tidak ditimpa sinkronisasi.
        db.upsert_provision("bootstrap", "// script saya sendiri").unwrap();
        let mut items = HashMap::new();
        items.insert("periodic_inform_interval".to_string(), "180".to_string());
        db.save_settings(&items).unwrap();
        let boot = db.list_provisions().unwrap().into_iter().find(|x| x.id == "bootstrap").unwrap();
        assert_eq!(boot.script, "// script saya sendiri");
        // DB lama: subjudul bawaan lama + provision 60 dengan pengaturan
        // 300 diselaraskan saat dibuka lagi; custom tidak disentuh.
        let mut items = HashMap::new();
        items.insert("brand_subtitle".to_string(), "Pure Rust ACS Server".to_string());
        items.insert("periodic_inform_interval".to_string(), "300".to_string());
        db.save_settings(&items).unwrap();
        db.upsert_provision("bootstrap", &bootstrap_provision_script(60)).unwrap();
        drop(db);
        let db = Db::open(path.to_str().unwrap()).unwrap();
        assert_eq!(db.get_all_settings().unwrap()["brand_subtitle"], "Panel pengelola modem pelanggan");
        let boot = db.list_provisions().unwrap().into_iter().find(|x| x.id == "bootstrap").unwrap();
        assert!(boot.script.contains("{value: 300}"), "{}", boot.script);
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn inform_bersamaan_banyak_tidak_ada_yang_hilang_terkunci() {
        // 227 modem inform nyaris bersamaan: antrean satu penulis +
        // transaksi IMMEDIATE membuat semuanya tersimpan, tanpa
        // gagal "database is locked" dan tanpa spin CPU.
        let path = std::env::temp_dir().join(format!("rust-acs-lock-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let started = std::time::Instant::now();
        let mut handles = Vec::new();
        for i in 0..227 {
            let db = db.clone();
            handles.push(std::thread::spawn(move || {
                let mut params = HashMap::new();
                for j in 0..20 {
                    params.insert(
                        format!("InternetGatewayDevice.DeviceInfo.Param{j}"),
                        (format!("nilai-{i}-{j}"), "xsd:string".to_string()));
                }
                db.upsert_device_inform(&sample_device(&format!("dev-lock-{i}")), &params)
            }));
        }
        for h in handles {
            h.join().unwrap().unwrap();
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(30),
            "227 inform bersamaan terlalu lama: {:?}", started.elapsed());
        assert_eq!(db.list_devices(None).unwrap().len(), 227);
        let (_retries, failures) = db.sqlite_lock_stats();
        assert_eq!(failures, 0);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn inform_menunggu_kunci_penulis_luar_lalu_tersimpan() {
        // Penulis di luar antrean (koneksi lain) memegang kunci
        // tulis sebentar: inform menunggu (busy_timeout/retry),
        // tidak dibuang.
        let path = std::env::temp_dir().join(format!("rust-acs-extlock-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.upsert_device_inform(&sample_device("dev-awal"), &HashMap::new()).unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch("PRAGMA busy_timeout = 10000; BEGIN IMMEDIATE; UPDATE settings SET value=value WHERE key='devices_baseline_at';").unwrap();
        let db2 = db.clone();
        let handle = std::thread::spawn(move || {
            db2.upsert_device_inform(&sample_device("dev-menunggu"), &HashMap::new())
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        raw.execute_batch("COMMIT;").unwrap();
        drop(raw);
        handle.join().unwrap().unwrap();
        assert!(db.get_device("dev-menunggu").unwrap().is_some());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn backup_online_bersamaan_inform_tetap_jalan() {
        // Backup Telegram/update bersamaan inform: salinan utuh
        // dan inform tidak gagal terkunci.
        let path = std::env::temp_dir().join(format!("rust-acs-bkconc-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let backup = std::env::temp_dir().join(format!("rust-acs-bkconc-out-{}-{}.db", std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        for i in 0..50 {
            let mut params = HashMap::new();
            for j in 0..50 {
                params.insert(format!("InternetGatewayDevice.Param{j}"),
                    ("x".repeat(200), "xsd:string".to_string()));
            }
            db.upsert_device_inform(&sample_device(&format!("dev-bk-{i}")), &params).unwrap();
        }
        let db2 = db.clone();
        let dest = backup.to_string_lossy().to_string();
        let handle = std::thread::spawn(move || db2.backup_database(&dest));
        for i in 50..100 {
            db.upsert_device_inform(&sample_device(&format!("dev-bk-{i}")), &HashMap::new()).unwrap();
        }
        handle.join().unwrap().unwrap();
        let copied = Connection::open(&backup).unwrap();
        let count: i64 = copied.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0)).unwrap();
        assert!(count >= 50, "backup hanya {count} perangkat");
        let integrity: String = copied.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(integrity, "ok");
        drop(copied);
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn retry_locked_terbatas_berjitter_tidak_spin() {
        for attempt in 1..=10u32 {
            let d = busy_retry_delay(attempt, "dev-apa-saja");
            assert!(d >= std::time::Duration::from_millis(25));
            assert!(d <= std::time::Duration::from_millis(450),
                "jeda retry {attempt} terlalu lama: {d:?}");
        }
        // Jitter: modem berbeda tidak bangun serentak.
        let delays: std::collections::HashSet<_> = (0..50)
            .map(|i| busy_retry_delay(3, &format!("dev-{i}")))
            .collect();
        assert!(delays.len() > 5);
        assert!(is_sqlite_busy(&anyhow::anyhow!("database is locked")));
        assert!(!is_sqlite_busy(&anyhow::anyhow!("kolom tidak ada")));
    }
}
