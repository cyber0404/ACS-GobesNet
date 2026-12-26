//! GET /api/insights — data Pusat Kendali + Mode TV NOC (0.3.3).
//!
//! Semua angka berasal dari database nyata: devices, device_odp,
//! olt_onus/olts, onu_device_map, rx_history, device_status_history,
//! tasks, faults, audit_log, settings, panel_users, dan folder backups
//! di samping database. Yang tidak diketahui ACS dinyatakan apa adanya:
//! - Isolir: ACS tidak menerima data isolir resmi dari Billing. Angka
//!   Pusat/TV memakai `totals` backend MikroTik (deteksi profil/
//!   address-list, belum terverifikasi Billing), bukan jumlah parsial/
//!   basi per router dari frontend. Total hanya diketahui bila PPPoE
//!   dan voucher sama-sama lengkap+segar dan masuk akal; selain itu
//!   `summary.isolated` = null (bukan 0, bukan jumlah sebagian) dan
//!   `isolated_status.known` = false. Daftar isolir menggabungkan tag
//!   manual ACS + pengguna terdeteksi MikroTik dengan dedup nama
//!   (huruf besar/kecil dan akhiran @domain tidak menggandakan baris).
//! - Populasi OLT/ACS/PPPoE dan sinyal lemah OLT vs ACS adalah
//!   populasi/sumber/ambang berbeda; selisihnya dijelaskan di
//!   `population`/`weak_reconciliation`, bukan dipaksa sama.
//! - Koordinat ODP tidak tersimpan, jadi tidak ada lat/lng karangan;
//!   frontend menggambar peta skema.
//! - Kapasitas PON memakai patokan EPON 1:64 (profil OLT yang ada
//!   HSGQ-E04ID EPON), diberi catatan karena splitter/lisensi nyata
//!   bisa berbeda.
//! - Firmware "lama" = versi lebih tua dari versi terbaru model yang
//!   sama yang benar-benar ada di jaringan ini, bukan klaim vendor.
//! - Restore database tidak punya catatan di ACS (restore manual di
//!   server tidak tercatat), jadi statusnya dinyatakan belum ada data.
//!
//! Keamanan role: endpoint boleh dibaca admin/teknisi/viewer yang sudah
//! login (middleware), tetapi bagian sensitif hanya untuk admin:
//! audit, hasil cek keamanan (mis. kata sandi bawaan), dan status
//! cadangan. Role lain menerima baris info jujur "hanya admin", bukan
//! data aslinya. Kata sandi WiFi/PPPoE, community SNMP, dan isi payload
//! task tidak pernah dikeluarkan.

use super::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const PON_CAPACITY_EPON: i64 = 64;

#[derive(Clone)]
struct DevRow {
    id: String,
    pppoe: String,
    serial: String,
    model: String,
    manufacturer: String,
    product_class: String,
    hardware: String,
    software: String,
    rx: Option<f64>,
    rx_updated_at: String,
    last_inform: String,
    online: bool,
    online_state: String,
    online_label: String,
    online_reason: String,
    wan_mac: String,
    wlan_password: String,
    tags: Vec<String>,
    odp_name: String,
    odp_distance_m: Option<i64>,
}

impl DevRow {
    fn label(&self) -> String {
        if !self.pppoe.trim().is_empty() {
            self.pppoe.trim().to_string()
        } else if !self.serial.trim().is_empty() {
            self.serial.trim().to_string()
        } else {
            self.id.clone()
        }
    }
}

#[derive(Clone)]
struct OnuRow {
    olt_id: i64,
    olt_name: String,
    idx: String,
    name: String,
    mac: String,
    pon_port: i64,
    status: String,
    rx: Option<f64>,
    weak_threshold: f64,
    last_seen: String,
}

fn norm_alnum(v: &str) -> String {
    v.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

/// Kunci dedup pengguna isolir: bagian sebelum `@domain`, hanya
/// alfanumerik, huruf kecil. "Joko@Gobes", "joko", dan "joko." adalah
/// pengguna yang sama; nama berbeda tetap berbeda.
fn isolir_user_key(v: &str) -> String {
    let local = v.trim().split('@').next().unwrap_or("");
    norm_alnum(local).to_lowercase()
}

fn opt_i64(v: &Value) -> Option<i64> {
    v.as_i64()
}

/// Periksa kelompok total MikroTik (aktif, total akun, isolir).
/// Hanya angka yang mustahil yang dibuang jadi belum diketahui
/// (negatif, aktif melebihi total akun, isolir melebihi total akun);
/// angka lain yang masuk akal tetap tampil. Mengembalikan
/// (aktif, total, isolir, alasan-alasan mustahil).
fn sanitize_totals_group(
    label: &str,
    mut active: Option<i64>,
    mut total: Option<i64>,
    mut isolir: Option<i64>,
) -> (Option<i64>, Option<i64>, Option<i64>, Vec<String>) {
    let mut issues = Vec::new();
    for (name, value) in [
        ("aktif", &mut active),
        ("total akun", &mut total),
        ("isolir terdeteksi", &mut isolir),
    ] {
        if let Some(v) = *value {
            if v < 0 {
                issues.push(format!("{label} {name} negatif ({v})"));
                *value = None;
            }
        }
    }
    if let (Some(a), Some(t)) = (active, total) {
        if a > t {
            issues.push(format!("{label} aktif {a} melebihi total akun {t}"));
            active = None;
        }
    }
    if let (Some(i), Some(t)) = (isolir, total) {
        if i > t {
            issues.push(format!("{label} isolir terdeteksi {i} melebihi total akun {t}"));
            isolir = None;
        }
    }
    (active, total, isolir, issues)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Ringkasan klasifikasi pembanding RX untuk hitungan Pusat.
/// Penilaiannya sendiri memakai `crate::rx_compare::evaluate`
/// (backend, satu definisi untuk detail perangkat/ONU/alarm):
/// lemah terkonfirmasi hanya bila dua sumber segar sama-sama
/// <= thresholds.good atau satu sumber segar lemah dua sampel
/// berturut-turut; satu bacaan = belum terkonfirmasi tanpa alarm;
/// selisih pasangan cocok > 1 dB = perlu cek mapping/konektor;
/// sumber basi/hilang dinyatakan jujur. Struct ini hanya memetakan
/// hasil evaluate ke tiga hitungan Pusat/Briefing/Cindy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RxCompareClass {
    confirmed: bool,
    unconfirmed: bool,
    needs_check: bool,
}

fn parse_ts(v: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(v, &Rfc3339).ok()
}

/// Batas bawah waktu sebagai awalan RFC3339 UTC "YYYY-MM-DDTHH:MM:SS"
/// untuk perbandingan string `created_at >= ?1`. Kolom waktu di
/// rx_history/olt_history/faults/tasks/audit_log diisi
/// `now_rfc3339()` (UTC, awalan sama), jadi perbandingan string
/// setara perbandingan waktu sampai ketelitian detik dan bisa
/// memakai indeks (device_id, created_at) dsb. Bentuk lama
/// `julianday(created_at) >= julianday('now', ...)` memaksa SQLite
/// memindai seluruh tabel + menghitung fungsi per baris — di DB
/// asli STB (histori RX 226 modem) itu membuat hitung insights
/// menit-menitan (audit live 0.3.22).
fn cutoff_prefix(now: OffsetDateTime, ago: time::Duration) -> String {
    let dt = now - ago;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

/// Awal hari WIB `days_back` hari sebelum hari WIB berjalan,
/// sebagai awalan RFC3339 UTC. Setara syarat lama
/// `date(created_at,'+7 hours') >= date('now','+7 hours','-29 days')`
/// untuk days_back=29, tetapi bisa memakai indeks created_at.
fn wib_day_cutoff_prefix(now: OffsetDateTime, days_back: i64) -> String {
    let wib_unix = now.unix_timestamp() + 7 * 3600;
    let day_start_wib = wib_unix - wib_unix.rem_euclid(86_400);
    let cutoff_unix = day_start_wib - days_back * 86_400 - 7 * 3600;
    OffsetDateTime::from_unix_timestamp(cutoff_unix)
        .map(|dt| cutoff_prefix(dt, time::Duration::ZERO))
        .unwrap_or_default()
}

fn fmt_duration(secs: i64) -> String {
    let secs = secs.max(0);
    // Durasi persis (kelas bug yang sama dengan riwayat online): jangan
    // dibulatkan ke menit terdekat, 7 menit 47 detik bukan 8 menit.
    if secs < 60 {
        format!("{secs} detik")
    } else if secs < 3600 {
        let m = secs / 60;
        let s = secs % 60;
        if s > 0 { format!("{m} menit {s} detik") } else { format!("{m} menit") }
    } else if secs < 86400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m > 0 { format!("{h} jam {m} menit") } else { format!("{h} jam") }
    } else {
        let d = secs / 86400;
        let h = (secs % 86400) / 3600;
        if h > 0 { format!("{d} hari {h} jam") } else { format!("{d} hari") }
    }
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Kemiripan nama ONU dengan nama PPPoE modem: 0..=1.
/// Menggabungkan jarak ejaan, kemiripan sesudah angka akhir dibuang,
/// dan tumpang-tindih kata. Bukan bukti kecocokan, hanya saran.
struct PreparedName {
    norm: String,
    chars: Vec<char>,
    stripped: String,
    tokens: HashSet<String>,
}

fn prepare_name(name: &str) -> PreparedName {
    let norm = norm_alnum(name).to_lowercase();
    let chars: Vec<char> = norm.chars().take(64).collect();
    let stripped = norm.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let tokens: HashSet<String> = name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(|t| t.to_string())
        .collect();
    PreparedName { norm, chars, stripped, tokens }
}

fn name_similarity_prepared(a: &PreparedName, b: &PreparedName) -> f64 {
    let (a_norm, b_norm) = (&a.norm, &b.norm);
    if a_norm.len() < 4 || b_norm.len() < 4 {
        return 0.0;
    }
    // Pangkas pasangan yang mustahil mencapai ambang saran sebelum
    // Levenshtein: beda panjang besar + tanpa kata bersama + tanpa
    // kandungan + awalan tanpa angka berbeda = skor pasti rendah.
    let len_ratio = a_norm.len().min(b_norm.len()) as f64
        / a_norm.len().max(b_norm.len()) as f64;
    let shared_token = a.tokens.iter().any(|t| b.tokens.contains(t));
    if len_ratio < 0.55 && !shared_token && a.stripped != b.stripped
        && !a_norm.contains(b_norm.as_str()) && !b_norm.contains(a_norm.as_str())
    {
        return 0.0;
    }
    let dist = levenshtein(&a.chars, &b.chars) as f64;
    let mut score = 1.0 - dist / a.chars.len().max(b.chars.len()) as f64;
    if a.stripped.len() >= 5 && a.stripped == b.stripped {
        score = score.max(0.84 + len_ratio * 0.13);
    }
    if a_norm.len().min(b_norm.len()) >= 5
        && (a_norm.contains(b_norm.as_str()) || b_norm.contains(a_norm.as_str()))
    {
        score = score.max(0.55 + len_ratio * 0.4);
    }
    if !a.tokens.is_empty() && !b.tokens.is_empty() {
        let inter = a.tokens.intersection(&b.tokens).count() as f64;
        let union = a.tokens.union(&b.tokens).count() as f64;
        if union > 0.0 {
            score = score.max((inter / union) * 0.75 + score * 0.25);
        }
    }
    score.clamp(0.0, 1.0)
}

fn name_similarity(onu_name: &str, pppoe: &str) -> f64 {
    name_similarity_prepared(&prepare_name(onu_name), &prepare_name(pppoe))
}

/// Banding versi firmware secara natural: V1.0.10 > V1.0.9.
fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let chunks = |s: &str| -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, text)) if *d == digit => text.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    };
    let (ca, cb) = (chunks(a), chunks(b));
    for i in 0..ca.len().max(cb.len()) {
        match (ca.get(i), cb.get(i)) {
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((da, ta)), Some((db, tb))) => {
                let ord = if *da && *db {
                    let na = ta.trim_start_matches('0');
                    let nb = tb.trim_start_matches('0');
                    na.len().cmp(&nb.len()).then_with(|| na.cmp(nb))
                } else {
                    ta.to_lowercase().cmp(&tb.to_lowercase())
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => break,
        }
    }
    Ordering::Equal
}

fn audit_title(action: &str) -> String {
    // Satu definisi label audit dengan daftar audit Pengaturan:
    // kode mentah seperti mikrotik_delete tidak tampil biasa.
    super::audit_action_label(action)
}

/// Samarkan nomor telepon panjang pada target/detail audit.
fn mask_long_digits(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= 10 {
            out.push_str(&run[..4]);
            out.push_str("••••");
            out.push_str(&run[run.len() - 2..]);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_ascii_digit() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

impl Db {
    /// Data Pusat Kendali. `role` = role sesi pemanggil (admin/teknisi/
    /// viewer); `https` = Some(true/false) bila skema permintaan terbaca
    /// dari header proxy, None bila tidak diketahui.
    pub fn insights(&self, role: &str, https: Option<bool>) -> Result<Value> {
        let is_admin = role == "admin";
        // Ringkasan MikroTik dibaca dari snapshot poll terakhir di
        // DB (bukan poll jaringan sinkron) SEBELUM memegang koneksi
        // insights: mikrotik_insights mengambil koneksi pool
        // sendiri, dan memanggilnya sambil memegang koneksi membuat
        // satu hitungan menahan 2–3 koneksi pool sekaligus — saat
        // pool (6) habis oleh pemanggil bersarang, antrean menunggu
        // limpahan 15 detik berulang (audit live 0.3.22).
        let compute_started = std::time::Instant::now();
        let (mut mikrotik_insight, mikrotik_priorities) = self.mikrotik_insights();
        let conn = self.conn();
        let thresholds = rx_thresholds_from_conn(&conn)?;
        let now = OffsetDateTime::now_utc();
        let generated_at = now_rfc3339();
        // Hanya kunci yang dipakai snapshot ini; nilai besar (mis.
        // catatan verifikasi update) tidak ikut dibaca tiap hitung.
        let settings: HashMap<String, String> = {
            let mut stmt = conn.prepare(
                "SELECT key, value FROM settings WHERE key IN \
                 ('backup_auto_enabled','backup_retention_days',\
                  'auth_enabled','admin_pass','admin_user',\
                  'cwmp_auth_enabled','cwmp_auth_pass',\
                  'nbi_auth_enabled','nbi_auth_pass','cr_password')")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut map = HashMap::new();
            for row in rows {
                let (k, v) = row?;
                map.insert(k, v);
            }
            map
        };
        let setting = |key: &str| settings.get(key).map(|v| v.as_str()).unwrap_or("");

        // ---- Modem + ODP ----
        let mut devices: Vec<DevRow> = {
            let sql = format!(
                "SELECT d.id, d.pppoe_username, d.serial_number, d.model_name, d.manufacturer, \
                        d.product_class, d.hardware_version, d.software_version, d.rx_power, \
                        d.rx_updated_at, d.last_inform, CASE WHEN {ONLINE_WINDOW_SQL} THEN 1 ELSE 0 END, \
                        d.wan_mac, d.wlan_password, d.tags, \
                        COALESCE(o.odp_name,''), o.odp_distance_m \
                 FROM devices d LEFT JOIN device_odp o ON o.device_id = d.id \
                 ORDER BY d.id"
            );
            // ONLINE_WINDOW_SQL memakai kolom last_inform tanpa alias;
            // di query ini hanya devices yang punya kolom itu.
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([], |r| {
                let tags_str: String = r.get(14)?;
                Ok(DevRow {
                    id: r.get(0)?,
                    pppoe: r.get(1)?,
                    serial: r.get(2)?,
                    model: r.get(3)?,
                    manufacturer: r.get(4)?,
                    product_class: r.get(5)?,
                    hardware: r.get(6)?,
                    software: r.get(7)?,
                    rx: r.get(8)?,
                    rx_updated_at: r.get(9)?,
                    last_inform: r.get(10)?,
                    online: r.get::<_, i64>(11)? != 0,
                    online_state: String::new(),
                    online_label: String::new(),
                    online_reason: String::new(),
                    wan_mac: r.get(12)?,
                    wlan_password: r.get(13)?,
                    tags: serde_json::from_str(&tags_str).unwrap_or_default(),
                    odp_name: r.get(15)?,
                    odp_distance_m: r.get(16)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        // Satu definisi online backend untuk snapshot ini: inform +
        // bukti PPPoE aktif/ONU online + masa tenggang restart.
        // online + belum_melapor + offline = total, sama dengan
        // stats/daftar/detail/briefing/Cindy.
        let (online_states, online, belum_melapor, offline) = online_states_conn(
            &conn, now.unix_timestamp(), self.started_unix);
        for d in devices.iter_mut() {
            if let Some(info) = online_states.get(&d.id) {
                d.online = info.is_online();
                d.online_state = info.state.clone();
                d.online_label = info.label.clone();
                d.online_reason = info.reason.clone();
            }
        }
        let dev_by_id: HashMap<&str, &DevRow> =
            devices.iter().map(|d| (d.id.as_str(), d)).collect();
        let total = devices.len() as i64;
        let rx_warning = devices
            .iter()
            .filter(|d| d.rx.map(|rx| rx <= thresholds.good && rx > thresholds.alarm).unwrap_or(false))
            .count() as i64;
        let rx_critical = devices
            .iter()
            .filter(|d| d.rx.map(|rx| rx <= thresholds.alarm).unwrap_or(false))
            .count() as i64;
        let weak = rx_warning + rx_critical;
        let rx_unknown = devices.iter().filter(|d| d.rx.is_none()).count() as i64;
        let rx_values: Vec<f64> = devices.iter().filter_map(|d| d.rx).collect();
        let avg_rx = if rx_values.is_empty() {
            Value::Null
        } else {
            json!(round2(rx_values.iter().sum::<f64>() / rx_values.len() as f64))
        };
        let last_inform = devices
            .iter()
            .map(|d| d.last_inform.as_str())
            .filter(|v| !v.is_empty())
            .max()
            .unwrap_or("")
            .to_string();

        // ODP: kelompok modem per nama ODP yang diisi admin/teknisi.
        let mut odp_groups: HashMap<String, Vec<&DevRow>> = HashMap::new();
        let mut without_odp = 0i64;
        for d in &devices {
            let name = d.odp_name.trim();
            if name.is_empty() {
                without_odp += 1;
            } else {
                odp_groups.entry(name.to_string()).or_default().push(d);
            }
        }
        let mut odp_list: Vec<Value> = odp_groups
            .iter()
            .map(|(name, members)| {
                let m_total = members.len() as i64;
                let m_online = members.iter().filter(|d| d.online).count() as i64;
                let m_belum = members.iter()
                    .filter(|d| d.online_state == ONLINE_STATE_BELUM).count() as i64;
                let m_weak = members
                    .iter()
                    .filter(|d| d.rx.map(|rx| rx <= thresholds.good).unwrap_or(false))
                    .count() as i64;
                let m_rx: Vec<f64> = members.iter().filter_map(|d| d.rx).collect();
                json!({
                    "name": name,
                    "total": m_total,
                    "online": m_online,
                    "belum_melapor_sejak_restart": m_belum,
                    "offline": m_total - m_online - m_belum,
                    "weak": m_weak,
                    "avg_rx": if m_rx.is_empty() { Value::Null } else { json!(round2(m_rx.iter().sum::<f64>() / m_rx.len() as f64)) },
                    "weakest_rx": m_rx.iter().cloned().fold(f64::INFINITY, f64::min).is_finite()
                        .then(|| json!(round2(m_rx.iter().cloned().fold(f64::INFINITY, f64::min)))).unwrap_or(Value::Null),
                    "devices": members.iter().map(|d| json!({
                        "device_id": d.id,
                        "name": d.label(),
                        "pppoe_username": d.pppoe,
                        "online": d.online,
                        "online_state": d.online_state,
                        "online_label": d.online_label,
                        "online_reason": d.online_reason,
                        "rx_power": d.rx.map(round2),
                        "odp_distance_m": d.odp_distance_m,
                        "last_inform": d.last_inform,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        odp_list.sort_by(|a, b| {
            let key = |v: &Value| {
                (
                    std::cmp::Reverse(v["offline"].as_i64().unwrap_or(0)),
                    std::cmp::Reverse(v["weak"].as_i64().unwrap_or(0)),
                    std::cmp::Reverse(v["total"].as_i64().unwrap_or(0)),
                )
            };
            key(a).cmp(&key(b)).then_with(|| {
                a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
            })
        });
        let odp_total = odp_list.len() as i64;

        // ---- OLT / ONU ----
        let olts: Vec<OltRecord> = {
            let mut stmt = conn.prepare(&format!("SELECT {OLT_COLUMNS} FROM olts ORDER BY id"))?;
            let rows = stmt.query_map([], map_olt_row)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        let onus: Vec<OnuRow> = {
            let mut stmt = conn.prepare(
                "SELECT o.olt_id, COALESCE(t.name,''), o.idx, o.name, o.mac, o.pon_port, \
                        o.status, o.rx_power, COALESCE(t.rx_weak_threshold, -24.0), o.last_seen \
                 FROM olt_onus o LEFT JOIN olts t ON t.id = o.olt_id \
                 ORDER BY t.name, o.pon_port, o.idx",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(OnuRow {
                    olt_id: r.get(0)?,
                    olt_name: r.get(1)?,
                    idx: r.get(2)?,
                    name: r.get(3)?,
                    mac: r.get(4)?,
                    pon_port: r.get(5)?,
                    status: r.get(6)?,
                    rx: r.get(7)?,
                    weak_threshold: r.get(8)?,
                    last_seen: r.get(9)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        let manual_map: HashMap<(i64, String), String> = {
            let mut stmt = conn.prepare("SELECT olt_id, idx, device_id FROM onu_device_map")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            })?;
            let mut map = HashMap::new();
            for row in rows {
                let (olt_id, idx, device_id) = row?;
                map.insert((olt_id, idx), device_id);
            }
            map
        };

        // Kecocokan modem<->ONU: resolver yang sama persis dengan
        // Perangkat/detail/SmartOLT/Dasbor (satu sumber kebenaran).
        // Ambigu simetris = belum cocok di semua permukaan.
        let excluded: HashSet<(i64, String, String)> = {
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
        let resolution = super::resolve_onu_device_pairs_excluding(
            &devices.iter().map(|d| super::MatchDevice {
                id: d.id.clone(), wan_mac: d.wan_mac.clone(),
                serial: d.serial.clone(), pppoe: d.pppoe.clone(),
            }).collect::<Vec<_>>(),
            &onus.iter().map(|o| super::MatchOnu {
                olt_id: o.olt_id, idx: o.idx.clone(), name: o.name.clone(),
                mac: o.mac.clone(), pon_port: o.pon_port,
            }).collect::<Vec<_>>(),
            &manual_map,
            &{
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
            },
            &excluded,
        );
        let matched_device_ids: HashSet<String> =
            resolution.by_device.keys().cloned().collect();
        let mut matched_pairs: Vec<(&OnuRow, String)> = Vec::new();
        let mut unmatched_onus: Vec<&OnuRow> = Vec::new();
        for onu in &onus {
            match resolution.by_onu.get(&(onu.olt_id, onu.idx.clone())) {
                Some(pair) => matched_pairs.push((onu, pair.device_id.clone())),
                None => unmatched_onus.push(onu),
            }
        }
        let ambiguous_onus = resolution.ambiguous_onus.len() as i64;
        let onu_total = onus.len() as i64;
        let onu_online = onus.iter().filter(|o| o.status == "online").count() as i64;
        let onu_weak = onus
            .iter()
            .filter(|o| o.rx.map(|rx| rx <= o.weak_threshold).unwrap_or(false))
            .count() as i64;
        let onu_critical = onus
            .iter()
            .filter(|o| o.rx.map(|rx| rx <= thresholds.alarm).unwrap_or(false))
            .count() as i64;
        let olt_last_success = olts
            .iter()
            .map(|o| o.last_success_at.as_str())
            .filter(|v| !v.is_empty())
            .max()
            .unwrap_or("")
            .to_string();
        // Kesegaran per OLT: label basi satu definisi dengan rx_compare
        // (max 15 menit / 2x jeda cek), bukan patokan jadwal polling.
        let olt_freshness: Vec<(i64, Option<i64>, bool)> = olts.iter().map(|o| {
            let age = rfc3339_age_secs(&o.last_success_at);
            (o.id, age, super::olt_data_stale(age, o.poll_secs))
        }).collect();
        let olts_stale = olt_freshness.iter().filter(|(_, _, stale)| *stale).count() as i64;
        let olts_fresh = olt_freshness.len() as i64 - olts_stale;
        let olt_oldest_age_secs = olt_freshness.iter().filter_map(|(_, age, _)| *age).max();

        // Saran cocokkan: nama ONU mirip nama PPPoE modem yang belum
        // terpakai ONU lain. Hanya saran, tidak mengubah mapping.
        // Satu modem hanya disarankan ke satu ONU (pasangan skor
        // tertinggi menang), supaya jumlah saran = jumlah baris daftar
        // dan tidak ada modem yang disarankan dobel.
        struct Candidate<'a> {
            score: f64,
            onu: &'a OnuRow,
            device: &'a DevRow,
            tied: bool,
        }
        let mut candidates: Vec<Candidate> = Vec::new();
        for onu in &unmatched_onus {
            if onu.name.trim().is_empty() {
                continue;
            }
            let mut scored: Vec<(f64, &DevRow)> = devices
                .iter()
                .filter(|d| !matched_device_ids.contains(&d.id) && !d.pppoe.trim().is_empty())
                .map(|d| (name_similarity(&onu.name, &d.pppoe), d))
                .filter(|(score, _)| *score >= 0.6)
                .collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            for (i, (score, device)) in scored.iter().take(3).enumerate() {
                let tied = i == 0
                    && scored.get(1).map(|(s2, _)| (*s2 - score).abs() < 0.02).unwrap_or(false);
                candidates.push(Candidate { score: *score, onu, device, tied });
            }
        }
        candidates.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        let mut used_onu: HashSet<(i64, String)> = HashSet::new();
        let mut used_device: HashSet<String> = HashSet::new();
        let mut mapping_suggestions: Vec<Value> = Vec::new();
        for cand in candidates {
            let onu_key = (cand.onu.olt_id, cand.onu.idx.clone());
            if used_onu.contains(&onu_key) || used_device.contains(&cand.device.id) {
                continue;
            }
            used_onu.insert(onu_key);
            used_device.insert(cand.device.id.clone());
            // Skor desimal nyata dari kemiripan nama (1 angka di
            // belakang koma), tidak dibulatkan/dibatasi seragam.
            let confidence = ((cand.score * 1000.0).round() / 10.0).clamp(1.0, 99.9);
            // Jujur: saran ini dari kemiripan, nama TIDAK sama persis
            // (mis. MDM6-UKUN-AP vs MDM1-UKUN-AP) — jangan dikarang sama.
            let mismatch = onu_name_mismatch(&cand.onu.name, &cand.device.pppoe, &cand.device.serial, &cand.device.wan_mac, &cand.onu.mac);
            let name_warning = onu_name_warning(&cand.onu.name, &cand.device.pppoe, mismatch);
            let mut reason = if mismatch {
                format!("Peringatan: {name_warning}. Ini hanya saran kemiripan nama, bukan bukti pelanggan yang sama")
            } else {
                "Nama ONU mirip nama PPPoE modem ini".to_string()
            };
            if cand.tied {
                reason.push_str("; ada modem lain yang sama miripnya, periksa baik-baik");
            }
            mapping_suggestions.push(json!({
                "onu_name": cand.onu.name,
                "mac": cand.onu.mac,
                "olt_id": cand.onu.olt_id,
                "olt_name": cand.onu.olt_name,
                "idx": cand.onu.idx,
                "pon_port": cand.onu.pon_port,
                "onu_status": cand.onu.status,
                "rx_power": cand.onu.rx.map(round2),
                "device_id": cand.device.id,
                "suggested_pppoe": cand.device.pppoe,
                "odp_name": cand.device.odp_name.trim(),
                "confidence": confidence,
                "name_mismatch": mismatch,
                "name_warning": name_warning,
                "reason": reason,
            }));
        }
        // Semua saran dikirim; ringkasan memakai angka yang sama persis
        // dengan panjang daftar ini (satu sumber).
        let suggestions_total = mapping_suggestions.len() as i64;

        // Kapasitas PON per OLT+port dari cache ONU nyata.
        let mut pon_groups: HashMap<(i64, i64), Vec<&OnuRow>> = HashMap::new();
        for onu in &onus {
            if onu.pon_port > 0 {
                pon_groups.entry((onu.olt_id, onu.pon_port)).or_default().push(onu);
            }
        }
        // OLT 4 PON yang polling-nya pernah berhasil: port kosong tetap
        // ditampilkan 0 agar kapasitas terlihat utuh.
        for olt in &olts {
            if olt.profile.contains("E04ID") && !olt.last_success_at.is_empty() {
                for port in 1..=4 {
                    pon_groups.entry((olt.id, port)).or_default();
                }
            }
        }
        let mut pon_capacity: Vec<Value> = pon_groups
            .iter()
            .map(|((olt_id, port), members)| {
                let used = members.len() as i64;
                let p_online = members.iter().filter(|o| o.status == "online").count() as i64;
                let p_weak = members
                    .iter()
                    .filter(|o| o.rx.map(|rx| rx <= o.weak_threshold).unwrap_or(false))
                    .count() as i64;
                // Kritis PON dihitung eksplisit (ambang alarm yang
                // sama dengan modem): weak = lemah non-kritis +
                // kritis, bukan angka lemah saja tanpa rincian.
                let p_critical = members
                    .iter()
                    .filter(|o| o.rx.map(|rx| rx <= thresholds.alarm).unwrap_or(false))
                    .count() as i64;
                let olt = olts.iter().find(|o| o.id == *olt_id);
                let olt_name = olt.map(|o| o.name.clone()).unwrap_or_default();
                let cache_age_secs = olt.and_then(|o| rfc3339_age_secs(&o.last_success_at));
                let poll_secs = olt.map(|o| normalize_olt_poll_secs(o.poll_secs)).unwrap_or(300);
                let cache_stale = olt_cache_stale(cache_age_secs, poll_secs);
                json!({
                    "olt_id": olt_id,
                    "olt_name": olt_name,
                    "port": port,
                    "used": used,
                    "online": p_online,
                    "offline": used - p_online,
                    "weak": p_weak,
                    "critical": p_critical,
                    "weak_non_critical": (p_weak - p_critical).max(0),
                    "weak_note": "RX lemah PON = lemah non-kritis + kritis (ambang kritis sama dengan modem)",
                    "capacity": PON_CAPACITY_EPON,
                    "free": (PON_CAPACITY_EPON - used).max(0),
                    // Persen tidak ditutup 100: 70/64 tampil 109% agar
                    // kelebihan kapasitas terlihat, bukan disembunyikan.
                    "percent": ((used as f64 / PON_CAPACITY_EPON as f64) * 100.0).round(),
                    "status": if used >= PON_CAPACITY_EPON { "penuh" }
                              else if used * 100 >= PON_CAPACITY_EPON * 90 { "hampir_penuh" }
                              else { "cukup" },
                    "last_success_at": olt.map(|o| o.last_success_at.clone()).unwrap_or_default(),
                    "cache_age_secs": cache_age_secs,
                    "poll_secs": poll_secs,
                    "polling_enabled": olt.map(|o| o.polling_enabled).unwrap_or(false),
                    "cache_stale": cache_stale,
                    "capacity_note": "Patokan EPON 1:64; kapasitas nyata tergantung splitter dan lisensi OLT",
                })
            })
            .collect();
        pon_capacity.sort_by(|a, b| {
            a["olt_name"]
                .as_str()
                .unwrap_or("")
                .cmp(b["olt_name"].as_str().unwrap_or(""))
                .then_with(|| a["port"].as_i64().cmp(&b["port"].as_i64()))
        });

        // ---- Firmware lama ----
        let mut fw_groups: HashMap<(String, String, String), HashMap<String, i64>> = HashMap::new();
        let mut fw_unknown = 0i64;
        for d in &devices {
            let version = d.software.trim();
            if version.is_empty() {
                fw_unknown += 1;
                continue;
            }
            let model = if !d.model.trim().is_empty() {
                d.model.trim().to_string()
            } else if !d.product_class.trim().is_empty() {
                d.product_class.trim().to_string()
            } else {
                "Model belum terbaca".to_string()
            };
            *fw_groups
                .entry((d.manufacturer.trim().to_string(), model, d.hardware.trim().to_string()))
                .or_default()
                .entry(version.to_string())
                .or_default() += 1;
        }
        let mut firmware_old: Vec<Value> = Vec::new();
        let mut firmware_old_devices = 0i64;
        for ((manufacturer, model, _hardware), versions) in &fw_groups {
            if versions.len() < 2 {
                continue;
            }
            let latest = versions
                .keys()
                .max_by(|a, b| version_cmp(a, b))
                .cloned()
                .unwrap_or_default();
            let model_total: i64 = versions.values().sum();
            for (version, count) in versions {
                if *version != latest {
                    firmware_old_devices += count;
                    firmware_old.push(json!({
                        "name": model,
                        "model": model,
                        "manufacturer": manufacturer,
                        "firmware": version,
                        "latest": latest,
                        "count": count,
                        "detail": format!("Model {model}: {count} modem versi {version}, dari {model_total} modem model ini; versi terbaru model ini di jaringan ini {latest}."),
                    }));
                }
            }
        }
        firmware_old.sort_by(|a, b| {
            b["count"].as_i64().cmp(&a["count"].as_i64()).then_with(|| {
                a["model"].as_str().unwrap_or("").cmp(b["model"].as_str().unwrap_or(""))
            })
        });
        firmware_old.truncate(20);
        if fw_unknown > 0 {
            firmware_old.push(json!({
                "name": "Versi belum terbaca",
                "model": "",
                "manufacturer": "",
                "firmware": "",
                "latest": "",
                "count": fw_unknown,
                "detail": "Versi perangkat lunak modem ini belum terbaca ACS",
            }));
        }

        // ---- MikroTik: totals backend adalah satu-satunya sumber
        // angka PPPoE/voucher/isolir untuk Pusat Kendali + Mode TV.
        // Frontend tidak boleh menjumlah router sendiri: jumlah parsial
        // (router basi/offline ikut atau terlewat) pernah membuat angka
        // isolir/PPPoE beda antarhalaman. `totals` dari
        // mikrotik_summary sudah null bila ada router aktif yang tidak
        // segar/lengkap; di sini ditambah penjaga angka mustahil dan
        // total isolir aktif/offline yang lengkap. (Bacaan
        // mikrotik_insights-nya sendiri di awal fungsi, sebelum
        // koneksi insights dipegang.)
        let mt_totals = mikrotik_insight["totals"].clone();
        let mut totals_issues: Vec<String> = Vec::new();
        let mut checked_group = |label: &str, prefix: &str| -> (Option<i64>, Option<i64>, Option<i64>) {
            let (active, total, isolir, issues) = sanitize_totals_group(
                label,
                opt_i64(&mt_totals[format!("{prefix}_active")]),
                opt_i64(&mt_totals[format!("{prefix}_total")]),
                opt_i64(&mt_totals[format!("{prefix}_isolir")]),
            );
            // Angka mustahil ditampilkan belum diketahui, bukan angka
            // yang tidak mungkin (mis. aktif > total akun).
            totals_issues.extend(issues);
            (active, total, isolir)
        };
        let (ppp_active_total, ppp_accounts_total, ppp_isolir_total) =
            checked_group("PPPoE", "ppp");
        let (hotspot_active_total, hotspot_accounts_total, hotspot_isolir_total) =
            checked_group("Voucher", "hotspot");
        let ppp_offline_total = match (ppp_accounts_total, ppp_active_total) {
            (Some(t), Some(a)) => Some(t - a),
            _ => None,
        };
        let hotspot_offline_total = match (hotspot_accounts_total, hotspot_active_total) {
            (Some(t), Some(a)) => Some(t - a),
            _ => None,
        };
        // Isolir aktif per jenis hanya bila total isolir jenis itu
        // diketahui DAN semua router aktif melaporkan isolir_active.
        // Satu router tanpa data = belum diketahui, bukan jumlah
        // sebagian router lain. Jumlah yang melebihi total isolir
        // adalah mustahil dan juga ditolak.
        let mt_routers: Vec<Value> = mikrotik_insight["routers"]
            .as_array().cloned().unwrap_or_default();
        let enabled_routers: Vec<&Value> = mt_routers.iter()
            .filter(|r| r["enabled"].as_bool().unwrap_or(false)).collect();
        let mut isolir_active_group = |label: &str, key: &str, total: Option<i64>| -> Option<i64> {
            let total = total?;
            // Utamakan totals backend bila sudah menyediakannya.
            let sum = match opt_i64(&mt_totals[key]) {
                Some(v) => v,
                None => {
                    if enabled_routers.is_empty() {
                        return None;
                    }
                    let mut sum = 0i64;
                    for r in &enabled_routers {
                        sum += opt_i64(&r[key])?;
                    }
                    sum
                }
            };
            if sum < 0 || sum > total {
                totals_issues.push(format!(
                    "{label} isolir aktif {sum} tidak masuk akal terhadap isolir terdeteksi {total}"));
                return None;
            }
            Some(sum)
        };
        let ppp_isolir_active = isolir_active_group("PPPoE", "ppp_isolir_active", ppp_isolir_total);
        let hotspot_isolir_active =
            isolir_active_group("Voucher", "hotspot_isolir_active", hotspot_isolir_total);
        // Total isolir terdeteksi hanya bila kedua jenis lengkap.
        // PPPoE dan voucher tetap dipisah di field masing-masing.
        let isolated_detected = match (ppp_isolir_total, hotspot_isolir_total) {
            (Some(p), Some(h)) => Some(p + h),
            _ => None,
        };
        let isolated_active = match (ppp_isolir_active, hotspot_isolir_active) {
            (Some(p), Some(h)) => Some(p + h),
            _ => None,
        };
        let isolated_offline = match (isolated_detected, isolated_active) {
            (Some(t), Some(a)) => Some(t - a),
            _ => None,
        };
        // Tulis kembali totals yang sudah dijaga + dilengkapi, supaya
        // Pusat/TV yang membaca mikrotik.totals mendapat angka yang
        // sama persis dengan summary di bawah.
        {
            let totals = &mut mikrotik_insight["totals"];
            if !totals.is_object() {
                *totals = json!({});
            }
            totals["ppp_active"] = json!(ppp_active_total);
            totals["ppp_total"] = json!(ppp_accounts_total);
            totals["ppp_offline"] = json!(ppp_offline_total);
            totals["ppp_isolir"] = json!(ppp_isolir_total);
            totals["ppp_isolir_active"] = json!(ppp_isolir_active);
            totals["ppp_isolir_offline"] = json!(match (ppp_isolir_total, ppp_isolir_active) {
                (Some(t), Some(a)) => Some(t - a), _ => None });
            totals["hotspot_active"] = json!(hotspot_active_total);
            totals["hotspot_total"] = json!(hotspot_accounts_total);
            totals["hotspot_offline"] = json!(hotspot_offline_total);
            totals["hotspot_isolir"] = json!(hotspot_isolir_total);
            totals["hotspot_isolir_active"] = json!(hotspot_isolir_active);
            totals["hotspot_isolir_offline"] = json!(match (hotspot_isolir_total, hotspot_isolir_active) {
                (Some(t), Some(a)) => Some(t - a), _ => None });
            totals["isolir_detected"] = json!(isolated_detected);
            totals["isolir_active"] = json!(isolated_active);
            totals["isolir_offline"] = json!(isolated_offline);
            totals["isolir_billing_verified"] = json!(false);
            totals["isolir_source"] =
                json!("Terdeteksi profil/address-list MikroTik, belum terverifikasi Billing");
            totals["totals_issues"] = json!(totals_issues);
        }

        // ---- Isolir: daftar gabungan ter-dedup ----
        // Baris yang sama dari tag manual, profil, address-list,
        // beberapa router, atau akhiran @domain digabung jadi satu
        // baris dengan semua sumbernya. PPPoE dan voucher dipisah:
        // nama sama di kedua layanan adalah dua akun berbeda.
        // Pengguna MikroTik hanya masuk daftar bila total jenisnya
        // lengkap+segar; daftar basi/parsial tidak ditampilkan
        // seolah data sekarang.
        let mut isolated: Vec<Value> = Vec::new();
        let mut isolated_index: HashMap<(String, String), usize> = HashMap::new();
        let mut isolated_manual = 0i64;
        // Modem ACS per kunci PPPoE; kunci ambigu (>1 modem) tidak
        // ditebak pemiliknya.
        let mut device_by_pppoe_key: HashMap<String, Option<&DevRow>> = HashMap::new();
        for d in &devices {
            let key = isolir_user_key(&d.pppoe);
            if key.is_empty() {
                continue;
            }
            match device_by_pppoe_key.get(&key) {
                None => { device_by_pppoe_key.insert(key, Some(d)); }
                Some(_) => { device_by_pppoe_key.insert(key, None); }
            }
        }
        let merge_isolated = |isolated: &mut Vec<Value>,
                                  index: &mut HashMap<(String, String), usize>,
                                  kind: &str, username: &str, source: &str,
                                  device: Option<&DevRow>,
                                  session_active: Option<bool>| {
            let key = (kind.to_string(), isolir_user_key(username));
            if key.1.is_empty() {
                return;
            }
            if let Some(&i) = index.get(&key) {
                let row = &mut isolated[i];
                if let Some(sources) = row["sources"].as_array_mut() {
                    if !sources.iter().any(|v| v.as_str() == Some(source)) {
                        sources.push(json!(source));
                    }
                }
                row["source"] = json!(row["sources"].as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("; "))
                    .unwrap_or_default());
                match (row["session_active"].as_bool(), session_active) {
                    (None, Some(active)) => {
                        row["session_active"] = json!(active);
                        row["session_status"] =
                            json!(if active { "aktif" } else { "offline" });
                    }
                    (Some(old), Some(active)) if old != active => {
                        // Sumber berbeda bertentangan: status sesi
                        // belum diketahui, jangan pilih salah satu.
                        row["session_active"] = Value::Null;
                        row["session_status"] = Value::Null;
                    }
                    _ => {}
                }
                if row["device_id"].is_null() {
                    if let Some(d) = device {
                        row["device_id"] = json!(d.id);
                        row["name"] = json!(d.label());
                        row["pppoe_username"] = json!(d.pppoe);
                        row["odp_name"] = json!(d.odp_name.trim());
                        row["online"] = json!(d.online);
                    }
                }
                return;
            }
            index.insert(key, isolated.len());
            isolated.push(json!({
                "device_id": device.map(|d| json!(d.id)).unwrap_or(Value::Null),
                "name": device.map(|d| d.label()).unwrap_or_else(|| username.trim().to_string()),
                "username": username.trim(),
                "pppoe_username": if kind == "PPPoE" {
                    device.map(|d| d.pppoe.clone()).unwrap_or_else(|| username.trim().to_string())
                } else { String::new() },
                "kind": kind,
                "odp_name": device.map(|d| d.odp_name.trim().to_string()).unwrap_or_default(),
                "online": device.map(|d| json!(d.online)).unwrap_or(Value::Null),
                "session_active": session_active,
                "session_status": session_active.map(|active|
                    if active { "aktif" } else { "offline" }),
                "source": source,
                "sources": [source],
                "since": Value::Null,
                "billing_verified": false,
                "reason": "Terdeteksi MikroTik/tag manual ACS, belum terverifikasi Billing; sebagian bisa masih aktif",
            }));
        };
        for d in &devices {
            let Some(tag) = d.tags.iter()
                .find(|t| crate::mikrotik::isolir_like(t)) else { continue };
            isolated_manual += 1;
            let username = if d.pppoe.trim().is_empty() { d.label() } else { d.pppoe.clone() };
            merge_isolated(&mut isolated, &mut isolated_index, "PPPoE", &username,
                &format!("Tag modem di ACS: {tag}"), Some(d), None);
        }
        for (kind, total_known, users_key, active_key, offline_key) in [
            ("PPPoE", ppp_isolir_total.is_some(), "ppp_isolir_users",
             "ppp_isolir_active_users", "ppp_isolir_offline_users"),
            ("Voucher", hotspot_isolir_total.is_some(), "hotspot_isolir_users",
             "hotspot_isolir_active_users", "hotspot_isolir_offline_users"),
        ] {
            if !total_known {
                continue;
            }
            for r in &enabled_routers {
                let router_name = r["name"].as_str().unwrap_or("MikroTik");
                let source = format!(
                    "Terdeteksi MikroTik {router_name} (profil/address-list), belum terverifikasi Billing");
                let status_keys = |key: &str| -> Option<std::collections::HashSet<String>> {
                    r[key].as_array().map(|rows| rows.iter()
                        .filter_map(|v| v.as_str())
                        .map(isolir_user_key).collect())
                };
                let active_keys = status_keys(active_key);
                let offline_keys = status_keys(offline_key);
                if let Some(users) = r[users_key].as_array() {
                    for user in users.iter().filter_map(|v| v.as_str()) {
                        let device = if kind == "PPPoE" {
                            device_by_pppoe_key.get(&isolir_user_key(user)).copied().flatten()
                        } else { None };
                        let key = isolir_user_key(user);
                        let session_active = match (&active_keys, &offline_keys) {
                            (Some(active), _) if active.contains(&key) => Some(true),
                            (_, Some(offline)) if offline.contains(&key) => Some(false),
                            // Daftar aktif lengkap: nama lain offline.
                            (Some(_), _) => Some(false),
                            // Daftar offline lengkap: nama lain aktif.
                            (_, Some(_)) => Some(true),
                            _ => None,
                        };
                        merge_isolated(&mut isolated, &mut isolated_index,
                            kind, user, &source, device, session_active);
                    }
                }
            }
        }
        isolated.sort_by(|a, b| {
            let rank = |v: &Value| if v["kind"].as_str() == Some("PPPoE") { 0 } else { 1 };
            rank(a).cmp(&rank(b)).then_with(|| {
                a["name"].as_str().unwrap_or("").to_lowercase()
                    .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
            })
        });
        let isolated_known = isolated_detected.is_some();
        let isolated_status = json!({
            // known = total terdeteksi MikroTik lengkap diketahui.
            // Bukan berarti terverifikasi Billing (lihat field di bawah).
            "known": isolated_known,
            "billing_verified": false,
            "partial": true,
            "detected_total": isolated_detected,
            "detected_pppoe": ppp_isolir_total,
            "detected_voucher": hotspot_isolir_total,
            "detected_active": isolated_active,
            "detected_offline": isolated_offline,
            "manual_count": isolated_manual,
            "list_count": isolated.len(),
            "source": if isolated_known {
                json!("Terdeteksi profil/address-list MikroTik, belum terverifikasi Billing")
            } else { Value::Null },
            "note": if isolated_known {
                format!("{} terdeteksi profil/address-list MikroTik (PPPoE {}, voucher {}), belum terverifikasi Billing{}; status isolir resmi ada di Billing dan belum terhubung ke ACS, jadi daftar bisa belum lengkap dan sebagian bisa masih aktif. Daftar di bawah ter-dedup ({} baris{}), jadi jumlah baris bisa beda dari total terdeteksi.",
                    isolated_detected.unwrap_or(0),
                    ppp_isolir_total.unwrap_or(0),
                    hotspot_isolir_total.unwrap_or(0),
                    match (isolated_active, isolated_offline) {
                        (Some(a), Some(o)) => format!(": {a} aktif, {o} offline"),
                        _ => String::new(),
                    },
                    isolated.len(),
                    if isolated_manual > 0 {
                        format!(", termasuk {isolated_manual} tag manual ACS yang digabung bila nama sama")
                    } else { String::new() })
            } else {
                "Total isolir terdeteksi belum diketahui lengkap: data MikroTik belum segar/lengkap atau tidak masuk akal, jadi angka sebagian/basi tidak dijumlahkan. Status isolir resmi ada di Billing dan belum terhubung ke ACS. Daftar kosong/belum lengkap bukan berarti tidak ada pelanggan terisolir.".to_string()
            },
            "totals_issues": totals_issues,
        });

        // ---- Rekonsiliasi populasi + sinyal lemah ----
        // OLT, ACS, dan PPPoE menghitung populasi berbeda, jadi
        // selisihnya dijelaskan dengan angka nyata, bukan dipaksa
        // sama: ONU OLT belum tentu modemnya melapor TR-069 ke ACS,
        // sesi PPPoE bisa ada tanpa inform ACS (dan sebaliknya), dan
        // akun PPPoE total mencakup yang tidak sedang sesi.
        let matched_onus = matched_pairs.len() as i64;
        let matched_devices = matched_device_ids.len() as i64;
        let acs_without_onu = (total - matched_devices).max(0);
        let mut population_notes: Vec<String> = Vec::new();
        if onu_total > 0 || total > 0 {
            population_notes.push(format!(
                "OLT mencatat {onu_total} ONU, ACS mencatat {total} modem (selisih {}): populasi berbeda. {matched_onus} ONU cocok ke modem ACS, {} ONU belum cocok (modemnya bisa belum melapor TR-069 ke ACS atau belum dicocokkan), dan {acs_without_onu} modem ACS belum punya pasangan ONU. Jadi angka OLT dan ACS memang bisa beda dan bukan berarti ada pelanggan hilang.",
                onu_total - total, unmatched_onus.len()));
        }
        match (ppp_active_total, ppp_accounts_total) {
            (Some(active), Some(accounts)) => population_notes.push(format!(
                "PPPoE aktif {active} dari {accounts} akun ({} akun tidak sedang sesi: offline, terisolir, atau cadangan — bukan hilang). PPPoE aktif bisa beda dari modem ACS online ({online}) karena modem bisa ber-sesi PPPoE tanpa melapor ke ACS, atau melapor ke ACS tanpa sesi PPPoE aktif.",
                accounts - active)),
            _ => population_notes.push(
                "PPPoE aktif/total akun belum diketahui lengkap dari MikroTik (belum segar/lengkap atau tidak masuk akal), jadi tidak dibandingkan dengan modem ACS dan tidak ditampilkan sebagai nol.".to_string()),
        }
        // Poll MikroTik gagal sesaat (<2 menit beruntun): angka
        // terakhir tetap masuk total, tetapi wajib berlabel basi
        // beserta umurnya, bukan disebut segar dan bukan offline.
        if mt_totals["data_stale"].as_bool().unwrap_or(false) {
            population_notes.push(format!(
                "Data MikroTik sedang ditahan dari bacaan terakhir (poll gagal sesaat, belum 2 menit beruntun, jadi belum dinyatakan offline): umur data tertua {} detik. Angka PPPoE/voucher/trafik di atas adalah data terakhir itu.",
                mt_totals["max_data_age_secs"].as_i64().unwrap_or(0)));
        }
        // Lemah OLT vs ACS: sumber, ambang, populasi, waktu baca beda.
        let mut olt_thresholds: Vec<f64> = onus.iter().map(|o| o.weak_threshold).collect();
        olt_thresholds.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        olt_thresholds.dedup();
        let (mut weak_both, mut weak_acs_only, mut weak_olt_only,
             mut weak_neither, mut weak_pairs_compared, mut weak_pairs_incomplete) =
            (0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
        for (onu, device_id) in &matched_pairs {
            let dev = dev_by_id.get(device_id.as_str());
            match (dev.and_then(|d| d.rx), onu.rx) {
                (Some(acs_rx), Some(olt_rx)) => {
                    weak_pairs_compared += 1;
                    match (acs_rx <= thresholds.good, olt_rx <= onu.weak_threshold) {
                        (true, true) => weak_both += 1,
                        (true, false) => weak_acs_only += 1,
                        (false, true) => weak_olt_only += 1,
                        (false, false) => weak_neither += 1,
                    }
                }
                _ => weak_pairs_incomplete += 1,
            }
        }

        // ---- Pembanding RX modem vs RX OLT (terkonfirmasi/belum) ----
        // Populasi hitungan baru: pasangan ONU-modem cocok (satu baris
        // per modem; pasangan dobel ke modem yang sama tidak dihitung
        // dua kali) + modem belum punya pasangan ONU + ONU belum cocok
        // ke modem. Jadi totalnya memang bisa beda dari `weak` (modem
        // saja) dan `onu_weak` (ONU saja); definisinya dinyatakan di
        // `rx_compare.definition`, bukan dipaksa sama.
        // Sampel riwayat terakhir+sebelumnya per modem/ONU untuk aturan
        // "sumber sama dua sampel berturut-turut lemah".
        // Sampel terakhir per modem/ONU lewat indeks
        // (device_id, id DESC)/(olt_id, idx, id DESC): window scan
        // histori 2 hari seluruh fleet adalah akar hitung snapshot
        // menit-menitan di STB. Aturan konfirmasi hanya butuh
        // rantai sampel terakhir; 10 cukup dan jujur.
        let cutoff_2d = cutoff_prefix(now, time::Duration::days(2));
        let modem_samples: HashMap<String, Vec<crate::rx_compare::HistorySample>> = {
            let mut map: HashMap<String, Vec<crate::rx_compare::HistorySample>> = HashMap::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT rx_power, created_at FROM rx_history \
                 WHERE device_id = ?1 AND created_at >= ?2 \
                 ORDER BY id DESC LIMIT 10",
            ) {
                for dev in devices.iter().filter(|d| {
                    d.rx.map(|rx| rx <= thresholds.good).unwrap_or(false)
                }) {
                    if let Ok(rows) = stmt.query_map(
                        params![dev.id, cutoff_2d],
                        |r| Ok((r.get::<_, f64>(0)?, r.get::<_, String>(1)?)),
                    ) {
                        let samples: Vec<_> = rows.flatten().map(|(rx, at)| {
                            crate::rx_compare::HistorySample {
                                rx: Some(rx), at_unix: rfc3339_unix(&at),
                            }
                        }).collect();
                        if !samples.is_empty() {
                            map.insert(dev.id.clone(), samples);
                        }
                    }
                }
            }
            map
        };
        let olt_samples: HashMap<(i64, String), Vec<crate::rx_compare::HistorySample>> = {
            let mut map: HashMap<(i64, String), Vec<crate::rx_compare::HistorySample>> = HashMap::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT rx_power, created_at FROM olt_history \
                 WHERE olt_id = ?1 AND idx = ?2 AND created_at >= ?3 \
                 ORDER BY id DESC LIMIT 10",
            ) {
                for onu in onus.iter().filter(|o| {
                    o.rx.map(|rx| rx <= o.weak_threshold).unwrap_or(false)
                }) {
                    if let Ok(rows) = stmt.query_map(
                        params![onu.olt_id, onu.idx, cutoff_2d],
                        |r| Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, String>(1)?)),
                    ) {
                        let samples: Vec<_> = rows.flatten().map(|(rx, at)| {
                            crate::rx_compare::HistorySample {
                                rx, at_unix: rfc3339_unix(&at),
                            }
                        }).collect();
                        if !samples.is_empty() {
                            map.insert((onu.olt_id, onu.idx.clone()), samples);
                        }
                    }
                }
            }
            map
        };
        #[derive(Clone)]
        struct RxCompareRow {
            name: String,
            device_id: Option<String>,
            pppoe: String,
            odp_name: String,
            online: bool,
            onu_name: String,
            olt_name: String,
            pon_port: Option<i64>,
            modem_rx: Option<f64>,
            modem_at: String,
            modem_fresh: bool,
            olt_rx: Option<f64>,
            olt_at: String,
            olt_fresh: bool,
            class: RxCompareClass,
            status: String,
            reason: String,
            ambiguous: bool,
            confirmed_basis: Option<String>,
            confirmation_reason: String,
            needs_check_reason: Option<String>,
            /// Objek rx_compare kontrak backend, untuk render dua
            /// sumber berdampingan di baris prioritas Pusat.
            compare: Value,
        }
        impl RxCompareRow {
            fn diff(&self) -> Option<f64> {
                match (self.modem_rx, self.olt_rx) {
                    (Some(a), Some(b)) => Some((a - b).abs()),
                    _ => None,
                }
            }
            fn classification(&self) -> &'static str {
                if self.class.confirmed {
                    "terkonfirmasi"
                } else if self.class.unconfirmed {
                    "belum_terkonfirmasi"
                } else if self.class.needs_check {
                    "perlu_cek"
                } else if self.modem_rx.is_none() && self.olt_rx.is_none() {
                    "belum_diketahui"
                } else {
                    "aman"
                }
            }
            fn to_json(&self) -> Value {
                json!({
                    "name": self.name,
                    "device_id": self.device_id,
                    "pppoe_username": self.pppoe,
                    "odp_name": self.odp_name,
                    "online": self.online,
                    "onu_name": self.onu_name,
                    "olt_name": self.olt_name,
                    "pon_port": self.pon_port,
                    "rx_modem": self.modem_rx.map(round2),
                    "rx_olt": self.olt_rx.map(round2),
                    "rx_diff_db": self.diff().map(round2),
                    "modem_at": if self.modem_at.is_empty() { Value::Null } else { json!(self.modem_at) },
                    "olt_at": if self.olt_at.is_empty() { Value::Null } else { json!(self.olt_at) },
                    "modem_fresh": self.modem_fresh,
                    "olt_fresh": self.olt_fresh,
                    "classification": self.classification(),
                    "status": self.status,
                    "label": self.reason,
                    "modem_stale": self.modem_rx.is_some() && !self.modem_fresh,
                    "olt_stale": self.olt_rx.is_some() && !self.olt_fresh,
                    "confirmed": self.class.confirmed,
                    "unconfirmed": self.class.unconfirmed,
                    "needs_check": self.class.needs_check,
                    "needs_check_reason": self.needs_check_reason,
                    "ambiguous": self.ambiguous,
                    "ambiguous_label": super::ambiguous_label(self.ambiguous),
                    "confirmed_basis": self.confirmed_basis,
                    "confirmation_reason": self.confirmation_reason,
                    "reason": self.reason,
                    "rx_compare": self.compare,
                })
            }
        }
        let olt_poll_by_id: HashMap<i64, i64> = olts.iter()
            .map(|o| (o.id, normalize_olt_poll_secs(o.poll_secs))).collect();
        let now_unix = now.unix_timestamp();
        let build_row = |name: String,
                         dev: Option<&DevRow>,
                         onu: Option<&OnuRow>|
         -> RxCompareRow {
            // Satu penilai resmi backend (crate::rx_compare): segar
            // modem <= 30 menit, segar OLT <= maks(15 menit, 2x jeda
            // cek OLT asal), dua sampel berturut-turut dalam 24 jam,
            // selisih pasangan cocok > 1 dB perlu cek. Pusat tidak
            // membuat definisi kedua yang bisa bertentangan dengan
            // detail perangkat/ONU dan gating alarm.
            let matched = dev.is_some() && onu.is_some();
            let pair_basis = match (dev, onu) {
                (Some(d), Some(o)) => resolution.by_onu
                    .get(&(o.olt_id, o.idx.clone()))
                    .filter(|p| p.device_id == d.id)
                    .map(|p| p.basis.to_string()),
                _ => None,
            };
            let ambiguous = dev.map(|d| resolution.device_ambiguous(&d.id))
                .unwrap_or(false)
                || onu.map(|o| resolution.onu_ambiguous(o.olt_id, &o.idx))
                    .unwrap_or(false);
            let cmp = crate::rx_compare::evaluate(&crate::rx_compare::RxCompareInput {
                matched,
                match_basis: pair_basis,
                ambiguous,
                modem: dev.map(|d| crate::rx_compare::SourceReading {
                    rx: d.rx,
                    at: d.rx.and_then(|_| {
                        let at = d.rx_updated_at.trim();
                        (!at.is_empty()).then(|| at.to_string())
                    }),
                    at_unix: d.rx.and_then(|_| rfc3339_unix(&d.rx_updated_at)),
                    history: modem_samples.get(&d.id).cloned().unwrap_or_default(),
                }),
                olt: onu.map(|o| crate::rx_compare::OltReading {
                    reading: crate::rx_compare::SourceReading {
                        rx: o.rx,
                        at: o.rx.and_then(|_| {
                            let at = o.last_seen.trim();
                            (!at.is_empty()).then(|| at.to_string())
                        }),
                        at_unix: o.rx.and_then(|_| rfc3339_unix(&o.last_seen)),
                        history: olt_samples
                            .get(&(o.olt_id, o.idx.clone()))
                            .cloned()
                            .unwrap_or_default(),
                    },
                    olt_name: {
                        let n = o.olt_name.trim();
                        (!n.is_empty()).then(|| n.to_string())
                    },
                    onu_name: {
                        let n = o.name.trim();
                        (!n.is_empty()).then(|| n.to_string())
                    },
                    pon_port: (o.pon_port > 0).then_some(o.pon_port),
                    poll_secs: olt_poll_by_id.get(&o.olt_id).copied().unwrap_or(300),
                }),
                weak_threshold: thresholds.good,
                critical_threshold: thresholds.alarm,
                now_unix,
            });
            let confirmed = cmp.weak_confirmed_internal;
            let class = RxCompareClass {
                confirmed,
                unconfirmed: (cmp.modem_weak || cmp.olt_weak) && !confirmed,
                needs_check: cmp.needs_check,
            };
            RxCompareRow {
                name,
                device_id: dev.map(|d| d.id.clone()),
                pppoe: dev.map(|d| d.pppoe.clone()).unwrap_or_default(),
                odp_name: dev.map(|d| d.odp_name.trim().to_string()).unwrap_or_default(),
                online: dev.map(|d| d.online).unwrap_or(false),
                onu_name: onu.map(|o| o.name.clone()).unwrap_or_default(),
                olt_name: onu.map(|o| o.olt_name.clone()).unwrap_or_default(),
                pon_port: onu.map(|o| o.pon_port),
                modem_rx: cmp.modem_rx,
                modem_at: cmp.modem_at.clone().unwrap_or_default(),
                modem_fresh: cmp.modem_rx.is_some() && !cmp.modem_stale,
                olt_rx: cmp.olt_rx,
                olt_at: cmp.olt_at.clone().unwrap_or_default(),
                olt_fresh: cmp.olt_rx.is_some() && !cmp.olt_stale,
                class,
                status: cmp.status.clone(),
                reason: cmp.label.clone(),
                ambiguous: cmp.ambiguous,
                confirmed_basis: cmp.confirmed_basis.clone(),
                confirmation_reason: cmp.confirmation_reason.clone(),
                needs_check_reason: cmp.needs_check_reason.clone(),
                compare: json!(cmp),
            }
        };
        let mut rx_compare_rows: Vec<RxCompareRow> = Vec::new();
        // Satu baris per modem memakai ONU pilihan resolver yang sama
        // dengan sisi modem di Perangkat/detail (urutan tetap), bukan
        // ONU pertama menurut urutan nama di daftar ini.
        let onu_by_key: HashMap<(i64, String), &OnuRow> = onus.iter()
            .map(|o| ((o.olt_id, o.idx.clone()), o)).collect();
        let mut chosen: Vec<(&OnuRow, String)> = resolution.by_device.values()
            .filter_map(|pair| onu_by_key.get(&(pair.olt_id, pair.idx.clone()))
                .map(|onu| (*onu, pair.device_id.clone())))
            .collect();
        chosen.sort_by(|a, b| a.1.cmp(&b.1));
        let duplicate_matched_pairs =
            (matched_pairs.len() as i64 - chosen.len() as i64).max(0);
        for (onu, device_id) in &chosen {
            if let Some(dev) = dev_by_id.get(device_id.as_str()) {
                rx_compare_rows.push(build_row(dev.label(), Some(dev), Some(onu)));
            }
        }
        let rx_compare_pairs = rx_compare_rows.len() as i64;
        let mut rx_compare_modem_only = 0i64;
        for dev in &devices {
            if !matched_device_ids.contains(&dev.id) {
                rx_compare_modem_only += 1;
                rx_compare_rows.push(build_row(dev.label(), Some(dev), None));
            }
        }
        let mut rx_compare_olt_only = 0i64;
        for onu in &unmatched_onus {
            rx_compare_olt_only += 1;
            let name = if onu.name.trim().is_empty() {
                format!("ONU {} PON {}", onu.idx, onu.pon_port)
            } else {
                onu.name.trim().to_string()
            };
            rx_compare_rows.push(build_row(name, None, Some(onu)));
        }
        let rx_weak_confirmed = rx_compare_rows.iter()
            .filter(|r| r.class.confirmed).count() as i64;
        // Rincian kritis dari populasi terkonfirmasi yang sama, agar
        // wording "total (lemah + kritis)" tidak memakai hitungan
        // kritis laporan modem yang populasinya berbeda.
        let rx_critical_confirmed = rx_compare_rows.iter()
            .filter(|r| r.status == "critical_confirmed").count() as i64;
        let rx_weak_unconfirmed = rx_compare_rows.iter()
            .filter(|r| r.class.unconfirmed).count() as i64;
        let rx_needs_check = rx_compare_rows.iter()
            .filter(|r| r.class.needs_check).count() as i64;
        let rx_compare_stale_or_missing = rx_compare_rows.iter()
            .filter(|r| (r.class.confirmed || r.class.unconfirmed || r.class.needs_check)
                && (!r.modem_fresh || !r.olt_fresh))
            .count() as i64;
        // Contoh per kategori: yang paling lemah/selisih terbesar
        // dulu. Perlu-cek memuat SEMUA nama (maks 50; sisanya
        // dinyatakan +N oleh Briefing/Cindy dari hitungan total,
        // bukan hilang diam-diam seperti 7 perlu-cek hanya 5 nama).
        let examples_for = |pick: &dyn Fn(&RxCompareRow) -> bool,
                            key: &dyn Fn(&RxCompareRow) -> f64,
                            limit: usize|
         -> Vec<Value> {
            let mut rows: Vec<&RxCompareRow> =
                rx_compare_rows.iter().filter(|r| pick(r)).collect();
            rows.sort_by(|a, b| key(a).partial_cmp(&key(b))
                .unwrap_or(std::cmp::Ordering::Equal));
            rows.iter().take(limit).map(|r| r.to_json()).collect()
        };
        let weakest_key = |r: &RxCompareRow| {
            [r.modem_rx, r.olt_rx].into_iter().flatten()
                .fold(f64::INFINITY, f64::min)
        };
        let rx_examples_confirmed =
            examples_for(&|r| r.class.confirmed, &weakest_key, 10);
        let rx_examples_unconfirmed =
            examples_for(&|r| r.class.unconfirmed, &weakest_key, 10);
        let rx_examples_needs_check = examples_for(
            &|r| r.class.needs_check,
            // Ambigu (perlu mapping manual) tampil dulu, lalu
            // selisih terbesar.
            &|r| (if r.ambiguous { -1000.0 } else { 0.0 })
                - r.diff().unwrap_or(0.0),
            50,
        );
        // Daftar gabungan untuk Briefing/Cindy: perlu-cek dulu (paling
        // butuh tindakan mapping), lalu terkonfirmasi, lalu belum
        // terkonfirmasi; nama yang sama tidak dobel, maks 10.
        let mut rx_examples_merged: Vec<Value> = Vec::new();
        for row in rx_examples_needs_check.iter()
            .chain(rx_examples_confirmed.iter())
            .chain(rx_examples_unconfirmed.iter())
        {
            let key = format!("{}|{}|{}|{}", row["name"].as_str().unwrap_or(""),
                row["device_id"].as_str().unwrap_or(""),
                row["onu_name"].as_str().unwrap_or(""),
                row["pon_port"].as_i64().unwrap_or(0));
            if rx_examples_merged.iter().any(|v| {
                format!("{}|{}|{}|{}", v["name"].as_str().unwrap_or(""),
                    v["device_id"].as_str().unwrap_or(""),
                    v["onu_name"].as_str().unwrap_or(""),
                    v["pon_port"].as_i64().unwrap_or(0)) == key
            }) {
                continue;
            }
            rx_examples_merged.push(row.clone());
            if rx_examples_merged.len() >= 50 {
                break;
            }
        }
        let fmt_dbm = |v: f64| format!("{v:.1}").replace('.', ",");
        let rx_compare_definition = format!(
            "Lemah = RX <= {} dBm (ambang lemah yang sama untuk modem dan OLT). Terkonfirmasi hanya bila RX modem dan RX OLT sama-sama lemah dan segar, atau satu sumber lemah dua sampel berturut-turut dengan sampel terakhir segar. Satu bacaan lemah = belum terkonfirmasi, bukan alarm. Selisih RX modem vs RX OLT pada pasangan cocok > 1 dB = perlu cek mapping/konektor; pasangan ambigu juga masuk perlu cek dan perlu mapping manual, dan tidak mengonfirmasi antar sumber. Segar: data modem <= 30 menit, data OLT <= maks(15 menit, 2x jeda cek OLT). Bacaan basi/hilang dinyatakan apa adanya dan tidak mengonfirmasi. Populasi: {rx_compare_pairs} pasangan ONU-modem cocok + {rx_compare_modem_only} modem belum berpasangan ONU + {rx_compare_olt_only} ONU belum cocok ke modem.",
            fmt_dbm(thresholds.good));
        let rx_compare = json!({
            "threshold_dbm": thresholds.good,
            "diff_threshold_db": 1.0,
            "rx_weak_confirmed": rx_weak_confirmed,
            "rx_critical_confirmed": rx_critical_confirmed,
            "rx_weak_unconfirmed": rx_weak_unconfirmed,
            "rx_needs_check": rx_needs_check,
            "compared_pairs": rx_compare_pairs,
            "modem_only": rx_compare_modem_only,
            "olt_only": rx_compare_olt_only,
            "duplicate_matched_pairs": duplicate_matched_pairs,
            "ambiguous_devices": resolution.ambiguous_devices.len() as i64,
            "ambiguous_onus": ambiguous_onus,
            "stale_or_missing_among_flagged": rx_compare_stale_or_missing,
            "definition": rx_compare_definition,
            "note": format!(
                "Sinyal lemah/kritis terkonfirmasi total {rx_weak_confirmed} ({} lemah + {rx_critical_confirmed} kritis) • belum terkonfirmasi {rx_weak_unconfirmed} • perlu cek mapping/konektor {rx_needs_check} (selisih >1 dB atau pasangan ambigu). Yang belum terkonfirmasi bukan alarm; yang perlu cek, periksa mapping/konektor dulu sebelum menyimpulkan kabel pelanggan rusak.", rx_weak_confirmed - rx_critical_confirmed),
            "examples_confirmed": rx_examples_confirmed,
            "examples_unconfirmed": rx_examples_unconfirmed,
            "examples_needs_check": rx_examples_needs_check,
            "examples": rx_examples_merged,
        });
        let weak_note = format!(
            "Sinyal lemah ACS {weak} modem (laporan modem ke ACS, RX <= {} dBm, termasuk {rx_critical} kritis <= {} dBm) vs lemah OLT {onu_weak} ONU (bacaan OLT, ambang {} dBm): sumber, ambang, populasi, dan waktu bacanya berbeda, jadi angkanya memang bisa beda. {rx_unknown} modem ACS RX-nya belum terbaca dan tidak dihitung lemah. Pada {weak_pairs_compared} pasangan ONU-modem cocok yang RX-nya terbaca dua-duanya: {weak_both} lemah di keduanya, {weak_acs_only} hanya lemah laporan modem, {weak_olt_only} hanya lemah bacaan OLT. Pembanding RX modem vs RX OLT (ambang lemah sama {} dBm untuk dua sumber): terkonfirmasi {rx_weak_confirmed}, belum terkonfirmasi {rx_weak_unconfirmed} (bukan alarm), perlu cek mapping/konektor {rx_needs_check} (selisih >1 dB atau pasangan ambigu).",
            fmt_dbm(thresholds.good), fmt_dbm(thresholds.alarm),
            if olt_thresholds.is_empty() { "belum diketahui".to_string() }
            else { olt_thresholds.iter().map(|v| fmt_dbm(*v)).collect::<Vec<_>>().join("/") },
            fmt_dbm(thresholds.good));
        let weak_reconciliation = json!({
            "acs_weak": weak,
            "acs_warning": rx_warning,
            "acs_critical": rx_critical,
            "acs_rx_unknown": rx_unknown,
            "acs_threshold_dbm": thresholds.good,
            "acs_critical_threshold_dbm": thresholds.alarm,
            "acs_source": "Laporan modem ke ACS (TR-069)",
            "olt_weak": onu_weak,
            "olt_thresholds_dbm": olt_thresholds,
            "olt_source": "Bacaan RX ONU oleh OLT (SmartOLT)",
            "matched_pairs_compared": weak_pairs_compared,
            "matched_pairs_incomplete": weak_pairs_incomplete,
            "weak_both": weak_both,
            "weak_acs_only": weak_acs_only,
            "weak_olt_only": weak_olt_only,
            "weak_neither": weak_neither,
            "rx_weak_confirmed": rx_weak_confirmed,
            "rx_critical_confirmed": rx_critical_confirmed,
            "rx_weak_unconfirmed": rx_weak_unconfirmed,
            "rx_needs_check": rx_needs_check,
            "note": weak_note,
        });
        population_notes.push(weak_note);
        population_notes.push(format!(
            "Online/offline beda sumber: ACS {online} online, {offline} offline, {belum_melapor} belum melapor sejak restart (dari laporan modem TR-069 terakhir); OLT {onu_online} dari {onu_total} ONU online (dari bacaan OLT). Modem bisa online di OLT tetapi belum melapor ke ACS, jadi angka offline ACS bukan berarti ONU mati di OLT. Alarm lemah utama memakai OLT sebagai pembanding; lemah laporan modem yang belum terkonfirmasi OLT dibedakan dan bukan alarm utama."));
        let population = json!({
            "acs": {
                "devices": total, "online": online,
                "belum_melapor_sejak_restart": belum_melapor,
                "offline": offline,
                "weak": weak, "rx_unknown": rx_unknown,
                "devices_without_matched_onu": acs_without_onu,
            },
            "olt": {
                "onus": onu_total, "online": onu_online,
                "offline": onu_total - onu_online, "weak": onu_weak,
                "matched_onus": matched_onus,
                "unmatched_onus": unmatched_onus.len(),
                "ambiguous_onus": ambiguous_onus,
                "matched_devices": matched_devices,
            },
            "pppoe": {
                "active": ppp_active_total,
                "accounts_total": ppp_accounts_total,
                "accounts_offline": ppp_offline_total,
                "isolir_detected": ppp_isolir_total,
                "isolir_active": ppp_isolir_active,
                "fresh": mt_totals["ppp_fresh"].as_bool().unwrap_or(false),
                "usable": mt_totals["ppp_usable"].as_bool().unwrap_or(false),
                "stale": mt_totals["ppp_stale"].as_bool().unwrap_or(false),
                "data_age_secs": mt_totals["max_data_age_secs"],
            },
            "voucher": {
                "active": hotspot_active_total,
                "accounts_total": hotspot_accounts_total,
                "accounts_offline": hotspot_offline_total,
                "isolir_detected": hotspot_isolir_total,
                "isolir_active": hotspot_isolir_active,
                "fresh": mt_totals["hotspot_fresh"].as_bool().unwrap_or(false),
                "usable": mt_totals["hotspot_usable"].as_bool().unwrap_or(false),
                "stale": mt_totals["hotspot_stale"].as_bool().unwrap_or(false),
                "data_age_secs": mt_totals["max_data_age_secs"],
            },
            "differences": {
                "olt_onus_minus_acs_devices": onu_total - total,
                "ppp_active_minus_acs_online":
                    ppp_active_total.map(|a| a - online),
                "acs_weak_minus_olt_weak": weak - onu_weak,
            },
            "totals_issues": totals_issues,
            "notes": population_notes,
        });

        // ---- Hitungan fault/task ----
        // Antrean satu sumber yang sama dengan Dasbor/ACS/Pengaturan/Briefing.
        let queue = task_queue_counts_conn(&conn)?;
        let (faults_total, faults_24h, failed_tasks_24h, stale_pending): (i64, i64, i64, i64) =
            conn.query_row(
                "SELECT (SELECT COUNT(*) FROM faults), \
                        (SELECT COUNT(*) FROM faults WHERE created_at >= ?1), \
                        (SELECT COUNT(*) FROM tasks WHERE status='failed' AND updated_at >= ?1), \
                        (SELECT COUNT(*) FROM tasks WHERE status='pending' AND created_at < ?2)",
                params![
                    cutoff_prefix(now, time::Duration::days(1)),
                    cutoff_prefix(now, time::Duration::hours(1))
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;

        // ---- Cadangan (info aman, tanpa path server) ----
        let backup_dir = std::path::Path::new(&self.inner.path)
            .parent()
            .map(|p| p.join("backups"))
            .unwrap_or_else(|| std::path::PathBuf::from("backups"));
        let mut backup_files: Vec<(String, u64, i64)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&backup_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let is_part = name.rsplit(".part").next()
                    .map(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
                    .unwrap_or(false);
                if !name.starts_with("gobesnet-acs-")
                    || !(name.ends_with(".db") || name.ends_with(".db.gz") || is_part) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    backup_files.push((name, meta.len(), modified));
                }
            }
        }
        backup_files.sort_by(|a, b| b.2.cmp(&a.2));
        // Bawaan backup Telegram aktif 00.00 WIB (Imam 2026-12-25).
        let backup_auto = setting("telegram_backup_enabled") != "false";
        let backup_retention: i64 =
            setting("backup_retention_days").trim().parse().unwrap_or(14);
        let last_download: String = conn
            .query_row(
                "SELECT COALESCE(MAX(created_at),'') FROM audit_log WHERE action='download_backup'",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let ts_of = |secs: i64| -> String {
            OffsetDateTime::from_unix_timestamp(secs)
                .map(|dt| dt.format(&Rfc3339).unwrap_or_default())
                .unwrap_or_default()
        };
        let backup = if !is_admin {
            json!({
                "status": "Hanya admin yang bisa melihat status cadangan",
                "items": [],
            })
        } else {
            let (last_at, last_size, last_name, next_at) = match backup_files.first() {
                Some((name, size, modified)) => (
                    json!(ts_of(*modified)),
                    json!(*size),
                    json!(name),
                    if backup_auto {
                        json!(ts_of(modified + 86400))
                    } else {
                        Value::Null
                    },
                ),
                None => (
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    if backup_auto {
                        json!("segera, dicek tiap menit")
                    } else {
                        Value::Null
                    },
                ),
            };
            json!({
                "last_backup_at": last_at,
                "size_bytes": last_size,
                "filename": last_name,
                "status": if backup_files.is_empty() {
                    if backup_auto { "Backup Telegram harian aktif, menunggu token/chat atau jadwal pertama" }
                    else { "Belum ada cadangan otomatis di server; unduh manual berkala" }
                } else if backup_auto {
                    "Backup Telegram harian aktif; lokal dirotasi ketat sesudah terkirim"
                } else {
                    "Otomatis nonaktif; cadangan terakhir dari unduhan/buatan manual"
                },
                "auto_enabled": backup_auto,
                "retention_days": backup_retention,
                "next_backup_at": next_at,
                "last_download_at": if last_download.is_empty() { Value::Null } else { json!(last_download) },
                "last_restore_at": Value::Null,
                "restore_status": "Belum pernah — belum ada catatan restore di ACS (restore manual di server tidak tercatat)",
                "download_url": "/api/backup.db",
                "items": backup_files.iter().take(5).map(|(name, size, modified)| json!({
                    "filename": name,
                    "size_bytes": size,
                    "created_at": ts_of(*modified),
                })).collect::<Vec<_>>(),
            })
        };
        let backup_age_secs: Option<i64> = backup_files
            .first()
            .map(|(_, _, modified)| now.unix_timestamp() - modified);

        // ---- Keamanan ----
        let security = if !is_admin {
            vec![json!({
                "key": "admin_only",
                "label": "Pemeriksaan keamanan",
                "detail": "Hanya admin yang bisa melihat hasil cek keamanan",
            })]
        } else {
            let mut rows: Vec<Value> = Vec::new();
            let mut push = |key: &str, label: &str, state: &str, detail: String| {
                // Bentuk disesuaikan parser pusat.js: ok=true -> Aman,
                // ok=false -> Perlu cek, status=danger (tanpa ok) ->
                // bahaya, tanpa keduanya -> Info.
                let mut row = json!({ "key": key, "label": label, "detail": detail });
                match state {
                    "ok" => row["ok"] = json!(true),
                    "warn" => row["ok"] = json!(false),
                    "danger" => row["status"] = json!("danger"),
                    _ => {}
                }
                rows.push(row);
            };
            let auth_enabled = setting("auth_enabled") != "false";
            push(
                "auth_enabled",
                "Login panel",
                if auth_enabled { "ok" } else { "danger" },
                if auth_enabled {
                    "Panel meminta login".into()
                } else {
                    "Login panel nonaktif: siapa pun yang bisa membuka panel dapat mengubah pengaturan".into()
                },
            );
            let admin_pass = setting("admin_pass");
            let admin_pass_default = admin_pass.is_empty() || admin_pass == "admin123";
            push(
                "admin_password_changed",
                "Kata sandi admin",
                if admin_pass_default { "danger" } else { "ok" },
                if admin_pass_default {
                    "Kata sandi admin masih bawaan pabrik, segera ganti di Pengaturan".into()
                } else {
                    "Kata sandi admin bukan bawaan pabrik".into()
                },
            );
            for (key, enable_key, pass_key, label) in [
                ("cwmp_auth", "cwmp_auth_enabled", "cwmp_auth_pass", "Login jalur modem (CWMP)"),
                ("nbi_auth", "nbi_auth_enabled", "nbi_auth_pass", "Login jalur aplikasi (NBI)"),
            ] {
                let enabled = setting(enable_key) == "true";
                let pass = setting(pass_key);
                let (state, detail) = if !enabled {
                    ("warn", "Jalur ini belum meminta login".to_string())
                } else if pass.is_empty() || pass == "acs123" {
                    ("danger", "Login aktif tetapi kata sandinya masih bawaan".to_string())
                } else {
                    ("ok", "Login aktif dengan kata sandi sendiri".to_string())
                };
                push(key, label, state, detail);
            }
            let cr_pass = setting("cr_password");
            push(
                "cr_password",
                "Kata sandi Connection Request",
                if cr_pass.is_empty() || cr_pass == "acs123" { "warn" } else { "ok" },
                if cr_pass.is_empty() || cr_pass == "acs123" {
                    "Masih bawaan; modem yang memakai kata sandi ini bisa dipanggil pihak lain di jaringan yang sama".into()
                } else {
                    "Sudah diganti dari bawaan".into()
                },
            );
            match https {
                Some(true) => push("https", "HTTPS panel", "ok",
                    "Permintaan ini datang lewat HTTPS (menurut header proxy)".into()),
                Some(false) => push("https", "HTTPS panel", "warn",
                    "Permintaan ini datang lewat HTTP biasa; gunakan alamat HTTPS panel".into()),
                None => push("https", "HTTPS panel", "info",
                    "Tidak terbaca dari server; panel lokal berjalan HTTP dan HTTPS biasanya dari tunnel/proxy di depannya".into()),
            }
            let (users_total, users_enabled, admins_enabled): (i64, i64, i64) = conn.query_row(
                "SELECT COUNT(*), COALESCE(SUM(enabled),0), \
                        COALESCE(SUM(CASE WHEN enabled=1 AND role='admin' THEN 1 ELSE 0 END),0) \
                 FROM panel_users",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let main_admin_name = setting("admin_user");
            let main_admin_name = if main_admin_name.trim().is_empty() { "admin".to_string() } else { main_admin_name.to_string() };
            push(
                "panel_users",
                "Pengguna panel",
                "info",
                format!("Admin utama {main_admin_name} aktif, ditambah {users_enabled} pengguna tambahan aktif dari {users_total} terdaftar ({admins_enabled} di antaranya admin tambahan)"),
            );
            let (login_failed_24h, login_locked_24h, login_last_at): (i64, i64, String) = conn.query_row(
                "SELECT COALESCE(SUM(CASE WHEN action='login_failed' THEN 1 ELSE 0 END),0), \
                        COALESCE(SUM(CASE WHEN action='login_locked' THEN 1 ELSE 0 END),0), \
                        COALESCE(MAX(CASE WHEN action IN ('login_failed','login_locked') THEN created_at END),'') \
                 FROM audit_log WHERE created_at >= ?1",
                params![cutoff_prefix(now, time::Duration::days(1))],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let login_last_wib = super::format_wib_human(&login_last_at)
                .unwrap_or_else(|| "jam belum diketahui".into());
            push(
                "failed_logins",
                "Percobaan login gagal 24 jam terakhir",
                if login_locked_24h > 0 {
                    "danger"
                } else if login_failed_24h > 0 {
                    "warn"
                } else {
                    "ok"
                },
                if login_failed_24h + login_locked_24h == 0 {
                    "Tidak ada login gagal tercatat".into()
                } else {
                    format!("{login_failed_24h} gagal, {login_locked_24h} sampai terkunci sementara; terakhir {login_last_wib}")
                },
            );
            let common_weak = [
                "12345678", "123456789", "password", "admin123", "87654321",
                "qwerty123", "11111111", "00000000", "gobesnet", "internet",
            ];
            let wifi_readable = devices.iter().filter(|d| !d.wlan_password.is_empty()).count();
            let wifi_weak = devices
                .iter()
                .filter(|d| {
                    let p = d.wlan_password.trim();
                    !p.is_empty()
                        && (p.chars().count() < 8
                            || common_weak.contains(&p.to_lowercase().as_str()))
                })
                .count();
            // Label "Aman" hanya bila cakupan bacaan cukup besar;
            // terbaca sedikit = belum diketahui untuk modem lain.
            let wifi_coverage_ok = total > 0 && (wifi_readable as i64) * 2 >= total;
            push(
                "weak_wifi_password",
                "Kata sandi WiFi lemah",
                if wifi_weak > 0 {
                    "warn"
                } else if wifi_coverage_ok {
                    "ok"
                } else {
                    "info"
                },
                if wifi_weak > 0 {
                    format!("{wifi_weak} dari {wifi_readable} modem yang kata sandi WiFi-nya terbaca ACS (dari {total} modem) memakai kata sandi lemah/umum")
                } else if wifi_coverage_ok {
                    format!("Tidak ada kata sandi lemah di {wifi_readable} dari {total} modem yang terbaca ACS")
                } else {
                    format!("Belum diketahui untuk semua modem: baru {wifi_readable} dari {total} modem yang kata sandi WiFi-nya terbaca ACS, dan di yang terbaca tidak ada yang lemah")
                },
            );
            let (backup_state, backup_detail) = match backup_age_secs {
                Some(age) if age <= 2 * 86400 => (
                    "ok",
                    format!("Cadangan otomatis terakhir {} lalu", fmt_duration(age)),
                ),
                Some(age) => (
                    "warn",
                    format!("Cadangan otomatis terakhir sudah {} lalu", fmt_duration(age)),
                ),
                None => (
                    "warn",
                    "Belum ada cadangan otomatis di server".to_string(),
                ),
            };
            push("backup_recent", "Cadangan data", backup_state, backup_detail);
            rows
        };

        // ---- Prioritas hari ini ----
        let mut priorities: Vec<(i64, Value)> = Vec::new();
        // Gugus ODP: banyak modem satu ODP offline bersamaan.
        for odp in &odp_list {
            let m_total = odp["total"].as_i64().unwrap_or(0);
            let m_offline = odp["offline"].as_i64().unwrap_or(0);
            if m_offline >= 3 || (m_total >= 4 && m_offline * 2 >= m_total && m_offline > 0) {
                let level = if m_offline >= 5 || (m_total >= 4 && m_offline == m_total) {
                    "kritis"
                } else {
                    "sedang"
                };
                priorities.push((
                    if level == "kritis" { 100 } else { 80 },
                    json!({
                        "kind": "odp_offline_cluster",
                        "level": level,
                        "title": format!("ODP {}: {m_offline} dari {m_total} modem offline", odp["name"].as_str().unwrap_or("")),
                        "detail": "Banyak modem satu ODP mati bersamaan; cek ODP dan jalur bersamanya dulu sebelum ke rumah pelanggan",
                        "odp_name": odp["name"],
                    }),
                ));
            }
        }
        // Modem offline terlama.
        let mut offline_devices: Vec<&DevRow> = devices.iter()
            .filter(|d| d.online_state == ONLINE_STATE_OFFLINE).collect();
        offline_devices.sort_by(|a, b| a.last_inform.cmp(&b.last_inform));
        for d in offline_devices.iter().take(8) {
            let age = parse_ts(&d.last_inform)
                .map(|dt| (now - dt).whole_seconds())
                .filter(|s| *s >= 0);
            let (level, score, detail) = match age {
                Some(secs) if secs >= 86400 => (
                    "kritis",
                    90,
                    format!("Tidak melapor sejak {} lalu", fmt_duration(secs)),
                ),
                Some(secs) if secs >= 3600 => (
                    "sedang",
                    70,
                    format!("Tidak melapor sejak {} lalu", fmt_duration(secs)),
                ),
                Some(secs) => (
                    "rendah",
                    40,
                    format!("Baru tidak melapor {} lalu", fmt_duration(secs)),
                ),
                None => (
                    "sedang",
                    65,
                    "Belum pernah melapor / waktu inform tidak terbaca".to_string(),
                ),
            };
            priorities.push((
                score,
                json!({
                    "kind": "device_offline",
                    "level": level,
                    "title": format!("{} offline", d.label()),
                    "detail": detail,
                    "device_id": d.id,
                    "pppoe_username": d.pppoe,
                    "odp_name": d.odp_name.trim(),
                    "rx_power": d.rx.map(round2),
                    "last_inform": d.last_inform,
                }),
            ));
        }
        // Sinyal lemah: prioritas utama HANYA yang terkonfirmasi
        // (dua sumber segar sama-sama lemah, atau satu sumber lemah
        // dua sampel berturut-turut). Yang belum terkonfirmasi masuk
        // catatan gabungan terpisah level rendah, bukan alarm per
        // modem. Selisih > 1 dB masuk catatan perlu cek
        // mapping/konektor. Prioritas lain tidak dihilangkan.
        let fmt_rx2 = |v: Option<f64>| match v {
            Some(v) => format!("{} dBm", format!("{v:.2}").replace('.', ",")),
            None => "belum terbaca".to_string(),
        };
        let mut confirmed_listed = 0i64;
        for row in rx_compare_rows.iter().filter(|r| r.class.confirmed && r.online) {
            confirmed_listed += 1;
            let weakest = [row.modem_rx, row.olt_rx].into_iter().flatten()
                .fold(f64::INFINITY, f64::min);
            let critical = weakest <= thresholds.alarm;
            priorities.push((
                if critical { 85 } else { 55 },
                json!({
                    "kind": if critical { "rx_critical" } else { "rx_weak" },
                    "level": if critical { "kritis" } else { "sedang" },
                    "title": format!("Sinyal {} lemah terkonfirmasi{}", row.name,
                        if critical { " (kritis)" } else { "" }),
                    "detail": format!(
                        "RX modem {} • RX OLT {}{}; {}. Cek kabel, konektor, dan ODP",
                        fmt_rx2(row.modem_rx), fmt_rx2(row.olt_rx),
                        row.diff().map(|d| format!(" • selisih {} dB",
                            format!("{d:.2}").replace('.', ","))).unwrap_or_default(),
                        row.reason),
                    "device_id": row.device_id,
                    "pppoe_username": row.pppoe,
                    "odp_name": row.odp_name,
                    "rx_power": row.modem_rx.map(round2),
                    "rx_modem": row.modem_rx.map(round2),
                    "rx_olt": row.olt_rx.map(round2),
                    "rx_diff_db": row.diff().map(round2),
                    "modem_at": if row.modem_at.is_empty() { Value::Null } else { json!(row.modem_at) },
                    "olt_at": if row.olt_at.is_empty() { Value::Null } else { json!(row.olt_at) },
                    "classification": "terkonfirmasi",
                    "needs_check": row.class.needs_check,
                    "rx_compare": row.compare,
                }),
            ));
        }
        // Terkonfirmasi yang modemnya offline / ONU belum cocok tidak
        // hilang: satu catatan gabungan (yang offline juga tetap ada
        // di prioritas offline di atas, tidak dobel alarm RX).
        let confirmed_rest: Vec<&RxCompareRow> = rx_compare_rows.iter()
            .filter(|r| r.class.confirmed && !r.online).collect();
        if !confirmed_rest.is_empty() {
            let contoh: Vec<String> = confirmed_rest.iter().take(3)
                .map(|r| format!("{} (RX modem {}, RX OLT {})",
                    r.name, fmt_rx2(r.modem_rx), fmt_rx2(r.olt_rx)))
                .collect();
            priorities.push((
                50,
                json!({
                    "kind": "rx_weak_confirmed",
                    "level": "sedang",
                    "title": format!("{} sinyal lemah terkonfirmasi (modem offline/belum cocok)",
                        confirmed_rest.len()),
                    "detail": format!(
                        "Contoh: {}. Yang offline cek dulu kenapa modem tidak melapor; yang belum cocok, cocokkan ONU ke modemnya di SmartOLT",
                        contoh.join("; ")),
                    "classification": "terkonfirmasi",
                    "count": confirmed_rest.len(),
                }),
            ));
        }
        let _ = confirmed_listed;
        if rx_needs_check > 0 {
            let contoh: Vec<String> = rx_compare_rows.iter()
                .filter(|r| r.class.needs_check).take(3)
                .map(|r| format!("{} (RX modem {}, RX OLT {}, selisih {} dB; {})",
                    r.name, fmt_rx2(r.modem_rx), fmt_rx2(r.olt_rx),
                    r.diff().map(|d| format!("{d:.2}").replace('.', ","))
                        .unwrap_or_else(|| "belum dihitung".into()),
                    r.needs_check_reason.as_deref().unwrap_or(&r.reason)))
                .collect();
            priorities.push((
                48,
                json!({
                    "kind": "rx_needs_check",
                    "level": "sedang",
                    "title": format!("{rx_needs_check} perlu cek mapping/konektor (selisih RX > 1 dB atau pasangan ambigu)"),
                    "detail": format!(
                        "Contoh: {}. Selisih sebesar ini atau pasangan ambigu bisa berarti ONU tertukar mapping-nya atau konektor kotor/longgar; cek mapping (mapping manual bila ambigu) dan konektor dulu sebelum menyimpulkan kabel pelanggan rusak",
                        contoh.join("; ")),
                    "classification": "perlu_cek",
                    "count": rx_needs_check,
                }),
            ));
        }
        if rx_weak_unconfirmed > 0 {
            let contoh: Vec<String> = rx_compare_rows.iter()
                .filter(|r| r.class.unconfirmed).take(3)
                .map(|r| format!("{} (RX modem {}, RX OLT {})",
                    r.name, fmt_rx2(r.modem_rx), fmt_rx2(r.olt_rx)))
                .collect();
            priorities.push((
                35,
                json!({
                    "kind": "rx_weak_unconfirmed",
                    "level": "rendah",
                    "title": format!("{rx_weak_unconfirmed} sinyal lemah belum terkonfirmasi (bukan alarm)"),
                    "detail": format!(
                        "Contoh: {}. Baru satu bacaan lemah, atau sumber pembandingnya basi/hilang, jadi belum tentu lemah beneran. Pantau sampel berikutnya; baru jadi prioritas utama bila terkonfirmasi dua sumber segar atau dua sampel berturut-turut",
                        contoh.join("; ")),
                    "classification": "belum_terkonfirmasi",
                    "count": rx_weak_unconfirmed,
                }),
            ));
        }
        // PON penuh / hampir penuh: penuh = 100%, hampir penuh >= 90%.
        // Di bawah itu (mis. 51/64 = 80%) tidak masuk prioritas.
        for pon in &pon_capacity {
            let percent = pon["percent"].as_f64().unwrap_or(0.0);
            if percent >= 90.0 {
                let full = percent >= 100.0;
                priorities.push((
                    if full { 82 } else { 60 },
                    json!({
                        "kind": "pon_capacity",
                        "level": if full { "kritis" } else { "sedang" },
                        "title": format!("{} PON {} {} ({}/{} ONU)",
                            pon["olt_name"].as_str().unwrap_or("OLT"),
                            pon["port"].as_i64().unwrap_or(0),
                            if full { "penuh" } else { "hampir penuh" },
                            pon["used"].as_i64().unwrap_or(0),
                            PON_CAPACITY_EPON),
                        "detail": if full {
                            "Sudah tidak ada sisa jalur ONU di PON ini (patokan EPON 1:64); pelanggan baru harus lewat PON/jalur lain"
                        } else {
                            "Sisa jalur ONU tinggal sedikit (patokan EPON 1:64); siapkan jalur lain sebelum menambah pelanggan baru"
                        },
                        "pon_port": pon["port"],
                    }),
                ));
            }
        }
        // SmartOLT: ONU offline / data basi.
        if onu_total > 0 {
            let onu_offline = onu_total - onu_online;
            if onu_offline > 0 {
                priorities.push((
                    68,
                    json!({
                        "kind": "onu_offline",
                        "level": "sedang",
                        "title": format!("{onu_offline} ONU offline di SmartOLT"),
                        "detail": "Lihat daftarnya di menu SmartOLT; sebagian bisa sama dengan modem offline di atas",
                    }),
                ));
            }
        }
        // Basi dinilai dari jeda cek tiap OLT, juga bila cache ONU masih
        // kosong (OLT belum pernah terbaca tetap perlu terlihat).
        for olt in &olts {
            let age = rfc3339_age_secs(&olt.last_success_at);
            if olt.polling_enabled && olt_cache_stale(age, olt.poll_secs) {
                let age_text = age.map(|a| format!("umur data {}", fmt_duration(a)))
                    .unwrap_or_else(|| "belum pernah berhasil dibaca".to_string());
                priorities.push((
                    62,
                    json!({
                        "kind": "olt_stale",
                        "level": "sedang",
                        "title": format!("Data SmartOLT {} sudah basi", olt.name),
                        "detail": if olt.last_error.is_empty() {
                            format!("{age_text}; jeda cek berkala {} detik", normalize_olt_poll_secs(olt.poll_secs))
                        } else {
                            format!("{age_text}; jeda cek berkala {} detik; error terakhir: {}", normalize_olt_poll_secs(olt.poll_secs), olt.last_error)
                        },
                    }),
                ));
            }
        }
        if faults_24h > 0 {
            priorities.push((
                58,
                json!({
                    "kind": "faults",
                    "level": "sedang",
                    "title": format!("{faults_24h} fault CWMP dalam 24 jam terakhir"),
                    "detail": "Lihat menu Fault untuk modem dan pesan errornya",
                }),
            ));
        }
        if stale_pending > 0 || failed_tasks_24h > 0 {
            priorities.push((
                52,
                json!({
                    "kind": "tasks",
                    "level": "sedang",
                    "title": format!("Perintah ke modem bermasalah: {stale_pending} antre lebih dari 1 jam, {failed_tasks_24h} gagal 24 jam terakhir"),
                    "detail": "Lihat menu Tugas; modem yang offline memang tidak bisa menerima perintah",
                }),
            ));
        }
        if !unmatched_onus.is_empty() {
            priorities.push((
                30,
                json!({
                    "kind": "mapping_unmatched",
                    "level": "rendah",
                    "title": format!("{} ONU belum cocok dengan modem ACS", unmatched_onus.len()),
                    "detail": if suggestions_total > 0 {
                        format!("Ada {suggestions_total} saran cocokkan dari nama yang mirip; periksa lalu cocokkan manual di SmartOLT")
                    } else {
                        "Cocokkan manual di menu SmartOLT agar ODP dan nama pelanggan tampil".to_string()
                    },
                }),
            ));
        }
        if firmware_old_devices > 0 {
            priorities.push((
                25,
                json!({
                    "kind": "firmware_old",
                    "level": "rendah",
                    "title": format!("{firmware_old_devices} modem memakai firmware lebih lama dari versi terbaru model yang sama (dari {total} modem ACS)"),
                    "detail": "Lihat daftar Firmware lama; upgrade bertahap, jangan serentak",
                }),
            ));
        }
        if is_admin {
            if setting("auth_enabled") == "false" {
                priorities.push((98, json!({
                    "kind": "security", "level": "kritis",
                    "title": "Login panel nonaktif",
                    "detail": "Aktifkan login di Pengaturan agar panel tidak terbuka untuk siapa pun",
                })));
            } else if setting("admin_pass").is_empty() || setting("admin_pass") == "admin123" {
                priorities.push((95, json!({
                    "kind": "security", "level": "kritis",
                    "title": "Kata sandi admin masih bawaan pabrik",
                    "detail": "Ganti di Pengaturan sekarang",
                })));
            }
            let backup_stale = backup_age_secs.map(|age| age > 7 * 86400).unwrap_or(true);
            if backup_stale {
                priorities.push((45, json!({
                    "kind": "backup", "level": "sedang",
                    "title": "Cadangan data belum baru",
                    "detail": "Unduh cadangan dari Pengaturan dan simpan salinannya di luar STB",
                })));
            }
        }
        // MikroTik offline/trafik turun/CPU/RAM/ping masuk prioritas
        // (mikrotik_insight sudah diambil di blok totals di atas).
        priorities.extend(mikrotik_priorities);
        if !totals_issues.is_empty() {
            priorities.push((
                66,
                json!({
                    "kind": "mikrotik_totals_implausible",
                    "level": "sedang",
                    "title": "Total PPPoE/voucher MikroTik tidak masuk akal, ditampilkan belum diketahui",
                    "detail": format!("{}; periksa data akun/sesi di MikroTik, angka mustahil tidak ditampilkan di Pusat/TV",
                        totals_issues.join("; ")),
                }),
            ));
        }
        // Urutan prioritas SATU definisi untuk Pusat dan TV:
        // skor turun, lalu kind, lalu judul (deterministik; skor
        // sama tidak bertukar urutan antar muatan/halaman).
        // Skor ikut dikirim agar TV tidak menghitung ulang urutan.
        priorities.sort_by(|a, b| b.0.cmp(&a.0)
            .then_with(|| a.1["kind"].as_str().unwrap_or("")
                .cmp(b.1["kind"].as_str().unwrap_or("")))
            .then_with(|| a.1["title"].as_str().unwrap_or("")
                .cmp(b.1["title"].as_str().unwrap_or(""))));
        // Semua prioritas dikirim; angka ringkasan = panjang daftar.
        let priorities_total = priorities.len() as i64;
        let priorities_list: Vec<Value> =
            priorities.into_iter().map(|(score, mut v)| {
                v["score"] = json!(score);
                v
            }).collect();

        // ---- Riwayat modem: offline/online, reboot, ganti WiFi ----
        let mut history: Vec<(String, Value)> = Vec::new();
        {
            // Hanya perpindahan status (bukan catatan pertama tiap modem,
            // yang hanya berarti "pertama kali terlihat").
            let mut stmt = conn.prepare(
                "SELECT h.device_id, h.status, h.started_at, \
                        (SELECT p.started_at FROM device_status_history p \
                         WHERE p.device_id = h.device_id AND p.id < h.id \
                         ORDER BY p.id DESC LIMIT 1) \
                 FROM device_status_history h \
                 WHERE EXISTS (SELECT 1 FROM device_status_history p \
                               WHERE p.device_id = h.device_id AND p.id < h.id) \
                 ORDER BY h.started_at DESC, h.id DESC LIMIT 60",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?;
            for row in rows {
                let (device_id, status, started_at, prev_started) = row?;
                let dev = dev_by_id.get(device_id.as_str());
                let label = dev.map(|d| d.label()).unwrap_or_else(|| device_id.clone());
                let prev_duration = prev_started
                    .as_deref()
                    .and_then(parse_ts)
                    .zip(parse_ts(&started_at))
                    .map(|(a, b)| (b - a).whole_seconds())
                    .filter(|s| *s >= 0);
                // Kata pada judul/detail menentukan label saringan di
                // frontend, jadi hindari kata "offline/terputus" pada
                // baris online agar tidak salah label.
                let (kind, title, detail) = if status == "offline" {
                    (
                        "offline",
                        format!("{label} offline"),
                        match prev_duration {
                            Some(secs) => format!(
                                "Tidak melapor ke ACS; sebelumnya melapor normal selama {}",
                                fmt_duration(secs)
                            ),
                            None => "Tidak melapor ke ACS".to_string(),
                        },
                    )
                } else {
                    (
                        "online",
                        format!("{label} online lagi"),
                        match prev_duration {
                            Some(secs) => format!(
                                "Melapor lagi sesudah tidak melapor selama {}",
                                fmt_duration(secs)
                            ),
                            None => "Melapor lagi ke ACS".to_string(),
                        },
                    )
                };
                history.push((
                    started_at.clone(),
                    json!({
                        "kind": kind,
                        "title": title,
                        "detail": detail,
                        "device_id": device_id,
                        "pppoe_username": dev.map(|d| d.pppoe.clone()).unwrap_or_default(),
                        "odp_name": dev.map(|d| d.odp_name.trim().to_string()).unwrap_or_default(),
                        "at": started_at,
                    }),
                ));
            }
        }
        {
            // Reboot + ganti WiFi dari antrean perintah nyata. Payload
            // task tidak pernah dikeluarkan (berisi kata sandi WiFi);
            // hanya nama parameternya yang dibaca untuk tahu jenisnya.
            // Dua bacaan terindeks (task_type, created_at): reboot
            // terbaru dan set_params terbaru; LIKE payload hanya di
            // dalam 200 set_params terbaru, bukan seluruh tasks.
            let mut task_rows: Vec<(String, String, String, String, String, String)> =
                Vec::new();
            for (task_type, limit) in [("reboot", 60i64), ("set_params", 200i64)] {
                let mut stmt = conn.prepare(
                    "SELECT device_id, task_type, payload, status, result, created_at \
                     FROM tasks WHERE task_type = ?1 \
                     ORDER BY created_at DESC, id DESC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![task_type, limit], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                })?;
                for row in rows { task_rows.push(row?); }
            }
            task_rows.retain(|(_, task_type, payload, _, _, _)| {
                task_type == "reboot"
                    || payload.contains("WLANConfiguration")
                    || payload.contains("WiFi.SSID")
                    || payload.contains("WLAN")
            });
            task_rows.sort_by(|a, b| b.5.cmp(&a.5));
            task_rows.truncate(60);
            for (device_id, task_type, payload, status, result, created_at) in task_rows {
                let dev = dev_by_id.get(device_id.as_str());
                let label = dev.map(|d| d.label()).unwrap_or_else(|| device_id.clone());
                let status_text = match status.as_str() {
                    "done" => "sudah dijalankan modem",
                    "failed" => "gagal",
                    "running" => "sedang dijalankan",
                    "cancelled" => "dibatalkan",
                    _ => "menunggu modem melapor",
                };
                let (kind, title, detail) = if task_type == "reboot" {
                    (
                        "reboot",
                        format!("Reboot {label}"),
                        format!("Perintah reboot dari panel: {status_text}"),
                    )
                } else {
                    let mut ssid_changed = false;
                    let mut password_changed = false;
                    let mut enable_changed = false;
                    if let Ok(parsed) = serde_json::from_str::<Value>(&payload) {
                        if let Some(params) = parsed.get("params").and_then(|v| v.as_array()) {
                            for item in params {
                                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                if name.ends_with(".SSID") {
                                    ssid_changed = true;
                                }
                                if name.contains("KeyPassphrase")
                                    || name.contains("PreSharedKey")
                                    || name.contains("WPAKey")
                                    || name.contains("WPAPassphrase")
                                {
                                    password_changed = true;
                                }
                                if name.ends_with(".Enable") {
                                    enable_changed = true;
                                }
                            }
                        }
                    }
                    let mut parts: Vec<&str> = Vec::new();
                    if ssid_changed {
                        parts.push("nama WiFi (SSID)");
                    }
                    if password_changed {
                        parts.push("kata sandi WiFi");
                    }
                    if enable_changed {
                        parts.push("aktif/nonaktif WiFi");
                    }
                    let what = if parts.is_empty() {
                        "pengaturan WiFi".to_string()
                    } else {
                        parts.join(" dan ")
                    };
                    (
                        "wifi",
                        format!("Ganti WiFi {label}"),
                        format!("{what} diubah dari panel: {status_text}"),
                    )
                };
                let _ = result; // hasil task tidak ditampilkan (bisa berisi detail teknis mentah)
                history.push((
                    created_at.clone(),
                    json!({
                        "kind": kind,
                        "title": title,
                        "detail": detail,
                        "device_id": device_id,
                        "pppoe_username": dev.map(|d| d.pppoe.clone()).unwrap_or_default(),
                        "odp_name": dev.map(|d| d.odp_name.trim().to_string()).unwrap_or_default(),
                        "at": created_at,
                    }),
                ));
            }
        }
        {
            // Cadangan catatan: reboot/ganti WiFi dari audit panel,
            // bila antrean task-nya sudah terhapus. Baris yang sama
            // dengan task (modem+jenis sama dalam 5 menit) tidak dobel.
            let mut stmt = conn.prepare(
                "SELECT action, target, actor, created_at FROM audit_log                  WHERE action IN ('reboot','wifi_change')                  ORDER BY id DESC LIMIT 60",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (action, target, actor, created_at) = row?;
                let kind = if action == "reboot" { "reboot" } else { "wifi" };
                let dup = history.iter().any(|(at, v)| {
                    v["kind"].as_str() == Some(kind)
                        && v["device_id"].as_str() == Some(target.as_str())
                        && parse_ts(at)
                            .zip(parse_ts(&created_at))
                            .map(|(a, b)| (a - b).whole_seconds().abs() <= 300)
                            .unwrap_or(false)
                });
                if dup {
                    continue;
                }
                let dev = dev_by_id.get(target.as_str());
                let label = dev.map(|d| d.label()).unwrap_or_else(|| target.clone());
                history.push((
                    created_at.clone(),
                    json!({
                        "kind": kind,
                        "title": if kind == "reboot" {
                            format!("Reboot {label}")
                        } else {
                            format!("Ganti WiFi {label}")
                        },
                        "detail": format!("Dilakukan dari panel oleh {actor}"),
                        "device_id": target,
                        "pppoe_username": dev.map(|d| d.pppoe.clone()).unwrap_or_default(),
                        "odp_name": dev.map(|d| d.odp_name.trim().to_string()).unwrap_or_default(),
                        "at": created_at,
                    }),
                ));
            }
        }
        history.sort_by(|a, b| b.0.cmp(&a.0));
        // Pastikan contoh terakhir tiap jenis tetap tampil walau
        // perpindahan status sedang ramai.
        let mut history_list: Vec<Value> =
            history.iter().take(40).map(|(_, v)| v.clone()).collect();
        for kind in ["offline", "online", "reboot", "wifi"] {
            if !history_list.iter().any(|v| v["kind"].as_str() == Some(kind)) {
                if let Some((_, v)) = history.iter().find(|(_, v)| v["kind"].as_str() == Some(kind)) {
                    history_list.push(v.clone());
                }
            }
        }
        history_list.sort_by(|a, b| {
            b["at"].as_str().unwrap_or("").cmp(a["at"].as_str().unwrap_or(""))
        });

        // ---- Audit terakhir (admin saja) ----
        let audit = if !is_admin {
            vec![json!({
                "title": "Catatan audit",
                "detail": "Hanya admin yang bisa melihat catatan audit",
                "at": Value::Null,
            })]
        } else {
            let mut stmt = conn.prepare(
                "SELECT actor, role, action, target, detail, created_at \
                 FROM audit_log ORDER BY id DESC LIMIT 100",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?;
            let main_admin = conn.query_row(
                "SELECT value FROM settings WHERE key='admin_user'", [],
                |r| r.get::<_, String>(0)).unwrap_or_default();
            let mut out = Vec::new();
            for row in rows {
                let (actor, actor_role, action, target, detail, created_at) = row?;
                let role_label = crate::db::audit_role_label(&actor, &actor_role, &main_admin);
                let dev = dev_by_id.get(target.as_str());
                let who = match dev {
                    Some(d) => format!("{} · oleh {actor} ({role_label})", d.label()),
                    None => format!("{actor} ({role_label})"),
                };
                let detail_clean: String = mask_long_digits(
                    &super::audit_detail_label(&detail))
                    .chars().take(200).collect();
                out.push(json!({
                    "title": audit_title(&action),
                    "action": action,
                    "action_label": audit_title(&action),
                    "detail_label": detail_clean,
                    "name": who,
                    "actor": actor,
                    "role": actor_role,
                    "role_label": role_label,
                    "target": mask_long_digits(&target),
                    "detail": detail_clean,
                    "device_id": if dev.is_some() { json!(target) } else { Value::Null },
                    "at": created_at,
                    "at_wib": super::format_wib_human(&created_at),
                }));
            }
            out
        };

        // ---- Grafik sinyal 7/30 hari (harian WIB, dari rx_history) ----
        // Bentuk lama memakai subquery berkorelasi per grup
        // hari+modem dengan date() di kedua sisi: tiap grup memindai
        // rx_history lagi (ribuan grup x seluruh histori) — penyebab
        // utama hitung insights menit-menitan di STB. Bentuk ini:
        // satu lintasan terindeks created_at >= awal hari WIB
        // (29 hari lalu), sampel terakhir per grup dari MAX(id)
        // (id naik seiring waktu sisip) lalu join PK sekali per grup.
        let signal_days: Vec<Value> = {
            let mut stmt = conn.prepare(
                "SELECT day, AVG(dev_avg), MIN(dev_avg), MAX(dev_avg), COUNT(*), \
                        COALESCE(SUM(CASE WHEN dev_last <= ?1 THEN 1 ELSE 0 END),0), \
                        COALESCE(SUM(CASE WHEN dev_last <= ?2 THEN 1 ELSE 0 END),0), \
                        SUM(samples) \
                 FROM (SELECT g.day AS day, g.dev_avg AS dev_avg, \
                              g.samples AS samples, last.rx_power AS dev_last \
                       FROM (SELECT date(created_at, '+7 hours') AS day, device_id, \
                                    AVG(rx_power) AS dev_avg, COUNT(*) AS samples, \
                                    MAX(id) AS last_id \
                             FROM rx_history \
                             WHERE created_at >= ?3 \
                             GROUP BY day, device_id) g \
                       JOIN rx_history last ON last.id = g.last_id) \
                 GROUP BY day ORDER BY day ASC",
            )?;
            let rows = stmt.query_map(
                params![
                    thresholds.good,
                    thresholds.alarm,
                    wib_day_cutoff_prefix(now, 29)
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<f64>>(1)?,
                        r.get::<_, Option<f64>>(2)?,
                        r.get::<_, Option<f64>>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, i64>(7)?,
                    ))
                },
            )?;
            let mut out = Vec::new();
            for row in rows {
                let (day, avg, min, max, dev_count, weak_count, critical_count, samples) = row?;
                out.push(json!({
                    "date": day,
                    "avg_rx": avg.map(round2),
                    "min_rx": min.map(round2),
                    "max_rx": max.map(round2),
                    "devices": dev_count,
                    "weak": weak_count,
                    "critical": critical_count,
                    "samples": samples,
                }));
            }
            out
        };
        // 7 hari = 7 hari kalender WIB terakhir, bukan 7 hari berdata
        // terakhir (yang bisa membentang lebih lama bila data jarang).
        let cutoff_7 = (now + time::Duration::hours(7) - time::Duration::days(6))
            .format(&time::format_description::well_known::Iso8601::DATE)
            .unwrap_or_default();
        let signal_7: Vec<Value> = signal_days
            .iter()
            .filter(|d| d["date"].as_str().unwrap_or("") >= cutoff_7.as_str())
            .cloned()
            .collect();

        // ---- Satu snapshot untuk Dasbor + Briefing ----
        // Angka Dasbor (/api/stats) dan data Briefing ditanam di
        // snapshot yang sama ini: generated_at, antrean, dan
        // hitungan RX Dasbor/Pusat/TV/Cindy/Briefing/badge anomali
        // tidak lagi berasal dari hitungan terpisah beda jam.
        let dashboard = {
            let mut value = match Self::stats_conn(&conn, self.started_unix) {
                Ok(mut stats) => {
                    let crit_ids: Vec<String> = stats.critical_devices
                        .iter().map(|d| d.id.clone()).collect();
                    for d in &mut stats.critical_devices {
                        d.connection_request_pass.clear();
                        d.wlan_password.clear();
                        if let Some(pos) = d.connection_request_url.find('?') {
                            d.connection_request_url.truncate(pos);
                        }
                    }
                    let mut v = serde_json::to_value(&stats)
                        .unwrap_or(Value::Null);
                    if let Some(items) = v.get_mut("critical_devices")
                        .and_then(|x| x.as_array_mut())
                    {
                        for (item, id) in items.iter_mut().zip(crit_ids.iter()) {
                            if let Some(obj) = item.as_object_mut() {
                                let cmp = rx_compare_rows.iter()
                                    .find(|r| r.device_id.as_deref() == Some(id.as_str()))
                                    .map(|r| r.compare.clone());
                                obj.insert("rx_compare".into(),
                                    cmp.unwrap_or(Value::Null));
                            }
                        }
                    }
                    v
                }
                Err(_) => Value::Null,
            };
            if let Some(obj) = value.as_object_mut() {
                obj.insert("rx_weak_confirmed".into(), json!(rx_weak_confirmed));
                obj.insert("rx_weak_unconfirmed".into(), json!(rx_weak_unconfirmed));
                obj.insert("rx_needs_check".into(), json!(rx_needs_check));
                obj.insert("rx_critical_confirmed".into(),
                    json!(rx_critical_confirmed));
                obj.insert("queue_tasks".into(), json!(queue.queue_tasks()));
            }
            value
        };
        let briefing_data = {
            let mut offline_sorted: Vec<&DevRow> = devices.iter()
                .filter(|d| d.online_state == ONLINE_STATE_OFFLINE).collect();
            let mut belum_sorted: Vec<&DevRow> = devices.iter()
                .filter(|d| d.online_state == ONLINE_STATE_BELUM).collect();
            belum_sorted.sort_by(|a, b| {
                a.last_inform.cmp(&b.last_inform).then_with(|| a.id.cmp(&b.id))
            });
            offline_sorted.sort_by(|a, b| {
                a.last_inform.cmp(&b.last_inform).then_with(|| a.id.cmp(&b.id))
            });
            let mut rx_sorted: Vec<&DevRow> = devices.iter()
                .filter(|d| d.rx.map(|rx| rx <= thresholds.good).unwrap_or(false))
                .collect();
            rx_sorted.sort_by(|a, b| {
                a.rx.partial_cmp(&b.rx).unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let faults_last_hour: i64 = conn.query_row(
                "SELECT COUNT(*) FROM faults WHERE created_at >= ?1 \
                 AND created_at <= ?2",
                params![
                    cutoff_prefix(now, time::Duration::hours(1)),
                    cutoff_prefix(now + time::Duration::minutes(1),
                        time::Duration::ZERO),
                ],
                |r| r.get(0),
            ).unwrap_or(0);
            let briefing_olts: Vec<BriefingOltSummary> = olts.iter().map(|olt| {
                let mine: Vec<&OnuRow> = onus.iter()
                    .filter(|o| o.olt_id == olt.id).collect();
                let age_secs = rfc3339_age_secs(&olt.last_success_at);
                let stale = olt_cache_stale(age_secs, olt.poll_secs);
                let mut pons: Vec<BriefingPonSummary> = Vec::new();
                for port in 1..=8i64 {
                    let members: Vec<&&OnuRow> = mine.iter()
                        .filter(|o| o.pon_port == port).collect();
                    if members.is_empty()
                        && !(olt.profile.contains("E04ID")
                            && !olt.last_success_at.is_empty() && port <= 4)
                    {
                        continue;
                    }
                    let online = members.iter()
                        .filter(|o| o.status == "online").count() as i64;
                    pons.push(BriefingPonSummary {
                        port,
                        total: members.len() as i64,
                        online,
                        offline: members.len() as i64 - online,
                        rx_weak: members.iter().filter(|o| {
                            o.rx.map(|rx| rx <= o.weak_threshold).unwrap_or(false)
                        }).count() as i64,
                        stale,
                        age_secs,
                    });
                }
                let online = mine.iter()
                    .filter(|o| o.status == "online").count() as i64;
                BriefingOltSummary {
                    name: if olt.name.trim().is_empty() {
                        "OLT".into()
                    } else {
                        olt.name.clone()
                    },
                    polling_enabled: olt.polling_enabled,
                    has_cache: !mine.is_empty() || !olt.last_success_at.is_empty(),
                    stale,
                    age_secs,
                    has_error: !olt.last_error.trim().is_empty(),
                    total: mine.len() as i64,
                    online,
                    offline: mine.len() as i64 - online,
                    rx_weak: mine.iter().filter(|o| {
                        o.rx.map(|rx| rx <= o.weak_threshold).unwrap_or(false)
                    }).count() as i64,
                    pons,
                }
            }).collect();
            let report = BriefingReportData {
                base: BriefingSnapshot {
                    total_devices: total,
                    online_devices: online,
                    belum_melapor_devices: belum_melapor,
                    belum_melapor_names: belum_sorted.iter().take(10)
                        .map(|d| d.label()).collect(),
                    offline_names: offline_sorted.iter().take(10)
                        .map(|d| d.label()).collect(),
                    rx_weak_count: rx_warning,
                    rx_critical_count: rx_critical,
                    rx_list: rx_sorted.iter().take(10)
                        .filter_map(|d| d.rx.map(|rx| (d.label(), rx)))
                        .collect(),
                    onu: if onu_total > 0 {
                        Some(BriefingOnuSummary {
                            total: onu_total,
                            online: onu_online,
                            offline: (onu_total - onu_online).max(0),
                            rx_weak: onu_weak,
                        })
                    } else {
                        None
                    },
                    total_faults: faults_total,
                    pending_tasks: queue.pending_tasks,
                    running_tasks: queue.running_tasks,
                    failed_tasks: queue.failed_tasks,
                },
                faults_last_hour,
                modem_last_inform_age_secs: rfc3339_age_secs(&last_inform),
                olts: briefing_olts,
                mikrotik: Some(mikrotik_insight.clone()),
            };
            serde_json::to_value(&report).unwrap_or(Value::Null)
        };
        let isolated_list_count = isolated.len();
        let acs_onu_reconciliation = json!({
            "acs_total": total, "onu_total": onu_total,
            "matched_pairs": resolution.by_onu.len(),
            "matched_devices": resolution.by_device.len(),
            "ambiguous_onu": ambiguous_onus,
            "ambiguous_devices": resolution.ambiguous_devices.len(),
            "unmatched_onu": unmatched_onus.len(),
            "unmatched_devices": total - resolution.by_device.len() as i64,
            "difference_onu_minus_acs": onu_total - total,
            "explanation": "Selisih total adalah ONU tanpa pasangan modem ACS dikurangi modem ACS tanpa pasangan ONU. Ambigu tidak dipasangkan menebak."
        });
        let mut out = json!({
            "ok": true,
            "generated_at": generated_at,
            "role": role,
            "summary": {
                "total": total,
                "online": online,
                "offline": offline,
                "weak": weak,
                // Total lemah eksplisit: rx_warning (lemah
                // non-kritis) + rx_critical. Permukaan lain
                // memakai angka ini, tidak menjumlah sendiri.
                "rx_warning": rx_warning,
                "rx_critical": rx_critical,
                "rx_unknown": rx_unknown,
                "avg_rx": avg_rx,
                "isolated": isolated_detected,
                "isolated_manual": isolated_manual,
                "priorities": priorities_total,
                "odp_total": odp_total,
                "devices_without_odp": without_odp,
                "onu_total": onu_total,
                "onu_online": onu_online,
                "onu_offline": onu_total - onu_online,
                "onu_weak": onu_weak,
                "onu_unmatched": unmatched_onus.len(),
                "onu_ambiguous": ambiguous_onus,
                "mapping_suggestions": suggestions_total,
                "firmware_old_devices": firmware_old_devices,
                "faults_total": faults_total,
                "faults_24h": faults_24h,
                "pending_tasks": queue.pending_tasks,
                "running_tasks": queue.running_tasks,
                "failed_tasks": queue.failed_tasks,
                "queue_tasks": queue.queue_tasks(),
                "last_inform": last_inform,
                "olt_last_success_at": olt_last_success,
                "olt_oldest_age_secs": olt_oldest_age_secs,
                "olts_fresh": olts_fresh,
                "olts_stale": olts_stale,
                "weak_definition": format!("Sinyal lemah: RX <= {:.1} dBm; kritis: RX <= {:.1} dBm", thresholds.good, thresholds.alarm),
                "rx_thresholds": {
                    "optimal": thresholds.optimal,
                    "good": thresholds.good,
                    "alarm": thresholds.alarm,
                },
            },
            "odp": odp_list,
            "mapping_suggestions": mapping_suggestions,
            "priorities": priorities_list,
            "pon_capacity": pon_capacity,
            "old_firmware": firmware_old,
            "firmware_coverage": {
                "readable": total - fw_unknown,
                "total": total,
                "unknown": fw_unknown,
                "note": "Cakupan Pusat Kendali: semua modem ACS; kelompok firmware per pabrikan+model+perangkat keras. Angka Pengaturan adalah hitungan versi semua modem tanpa pengelompokan model, jadi bisa beda.",
            },
            "isolated": isolated,
            "isolated_status": isolated_status,
            "population": population,
            "weak_reconciliation": weak_reconciliation,
            "rx_compare": rx_compare,
            "security": security,
            "backup": backup,
            "audit": audit,
            "device_history": history_list,
            "mikrotik": mikrotik_insight,
            "dashboard": dashboard,
            "briefing_data": briefing_data,
            "signal_trend": {
                "days7": signal_7,
                "days30": signal_days,
                "note": "Garis rata-rata RX harian (WIB); batang jumlah modem yang sampel terakhir hari itu lemah menurut ambang sekarang; hari tanpa data kosong",
            },
        });
        // Field isolir/PPPoE/voucher dari totals backend ditambahkan
        // di luar makro json! besar (batas rekursi makro). Isolir
        // Pusat/TV = terdeteksi MikroTik, belum terverifikasi Billing;
        // null bila belum lengkap/segar/masuk akal.
        out["summary"]["acs_onu_reconciliation"] = acs_onu_reconciliation;
        // Total lemah eksplisit (di luar makro json besar):
        // lemah non-kritis + kritis, satu angka untuk semua permukaan.
        out["summary"]["weak_total"] = json!(rx_warning + rx_critical);
        out["summary"]["weak_note"] =
            json!("Total sinyal lemah = lemah non-kritis + kritis");
        out["summary"]["onu_critical"] = json!(onu_critical);
        out["summary"]["onu_weak_non_critical"] =
            json!((onu_weak - onu_critical).max(0));
        for (key, value) in [
            ("isolated_detected", isolated_detected),
            ("isolated_pppoe", ppp_isolir_total),
            ("isolated_voucher", hotspot_isolir_total),
            ("isolated_active", isolated_active),
            ("isolated_offline", isolated_offline),
            ("ppp_active", ppp_active_total),
            ("ppp_total", ppp_accounts_total),
            ("ppp_offline", ppp_offline_total),
            ("hotspot_active", hotspot_active_total),
            ("hotspot_total", hotspot_accounts_total),
            ("hotspot_offline", hotspot_offline_total),
        ] {
            out["summary"][key] = json!(value);
        }
        out["summary"]["belum_melapor_sejak_restart"] = json!(belum_melapor);
        out["summary"]["isolated_list_count"] = json!(isolated_list_count);
        // Hitungan pembanding RX di luar makro json! besar (batas
        // rekursi makro), dekat hitungan weak lama secara makna.
        out["summary"]["rx_weak_confirmed"] = json!(rx_weak_confirmed);
        out["summary"]["rx_critical_confirmed"] = json!(rx_critical_confirmed);
        out["summary"]["rx_weak_unconfirmed"] = json!(rx_weak_unconfirmed);
        out["summary"]["rx_needs_check"] = json!(rx_needs_check);
        out["summary"]["device_ambiguous"] =
            json!(resolution.ambiguous_devices.len() as i64);
        out["process_started_at"] = json!(self.process_started_at());
        out["computed_at"] = json!(now_rfc3339());
        out["compute_ms"] =
            json!(compute_started.elapsed().as_millis() as i64);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_device(id: &str) -> DeviceRecord {
        DeviceRecord {
            id: id.to_string(),
            oui: "949869".into(),
            manufacturer: "ZTE".into(),
            product_class: "F670L".into(),
            model_name: "F670L".into(),
            serial_number: format!("SN-{id}"),
            software_version: "V1.0.10".into(),
            hardware_version: "V1".into(),
            data_model: "TR-098".into(),
            vendor_profile: "zte".into(),
            connection_request_url: String::new(),
            connection_request_user: String::new(),
            connection_request_pass: String::new(),
            ip_address: String::new(),
            last_inform: now_rfc3339(),
            inform_events: String::new(),
            tags: vec![],
            rx_power: Some(-21.0),
            rx_updated_at: now_rfc3339(),
            rx_source_path: String::new(),
            tx_power: Some(2.0),
            temperature: None,
            pon_mode: String::new(),
            wlan_ssid: "Rumah".into(),
            wlan_ssids: Vec::new(),
            wlan_password: "kata-sandi-kuat-123".into(),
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

    fn temp_db(tag: &str) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-insights-{tag}-{}-{}.db",
            std::process::id(),
            now_rfc3339().replace(':', "-")
        ));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        (db, path)
    }

    #[test]
    fn offline_tetap_berpasangan_dan_iis_tidak_dobel() {
        // 6 modem offline di ACS tetapi ONU-nya online di OLT:
        // pencocokan tidak boleh mensyaratkan modem online.
        // IIS nama terpotong: satu baris pembanding, bukan baris
        // modem-saja + ONU-saja yang dobel di Briefing.
        let (db, path) = temp_db("offline-iis");
        let old = (OffsetDateTime::now_utc() - time::Duration::days(2))
            .format(&Rfc3339).unwrap();
        for i in 1..=6 {
            let mut dev = sample_device(&format!("dev-off{i}"));
            dev.pppoe_username = format!("MDM{i}-PELANGGAN{i}");
            dev.rx_power = Some(-28.0);
            db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
            db.conn().execute(
                "UPDATE devices SET last_inform=?2 WHERE id=?1",
                params![dev.id, old]).unwrap();
        }
        let mut iis = sample_device("dev-iis");
        iis.pppoe_username = "@NUS-IIS-SUSANTI".into();
        iis.rx_power = Some(-26.02);
        db.upsert_device_inform(&iis, &HashMap::new()).unwrap();

        let olt_id = db.list_olts().unwrap()[0].id;
        let mut onus: Vec<OltOnuRecord> = (1..=6).map(|i| OltOnuRecord {
            olt_id, olt_name: String::new(), idx: i.to_string(),
            name: format!("MDM{i}-PELANGGAN{i}"),
            mac: format!("11:11:11:11:11:{i:02}"), pon_port: 1,
            status: "online".into(), rx_power: Some(-28.5),
            tx_power: Some(2.0), distance_m: Some(500),
            last_seen: now_rfc3339(),
        }).collect();
        onus.push(OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "9".into(),
            name: "NUS-IIS-SUSAN-5G".into(),
            mac: "11:11:11:11:11:10".into(), pon_port: 1,
            status: "online".into(), rx_power: Some(-27.44),
            tx_power: Some(2.0), distance_m: Some(500),
            last_seen: now_rfc3339(),
        });
        db.replace_olt_onus(olt_id, &onus).unwrap();

        let v = db.insights("admin", Some(true)).unwrap();
        assert_eq!(v["summary"]["offline"], 6, "{}", v["summary"]);
        assert_eq!(v["summary"]["onu_online"], 7);
        assert_eq!(v["summary"]["onu_unmatched"], 0,
            "offline tetap berpasangan: {}", v["summary"]);
        assert_eq!(v["rx_compare"]["compared_pairs"], 7);
        assert_eq!(v["rx_compare"]["modem_only"], 0);
        assert_eq!(v["rx_compare"]["olt_only"], 0);
        // IIS tepat satu contoh (tidak dobel modem/ONU).
        let examples = v["rx_compare"]["examples"].as_array().unwrap();
        let iis_rows = examples.iter().filter(|e|
            e["device_id"] == "dev-iis"
            || e["onu_name"] == "NUS-IIS-SUSAN-5G").count();
        assert_eq!(iis_rows, 1, "{examples:?}");
        // Hitungan lemah menjumlah + kritis PON terhitung.
        assert_eq!(v["summary"]["weak_total"],
            v["summary"]["rx_warning"].as_i64().unwrap()
                + v["summary"]["rx_critical"].as_i64().unwrap());
        let pon = v["pon_capacity"].as_array().unwrap().iter()
            .find(|p| p["port"] == 1).unwrap();
        assert_eq!(pon["critical"], 7, "{pon}");
        assert_eq!(pon["weak"].as_i64().unwrap(),
            pon["weak_non_critical"].as_i64().unwrap()
                + pon["critical"].as_i64().unwrap());
        // Prioritas: skor eksplisit, urutan skor menurun (Pusat=TV).
        let prio = v["priorities"].as_array().unwrap();
        assert!(prio.iter().all(|p| p["score"].is_number()));
        let scores: Vec<i64> = prio.iter()
            .map(|p| p["score"].as_i64().unwrap()).collect();
        let mut sorted = scores.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(scores, sorted);
        assert_eq!(v["summary"]["priorities"], prio.len() as i64);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn durasi_persis_tidak_dibulatkan() {
        // 7 menit 47 detik bukan 8 menit (detik palsu kelas riwayat online).
        assert_eq!(fmt_duration(467), "7 menit 47 detik");
        assert_eq!(fmt_duration(480), "8 menit");
        assert_eq!(fmt_duration(47), "47 detik");
        assert_eq!(fmt_duration(3600 + 47 * 60), "1 jam 47 menit");
    }

    #[test]
    fn cutoff_prefix_dan_awal_hari_wib() {
        let now = OffsetDateTime::parse("2026-12-23T06:30:45Z", &Rfc3339).unwrap();
        assert_eq!(
            cutoff_prefix(now, time::Duration::days(2)),
            "2026-12-21T06:30:45"
        );
        assert_eq!(
            cutoff_prefix(now, time::Duration::hours(1)),
            "2026-12-23T05:30:45"
        );
        // 06:30 UTC = 13:30 WIB 23 Des; awal hari WIB 29 hari
        // sebelumnya = 24 Nov 00:00 WIB = 23 Nov 17:00 UTC.
        assert_eq!(wib_day_cutoff_prefix(now, 29), "2026-11-23T17:00:00");
        // 18:30 UTC = 01:30 WIB hari berikutnya (24 Des).
        let malam = OffsetDateTime::parse("2026-12-23T18:30:00Z", &Rfc3339).unwrap();
        assert_eq!(wib_day_cutoff_prefix(malam, 29), "2026-11-24T17:00:00");
        // Perbandingan string setara urutan waktu untuk RFC3339 UTC.
        assert!("2026-12-21T06:30:45.123Z" >= cutoff_prefix(now, time::Duration::days(2)).as_str());
        assert!("2026-12-21T06:30:44.999Z" < cutoff_prefix(now, time::Duration::days(2)).as_str());
    }

    #[test]
    fn grafik_sinyal_sampel_terakhir_per_hari() {
        // Regresi query grafik: dev_last = sampel terakhir hari itu
        // per modem (untuk hitungan lemah/kritis), rata-rata dari
        // semua sampel hari itu, hari di luar 30 hari tidak masuk.
        let (db, path) = temp_db("grafik");
        let dev = sample_device("dev-grafik");
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        let conn = db.conn();
        // Tengah hari WIB kemarin (deterministik terhadap batas hari).
        let kemarin_tengah = OffsetDateTime::parse(
            &format!("{}Z", wib_day_cutoff_prefix(OffsetDateTime::now_utc(), 1)),
            &Rfc3339,
        )
        .unwrap()
            + time::Duration::hours(12);
        let ts = |dt: OffsetDateTime| dt.format(&Rfc3339).unwrap();
        // Kemarin: sehat pagi, kritis sore (terakhir) -> lemah+kritis 1.
        conn.execute(
            "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-grafik',-20.0,?1)",
            params![ts(kemarin_tengah)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-grafik',-29.0,?1)",
            params![ts(kemarin_tengah + time::Duration::hours(1))],
        )
        .unwrap();
        // 40 hari lalu: di luar jendela 30 hari.
        conn.execute(
            "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-grafik',-29.0,?1)",
            params![ts(kemarin_tengah - time::Duration::days(39))],
        )
        .unwrap();
        drop(conn);
        let v = db.insights("viewer", None).unwrap();
        let days = v["signal_trend"]["days30"].as_array().unwrap();
        // Hanya hari kemarin (+ mungkin hari ini dari inform awal).
        assert!(days.len() <= 2, "{days:?}");
        let kemarin = days
            .iter()
            .find(|d| d["samples"].as_i64() == Some(2))
            .expect("hari dengan 2 sampel harus ada");
        assert_eq!(kemarin["devices"], 1);
        assert_eq!(kemarin["avg_rx"], -24.5);
        assert_eq!(kemarin["weak"], 1);
        assert_eq!(kemarin["critical"], 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn similarity_dan_versi() {
        assert!(name_similarity("BudiSantosa", "budi.santoso") > 0.8);
        assert!(name_similarity("SitiAminah", "siti-aminah-rt15") >= 0.6);
        assert!(name_similarity("Agus", "agus123") < 0.6);
        assert!(name_similarity("Budi", "JokoPrasetyo") < 0.6);
        assert_eq!(version_cmp("V1.0.10", "V1.0.9"), std::cmp::Ordering::Greater);
        assert_eq!(version_cmp("V1.0.9", "V1.0.10"), std::cmp::Ordering::Less);
        assert_eq!(version_cmp("RP0100", "RP0100"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn insights_data_nyata_dan_role_aman() {
        let (db, path) = temp_db("utama");
        // Modem online sehat + ODP.
        let mut budi = sample_device("dev-budi");
        budi.pppoe_username = "budi.santoso".into();
        budi.wan_mac = "AA:BB:CC:DD:EE:01".into();
        db.upsert_device_inform(&budi, &HashMap::new()).unwrap();
        db.save_device_odp("dev-budi", "ODP-1", Some(80)).unwrap();
        // Modem offline + RX kritis + firmware lama, ODP sama.
        let mut siti = sample_device("dev-siti");
        siti.pppoe_username = "siti.aminah".into();
        siti.software_version = "V1.0.9".into();
        siti.rx_power = Some(-29.5);
        siti.last_inform = (OffsetDateTime::now_utc() - time::Duration::days(2))
            .format(&Rfc3339)
            .unwrap();
        db.upsert_device_inform(&siti, &HashMap::new()).unwrap();
        db.save_device_odp("dev-siti", "ODP-1", Some(95)).unwrap();
        // Modem bertanda isolir manual.
        let mut joko = sample_device("dev-joko");
        joko.pppoe_username = "joko".into();
        joko.tags = vec!["isolir".into()];
        db.upsert_device_inform(&joko, &HashMap::new()).unwrap();

        // ONU: satu cocok MAC, satu nama mirip (saran), satu tanpa saran.
        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = |idx: &str, name: &str, mac: &str, pon: i64| OltOnuRecord {
            olt_id,
            olt_name: String::new(),
            idx: idx.into(),
            name: name.into(),
            mac: mac.into(),
            pon_port: pon,
            status: "online".into(),
            rx_power: Some(-22.0),
            tx_power: Some(2.0),
            distance_m: Some(500),
            last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(
            olt_id,
            &[
                onu("1", "ONU-BUDI", "AA:BB:CC:DD:EE:01", 1),
                onu("2", "SitiAminaha", "AA:BB:CC:DD:EE:99", 1),
                onu("3", "XYZ-ASING", "AA:BB:CC:DD:EE:98", 2),
            ],
        )
        .unwrap();

        // Riwayat status: perpindahan online->offline untuk siti.
        {
            let conn = db.conn();
            let t1 = (OffsetDateTime::now_utc() - time::Duration::days(3))
                .format(&Rfc3339)
                .unwrap();
            let t2 = (OffsetDateTime::now_utc() - time::Duration::days(2))
                .format(&Rfc3339)
                .unwrap();
            conn.execute(
                "INSERT INTO device_status_history(device_id,status,started_at,ended_at) VALUES('dev-siti','online',?1,?2)",
                params![t1, t2],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO device_status_history(device_id,status,started_at,ended_at) VALUES('dev-siti','offline',?1,'')",
                params![t2],
            )
            .unwrap();
            // Sampel sinyal 10 hari lalu untuk grafik 30 hari.
            let old = (OffsetDateTime::now_utc() - time::Duration::days(10))
                .format(&Rfc3339)
                .unwrap();
            conn.execute(
                "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-budi',-23.0,?1)",
                params![old],
            )
            .unwrap();
        }
        // Reboot + ganti WiFi (payload berisi kata sandi, tidak boleh bocor).
        db.enqueue_task("dev-budi", "reboot", &json!({})).unwrap();
        db.enqueue_task(
            "dev-budi",
            "set_params",
            &json!({"params":[
                {"name":"InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID","value":"RumahBaru"},
                {"name":"InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase","value":"rahasia-wifi-xyz"}
            ]}),
        )
        .unwrap();
        // Antrean: 1 menunggu + 1 berjalan + 1 gagal, satu sumber di
        // insights/stats/health/briefing/daftar tugas.
        db.enqueue_task("dev-budi", "get_params", &json!({"paths":["InternetGatewayDevice."]})).unwrap();
        {
            let conn = db.conn();
            conn.execute("UPDATE tasks SET status='running' WHERE task_type='set_params'", []).unwrap();
            conn.execute("UPDATE tasks SET status='failed' WHERE task_type='get_params'", []).unwrap();
            // OLT basi satu definisi dgn label kartu/rx_compare:
            // umur > maks(900, 2x jeda cek); 901 dtk > 900 dtk.
            let old = (OffsetDateTime::now_utc() - time::Duration::seconds(901)).format(&Rfc3339).unwrap();
            conn.execute("UPDATE olts SET polling_enabled=1, poll_secs=300, last_success_at=?1 WHERE id=?2", params![old, olt_id]).unwrap();
        }
        db.add_audit_log_role("admin", "admin", "login_failed", "panel", "Login gagal dari 10.0.0.9")
            .unwrap();
        // Berkas cadangan otomatis di samping DB.
        let backup_dir = path.parent().unwrap().join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();
        let backup_file = backup_dir.join(format!(
            "gobesnet-acs-insights-test-{}.db",
            std::process::id()
        ));
        std::fs::write(&backup_file, b"isi-cadangan-tes").unwrap();

        let admin = db.insights("admin", Some(true)).unwrap();
        assert_eq!(admin["summary"]["total"], 3);
        assert_eq!(admin["summary"]["online"], 2);
        assert_eq!(admin["summary"]["offline"], 1);
        assert_eq!(admin["summary"]["rx_critical"], 1);
        assert_eq!(admin["summary"]["onu_total"], 3);
        assert_eq!(admin["summary"]["onu_unmatched"], 2);
        assert_eq!(admin["summary"]["pending_tasks"], 1);
        assert_eq!(admin["summary"]["running_tasks"], 1);
        assert_eq!(admin["summary"]["failed_tasks"], 1);
        assert_eq!(admin["summary"]["queue_tasks"], 2);
        assert_eq!(admin["summary"]["olts_stale"], 1);
        let stats = db.stats().unwrap();
        let health = db.system_health().unwrap();
        let briefing = db.briefing_snapshot().unwrap();
        assert_eq!((stats.pending_tasks, stats.running_tasks, stats.failed_tasks), (1, 1, 1));
        assert_eq!((health.pending_tasks, health.running_tasks, health.failed_tasks), (1, 1, 1));
        assert_eq!((briefing.pending_tasks, briefing.running_tasks, briefing.failed_tasks), (1, 1, 1));
        // Dasbor + Briefing tertanam di snapshot yang sama:
        // antrean dan hitungan persis summary snapshot ini.
        assert_eq!(admin["dashboard"]["pending_tasks"], 1);
        assert_eq!(admin["dashboard"]["queue_tasks"], 2);
        assert_eq!(admin["dashboard"]["total_devices"],
            admin["summary"]["total"]);
        assert_eq!(admin["briefing_data"]["base"]["pending_tasks"], 1);
        assert_eq!(admin["briefing_data"]["base"]["total_devices"],
            admin["summary"]["total"]);
        // ODP + modem per ODP.
        let odp = &admin["odp"][0];
        assert_eq!(odp["name"], "ODP-1");
        assert_eq!(odp["total"], 2);
        assert_eq!(odp["online"], 1);
        assert_eq!(odp["devices"].as_array().unwrap().len(), 2);
        // Saran mapping nama mirip.
        let sugg = admin["mapping_suggestions"].as_array().unwrap();
        assert_eq!(sugg.len(), 1);
        assert_eq!(sugg[0]["onu_name"], "SitiAminaha");
        assert_eq!(sugg[0]["suggested_pppoe"], "siti.aminah");
        assert!(sugg[0]["confidence"].as_f64().unwrap() >= 80.0);
        assert_eq!(sugg[0]["name_mismatch"], true);
        assert!(sugg[0]["name_warning"].as_str().unwrap().contains("bisa beda"));
        assert!(sugg[0]["reason"].as_str().unwrap().contains("bukan bukti pelanggan yang sama"));
        assert_eq!(admin["summary"]["mapping_suggestions"], sugg.len() as i64);
        assert_eq!(
            admin["summary"]["priorities"],
            admin["priorities"].as_array().unwrap().len() as i64
        );
        // Modem offline kritis cukup satu prioritas offline, tidak dobel RX.
        let kinds: Vec<&str> = admin["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["kind"].as_str())
            .collect();
        assert!(kinds.contains(&"device_offline"), "{kinds:?}");
        assert!(!kinds.contains(&"rx_critical"), "offline tidak dobel kritis: {kinds:?}");
        assert!(kinds.contains(&"olt_stale"), "{kinds:?}");
        // Kapasitas PON dari cache nyata.
        let pon1 = admin["pon_capacity"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["port"] == 1)
            .unwrap();
        assert_eq!(pon1["used"], 2);
        assert_eq!(pon1["capacity"], 64);
        assert_eq!(pon1["free"], 62);
        assert_eq!(pon1["poll_secs"], 300);
        assert_eq!(pon1["cache_stale"], true);
        assert!(pon1["cache_age_secs"].as_i64().unwrap() >= 301);
        // Firmware lama V1.0.9 vs terbaru V1.0.10 model sama.
        let fw = admin["old_firmware"].as_array().unwrap();
        assert!(fw.iter().any(|r| r["firmware"] == "V1.0.9" && r["latest"] == "V1.0.10" && r["count"] == 1));
        // Isolir dari tag manual, sumbernya jujur.
        assert!(admin["summary"]["isolated"].is_null()); assert_eq!(admin["summary"]["isolated_manual"],1);
        assert_eq!(admin["isolated"][0]["name"], "joko");
        assert!(admin["isolated"][0]["source"].as_str().unwrap().contains("Tag"));
        assert_eq!(admin["isolated_status"]["known"], false); assert_eq!(admin["isolated_status"]["partial"], true);
        // Keamanan admin: kata sandi bawaan terdeteksi, tanpa nilainya.
        let sec = admin["security"].as_array().unwrap();
        assert!(sec.iter().any(|r| r["key"] == "admin_password_changed" && r["status"] == "danger"));
        assert!(sec.iter().any(|r| r["key"] == "failed_logins"));
        // Cadangan admin: berkas nyata terbaca, restore jujur belum ada.
        assert!(admin["backup"]["filename"].as_str().unwrap().contains("gobesnet-acs-"));
        assert!(admin["backup"]["restore_status"].as_str().unwrap().contains("Belum pernah"));
        // Audit admin terbaca.
        assert!(admin["audit"].as_array().unwrap().iter().any(|r| r["action"] == "login_failed"));
        // Riwayat: offline, reboot, wifi.
        let hist_kinds: Vec<&str> = admin["device_history"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["kind"].as_str())
            .collect();
        assert!(hist_kinds.contains(&"offline"), "{hist_kinds:?}");
        assert!(hist_kinds.contains(&"reboot"), "{hist_kinds:?}");
        assert!(hist_kinds.contains(&"wifi"), "{hist_kinds:?}");
        // Grafik sinyal: 30 hari memuat hari lama, 7 hari tidak.
        assert!(admin["signal_trend"]["days30"].as_array().unwrap().len() >= 2);
        assert!(admin["signal_trend"]["days7"].as_array().unwrap().len() >= 1);
        // Tidak ada rahasia bocor di JSON admin sekalipun.
        let admin_text = admin.to_string();
        assert!(!admin_text.contains("rahasia-wifi-xyz"));
        assert!(!admin_text.contains("admin123"));
        assert!(!admin_text.contains("kata-sandi-kuat-123"));

        // Viewer/teknisi: bagian sensitif tertutup, data operasional tetap.
        for role in ["viewer", "teknisi"] {
            let v = db.insights(role, None).unwrap();
            assert_eq!(v["summary"]["total"], 3);
            assert_eq!(v["security"].as_array().unwrap().len(), 1);
            assert!(v["security"][0]["detail"].as_str().unwrap().contains("Hanya admin"));
            assert!(v["audit"][0]["detail"].as_str().unwrap().contains("Hanya admin"));
            assert!(v["backup"]["status"].as_str().unwrap().contains("Hanya admin"));
            assert!(v["backup"].get("filename").is_none());
            let text = v.to_string();
            assert!(!text.contains("login_failed"));
            assert!(!text.contains("gobesnet-acs-insights-test"));
            assert!(!text.contains("rahasia-wifi-xyz"));
        }

        let _ = std::fs::remove_file(&backup_file);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn insights_db_kosong_isolir_tidak_dikarang() {
        let (db, path) = temp_db("kosong");
        let v = db.insights("admin", None).unwrap();
        assert_eq!(v["summary"]["total"], 0);
        assert!(v["summary"]["isolated"].is_null());
        assert_eq!(v["isolated_status"]["known"], false);
        assert!(v["isolated"].as_array().unwrap().is_empty());
        assert!(v["odp"].as_array().unwrap().is_empty());
        assert!(v["pon_capacity"].as_array().unwrap().is_empty());
        assert!(v["signal_trend"]["days30"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pon_penuh_saran_unik_dan_cakupan_wifi_jujur() {
        let (db, path) = temp_db("pon");
        // 3 modem, hanya 1 kata sandi WiFi terbaca -> belum boleh "Aman".
        for (id, pppoe) in [("d1", "budi.santoso"), ("d2", "siti.aminah"), ("d3", "joko.prasetyo")] {
            let mut d = sample_device(id);
            d.pppoe_username = pppoe.into();
            if id != "d1" { d.wlan_password = String::new(); }
            db.upsert_device_inform(&d, &HashMap::new()).unwrap();
        }
        let olt_id = db.list_olts().unwrap()[0].id;
        let mut onus = Vec::new();
        // PON 1 penuh 64 ONU; dua nama mirip modem yang sama tidak boleh
        // menghasilkan dua saran ke modem yang sama.
        for i in 1..=64 {
            let name = match i {
                1 => "BudiSantosa".to_string(),
                2 => "BudiSantosi".to_string(),
                3 => "SitiAminaha".to_string(),
                _ => format!("ONU-{i}"),
            };
            onus.push(OltOnuRecord {
                olt_id, olt_name: String::new(), idx: i.to_string(), name,
                mac: format!("AA:BB:CC:DD:{:02X}:{:02X}", i / 256, i % 256),
                pon_port: 1, status: "online".into(), rx_power: Some(-22.0),
                tx_power: Some(2.0), distance_m: Some(100), last_seen: now_rfc3339(),
            });
        }
        // PON 2: 51/64 (80%) tidak boleh masuk prioritas hampir penuh.
        for i in 1..=51 {
            onus.push(OltOnuRecord {
                olt_id, olt_name: String::new(), idx: format!("2-{i}"),
                name: format!("ONU2-{i}"),
                mac: format!("AA:BB:CC:EE:{:02X}:{:02X}", i / 256, i % 256),
                pon_port: 2, status: "online".into(), rx_power: Some(-22.0),
                tx_power: Some(2.0), distance_m: Some(100), last_seen: now_rfc3339(),
            });
        }
        db.replace_olt_onus(olt_id, &onus).unwrap();
        let v = db.insights("admin", None).unwrap();
        let pon = v["pon_capacity"].as_array().unwrap();
        assert_eq!(pon.iter().find(|x| x["port"] == 1).unwrap()["status"], "penuh");
        assert_eq!(pon.iter().find(|x| x["port"] == 2).unwrap()["status"], "cukup");
        let titles: Vec<&str> = v["priorities"].as_array().unwrap().iter()
            .filter_map(|x| x["title"].as_str()).collect();
        assert!(titles.iter().any(|t| t.contains("PON 1 penuh (64/64 ONU)")), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains("PON 2")), "{titles:?}");
        // Saran: modem tidak dobel, skor desimal tidak seragam.
        let sugg = v["mapping_suggestions"].as_array().unwrap();
        let mut targets: Vec<&str> = sugg.iter().filter_map(|x| x["suggested_pppoe"].as_str()).collect();
        let total = targets.len();
        targets.sort(); targets.dedup();
        assert_eq!(targets.len(), total, "saran ke modem yang sama dobel");
        assert_eq!(v["summary"]["mapping_suggestions"], total as i64);
        let scores: Vec<f64> = sugg.iter().filter_map(|x| x["confidence"].as_f64()).collect();
        assert!(scores.iter().all(|c| *c < 100.0));
        if scores.len() > 1 {
            assert!(scores.iter().any(|c| (c - scores[0]).abs() > 0.01), "skor seragam: {scores:?}");
        }
        // Keamanan WiFi: cakupan 1/3 -> info, bukan ok/Aman.
        let wifi = v["security"].as_array().unwrap().iter()
            .find(|x| x["key"] == "weak_wifi_password").unwrap().clone();
        assert!(wifi.get("ok").is_none(), "{wifi}");
        assert!(wifi["detail"].as_str().unwrap().contains("1 dari 3"), "{wifi}");
        let _ = std::fs::remove_file(&path);
    }
    fn seed_mikrotik(db: &Db, name: &str, host: &str, snap: PollSnapshot) -> i64 {
        let input = MikrotikInput {
            name: name.into(), host: host.into(), port: 8728,
            username: "acs".into(), password: Some("rahasia-router".into()),
            enabled: true, selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let created = db.create_mikrotik(&input).unwrap();
        db.record_mikrotik_poll(created.id, &snap).unwrap();
        created.id
    }

    #[test]
    fn isolir_dari_totals_backend_dedup_dan_rekonsiliasi() {
        let (db, path) = temp_db("isolir-totals");
        // Budi: lemah laporan modem (-25 <= -24), ONU-nya sehat.
        let mut budi = sample_device("dev-budi");
        budi.pppoe_username = "budi".into();
        budi.wan_mac = "AA:BB:CC:DD:EE:01".into();
        budi.rx_power = Some(-25.0);
        db.upsert_device_inform(&budi, &HashMap::new()).unwrap();
        // Siti: modem sehat, ONU lemah bacaan OLT (-26 <= -24).
        let mut siti = sample_device("dev-siti");
        siti.pppoe_username = "siti".into();
        siti.wan_mac = "AA:BB:CC:DD:EE:02".into();
        siti.rx_power = Some(-20.0);
        db.upsert_device_inform(&siti, &HashMap::new()).unwrap();
        // Joko: tag manual isolir, juga terdeteksi MikroTik.
        let mut joko = sample_device("dev-joko");
        joko.pppoe_username = "joko".into();
        joko.tags = vec!["isolir".into()];
        db.upsert_device_inform(&joko, &HashMap::new()).unwrap();
        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = |idx: &str, name: &str, mac: &str, rx: f64| OltOnuRecord {
            olt_id, olt_name: String::new(), idx: idx.into(), name: name.into(),
            mac: mac.into(), pon_port: 1, status: "online".into(),
            rx_power: Some(rx), tx_power: Some(2.0), distance_m: Some(100),
            last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(olt_id, &[
            onu("1", "ONU-BUDI", "AA:BB:CC:DD:EE:01", -20.0),
            onu("2", "ONU-SITI", "AA:BB:CC:DD:EE:02", -26.0),
            onu("3", "ONU-ASING", "AA:BB:CC:DD:EE:99", -21.0),
        ]).unwrap();
        // Totals backend: PPPoE aktif 2/5 akun, isolir 2 (1 aktif);
        // voucher aktif 3/10, isolir 1 (1 aktif). Daftar pengguna
        // sengaja dobel varian huruf/@domain untuk dedup.
        seed_mikrotik(&db, "PPPoE Utama", "192.168.4.1", PollSnapshot {
            identity: "Gobes".into(), uptime: "2d".into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(),
                kind: "ether".into(), running: true, rx_bytes: Some(1_000_000),
                tx_bytes: Some(500_000), ..Default::default() }],
            ppp_active: Some(2), ppp_total: Some(5), ppp_isolir: Some(2),
            ppp_isolir_users: vec!["JOKO@gobes".into(), "siti".into(), "joko".into()],
            ppp_isolir_active: Some(1),
            ppp_isolir_active_users: vec!["joko".into()],
            ppp_isolir_offline_users: vec!["siti".into()],
            hotspot_active: Some(3), hotspot_total: Some(10), hotspot_isolir: Some(1),
            hotspot_isolir_users: vec!["voucher1".into(), "VOUCHER1@wifi".into()],
            hotspot_isolir_active: Some(1),
            hotspot_isolir_active_users: vec!["voucher1".into()],
            ..Default::default()
        });
        let v = db.insights("admin", None).unwrap();
        // Angka Pusat/TV = totals backend, terpisah PPPoE/voucher.
        assert_eq!(v["summary"]["isolated"], 3);
        assert_eq!(v["summary"]["isolated_pppoe"], 2);
        assert_eq!(v["summary"]["isolated_voucher"], 1);
        assert_eq!(v["summary"]["isolated_active"], 2);
        assert_eq!(v["summary"]["isolated_offline"], 1);
        assert_eq!(v["summary"]["isolated_manual"], 1);
        assert_eq!(v["summary"]["ppp_active"], 2);
        assert_eq!(v["summary"]["ppp_total"], 5);
        assert_eq!(v["summary"]["ppp_offline"], 3);
        assert_eq!(v["mikrotik"]["totals"]["isolir_detected"], 3);
        assert_eq!(v["mikrotik"]["totals"]["isolir_active"], 2);
        assert_eq!(v["mikrotik"]["totals"]["isolir_offline"], 1);
        assert_eq!(v["mikrotik"]["totals"]["isolir_billing_verified"], false);
        assert_eq!(v["isolated_status"]["known"], true);
        assert_eq!(v["isolated_status"]["billing_verified"], false);
        assert!(v["isolated_status"]["note"].as_str().unwrap()
            .contains("belum terverifikasi Billing"));
        // Daftar ter-dedup: joko sekali (tag+MikroTik), siti, voucher1.
        let list = v["isolated"].as_array().unwrap();
        assert_eq!(list.len(), 3, "{list:?}");
        assert_eq!(v["summary"]["isolated_list_count"], 3);
        let status_of = |name: &str| list.iter()
            .find(|row| row["username"].as_str()
                .is_some_and(|u| u.eq_ignore_ascii_case(name)
                    || u.to_lowercase().starts_with(&format!("{}@", name.to_lowercase()))))
            .map(|row| row["session_status"].clone());
        assert_eq!(status_of("joko"), Some(json!("aktif")));
        assert_eq!(status_of("siti"), Some(json!("offline")));
        assert_eq!(status_of("voucher1"), Some(json!("aktif")));
        assert_eq!(v["mikrotik"]["routers"][0]["ppp_isolir_active_users"],
            json!(["JOKO@gobes"]));
        assert_eq!(v["mikrotik"]["routers"][0]["ppp_isolir_offline_users"],
            json!(["siti"]));
        let joko_rows: Vec<&Value> = list.iter()
            .filter(|r| r["name"] == "joko").collect();
        assert_eq!(joko_rows.len(), 1);
        assert_eq!(joko_rows[0]["device_id"], "dev-joko");
        assert!(joko_rows[0]["source"].as_str().unwrap().contains("Tag"));
        assert!(joko_rows[0]["source"].as_str().unwrap().contains("MikroTik"));
        assert!(list.iter().any(|r| r["kind"] == "Voucher" && r["name"] == "voucher1"));
        // Rekonsiliasi populasi: OLT 3 ONU vs ACS 3 modem, PPPoE 2/5.
        let pop = &v["population"];
        assert_eq!(pop["olt"]["onus"], 3);
        assert_eq!(pop["acs"]["devices"], 3);
        assert_eq!(pop["olt"]["matched_onus"], 2);
        assert_eq!(pop["olt"]["unmatched_onus"], 1);
        assert_eq!(pop["acs"]["devices_without_matched_onu"], 1);
        assert_eq!(pop["pppoe"]["active"], 2);
        assert_eq!(pop["pppoe"]["accounts_total"], 5);
        assert_eq!(pop["pppoe"]["accounts_offline"], 3);
        let notes = pop["notes"].to_string();
        assert!(notes.contains("populasi berbeda"), "{notes}");
        assert!(notes.contains("tidak sedang sesi"), "{notes}");
        // Lemah ACS 1 (budi) vs OLT 1 (siti), pasangan cocok terpisah.
        let weak = &v["weak_reconciliation"];
        assert_eq!(weak["acs_weak"], 1);
        assert_eq!(weak["olt_weak"], 1);
        assert_eq!(weak["matched_pairs_compared"], 2);
        assert_eq!(weak["weak_acs_only"], 1);
        assert_eq!(weak["weak_olt_only"], 1);
        assert_eq!(weak["weak_both"], 0);
        assert!(weak["note"].as_str().unwrap().contains("memang bisa beda"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn total_pppoe_mustahil_tidak_ditampilkan() {
        let (db, path) = temp_db("mustahil");
        // Aktif 10 > total akun 5 dan isolir 7 > 5: mustahil.
        seed_mikrotik(&db, "PPPoE Rusak", "192.168.4.1", PollSnapshot {
            identity: "Gobes".into(), uptime: "2d".into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(),
                kind: "ether".into(), running: true, rx_bytes: Some(1_000_000),
                tx_bytes: Some(500_000), ..Default::default() }],
            ppp_active: Some(10), ppp_total: Some(5), ppp_isolir: Some(7),
            ppp_isolir_users: (1..=7).map(|i| format!("isolir{i}")).collect(), ppp_isolir_active: Some(9),
            hotspot_active: Some(0), hotspot_total: Some(10), hotspot_isolir: Some(0),
            hotspot_isolir_users: vec![], hotspot_isolir_active: Some(0),
            ..Default::default()
        });
        let v = db.insights("admin", None).unwrap();
        assert!(v["summary"]["ppp_active"].is_null(), "{}", v["summary"]);
        assert_eq!(v["summary"]["ppp_total"], 5, "total akun masuk akal tetap tampil");
        assert!(v["summary"]["isolated"].is_null());
        assert!(v["mikrotik"]["totals"]["ppp_active"].is_null());
        assert!(v["mikrotik"]["totals"]["isolir_detected"].is_null());
        assert_eq!(v["isolated_status"]["known"], false);
        assert!(v["isolated"].as_array().unwrap().is_empty(),
            "daftar dari total mustahil tidak ditampilkan");
        assert!(v["population"]["totals_issues"].to_string().contains("melebihi"));
        assert!(v["priorities"].as_array().unwrap().iter()
            .any(|p| p["kind"] == "mikrotik_totals_implausible"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn isolir_parsial_basi_tidak_dijumlahkan() {
        let (db, path) = temp_db("parsial");
        let snap = |isolir: i64, user: &str| PollSnapshot {
            identity: "Gobes".into(), uptime: "2d".into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(),
                kind: "ether".into(), running: true, rx_bytes: Some(1_000_000),
                tx_bytes: Some(500_000), ..Default::default() }],
            ppp_active: Some(2), ppp_total: Some(5), ppp_isolir: Some(isolir),
            ppp_isolir_users: vec![user.into()], ppp_isolir_active: Some(0),
            hotspot_active: Some(0), hotspot_total: Some(10), hotspot_isolir: Some(0),
            hotspot_isolir_users: vec![], hotspot_isolir_active: Some(0),
            ..Default::default()
        };
        seed_mikrotik(&db, "PPPoE Segar", "192.168.4.1", snap(1, "segar"));
        let stale_id = seed_mikrotik(&db, "PPPoE Basi", "192.168.4.2", snap(1, "basi"));
        // Router kedua basi: totals backend null, bukan jumlah router
        // pertama saja dan bukan daftar basi.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotiks SET ppp_checked_at=ppp_checked_at-3600, ppp_isolir_checked_at=ppp_isolir_checked_at-3600 WHERE id=?1",
                params![stale_id]).unwrap();
        }
        let v = db.insights("admin", None).unwrap();
        assert!(v["summary"]["isolated"].is_null(), "{}", v["summary"]);
        assert!(v["summary"]["isolated_pppoe"].is_null());
        assert_eq!(v["isolated_status"]["known"], false);
        assert!(v["isolated"].as_array().unwrap().is_empty(), "{}", v["isolated"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn insights_rx_compare_hitungan_contoh_dan_prioritas() {
        let (db, path) = temp_db("rx-compare");
        // Ambang lemah live Imam: -26 (optimal -20, alarm -28).
        {
            let conn = db.conn();
            for (k, v) in [("rx_optimal_threshold", "-20"),
                           ("rx_good_threshold", "-26"),
                           ("rx_alarm_threshold", "-28")] {
                conn.execute(
                    "INSERT INTO settings(key,value) VALUES(?1,?2) \
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![k, v]).unwrap();
            }
        }
        // SUSANTI: modem lemah segar, OLT sehat segar, selisih 1,76.
        let mut susanti = sample_device("dev-susanti");
        susanti.pppoe_username = "SUSANTI".into();
        susanti.wan_mac = "AA:BB:CC:DD:EE:10".into();
        susanti.rx_power = Some(-27.45);
        db.upsert_device_inform(&susanti, &HashMap::new()).unwrap();
        // Budi: modem + OLT sama-sama lemah segar = terkonfirmasi.
        let mut budi = sample_device("dev-budi2");
        budi.pppoe_username = "budi.lemah".into();
        budi.wan_mac = "AA:BB:CC:DD:EE:11".into();
        budi.rx_power = Some(-27.0);
        db.upsert_device_inform(&budi, &HashMap::new()).unwrap();
        // Siti: modem lemah dua sampel berturut-turut, tanpa ONU.
        let mut siti = sample_device("dev-siti2");
        siti.pppoe_username = "siti.lemah".into();
        siti.rx_power = Some(-27.2);
        db.upsert_device_inform(&siti, &HashMap::new()).unwrap();
        {
            let conn = db.conn();
            let prev = (OffsetDateTime::now_utc() - time::Duration::minutes(6))
                .format(&Rfc3339).unwrap();
            // Sampel siti sebelumnya (-26,8, 6 menit lalu) lalu sampel
            // terakhir -27,2 sekarang: urutan id = urutan waktu.
            conn.execute(
                "UPDATE rx_history SET rx_power=-26.8, created_at=?1 WHERE device_id='dev-siti2'",
                params![prev]).unwrap();
            conn.execute(
                "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-siti2',-27.2,?1)",
                params![now_rfc3339()]).unwrap();
            // Sampel SUSANTI sebelumnya sehat: tidak boleh terkonfirmasi
            // lewat jalur dua sampel.
            conn.execute(
                "UPDATE rx_history SET rx_power=-20.0, created_at=?1 WHERE device_id='dev-susanti'",
                params![prev]).unwrap();
            conn.execute(
                "INSERT INTO rx_history(device_id,rx_power,created_at) VALUES('dev-susanti',-27.45,?1)",
                params![now_rfc3339()]).unwrap();
        }
        let olt_id = db.list_olts().unwrap()[0].id;
        let onu = |idx: &str, name: &str, mac: &str, rx: f64| OltOnuRecord {
            olt_id, olt_name: String::new(), idx: idx.into(), name: name.into(),
            mac: mac.into(), pon_port: 1, status: "online".into(),
            rx_power: Some(rx), tx_power: Some(2.0), distance_m: Some(100),
            last_seen: now_rfc3339(),
        };
        db.replace_olt_onus(olt_id, &[
            onu("10", "ONU-SUSANTI", "AA:BB:CC:DD:EE:10", -25.6864),
            onu("11", "ONU-BUDI", "AA:BB:CC:DD:EE:11", -26.5),
        ]).unwrap();
        // OLT segar menurut jeda ceknya sendiri.
        {
            let conn = db.conn();
            conn.execute(
                "UPDATE olts SET polling_enabled=1, poll_secs=300, last_success_at=?1 WHERE id=?2",
                params![now_rfc3339(), olt_id]).unwrap();
        }
        let v = db.insights("admin", None).unwrap();
        assert_eq!(v["summary"]["rx_weak_confirmed"], 2, "{}", v["rx_compare"]);
        assert_eq!(v["summary"]["rx_weak_unconfirmed"], 1, "{}", v["rx_compare"]);
        assert_eq!(v["summary"]["rx_needs_check"], 1, "{}", v["rx_compare"]);
        let cmp = &v["rx_compare"];
        assert_eq!(cmp["threshold_dbm"], -26.0);
        let sus = cmp["examples_unconfirmed"].as_array().unwrap().iter()
            .find(|r| r["name"] == "SUSANTI").expect("contoh SUSANTI");
        assert_eq!(sus["rx_modem"], -27.45);
        assert_eq!(sus["rx_olt"], -25.69);
        assert_eq!(sus["rx_diff_db"], 1.76);
        assert_eq!(sus["classification"], "belum_terkonfirmasi");
        assert_eq!(sus["needs_check"], true);
        assert!(sus["modem_at"].as_str().is_some_and(|t| !t.is_empty()));
        assert!(sus["olt_at"].as_str().is_some_and(|t| !t.is_empty()));
        assert_eq!(sus["modem_fresh"], true);
        assert_eq!(sus["olt_fresh"], true);
        // Prioritas utama hanya terkonfirmasi; SUSANTI tidak jadi
        // alarm rx_weak per modem, melainkan catatan gabungan.
        let prio = v["priorities"].as_array().unwrap();
        assert!(prio.iter().any(|p| p["kind"] == "rx_weak"
            && p["title"].as_str().unwrap_or("").contains("budi.lemah")
            && p["title"].as_str().unwrap_or("").contains("terkonfirmasi")), "{prio:?}");
        assert!(!prio.iter().any(|p| (p["kind"] == "rx_weak" || p["kind"] == "rx_critical")
            && p["title"].as_str().unwrap_or("").contains("SUSANTI")), "{prio:?}");
        assert!(prio.iter().any(|p| p["kind"] == "rx_weak_unconfirmed"
            && p["level"] == "rendah"
            && p["detail"].as_str().unwrap_or("").contains("SUSANTI")), "{prio:?}");
        assert!(prio.iter().any(|p| p["kind"] == "rx_needs_check"
            && p["title"].as_str().unwrap_or("").contains("mapping/konektor")), "{prio:?}");
        let _ = std::fs::remove_file(&path);
    }

}
