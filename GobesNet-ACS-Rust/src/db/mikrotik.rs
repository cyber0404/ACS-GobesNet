//! MikroTik (0.3.5): konfigurasi router, sampel trafik, akumulasi
//! pemakaian harian, riwayat offline, backup config, lokasi peta.
//! Kata sandi router tersimpan di DB server (diperlukan untuk login API),
//! tidak pernah diserialisasi ke API/log/audit/GitHub.

use super::*;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const MIKROTIK_TABLES_SQL: &str = "
CREATE TABLE IF NOT EXISTS mikrotiks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL DEFAULT '',
    port INTEGER NOT NULL DEFAULT 8728,
    username TEXT NOT NULL DEFAULT '',
    password TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1,
    selected_interfaces TEXT NOT NULL DEFAULT '[]',
    location TEXT NOT NULL DEFAULT '',
    latitude REAL,
    longitude REAL,
    capacity_mbps REAL NOT NULL DEFAULT 0,
    ping_target TEXT NOT NULL DEFAULT '',
    backup_enabled INTEGER NOT NULL DEFAULT 0,
    backup_time TEXT NOT NULL DEFAULT '03:00',
    last_status TEXT NOT NULL DEFAULT 'belum_dicek',
    last_seen_at TEXT NOT NULL DEFAULT '',
    last_poll_at TEXT NOT NULL DEFAULT '',
    last_error TEXT NOT NULL DEFAULT '',
    identity TEXT NOT NULL DEFAULT '',
    board TEXT NOT NULL DEFAULT '',
    version TEXT NOT NULL DEFAULT '',
    uptime TEXT NOT NULL DEFAULT '',
    cpu_load REAL,
    ram_used INTEGER,
    ram_total INTEGER,
    temperature REAL,
    interfaces_json TEXT NOT NULL DEFAULT '[]',
    top_users_json TEXT NOT NULL DEFAULT '[]',
    ppp_active INTEGER,
    ppp_total INTEGER,
    ppp_isolir INTEGER,
    hotspot_active INTEGER,
    hotspot_total INTEGER,
    hotspot_isolir INTEGER,
    gateway TEXT NOT NULL DEFAULT '',
    ping_ms REAL,
    ping_loss REAL,
    ping_target_used TEXT NOT NULL DEFAULT '',
    last_ping_at INTEGER NOT NULL DEFAULT 0,
    last_ping_attempt_at INTEGER NOT NULL DEFAULT 0,
    ppp_checked_at INTEGER NOT NULL DEFAULT 0,
    rx_bps REAL NOT NULL DEFAULT 0,
    tx_bps REAL NOT NULL DEFAULT 0,
    data_since TEXT NOT NULL DEFAULT '',
    fail_since_at INTEGER NOT NULL DEFAULT 0,
    fail_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS mikrotik_counters (
    mikrotik_id INTEGER NOT NULL, interface TEXT NOT NULL,
    rx_bytes INTEGER NOT NULL DEFAULT 0, tx_bytes INTEGER NOT NULL DEFAULT 0,
    rx_bps REAL NOT NULL DEFAULT 0, tx_bps REAL NOT NULL DEFAULT 0,
    updated_ts INTEGER NOT NULL DEFAULT 0,
    updated_ms INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (mikrotik_id, interface)
);
CREATE TABLE IF NOT EXISTS mikrotik_samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    mikrotik_id INTEGER NOT NULL, ts INTEGER NOT NULL,
    rx_bps REAL NOT NULL DEFAULT 0, tx_bps REAL NOT NULL DEFAULT 0,
    cpu_load REAL, ram_pct REAL,
    ppp_active INTEGER, hotspot_active INTEGER,
    ping_ms REAL, ping_loss REAL
);
CREATE INDEX IF NOT EXISTS idx_mt_samples ON mikrotik_samples(mikrotik_id, ts);
CREATE TABLE IF NOT EXISTS mikrotik_hourly (
    mikrotik_id INTEGER NOT NULL, hour_ts INTEGER NOT NULL,
    rx_bps_sum REAL NOT NULL DEFAULT 0, tx_bps_sum REAL NOT NULL DEFAULT 0,
    rx_bps_max REAL NOT NULL DEFAULT 0, tx_bps_max REAL NOT NULL DEFAULT 0,
    total_bps_max REAL NOT NULL DEFAULT 0,
    samples INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (mikrotik_id, hour_ts)
);
CREATE TABLE IF NOT EXISTS mikrotik_iface_minute (
    mikrotik_id INTEGER NOT NULL, interface TEXT NOT NULL, minute_ts INTEGER NOT NULL,
    rx_bps_sum REAL NOT NULL DEFAULT 0, tx_bps_sum REAL NOT NULL DEFAULT 0,
    samples INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (mikrotik_id, interface, minute_ts)
);
CREATE TABLE IF NOT EXISTS mikrotik_usage_day (
    mikrotik_id INTEGER NOT NULL, day TEXT NOT NULL,
    rx_bytes INTEGER NOT NULL DEFAULT 0, tx_bytes INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (mikrotik_id, day)
);
CREATE TABLE IF NOT EXISTS mikrotik_user_usage (
    mikrotik_id INTEGER NOT NULL, day TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
    rx_bytes INTEGER NOT NULL DEFAULT 0, tx_bytes INTEGER NOT NULL DEFAULT 0,
    last_rx INTEGER, last_tx INTEGER,
    PRIMARY KEY (mikrotik_id, day, kind, username)
);
CREATE TABLE IF NOT EXISTS mikrotik_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    mikrotik_id INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT 'offline',
    detail TEXT NOT NULL DEFAULT '',
    started_at TEXT NOT NULL DEFAULT '', ended_at TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_mt_events ON mikrotik_events(mikrotik_id, id DESC);
CREATE TABLE IF NOT EXISTS mikrotik_backups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    mikrotik_id INTEGER NOT NULL, filename TEXT NOT NULL DEFAULT '',
    path TEXT NOT NULL DEFAULT '', size_bytes INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL DEFAULT 'manual', created_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS odp_locations (
    name TEXT PRIMARY KEY, location TEXT NOT NULL DEFAULT '',
    latitude REAL, longitude REAL, updated_at TEXT NOT NULL DEFAULT ''
);
";

#[derive(Debug, Clone, Serialize)]
pub struct MikrotikRecord {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub enabled: bool,
    pub selected_interfaces: Vec<String>,
    pub location: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub capacity_mbps: f64,
    pub ping_target: String,
    pub backup_enabled: bool,
    pub backup_time: String,
    pub last_status: String,
    pub last_seen_at: String,
    pub last_poll_at: String,
    pub last_error: String,
    pub identity: String,
    pub board: String,
    pub version: String,
    pub uptime: String,
    pub cpu_load: Option<f64>,
    pub ram_used: Option<i64>,
    pub ram_total: Option<i64>,
    pub temperature: Option<f64>,
    pub interfaces: Value,
    pub top_users: Value,
    pub ppp_active: Option<i64>,
    pub ppp_total: Option<i64>,
    pub ppp_isolir: Option<i64>,
    pub hotspot_active: Option<i64>,
    pub hotspot_total: Option<i64>,
    pub hotspot_isolir: Option<i64>,
    pub gateway: String,
    pub ping_ms: Option<f64>,
    pub ping_loss: Option<f64>,
    pub ping_target_used: String,
    pub last_ping_at: i64,
    pub last_ping_attempt_at: i64,
    pub ppp_checked_at: i64,
    pub hotspot_checked_at: i64,
    pub ppp_secret_checked_at: i64,
    pub hotspot_user_checked_at: i64,
    pub traffic_checked_at: i64,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub data_since: String,
    /// Awal rentetan poll gagal beruntun (unix detik, 0 = tidak ada).
    /// Satu kegagalan sesaat (mis. os error 11 / WouldBlock saat
    /// membaca API) bukan bukti router offline: status offline dan
    /// peringatannya hanya sesudah rentetan ini >= 2 menit.
    pub fail_since_at: i64,
    pub fail_count: i64,
    pub created_at: String,
    pub updated_at: String,
}
/// PPPoE hanya disebut "sekarang" bila /ppp/active benar-benar
/// terbaca pada poll online terakhir dan umurnya masih masuk akal
/// untuk poll 5 detik. Angka lama sesudah router offline/poll macet
/// tidak boleh ikut total seolah masih segar.
pub const PPP_FRESH_MAX_AGE_SECS: i64 = 30;
/// Poll gagal beruntun minimal selama ini sebelum router dinyatakan
/// offline dan peringatan offline dibuat. Di bawah itu data terakhir
/// ditahan apa adanya (bukan trafik 0), dilabeli basi beserta umurnya,
/// dan tetap masuk total gabungan selama sumbernya memang segar saat
/// kegagalan mulai. Poll berkala berjalan tiap 5 detik, jadi ini
/// kira-kira 24 kegagalan beruntun, bukan satu kedipan koneksi.
pub const POLL_FAILURE_OFFLINE_SECS: i64 = 120;
/// Batas kewajaran laju satu interface/router. RB5009 SFP+ 10G;
/// 25 Gbps memberi ruang bonding, tetapi menolak lonjakan ratusan Gbps
/// akibat counter basi/duplikat/gap yang dibagi interval sangat pendek.
pub const MAX_PLAUSIBLE_BPS: f64 = 25_000_000_000.0;
pub fn normalize_top_username(name: &str) -> String {
    let mut n = name.trim().trim_matches(|c| c=='<' || c=='>').trim().to_lowercase();
    for prefix in ["pppoe-","hotspot-","queue-"] { if let Some(x)=n.strip_prefix(prefix) { n=x.to_string(); } }
    // Realm PPPoE bukan pengguna lain: "budi@gobes" == "budi"
    // (sama seperti pencocokan sesi di src/mikrotik.rs). Tanpa ini
    // varian @domain lolos dedup dan bisa terhitung dua kali.
    let n = n.split('@').next().unwrap_or("").trim().to_string();
    n.trim_matches(|c| c=='<' || c=='>').trim().to_string()
}

/// Jenis pengguna ternormalisasi. Alias lama/kosong tidak boleh
/// menjadi jenis kedua untuk sesi yang sama (itu menggelembungkan
/// top PPPoE/voucher saat digabung antar-jenis).
pub fn normalize_top_kind(kind: &str) -> String {
    match kind.trim().to_lowercase().as_str() {
        "" | "ppp" | "pppoe" => "pppoe".into(),
        "hotspot" | "voucher" => "voucher".into(),
        other => other.to_string(),
    }
}

/// Hanya sesi PPPoE/voucher (atau gabungannya) yang boleh masuk top
/// dan pemakaian per pengguna. Jenis lain dari snapshot/DB lama
/// (queue agregat, label bebas) bukan pengguna: membiarkannya lolos
/// membuat ranking palsu yang tidak terikat kesegaran sumber mana pun.
pub fn is_known_top_kind(kind: &str) -> bool {
    matches!(kind, "pppoe" | "voucher" | "campuran")
}

/// Daftar isolir tanpa duplikat varian nama/@domain, urut nama.
/// Bentuk nama pertama dipertahankan untuk tampilan.
fn dedup_isolir_users(users: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for u in users {
        let key = normalize_top_username(u);
        if !key.is_empty() && seen.insert(key) {
            out.push(u.trim().to_string());
        }
    }
    out.sort_by(|a, b| normalize_top_username(a).cmp(&normalize_top_username(b))
        .then_with(|| a.cmp(b)));
    out
}

/// Samakan hitungan isolir dengan daftar nama yang benar-benar ada.
/// Duplikat varian nama/@domain tidak menggelembungkan total. Bila
/// daftar nama lebih sedikit daripada total mentah, daftar itu
/// sebagian: total dipertahankan dan status per nama hanya dikirim
/// bila daftar aktif/offline terbukti lengkap (jumlahnya cocok),
/// bukan daftar sebagian yang bisa disalahartikan frontend sebagai
/// daftar lengkap. Sumber tak terbaca (total None) tidak menyisakan
/// nama/aktif lama yang tampil seolah pasti.
fn sanitize_isolir(
    count: Option<i64>,
    users: &[String],
    active: Option<i64>,
    active_users: &[String],
    offline_users: &[String],
) -> (Option<i64>, Vec<String>, Option<i64>, Option<Vec<String>>, Option<Vec<String>>) {
    let Some(raw_count) = count.filter(|c| *c >= 0) else {
        return (None, Vec::new(), None, None, None);
    };
    let raw_named = users.iter()
        .filter(|u| !normalize_top_username(u).is_empty()).count() as i64;
    let users = dedup_isolir_users(users);
    let count = if users.is_empty() || raw_named < raw_count {
        raw_count
    } else {
        users.len() as i64
    };
    let display: HashMap<String, String> = users.iter()
        .map(|u| (normalize_top_username(u), u.clone())).collect();
    let subset = |list: &[String]| -> Vec<String> {
        dedup_isolir_users(list).into_iter()
            .filter_map(|u| display.get(&normalize_top_username(&u)).cloned())
            .collect()
    };
    let mut active_list = subset(active_users);
    let mut offline_list = subset(offline_users);
    // Nama yang diklaim aktif sekaligus offline statusnya tidak
    // diketahui; jangan pilih salah satu secara acak.
    let active_keys: std::collections::HashSet<String> = active_list.iter()
        .map(|u| normalize_top_username(u)).collect();
    let offline_keys: std::collections::HashSet<String> = offline_list.iter()
        .map(|u| normalize_top_username(u)).collect();
    let overlap: std::collections::HashSet<String> =
        active_keys.intersection(&offline_keys).cloned().collect();
    if !overlap.is_empty() {
        active_list.retain(|u| !overlap.contains(&normalize_top_username(u)));
        offline_list.retain(|u| !overlap.contains(&normalize_top_username(u)));
    }
    let users_complete = count == users.len() as i64;
    let mut active = active.map(|a| a.clamp(0, count));
    if active.is_none() {
        if users_complete
            && active_list.len() + offline_list.len() == users.len()
            && (!active_list.is_empty() || !offline_list.is_empty() || count == 0) {
            active = Some(active_list.len() as i64);
        } else if !active_list.is_empty() && offline_list.is_empty() {
            // Daftar aktif eksplisit dari pembaca router adalah
            // daftar lengkap; jumlahnya menjadi aktif diketahui.
            active = Some(active_list.len() as i64);
        } else if !offline_list.is_empty() && active_list.is_empty() {
            active = Some((count - offline_list.len() as i64).clamp(0, count));
        }
    }
    let Some(active_count) = active else {
        return (Some(count), users, None, None, None);
    };
    let offline_count = count - active_count;
    // Daftar yang jumlahnya melebihi hitungan aktif/offline adalah
    // tidak konsisten: status per nama belum diketahui.
    if active_list.len() as i64 > active_count
        || offline_list.len() as i64 > offline_count {
        return (Some(count), users, Some(active_count), None, None);
    }
    if active_count == 0 {
        active_list = Vec::new();
        offline_list = users.clone();
    } else if offline_count == 0 {
        active_list = users.clone();
        offline_list = Vec::new();
    } else if users_complete
        && active_list.len() as i64 == active_count
        && offline_list.is_empty() {
        let keys: std::collections::HashSet<String> = active_list.iter()
            .map(|u| normalize_top_username(u)).collect();
        offline_list = users.iter()
            .filter(|u| !keys.contains(&normalize_top_username(u))).cloned().collect();
    } else if users_complete
        && offline_list.len() as i64 == offline_count
        && active_list.is_empty() {
        let keys: std::collections::HashSet<String> = offline_list.iter()
            .map(|u| normalize_top_username(u)).collect();
        active_list = users.iter()
            .filter(|u| !keys.contains(&normalize_top_username(u))).cloned().collect();
    }
    let active_out = (active_list.len() as i64 == active_count)
        .then_some(active_list);
    let offline_out = (offline_list.len() as i64 == offline_count)
        .then_some(offline_list);
    (Some(count), users, Some(active_count), active_out, offline_out)
}

fn fresh_at(enabled: bool, status: &str, checked_at: i64, now: i64) -> bool {
    enabled && status == "online" && checked_at > 0
        && now >= checked_at && now - checked_at <= PPP_FRESH_MAX_AGE_SECS
}

/// Keadaan poll efektif pada satu waktu. `held` = poll sedang gagal
/// tetapi rentetannya belum 2 menit: router TIDAK dinyatakan offline,
/// data terakhir ditahan dengan label basi + umur. `offline` hanya
/// sesudah gagal beruntun >= POLL_FAILURE_OFFLINE_SECS (atau status
/// offline lama yang rentetannya memang sudah melewati batas itu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollHealth {
    pub status: &'static str,
    pub held: bool,
    pub offline: bool,
    pub fail_since_at: Option<i64>,
    pub fail_secs: i64,
    pub seen_ts: Option<i64>,
    pub data_age_secs: Option<i64>,
}

impl MikrotikRecord {
    fn rfc3339_ts(value: &str) -> Option<i64> {
        OffsetDateTime::parse(value, &Rfc3339).ok().map(|t| t.unix_timestamp())
    }
    pub fn poll_health_at(&self, now: i64) -> PollHealth {
        let seen_ts = Self::rfc3339_ts(&self.last_seen_at);
        let data_age_secs = seen_ts.map(|seen| (now - seen).max(0));
        // DB lama (sebelum fail_since_at ada) bisa menyimpan offline
        // dari satu kegagalan sesaat: last_poll_at adalah kegagalan
        // terakhir yang tercatat. Bila itu masih <2 menit sesudah
        // router terakhir terbaca, rentetannya belum terbukti 2 menit
        // beruntun, jadi perlakukan sebagai ditahan-basi, bukan
        // offline. Kegagalan berikutnya akan menulis fail_since_at
        // yang sebenarnya.
        let legacy_fail_since = if self.fail_since_at <= 0
            && self.last_status == "offline" {
            match (seen_ts, Self::rfc3339_ts(&self.last_poll_at)) {
                (Some(seen), Some(poll)) if poll >= seen
                    && poll - seen < POLL_FAILURE_OFFLINE_SECS => Some(poll),
                _ => None,
            }
        } else { None };
        let fail_since_at = if self.fail_since_at > 0 {
            Some(self.fail_since_at)
        } else {
            legacy_fail_since
        };
        let fail_secs = fail_since_at.map(|since| (now - since).max(0)).unwrap_or(0);
        let held = self.enabled && fail_since_at.is_some()
            && fail_secs < POLL_FAILURE_OFFLINE_SECS;
        let offline = self.enabled && !held && (self.last_status == "offline"
            || (fail_since_at.is_some()
                && fail_secs >= POLL_FAILURE_OFFLINE_SECS));
        let status = if offline {
            "offline"
        } else if held && seen_ts.is_some() {
            // Data terakhir masih ditahan: bukan offline, bukan pula
            // segar. Frontend melabelinya basi dari data_stale/umur.
            "online"
        } else if held {
            // Belum pernah terbaca dan poll baru gagal sesaat:
            // belum diketahui, bukan offline.
            "belum_dicek"
        } else if self.last_status == "online" {
            "online"
        } else {
            "belum_dicek"
        };
        PollHealth { status, held, offline, fail_since_at, fail_secs,
                     seen_ts, data_age_secs }
    }
    /// Satu sumber (PPPoE/voucher/trafik/isolir/telemetri) boleh
    /// dipakai sebagai angka sekarang bila segar, ATAU sedang ditahan
    /// dan sumber itu memang segar saat rentetan kegagalan mulai.
    /// Sumber yang sudah basi sebelum poll gagal tidak dihidupkan
    /// lagi oleh masa tahan ini.
    pub fn source_usable_at(&self, checked_at: i64, now: i64) -> bool {
        let health = self.poll_health_at(now);
        if fresh_at(self.enabled, health.status, checked_at, now) {
            return true;
        }
        match (health.held, health.fail_since_at) {
            (true, Some(since)) => checked_at > 0 && checked_at <= since
                && since - checked_at <= PPP_FRESH_MAX_AGE_SECS,
            _ => false,
        }
    }
}

impl MikrotikRecord {
    pub fn password_set(&self) -> bool { !self.password.is_empty() }
    pub fn ppp_fresh_at(&self, now: i64) -> bool {
        self.ppp_active.is_some()
            && fresh_at(self.enabled, self.poll_health_at(now).status,
                        self.ppp_checked_at, now)
    }
    pub fn to_api_json(&self) -> Value {
        self.to_api_json_at(now_ts())
    }
    pub fn to_api_json_at(&self, now: i64) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        if let Some(o) = v.as_object_mut() {
            o.remove("password");
            o.insert("password_set".into(), json!(self.password_set()));
            // Status efektif: kegagalan sesaat (<2 menit beruntun)
            // tidak melabeli router offline dan tidak menolkan
            // trafik; data terakhir ditahan + label basi/umur.
            let health = self.poll_health_at(now);
            o.insert("last_status".into(), json!(health.status));
            o.insert("online".into(), json!(self.enabled && health.status == "online"));
            o.insert("poll_state".into(), json!(if !self.enabled {
                "nonaktif"
            } else if health.offline {
                "offline"
            } else if health.held {
                "gagal_sesaat"
            } else {
                health.status
            }));
            o.insert("data_stale".into(),
                json!(health.held && health.seen_ts.is_some()));
            o.insert("data_age_secs".into(), json!(health.data_age_secs));
            o.insert("fail_since_at".into(), json!(health.fail_since_at));
            o.insert("fail_duration_secs".into(),
                json!(if health.fail_since_at.is_some() {
                    Some(health.fail_secs)
                } else { None }));
            o.insert("offline_confirmed".into(), json!(health.offline));
            // Kesegaran telemetri/traffic/total akun dipisah: router
            // online dengan satu perintah gagal tidak membuat angka
            // lama perintah itu tampil sebagai angka sekarang.
            let seen_age = OffsetDateTime::parse(&self.last_seen_at, &Rfc3339)
                .map(|t| now - t.unix_timestamp()).unwrap_or(i64::MAX);
            let telemetry_fresh = self.enabled && health.status == "online"
                && (-PPP_FRESH_MAX_AGE_SECS..=PPP_FRESH_MAX_AGE_SECS).contains(&seen_age);
            let telemetry_usable = health.seen_ts
                .map(|seen| self.source_usable_at(seen, now)).unwrap_or(false);
            o.insert("telemetry_fresh".into(), json!(telemetry_fresh));
            o.insert("telemetry_usable".into(), json!(telemetry_usable));
            o.insert("telemetry_stale".into(), json!(!telemetry_fresh));
            o.insert("telemetry_age_secs".into(),
                if seen_age == i64::MAX { Value::Null } else { json!(seen_age.max(0)) });
            if !telemetry_usable {
                // CPU/RAM/suhu lama bukan kondisi sekarang, kecuali
                // sedang ditahan sesaat (<2 menit, label basi+umur).
                // Identitas,
                // board, versi, uptime terakhir tetap data konfigurasi
                // terakhir dan diberi label stale di atas.
                for key in ["cpu_load", "ram_used", "ram_total", "temperature"] {
                    o.insert(key.into(), Value::Null);
                }
            }
            let ram_pct = if telemetry_usable {
                match (self.ram_used, self.ram_total) {
                    (Some(u), Some(t)) if t > 0 =>
                        Some(((u as f64 / t as f64) * 1000.0).round() / 10.0),
                    _ => None,
                }
            } else { None };
            o.insert("ram_pct".into(), json!(ram_pct));

            let ppp_fresh = self.ppp_fresh_at(now);
            let ppp_usable = self.ppp_active.is_some()
                && self.source_usable_at(self.ppp_checked_at, now);
            let ppp_total_fresh = self.ppp_total.is_some()
                && fresh_at(self.enabled, health.status,
                            self.ppp_secret_checked_at, now);
            let ppp_total_usable = self.ppp_total.is_some()
                && self.source_usable_at(self.ppp_secret_checked_at, now);
            o.insert("ppp_fresh".into(), json!(ppp_fresh));
            o.insert("ppp_usable".into(), json!(ppp_usable));
            o.insert("ppp_stale".into(), json!(ppp_usable && !ppp_fresh));
            o.insert("ppp_total_fresh".into(), json!(ppp_total_fresh));
            o.insert("ppp_total_usable".into(), json!(ppp_total_usable));
            o.insert("ppp_checked_at".into(),
                if self.ppp_checked_at > 0 { json!(self.ppp_checked_at) } else { Value::Null });
            o.insert("ppp_secret_checked_at".into(),
                if self.ppp_secret_checked_at > 0 {
                    json!(self.ppp_secret_checked_at)
                } else { Value::Null });
            if !ppp_usable {
                o.insert("ppp_active".into(), Value::Null);
            }
            if !ppp_total_usable {
                o.insert("ppp_total".into(), Value::Null);
            }
            let hotspot_fresh = self.hotspot_active.is_some()
                && fresh_at(self.enabled, health.status,
                            self.hotspot_checked_at, now);
            let hotspot_usable = self.hotspot_active.is_some()
                && self.source_usable_at(self.hotspot_checked_at, now);
            let hotspot_total_fresh = self.hotspot_total.is_some()
                && fresh_at(self.enabled, health.status,
                            self.hotspot_user_checked_at, now);
            let hotspot_total_usable = self.hotspot_total.is_some()
                && self.source_usable_at(self.hotspot_user_checked_at, now);
            o.insert("hotspot_fresh".into(), json!(hotspot_fresh));
            o.insert("hotspot_usable".into(), json!(hotspot_usable));
            o.insert("hotspot_stale".into(),
                json!(hotspot_usable && !hotspot_fresh));
            o.insert("hotspot_total_fresh".into(), json!(hotspot_total_fresh));
            o.insert("hotspot_total_usable".into(), json!(hotspot_total_usable));
            o.insert("hotspot_checked_at".into(),
                if self.hotspot_checked_at > 0 {
                    json!(self.hotspot_checked_at)
                } else { Value::Null });
            o.insert("hotspot_user_checked_at".into(),
                if self.hotspot_user_checked_at > 0 {
                    json!(self.hotspot_user_checked_at)
                } else { Value::Null });
            if !hotspot_usable {
                o.insert("hotspot_active".into(), Value::Null);
            }
            if !hotspot_total_usable {
                o.insert("hotspot_total".into(), Value::Null);
            }

            // Top sesi: saring per jenis menurut kesegaran sumbernya.
            // PPPoE basi tidak menyembunyikan voucher segar, dan
            // sebaliknya; campuran butuh kedua sumber segar. Duplikat
            // username+jenis dipilih counter terbesar (trafik sama),
            // jenis berbeda dijumlah sebagai campuran.
            let mut by_kind: HashMap<(String, String), (i64, Value)> = HashMap::new();
            let mut top_partial = !ppp_usable || !hotspot_usable;
            if telemetry_usable {
                if let Some(rows) = self.top_users.as_array() {
                    for row in rows {
                        let kind = normalize_top_kind(row["kind"].as_str().unwrap_or(""));
                        if !is_known_top_kind(&kind) { continue; }
                        let kind_fresh = match kind.as_str() {
                            "pppoe" => ppp_usable,
                            "voucher" => hotspot_usable,
                            "campuran" => ppp_usable && hotspot_usable,
                            _ => false,
                        };
                        if !kind_fresh {
                            top_partial = true;
                            continue;
                        }
                        let key = normalize_top_username(
                            row["username"].as_str().unwrap_or(""));
                        if key.is_empty() { continue; }
                        let rx = row["rx_bytes"].as_i64().filter(|v| *v >= 0);
                        let txb = row["tx_bytes"].as_i64().filter(|v| *v >= 0);
                        let known = rx.unwrap_or(0).saturating_add(txb.unwrap_or(0));
                        if known <= 0 { continue; }
                        let slot = (key.clone(), kind.clone());
                        let replace = by_kind.get(&slot)
                            .map(|(old, _)| known > *old).unwrap_or(true);
                        if replace {
                            let mut row = row.clone();
                            row["username"] = json!(key);
                            row["kind"] = json!(kind);
                            row["rx_bytes"] = json!(rx);
                            row["tx_bytes"] = json!(txb);
                            by_kind.insert(slot, (known, row));
                        }
                    }
                }
            } else {
                top_partial = true;
            }
            let mut grouped: HashMap<String, Vec<Value>> = HashMap::new();
            for ((username, _), (_, row)) in by_kind {
                grouped.entry(username).or_default().push(row);
            }
            let mut rows: Vec<(i64, Value)> = Vec::new();
            for (username, mut parts) in grouped {
                parts.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()));
                let mut iter = parts.into_iter();
                let Some(mut agg) = iter.next() else { continue };
                for row in iter {
                    for key in ["rx_bytes", "tx_bytes"] {
                        agg[key] = match (agg[key].as_i64(), row[key].as_i64()) {
                            (Some(a), Some(b)) => json!(a.saturating_add(b)),
                            (a, b) => json!(a.or(b)),
                        };
                    }
                    if agg["kind"] != row["kind"] {
                        agg["kind"] = json!("campuran");
                    }
                }
                let rx = agg["rx_bytes"].as_i64();
                let txb = agg["tx_bytes"].as_i64();
                let known = rx.unwrap_or(0).saturating_add(txb.unwrap_or(0));
                agg["username"] = json!(username);
                agg["total_bytes"] = match (rx, txb) {
                    (Some(a), Some(b)) => json!(a.saturating_add(b)),
                    _ => Value::Null,
                };
                agg["counter_complete"] = json!(rx.is_some() && txb.is_some());
                rows.push((known, agg));
            }
            rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(||
                a.1["username"].as_str().cmp(&b.1["username"].as_str())));
            let top_fresh = telemetry_fresh && (ppp_fresh || hotspot_fresh);
            let top_usable = telemetry_usable && (ppp_usable || hotspot_usable);
            o.insert("top_users_fresh".into(), json!(top_fresh));
            o.insert("top_users_usable".into(), json!(top_usable));
            o.insert("top_users_stale".into(), json!(top_usable && !top_fresh));
            o.insert("top_users_partial".into(), json!(top_partial));
            o.insert("top_users".into(),
                json!(rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()));

            // Bps sekarang hanya bila semua interface terpilih ada
            // pada snapshot segar. Satu interface hilang/basi membuat
            // total router sebagian, jadi null (belum diketahui),
            // bukan jumlah interface yang tersisa.
            // Interface terpilih yang nonaktif di router atau counter-nya
            // tidak terbaca (null) tidak membuktikan trafik 0: total
            // router belum diketahui, bukan jumlah sisanya/nol palsu.
            let selected_unique: std::collections::HashSet<&str> =
                self.selected_interfaces.iter().map(|s| s.as_str()).collect();
            let selected_complete = !selected_unique.is_empty()
                && selected_unique.iter().all(|name| {
                    self.interfaces.as_array().map(|rows| rows.iter().any(|r| {
                        r["name"].as_str() == Some(name)
                            && r["disabled"].as_bool() != Some(true)
                            && r["rx_bytes"].as_i64().is_some_and(|v| v >= 0)
                            && r["tx_bytes"].as_i64().is_some_and(|v| v >= 0)
                    })).unwrap_or(false)
                });
            let traffic_fresh = telemetry_fresh && selected_complete
                && fresh_at(self.enabled, health.status,
                            self.traffic_checked_at, now);
            let traffic_usable = telemetry_usable && selected_complete
                && self.source_usable_at(self.traffic_checked_at, now);
            o.insert("traffic_checked_at".into(),
                if self.traffic_checked_at > 0 {
                    json!(self.traffic_checked_at)
                } else { Value::Null });
            o.insert("traffic_fresh".into(), json!(traffic_fresh));
            o.insert("traffic_usable".into(), json!(traffic_usable));
            o.insert("traffic_stale".into(),
                json!(traffic_usable && !traffic_fresh));
            o.insert("traffic_partial".into(), json!(!traffic_usable));
            // DB lama menolkan rx/tx_bps pada satu kegagalan; bps per
            // interface terpilih di snapshot terakhir masih utuh.
            // Pulihkan jumlahnya hanya bila total tersimpan 0/0
            // sedangkan interface membuktikan laju bukan nol, agar
            // masa tahan tidak menampilkan trafik 0 karangan.
            let (mut held_rx, mut held_tx) = (self.rx_bps, self.tx_bps);
            if health.held && held_rx == 0.0 && held_tx == 0.0 {
                if let Some(rows) = self.interfaces.as_array() {
                    let (mut sum_rx, mut sum_tx) = (0f64, 0f64);
                    for row in rows {
                        if row["name"].as_str()
                            .map(|n| selected_unique.contains(n)).unwrap_or(false) {
                            sum_rx += row["rx_bps"].as_f64().unwrap_or(0.0);
                            sum_tx += row["tx_bps"].as_f64().unwrap_or(0.0);
                        }
                    }
                    if sum_rx > 0.0 || sum_tx > 0.0 {
                        held_rx = sum_rx;
                        held_tx = sum_tx;
                    }
                }
            }
            for (key, bps) in [("rx_bps", held_rx), ("tx_bps", held_tx)] {
                o.insert(key.into(), if traffic_usable
                    && bps.is_finite() && (0.0..=MAX_PLAUSIBLE_BPS).contains(&bps) {
                    json!(bps)
                } else {
                    Value::Null
                });
            }
            o.insert("ppp_offline".into(), json!(if ppp_usable && ppp_total_usable {
                match (self.ppp_total, self.ppp_active) {
                    (Some(t), Some(a)) => Some((t - a).max(0)), _ => None }
            } else { None }));
            o.insert("hotspot_offline".into(),
                json!(if hotspot_usable && hotspot_total_usable {
                    match (self.hotspot_total, self.hotspot_active) {
                        (Some(t), Some(a)) => Some((t - a).max(0)), _ => None }
                } else { None }));
            // Ping berkala 30 detik; hasil >2 menit diberi label basi
            // walau nilai terakhir tetap ditampilkan beserta waktunya.
            let ping_fresh = self.last_ping_at > 0
                && (-30..=120).contains(&(now - self.last_ping_at));
            o.insert("ping_fresh".into(), json!(ping_fresh));
            o.insert("ping_age_secs".into(), json!(if self.last_ping_at > 0 {
                Some((now - self.last_ping_at).max(0))
            } else { None }));
            o.insert("last_ping_at".into(),
                if self.last_ping_at > 0 { json!(self.last_ping_at) } else { Value::Null });
            o.insert("last_ping_attempt_at".into(),
                if self.last_ping_attempt_at > 0 {
                    json!(self.last_ping_attempt_at)
                } else { Value::Null });
        }
        v
    }
}

#[derive(Debug, Clone, Default)]
pub struct MikrotikInput {
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    pub password: Option<String>,
    pub enabled: bool,
    pub selected_interfaces: Vec<String>,
    pub location: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub capacity_mbps: f64,
    pub ping_target: String,
    pub backup_enabled: bool,
    pub backup_time: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InterfaceSnapshot {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub running: bool,
    pub disabled: bool,
    /// None = field counter tidak terbaca/tidak valid di router.
    /// Bukan 0: nol karangan menimpa baseline dan delta berikutnya
    /// mengklaim seluruh counter sejak boot sebagai pemakaian baru.
    pub rx_bytes: Option<i64>,
    pub tx_bytes: Option<i64>,
    pub comment: String,
    #[serde(default)]
    pub rx_bps: f64,
    #[serde(default)]
    pub tx_bps: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UserSnapshot {
    pub kind: String,
    pub username: String,
    pub address: String,
    pub mac: String,
    pub uptime: String,
    pub profile: String,
    pub rx_bytes: Option<i64>,
    pub tx_bytes: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct PollSnapshot {
    pub identity: String,
    pub board: String,
    pub version: String,
    pub uptime: String,
    pub cpu_load: Option<f64>,
    pub ram_used: Option<i64>,
    pub ram_total: Option<i64>,
    pub temperature: Option<f64>,
    pub interfaces: Vec<InterfaceSnapshot>,
    /// Unix milidetik tepat sesudah /interface/print selesai dibaca.
    /// Delta counter memakai waktu ini, bukan waktu selesai seluruh
    /// snapshot (perintah opsional/ping bisa menambah beberapa detik).
    pub counter_read_at_ms: i64,
    pub ppp_active: Option<i64>,
    /// Unix milidetik tepat sesudah /ppp/active/print berhasil dibaca;
    /// 0 bila perintah itu gagal/belum terbaca.
    pub ppp_checked_at_ms: i64,
    pub ppp_total: Option<i64>,
    pub ppp_isolir: Option<i64>,
    pub hotspot_active: Option<i64>,
    pub hotspot_total: Option<i64>,
    pub hotspot_isolir: Option<i64>,
    pub ppp_isolir_users: Vec<String>,
    pub ppp_isolir_active: Option<i64>,
    /// Nama isolir yang sesinya terbukti aktif/offline pada poll ini.
    /// Kosong + active None berarti status per nama belum diketahui.
    pub ppp_isolir_active_users: Vec<String>,
    pub ppp_isolir_offline_users: Vec<String>,
    pub hotspot_isolir_users: Vec<String>,
    pub hotspot_isolir_active: Option<i64>,
    pub hotspot_isolir_active_users: Vec<String>,
    pub hotspot_isolir_offline_users: Vec<String>,
    pub hotspot_checked_at_ms: i64,
    pub ppp_secret_checked_at_ms: i64,
    pub hotspot_user_checked_at_ms: i64,
    pub top_users: Vec<UserSnapshot>,
    pub gateway: String,
    pub ping_ms: Option<f64>,
    pub ping_loss: Option<f64>,
    pub ping_target_used: String,
    /// true hanya bila hasil ping konklusif (sent/received lengkap).
    pub ping_done: bool,
    /// true bila ping sempat dicoba, termasuk hasil belum konklusif;
    /// dipakai hanya untuk jeda percobaan, bukan mengklaim hasil.
    pub ping_attempted: bool,
}

/// Satu baris per pengguna sebelum dicatat: queue dibuang (queue
/// agregat/tak cocok bukan pengguna, queue yang cocok menghitung
/// trafik sesi yang sama), duplikat username+jenis yang sama
/// dipilih counter terbesarnya (bukan dijumlah, itu trafik yang
/// sama tercatat dua kali), sedangkan jenis berbeda untuk username
/// yang sama dijumlah sebagai "campuran" seperti backend sesi.
/// Sesi 0 B tetap dicatat sebagai baseline delta hari ini; yang
/// menyaring 0 B hanya tampilan ranking.
fn dedup_top_users(users: &[UserSnapshot]) -> Vec<UserSnapshot> {
    let known = |u: &UserSnapshot| u.rx_bytes.unwrap_or(0).max(0) + u.tx_bytes.unwrap_or(0).max(0);
    // Tahap 1: username+jenis sama -> counter terbesar.
    let mut by_kind: HashMap<(String, String), UserSnapshot> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut seen_names = std::collections::HashSet::new();
    for u in users {
        let kind = normalize_top_kind(&u.kind);
        if !is_known_top_kind(&kind) { continue; }
        let key = normalize_top_username(&u.username);
        if key.is_empty() { continue; }
        if seen_names.insert(key.clone()) { order.push(key.clone()); }
        let mut u = u.clone();
        u.username = key.clone();
        u.kind = kind.clone();
        u.rx_bytes = u.rx_bytes.filter(|v| *v >= 0);
        u.tx_bytes = u.tx_bytes.filter(|v| *v >= 0);
        match by_kind.get(&(key.clone(), kind.clone())) {
            Some(old) if known(old) >= known(&u) => {}
            _ => { by_kind.insert((key, kind), u); }
        }
    }
    // Tahap 2: gabung antar-jenis per username.
    let mut grouped: HashMap<String, Vec<UserSnapshot>> = HashMap::new();
    for ((name, _), u) in by_kind {
        grouped.entry(name).or_default().push(u);
    }
    let mut out: Vec<UserSnapshot> = Vec::new();
    for key in order {
        let mut rows: Vec<UserSnapshot> = grouped.remove(&key).unwrap_or_default();
        rows.sort_by(|a, b| a.kind.cmp(&b.kind));
        let mut iter = rows.into_iter();
        let Some(mut agg) = iter.next() else { continue };
        for u in iter {
            agg.rx_bytes = match (agg.rx_bytes, u.rx_bytes) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (a, b) => a.or(b),
            };
            agg.tx_bytes = match (agg.tx_bytes, u.tx_bytes) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (a, b) => a.or(b),
            };
            if agg.kind != u.kind { agg.kind = "campuran".into(); }
            // Uptime tertua mewakili username ini; sesi baru sesaat
            // tidak menandai seluruhnya sebagai restart.
            let old_up = parse_router_uptime_secs(&agg.uptime).unwrap_or(0);
            let new_up = parse_router_uptime_secs(&u.uptime).unwrap_or(0);
            if new_up > old_up { agg.uptime = u.uptime.clone(); }
            for (slot, value) in [(&mut agg.address, &u.address), (&mut agg.mac, &u.mac)] {
                if !value.is_empty() && !slot.split(", ").any(|a| a == value) {
                    if !slot.is_empty() { slot.push_str(", "); }
                    slot.push_str(value);
                }
            }
            if agg.profile.is_empty() { agg.profile = u.profile.clone(); }
        }
        out.push(agg);
    }
    out.sort_by(|a, b| known(b).cmp(&known(a)).then_with(|| a.username.cmp(&b.username)));
    out
}

const MT_COLUMNS: &str = "id,name,host,port,username,password,enabled,selected_interfaces,location,latitude,longitude,capacity_mbps,ping_target,backup_enabled,backup_time,last_status,last_seen_at,last_poll_at,last_error,identity,board,version,uptime,cpu_load,ram_used,ram_total,temperature,interfaces_json,top_users_json,ppp_active,ppp_total,ppp_isolir,hotspot_active,hotspot_total,hotspot_isolir,gateway,ping_ms,ping_loss,ping_target_used,last_ping_at,rx_bps,tx_bps,data_since,created_at,updated_at,last_ping_attempt_at,ppp_checked_at,hotspot_checked_at,ppp_secret_checked_at,hotspot_user_checked_at,traffic_checked_at,fail_since_at,fail_count";

fn map_mt_row(r: &rusqlite::Row) -> rusqlite::Result<MikrotikRecord> {
    let sel: String = r.get(7)?;
    let ifaces: String = r.get(27)?;
    let top: String = r.get(28)?;
    Ok(MikrotikRecord {
        id: r.get(0)?, name: r.get(1)?, host: r.get(2)?, port: r.get(3)?,
        username: r.get(4)?, password: r.get(5)?, enabled: r.get::<_, i64>(6)? != 0,
        selected_interfaces: serde_json::from_str(&sel).unwrap_or_default(),
        location: r.get(8)?, latitude: r.get(9)?, longitude: r.get(10)?,
        capacity_mbps: r.get(11)?, ping_target: r.get(12)?,
        backup_enabled: r.get::<_, i64>(13)? != 0, backup_time: r.get(14)?,
        last_status: r.get(15)?, last_seen_at: r.get(16)?, last_poll_at: r.get(17)?,
        last_error: r.get(18)?, identity: r.get(19)?, board: r.get(20)?,
        version: r.get(21)?, uptime: r.get(22)?, cpu_load: r.get(23)?,
        ram_used: r.get(24)?, ram_total: r.get(25)?, temperature: r.get(26)?,
        interfaces: serde_json::from_str(&ifaces).unwrap_or_else(|_| json!([])),
        top_users: serde_json::from_str(&top).unwrap_or_else(|_| json!([])),
        ppp_active: r.get(29)?, ppp_total: r.get(30)?, ppp_isolir: r.get(31)?,
        hotspot_active: r.get(32)?, hotspot_total: r.get(33)?, hotspot_isolir: r.get(34)?,
        gateway: r.get(35)?, ping_ms: r.get(36)?, ping_loss: r.get(37)?,
        ping_target_used: r.get(38)?, last_ping_at: r.get(39)?,
        rx_bps: r.get(40)?, tx_bps: r.get(41)?, data_since: r.get(42)?,
        created_at: r.get(43)?, updated_at: r.get(44)?,
        last_ping_attempt_at: r.get(45)?, ppp_checked_at: r.get(46)?,
        hotspot_checked_at: r.get(47)?, ppp_secret_checked_at: r.get(48)?,
        hotspot_user_checked_at: r.get(49)?, traffic_checked_at: r.get(50)?,
        fail_since_at: r.get(51)?, fail_count: r.get(52)?,
    })
}

pub fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
/// Tanggal WIB (UTC+7) dari unix ts: "2026-12-20".
pub fn wib_day(ts: i64) -> String {
    OffsetDateTime::from_unix_timestamp(ts + 7 * 3600)
        .ok()
        .and_then(|d| d.format(&time::format_description::well_known::Iso8601::DATE).ok())
        .unwrap_or_default()
}
pub fn wib_hhmm(ts: i64) -> String {
    OffsetDateTime::from_unix_timestamp(ts + 7 * 3600)
        .map(|d| format!("{:02}:{:02}", d.hour(), d.minute()))
        .unwrap_or_default()
}
fn wib_week_start_day(ts: i64) -> String {
    // Senin sebagai awal minggu WIB.
    let d = OffsetDateTime::from_unix_timestamp(ts + 7 * 3600).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let back = (d.weekday().number_days_from_monday()) as i64;
    wib_day(ts - back * 86400)
}
/// Uptime RouterOS berbentuk "1w2d3h4m5s" (bagian nol bisa hilang).
/// Bentuk jam "12:34:56" juga diterima. Kosong/aneh = belum diketahui.
pub fn parse_router_uptime_secs_pub(value: &str) -> Option<i64> { parse_router_uptime_secs(value) }
fn parse_router_uptime_secs(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() { return None; }
    if value.contains(':') {
        let parts: Vec<&str> = value.split(':').collect();
        if parts.len() != 3 { return None; }
        let h: i64 = parts[0].trim().parse().ok()?;
        let m: i64 = parts[1].trim().parse().ok()?;
        let s: i64 = parts[2].trim().parse().ok()?;
        if h < 0 || !(0..60).contains(&m) || !(0..60).contains(&s) { return None; }
        return h.checked_mul(3600)?.checked_add(m * 60 + s);
    }
    let mut total: i64 = 0;
    let mut number = String::new();
    let mut seen = false;
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            number.push(ch);
            continue;
        }
        let multiplier = match ch {
            'w' => 7 * 86400,
            'd' => 86400,
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        if number.is_empty() { return None; }
        let n: i64 = number.parse().ok()?;
        total = total.checked_add(n.checked_mul(multiplier)?)?;
        number.clear();
        seen = true;
    }
    if !seen || !number.is_empty() { None } else { Some(total) }
}

/// Reboot terbukti hanya dari uptime: uptime sekarang lebih kecil
/// daripada uptime lama + lama interval (toleransi 5 detik untuk
/// resolusi uptime dan urutan baca resource/interface). Ini juga
/// menangkap reboot yang uptime barunya sudah melewati uptime lama
/// karena router sempat lama tidak terpantau.
fn router_reboot_proven(prev_uptime: &str, cur_uptime: &str, dt_ms: i64) -> bool {
    match (parse_router_uptime_secs(prev_uptime), parse_router_uptime_secs(cur_uptime)) {
        (Some(prev), Some(cur)) => {
            let expected = prev as f64 + dt_ms as f64 / 1000.0;
            (cur as f64) + 5.0 < expected
        }
        _ => false,
    }
}

/// Hasil ping hanya boleh menggantikan hasil lama bila konklusif:
/// loss terbaca 0..100, dan latency wajib ada kecuali semua paket
/// hilang. Error API/timeout/baris tak lengkap bukan bukti loss 100%.
fn ping_result_conclusive(snap: &PollSnapshot) -> bool {
    if !snap.ping_done { return false; }
    match snap.ping_loss {
        Some(loss) if loss.is_finite() && (0.0..=100.0).contains(&loss) => {
            if loss >= 100.0 {
                snap.ping_ms.is_none()
            } else {
                matches!(snap.ping_ms, Some(ms) if ms.is_finite() && ms >= 0.0)
            }
        }
        _ => false,
    }
}

pub fn normalize_mt_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}
pub fn normalize_mt_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_lowercase()
}
/// DB lama belum punya total_bps_max (puncak RX+TX pada poll yang
/// sama; menjumlah rx_bps_max+tx_bps_max bisa menggabungkan dua
/// waktu berbeda sehingga puncak/prediksi kegedean).
fn ensure_mt_hourly_total(conn: &Connection) {
    let has: bool = conn.prepare("PRAGMA table_info(mikrotik_hourly)")
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            let mut found = false;
            for row in rows { if row? == "total_bps_max" { found = true; } }
            Ok(found)
        }).unwrap_or(false);
    if !has {
        let _ = conn.execute(
            "ALTER TABLE mikrotik_hourly ADD COLUMN total_bps_max REAL NOT NULL DEFAULT 0", []);
    }
}

/// Kolom tambahan sesudah DB lama terbuat. Nilai lama tetap utuh;
/// updated_ms=0 dibaca sebagai cadangan dari updated_ts (detik),
/// ppp_checked_at=0 berarti kesegaran PPPoE belum terbukti.
fn cleanup_mt_outliers(conn: &Connection) {
    let _ = conn.execute("DELETE FROM mikrotik_samples WHERE rx_bps>?1 OR tx_bps>?1 OR rx_bps<0 OR tx_bps<0", params![MAX_PLAUSIBLE_BPS]);
    let _ = conn.execute("DELETE FROM mikrotik_iface_minute WHERE samples>0 AND (rx_bps_sum/samples>?1 OR tx_bps_sum/samples>?1)", params![MAX_PLAUSIBLE_BPS]);
    let _ = conn.execute("DELETE FROM mikrotik_hourly WHERE samples>0 AND (rx_bps_sum/samples>?1 OR tx_bps_sum/samples>?1 OR rx_bps_max>?1 OR tx_bps_max>?1 OR total_bps_max>?2)", params![MAX_PLAUSIBLE_BPS, MAX_PLAUSIBLE_BPS*2.0]);
    // Bps "sekarang" tersimpan yang mustahil (DB lama) dinolkan agar
    // tidak ikut total agregat; poll sah berikutnya mengisinya lagi.
    let _ = conn.execute("UPDATE mikrotiks SET rx_bps=0 WHERE rx_bps>?1 OR rx_bps<0", params![MAX_PLAUSIBLE_BPS]);
    let _ = conn.execute("UPDATE mikrotiks SET tx_bps=0 WHERE tx_bps>?1 OR tx_bps<0", params![MAX_PLAUSIBLE_BPS]);
    // Byte negatif tidak pernah sah; jepit ke 0, jangan biarkan
    // mengurangi total periode/pengguna lain.
    let _ = conn.execute("UPDATE mikrotik_usage_day SET rx_bytes=MAX(rx_bytes,0),tx_bytes=MAX(tx_bytes,0) WHERE rx_bytes<0 OR tx_bytes<0", []);
    let _ = conn.execute("UPDATE mikrotik_user_usage SET rx_bytes=MAX(rx_bytes,0),tx_bytes=MAX(tx_bytes,0) WHERE rx_bytes<0 OR tx_bytes<0", []);
}
fn ensure_mt_columns(conn: &Connection) {
    // Kolom per tabel dibaca sekali per panggilan (bukan per kolom,
    // dan bukan cache lintas database).
    let mut mt_columns_cache: std::collections::HashMap<
        String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for (table, column, ddl) in [
        ("mikrotiks", "last_ping_attempt_at",
         "ALTER TABLE mikrotiks ADD COLUMN last_ping_attempt_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "ppp_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "hotspot_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "ppp_isolir_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_isolir_users_json TEXT NOT NULL DEFAULT '[]'"),
        ("mikrotiks", "ppp_isolir_active",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_isolir_active INTEGER"),
        ("mikrotiks", "hotspot_isolir_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_isolir_users_json TEXT NOT NULL DEFAULT '[]'"),
        ("mikrotiks", "hotspot_isolir_active",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_isolir_active INTEGER"),
        // Kapan daftar isolir terakhir benar-benar terbaca dari
        // router; 0 = belum terbukti segar (DB lama), isolir lama
        // tidak ditampilkan sebagai angka pasti sampai poll berikut.
        ("mikrotiks", "ppp_isolir_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_isolir_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "hotspot_isolir_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_isolir_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotik_counters", "updated_ms",
         "ALTER TABLE mikrotik_counters ADD COLUMN updated_ms INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "ppp_secret_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_secret_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "hotspot_user_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_user_checked_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "traffic_checked_at",
         "ALTER TABLE mikrotiks ADD COLUMN traffic_checked_at INTEGER NOT NULL DEFAULT 0"),
        // Rentetan poll gagal beruntun: offline/peringatan hanya
        // sesudah >=2 menit; sebelumnya data terakhir ditahan basi.
        ("mikrotiks", "fail_since_at",
         "ALTER TABLE mikrotiks ADD COLUMN fail_since_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotiks", "fail_count",
         "ALTER TABLE mikrotiks ADD COLUMN fail_count INTEGER NOT NULL DEFAULT 0"),
        // Daftar status per nama isolir; JSON null = belum diketahui,
        // [] = terbukti tidak ada pada sisi itu.
        ("mikrotiks", "ppp_isolir_active_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_isolir_active_users_json TEXT NOT NULL DEFAULT 'null'"),
        ("mikrotiks", "ppp_isolir_offline_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN ppp_isolir_offline_users_json TEXT NOT NULL DEFAULT 'null'"),
        ("mikrotiks", "hotspot_isolir_active_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_isolir_active_users_json TEXT NOT NULL DEFAULT 'null'"),
        ("mikrotiks", "hotspot_isolir_offline_users_json",
         "ALTER TABLE mikrotiks ADD COLUMN hotspot_isolir_offline_users_json TEXT NOT NULL DEFAULT 'null'"),
        // Cakupan total harian: counted=interval benar-benar terhitung,
        // partial=ada interface/interval terpilih yang hilang/ditolak.
        ("mikrotik_usage_day", "partial",
         "ALTER TABLE mikrotik_usage_day ADD COLUMN partial INTEGER NOT NULL DEFAULT 0"),
        ("mikrotik_usage_day", "counted",
         "ALTER TABLE mikrotik_usage_day ADD COLUMN counted INTEGER NOT NULL DEFAULT 1"),
        // Baseline pengguna lintas tengah malam + deteksi restart sesi.
        ("mikrotik_user_usage", "last_seen_at",
         "ALTER TABLE mikrotik_user_usage ADD COLUMN last_seen_at INTEGER NOT NULL DEFAULT 0"),
        ("mikrotik_user_usage", "last_uptime_secs",
         "ALTER TABLE mikrotik_user_usage ADD COLUMN last_uptime_secs INTEGER"),
    ] {
        let existing = mt_columns_cache.entry(table.to_string())
            .or_insert_with(|| {
                let mut cols = std::collections::HashSet::new();
                if let Ok(mut stmt) = conn.prepare(
                    &format!("SELECT name FROM pragma_table_info('{table}')")) {
                    if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                        cols.extend(rows.flatten());
                    }
                }
                cols
            });
        if !existing.contains(column) {
            let _ = conn.execute(ddl, []);
            existing.insert(column.to_string());
        }
    }
}

impl Db {
    /// Pesan duplikat yang jelas bila nama sama (tidak peka huruf/
    /// spasi) atau host+port sama dengan router lain.
    pub fn mikrotik_duplicate_message(&self, input: &MikrotikInput, exclude_id: Option<i64>)
        -> Result<Option<String>> {
        let name = normalize_mt_name(&input.name);
        let host = normalize_mt_host(&input.host);
        for other in self.list_mikrotiks()? {
            if Some(other.id) == exclude_id { continue; }
            if normalize_mt_name(&other.name) == name {
                return Ok(Some(format!(
                    "MikroTik duplikat: nama \"{}\" sudah dipakai MikroTik lain. Ganti nama agar mudah dibedakan.",
                    other.name)));
            }
            if normalize_mt_host(&other.host) == host && other.port == input.port {
                return Ok(Some(format!(
                    "MikroTik duplikat: alamat {}:{} sudah tercatat sebagai \"{}\". Router yang sama tidak perlu ditambah lagi; edit yang sudah ada bila perlu.",
                    other.host, other.port, other.name)));
            }
        }
        Ok(None)
    }
    pub fn list_mikrotiks(&self) -> Result<Vec<MikrotikRecord>> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        ensure_mt_hourly_total(&conn);
        cleanup_mt_outliers(&conn);
        let mut stmt = conn.prepare(&format!("SELECT {MT_COLUMNS} FROM mikrotiks ORDER BY id"))?;
        let rows = stmt.query_map([], map_mt_row)?;
        let mut out = Vec::new();
        for r in rows { out.push(r?); }
        Ok(out)
    }
    pub fn get_mikrotik(&self, id: i64) -> Result<Option<MikrotikRecord>> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        match conn.query_row(&format!("SELECT {MT_COLUMNS} FROM mikrotiks WHERE id=?1"), params![id], map_mt_row) {
            Ok(m) => Ok(Some(m)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn create_mikrotik(&self, input: &MikrotikInput) -> Result<MikrotikRecord> {
        if let Some(msg) = self.mikrotik_duplicate_message(input, None)? {
            anyhow::bail!(msg);
        }
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let now = now_rfc3339();
        conn.execute(
            "INSERT INTO mikrotiks(name,host,port,username,password,enabled,selected_interfaces,location,latitude,longitude,capacity_mbps,ping_target,backup_enabled,backup_time,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?15)",
            params![input.name, input.host, input.port, input.username,
                input.password.clone().unwrap_or_default(), input.enabled as i64,
                serde_json::to_string(&input.selected_interfaces).unwrap_or_else(|_| "[]".into()),
                input.location, input.latitude, input.longitude, input.capacity_mbps,
                input.ping_target, input.backup_enabled as i64, input.backup_time, now])?;
        let id = conn.last_insert_rowid();
        drop(conn);
        self.get_mikrotik(id)?.ok_or_else(|| anyhow::anyhow!("MikroTik baru tidak terbaca"))
    }
    /// Kata sandi kosong/None saat edit = pertahankan yang tersimpan.
    pub fn update_mikrotik(&self, id: i64, input: &MikrotikInput) -> Result<Option<MikrotikRecord>> {
        if let Some(msg) = self.mikrotik_duplicate_message(input, Some(id))? {
            anyhow::bail!(msg);
        }
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let changed = conn.execute(
            "UPDATE mikrotiks SET name=?2,host=?3,port=?4,username=?5,
             password=CASE WHEN ?6='' THEN password ELSE ?6 END,
             enabled=?7,selected_interfaces=?8,location=?9,latitude=?10,longitude=?11,
             capacity_mbps=?12,ping_target=?13,backup_enabled=?14,backup_time=?15,updated_at=?16
             WHERE id=?1",
            params![id, input.name, input.host, input.port, input.username,
                input.password.clone().unwrap_or_default(), input.enabled as i64,
                serde_json::to_string(&input.selected_interfaces).unwrap_or_else(|_| "[]".into()),
                input.location, input.latitude, input.longitude, input.capacity_mbps,
                input.ping_target, input.backup_enabled as i64, input.backup_time, now_rfc3339()])?;
        drop(conn);
        if changed == 0 { Ok(None) } else { self.get_mikrotik(id) }
    }
    /// Hapus router + semua data miliknya. Mengembalikan path berkas
    /// backup config agar pemanggil bisa menghapus berkasnya juga.
    pub fn delete_mikrotik(&self, id: i64) -> Result<Option<Vec<String>>> {
        let mut conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let paths: Vec<String> = {
            let mut stmt = conn.prepare("SELECT path FROM mikrotik_backups WHERE mikrotik_id=?1")?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
            let mut v = Vec::new();
            for r in rows { v.push(r?); }
            v
        };
        let tx = conn.transaction()?;
        for table in ["mikrotik_counters", "mikrotik_samples", "mikrotik_hourly",
                      "mikrotik_iface_minute", "mikrotik_usage_day", "mikrotik_user_usage",
                      "mikrotik_events", "mikrotik_backups"] {
            tx.execute(&format!("DELETE FROM {table} WHERE mikrotik_id=?1"), params![id])?;
        }
        let changed = tx.execute("DELETE FROM mikrotiks WHERE id=?1", params![id])?;
        tx.commit()?;
        Ok(if changed > 0 { Some(paths) } else { None })
    }

    pub fn record_mikrotik_poll(&self, id: i64, snap: &PollSnapshot) -> Result<()> {
        let mut conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let ts = now_ts();
        let now = now_rfc3339();
        let day = wib_day(ts);
        // Waktu counter dibaca di router (ms), bukan waktu snapshot
        // selesai diproses. Snapshot lama/tes tanpa timestamp memakai
        // waktu catat sebagai cadangan.
        let counter_ms = if snap.counter_read_at_ms > 0 {
            snap.counter_read_at_ms
        } else {
            now_ms()
        };
        // Snapshot yang seluruh cap bacanya sudah lama tidak boleh
        // menyegarkan last_seen/isolir hanya karena baru dicatat.
        // Cap masa depan (jitter jam/tes) dijepit ke waktu catat.
        let reference_ms = [counter_ms, snap.ppp_checked_at_ms,
            snap.hotspot_checked_at_ms, snap.ppp_secret_checked_at_ms,
            snap.hotspot_user_checked_at_ms].into_iter().max().unwrap_or(counter_ms);
        let seen_ts = if reference_ms > 0
            && reference_ms < (ts - PPP_FRESH_MAX_AGE_SECS) * 1000 {
            reference_ms / 1000
        } else { ts };
        let seen_at = OffsetDateTime::from_unix_timestamp(seen_ts)
            .ok().and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_else(|| now.clone());
        let (selected, capacity_mbps, prev_uptime, prev_poll_at): (Vec<String>, f64, String, String) = conn.query_row(
            "SELECT selected_interfaces,capacity_mbps,uptime,last_poll_at FROM mikrotiks WHERE id=?1",
            params![id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .map(|(s, capacity, uptime, poll_at)| {
                (serde_json::from_str(&s).unwrap_or_default(), capacity, uptime, poll_at)
            })
            .unwrap_or_default();
        // prev_uptime dicatat pada poll sukses terakhir. Selang
        // reboot harus dihitung dari poll itu, BUKAN dari baseline
        // counter interface: interface yang hilang sesaat lalu
        // kembali membuat dt counter panjang dan uptime normal
        // terlihat seperti reboot.
        let uptime_elapsed_ms: Option<i64> = OffsetDateTime::parse(&prev_poll_at, &Rfc3339)
            .ok().map(|t| counter_ms - t.unix_timestamp() * 1000)
            .filter(|ms| *ms >= 0);
        let capacity_bps = if capacity_mbps.is_finite() && capacity_mbps > 0.0 {
            (capacity_mbps * 1_000_000.0).min(MAX_PLAUSIBLE_BPS)
        } else { MAX_PLAUSIBLE_BPS };
        // Counter sebelumnya per interface. DB lama hanya punya
        // updated_ts detik; updated_ms=0 berarti pakai detik*1000.
        let mut prev: HashMap<String, (i64, i64, i64)> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT interface,rx_bytes,tx_bytes,updated_ts,updated_ms FROM mikrotik_counters WHERE mikrotik_id=?1")?;
            let rows = stmt.query_map(params![id], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))?;
            for row in rows {
                let (n, rx, txb, t, ms) = row?;
                prev.insert(n, (rx, txb, if ms > 0 { ms } else { t.saturating_mul(1000) }));
            }
        }
        ensure_mt_hourly_total(&conn);
        let mut ifaces = snap.interfaces.clone();
        { let mut seen=std::collections::HashSet::new(); ifaces.retain(|i| seen.insert(i.name.clone())); }
        let selected: Vec<String> = { let mut seen=std::collections::HashSet::new(); selected.into_iter().filter(|n| seen.insert(n.clone())).collect() };
        let (mut total_rx_bps, mut total_tx_bps) = (0f64, 0f64);
        let mut usage_by_day: HashMap<String,(i64,i64)> = HashMap::new();
        let mut usage_partial = false;
        let mut rate_valid_selected;
        let mut selected_rate_valid_count = 0usize;
        // Interval yang benar-benar terhitung: interface terpilih ada
        // dan counter sebelumnya valid. Poll pertama (baseline) atau
        // poll tanpa interface terpilih bukan awal pencatatan total.
        let mut counted_selected = false;
        // Delta agregat interface terpilih untuk cek outlier gabungan:
        // tiap interface bisa lolos batas kapasitas sendiri-sendiri
        // tetapi jumlahnya (fisik+VLAN trafik sama, duplikat) tidak.
        let (mut selected_d_rx, mut selected_d_tx) = (0i64, 0i64);
        let mut selected_max_dt_ms = 0i64;
        let tx = conn.transaction()?;
        for iface in ifaces.iter_mut() {
            // Counter negatif/tak terbaca = belum diketahui, bukan 0.
            iface.rx_bytes = iface.rx_bytes.filter(|v| *v >= 0);
            iface.tx_bytes = iface.tx_bytes.filter(|v| *v >= 0);
            let counter = iface.rx_bytes.zip(iface.tx_bytes);
            let previous = prev.get(&iface.name).copied();
            // Snapshot yang timestamp counter-nya tidak lebih baru
            // daripada baseline adalah data basi/terlambat: jangan
            // timpa baseline yang lebih baru dengannya.
            let stale_counter = matches!(previous, Some((_, _, prev_ms)) if counter_ms <= prev_ms);
            let mut interval_counted = false;
            let mut rate_valid = false;
            let mut prev_ms_for_usage: Option<i64> = None;
            let mut selected_interval_rejected = false;
            // Interface nonaktif di router tidak membawa trafik dan
            // counter tak terbaca tidak membuktikan delta 0: interval
            // terpilihnya ditolak (sebagian), baseline counter yang
            // terbaca tetap digeser agar sesudah aktif lagi delta
            // tidak mengklaim trafik masa nonaktif.
            if counter.is_none() || iface.disabled {
                selected_interval_rejected = true;
            }
            let (rx_bps, tx_bps, d_rx, d_tx) = match (previous, counter) {
                (Some((prx, ptx, prev_ms)), Some((cur_rx, cur_tx)))
                    if counter_ms > prev_ms && !iface.disabled => {
                    // Gap >1 jam tetap delta counter sah bila monoton
                    // dan laju rata-ratanya masuk akal; menolaknya
                    // membuat total periode hilang sebagian diam-diam.
                    let dt_ms = counter_ms - prev_ms;
                    prev_ms_for_usage = Some(prev_ms);
                    let reboot_dt_ms = uptime_elapsed_ms.map(|ms| ms.min(dt_ms)).unwrap_or(dt_ms);
                    let reboot = router_reboot_proven(&prev_uptime, &snap.uptime, reboot_dt_ms);
                    let counter_dropped = cur_rx < prx || cur_tx < ptx;
                    if counter_dropped && !reboot {
                        // Counter turun tanpa bukti reboot (uptime tidak
                        // turun): ini bukan reset yang boleh dihitung
                        // sebagai delta=nilai sekarang. Tolak interval
                        // ini, lalu jadikan nilai sekarang baseline baru.
                        selected_interval_rejected = true;
                        (0.0, 0.0, 0, 0)
                    } else {
                        let (drx, dtx) = if reboot {
                            // Sesudah reboot counter mulai dari 0; nilai
                            // sekarang = trafik sejak router hidup lagi.
                            (cur_rx.max(0), cur_tx.max(0))
                        } else {
                            (cur_rx - prx, cur_tx - ptx)
                        };
                        // Sesudah reboot counter hanya terkumpul selama
                        // uptime baru; laju dan pembagian hari memakai
                        // jendela itu, bukan seluruh gap sejak poll lama.
                        let effective_dt_ms = if reboot {
                            parse_router_uptime_secs(&snap.uptime)
                                .map(|secs| (secs * 1000).clamp(0, dt_ms))
                                .unwrap_or(dt_ms)
                        } else { dt_ms };
                        if reboot {
                            prev_ms_for_usage = Some(counter_ms - effective_dt_ms);
                        }
                        // Gap >2 menit delta total tetap sah, tetapi
                        // bukan sampel laju sesaat: jangan masuk
                        // grafik/rata-rata sebagai 0.
                        let avg_rx = if effective_dt_ms > 0 {
                            drx as f64 * 8000.0 / effective_dt_ms as f64
                        } else if drx > 0 { f64::INFINITY } else { 0.0 };
                        let avg_tx = if effective_dt_ms > 0 {
                            dtx as f64 * 8000.0 / effective_dt_ms as f64
                        } else if dtx > 0 { f64::INFINITY } else { 0.0 };
                        let (rx_bps, tx_bps) = if dt_ms > 120_000 {
                            (0.0, 0.0)
                        } else { (avg_rx, avg_tx) };
                        if dt_ms < 1000 || avg_rx > capacity_bps || avg_tx > capacity_bps {
                            // Bps melebihi kapasitas uplink yang diisi
                            // tidak masuk akal: tolak bps+delta interval
                            // ini (jangan cemari grafik/puncak/total),
                            // baseline tetap digeser ke counter sekarang
                            // agar interval berikutnya normal lagi.
                            selected_interval_rejected = true;
                            (0.0, 0.0, 0, 0)
                        } else {
                            interval_counted = true;
                            rate_valid = dt_ms <= 120_000;
                            (rx_bps, tx_bps, drx, dtx)
                        }
                    }
                }
                _ => (0.0, 0.0, 0, 0),
            };
            iface.rx_bps = rx_bps;
            iface.tx_bps = tx_bps;
            if !stale_counter && counter.is_some() {
                tx.execute(
                    "INSERT INTO mikrotik_counters(mikrotik_id,interface,rx_bytes,tx_bytes,rx_bps,tx_bps,updated_ts,updated_ms)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                     ON CONFLICT(mikrotik_id,interface) DO UPDATE SET rx_bytes=excluded.rx_bytes,
                       tx_bytes=excluded.tx_bytes,rx_bps=excluded.rx_bps,tx_bps=excluded.tx_bps,
                       updated_ts=excluded.updated_ts,updated_ms=excluded.updated_ms",
                    params![id, iface.name, iface.rx_bytes, iface.tx_bytes, rx_bps, tx_bps,
                            counter_ms / 1000, counter_ms])?;
                // Agregat menit hanya sampel laju valid (bukan gap 0).
                if rate_valid {
                let minute = ts - (ts % 60);
                tx.execute(
                    "INSERT INTO mikrotik_iface_minute(mikrotik_id,interface,minute_ts,rx_bps_sum,tx_bps_sum,samples)
                     VALUES(?1,?2,?3,?4,?5,1)
                     ON CONFLICT(mikrotik_id,interface,minute_ts) DO UPDATE SET
                       rx_bps_sum=rx_bps_sum+excluded.rx_bps_sum, tx_bps_sum=tx_bps_sum+excluded.tx_bps_sum,
                       samples=samples+1",
                    params![id, iface.name, minute, rx_bps, tx_bps])?;
                }
            }
            if selected.iter().any(|s| s == &iface.name) {
                if rate_valid {
                    total_rx_bps += rx_bps;
                    total_tx_bps += tx_bps;
                    selected_rate_valid_count += 1;
                }
                if selected_interval_rejected || previous.is_none() {
                    // Baseline pertama/interval ditolak berarti trafik
                    // sebelum titik ini pada hari yang sama tidak
                    // tercatat: total hari itu sebagian, bukan lengkap.
                    usage_partial = true;
                }
                if interval_counted {
                    counted_selected = true;
                    selected_d_rx = selected_d_rx.saturating_add(d_rx.max(0));
                    selected_d_tx = selected_d_tx.saturating_add(d_tx.max(0));
                    // Bagi delta proporsional bila interval melewati
                    // tengah malam WIB; sisa pembulatan masuk segmen
                    // terakhir agar jumlah antarhari persis delta.
                    let start_ms = prev_ms_for_usage.unwrap_or(counter_ms);
                    selected_max_dt_ms = selected_max_dt_ms.max(counter_ms - start_ms);
                    let total_ms = (counter_ms-start_ms).max(1) as f64;
                    let mut segments: Vec<(String, i64)> = Vec::new();
                    let mut cursor = start_ms;
                    while cursor < counter_ms {
                        let day_start_wib = ((cursor/1000 + 25200) / 86400) * 86400 - 25200;
                        let next_ms = ((day_start_wib + 86400) * 1000).min(counter_ms);
                        segments.push((wib_day(cursor/1000), next_ms-cursor));
                        cursor = next_ms;
                    }
                    if segments.is_empty() {
                        segments.push((wib_day(counter_ms/1000), 0));
                    }
                    let (mut allocated_rx, mut allocated_tx) = (0i64, 0i64);
                    let last_idx = segments.len() - 1;
                    for (idx, (seg_day, seg_ms)) in segments.into_iter().enumerate() {
                        let (seg_rx, seg_tx) = if idx == last_idx {
                            (d_rx - allocated_rx, d_tx - allocated_tx)
                        } else {
                            let frac = seg_ms as f64 / total_ms;
                            ((d_rx as f64 * frac).round() as i64,
                             (d_tx as f64 * frac).round() as i64)
                        };
                        allocated_rx += seg_rx;
                        allocated_tx += seg_tx;
                        let e = usage_by_day.entry(seg_day).or_insert((0,0));
                        e.0 += seg_rx;
                        e.1 += seg_tx;
                    }
                }
            }
        }
        if selected.iter().any(|name| !ifaces.iter().any(|i| &i.name == name)) {
            usage_partial = true;
        }
        // Sampel laju router hanya lengkap bila SEMUA interface
        // terpilih punya interval laju valid; jumlah sebagian tidak
        // masuk grafik/total sekarang.
        rate_valid_selected = !selected.is_empty()
            && selected_rate_valid_count == selected.len();
        if !rate_valid_selected {
            total_rx_bps = 0.0;
            total_tx_bps = 0.0;
        }
        // Agregat terpilih melebihi kapasitas uplink selama interval
        // terpanjangnya = outlier/terhitung ganda: tolak total +
        // sampel interval ini (baseline counter sudah bergeser,
        // interval berikutnya normal lagi). Batas memakai interval
        // terpanjang agar interface yang kembali sesudah gap tidak
        // dihukum; kelonggaran 2 detik untuk urutan baca counter.
        if counted_selected && selected_max_dt_ms > 0 {
            let bound_bytes = capacity_bps / 8.0
                * (selected_max_dt_ms as f64 / 1000.0 + 2.0);
            if selected_d_rx as f64 > bound_bytes
                || selected_d_tx as f64 > bound_bytes
                || total_rx_bps > capacity_bps
                || total_tx_bps > capacity_bps {
                counted_selected = false;
                usage_partial = true;
                rate_valid_selected = false;
                total_rx_bps = 0.0;
                total_tx_bps = 0.0;
                usage_by_day.clear();
            }
        }
        // Catat baris hari juga saat delta 0 asal interval terhitung,
        // agar "sejak" jujur dan hari sepi tidak dianggap belum ada
        // data. Baseline/interval ditolak/interface hilang hanya
        // menandai hari sebagian (counted=0), bukan mengklaim total 0.
        if counted_selected {
            for (d,(urx,utx)) in &usage_by_day {
            tx.execute(
                "INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes,partial,counted) VALUES(?1,?2,?3,?4,?5,1)
                 ON CONFLICT(mikrotik_id,day) DO UPDATE SET rx_bytes=rx_bytes+excluded.rx_bytes,
                   tx_bytes=tx_bytes+excluded.tx_bytes,
                   partial=MAX(partial,excluded.partial), counted=1",
                params![id, d, urx, utx, usage_partial as i64])?;
            }
        } else if !selected.is_empty() && usage_partial {
            tx.execute(
                "INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes,partial,counted) VALUES(?1,?2,0,0,1,0)
                 ON CONFLICT(mikrotik_id,day) DO UPDATE SET partial=1",
                params![id, wib_day(counter_ms/1000)])?;
        }
        // Pemakaian per pengguna (delta counter sesi, tahan reset sesi).
        // Dedup dulu: queue tak cocok/agregat tidak pernah jadi
        // pengguna hari ini, varian nama yang sama tidak dobel.
        let top_users = dedup_top_users(&snap.top_users);
        let today_start_ts = ((ts + 25200) / 86400) * 86400 - 25200;
        let seconds_since_midnight = (ts - today_start_ts).max(0);
        for u in &top_users {
            let uname = u.username.clone();
            if uname.is_empty() || (u.rx_bytes.is_none() && u.tx_bytes.is_none()) { continue; }
            // Baseline hari ini; bila belum ada, baseline terakhir
            // hari sebelumnya dipakai agar delta lintas tengah malam
            // tidak hilang seluruhnya. Alias kind lama dinormalisasi
            // saat dibaca agar hotspot/voucher tidak jadi dua baris.
            // Baseline dari hari terakhir yang tercatat, jenis apa pun:
            // transisi campuran<->pppoe/voucher (sesi kedua berakhir/
            // mulai) tidak boleh terlihat seperti pengguna baru yang
            // counter penuhnya dihitung lagi hari ini. Jenis persis
            // didahulukan; jenis berbeda hanya jadi penanda bahwa
            // pengguna sudah tercatat, deltanya tidak dikarang dari
            // counter gabungan/sebagian yang tidak sebanding.
            type UserBaseline = (String, String, Option<i64>, Option<i64>, i64, Option<i64>);
            let baseline_rows: Vec<UserBaseline> = {
                let mut rows = Vec::new();
                if let Ok(mut stmt) = tx.prepare(
                    "SELECT day,kind,last_rx,last_tx,last_seen_at,last_uptime_secs
                     FROM mikrotik_user_usage
                     WHERE mikrotik_id=?1 AND username=?2 AND day<=?3
                       AND day=(SELECT MAX(day) FROM mikrotik_user_usage
                                WHERE mikrotik_id=?1 AND username=?2 AND day<=?3)") {
                    if let Ok(mapped) = stmt.query_map(params![id, uname, day],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?,
                                r.get(4)?, r.get(5)?))) {
                        rows.extend(mapped.flatten());
                    }
                }
                rows
            };
            let baseline: Option<UserBaseline> = baseline_rows.iter()
                .find(|r| normalize_top_kind(&r.1) == u.kind).cloned()
                .or_else(|| baseline_rows.into_iter().next());
            let kind_mismatch = baseline.as_ref()
                .is_some_and(|r| normalize_top_kind(&r.1) != u.kind);
            let session_secs = parse_router_uptime_secs(&u.uptime);
            let session_started_today = session_secs
                .is_some_and(|secs| secs <= seconds_since_midnight + 5);
            let (prev_day, prev_rx, prev_tx, prev_seen, prev_uptime) = match baseline {
                Some((d, _kind, rx, txb, seen, up)) => (Some(d), rx, txb, seen, up),
                None => (None, None, None, 0, None),
            };
            let elapsed_secs = if prev_seen > 0 { (ts - prev_seen).max(0) } else { 0 };
            // Restart terbukti dari uptime yang mundur terhadap
            // baseline, atau counter turun dan sesi sekarang mulai
            // sesudah baseline. Sesi sama yang mulai hari ini tidak
            // boleh dihitung penuh lagi pada poll berikutnya.
            let counter_dropped = matches!((u.rx_bytes, prev_rx),
                    (Some(c), Some(p)) if c < p)
                || matches!((u.tx_bytes, prev_tx),
                    (Some(c), Some(p)) if c < p);
            let session_restarted = !kind_mismatch && match (session_secs, prev_uptime) {
                (Some(cur), Some(prev)) if elapsed_secs > 0 =>
                    cur + 5 < prev + elapsed_secs,
                _ => counter_dropped && session_secs.is_some_and(|secs|
                    prev_seen > 0 && ts - secs > prev_seen + 5),
            };
            // Fraksi delta yang jatuh hari ini bila baseline kemarin.
            // Baseline lama tanpa cap waktu tidak dialokasikan secara
            // karangan; hanya baseline hari ini yang fraksinya pasti 1.
            let today_fraction = if prev_day.as_deref() == Some(day.as_str()) {
                1.0
            } else if prev_seen > 0 && prev_seen < today_start_ts && ts > prev_seen {
                ((ts - today_start_ts) as f64 / (ts - prev_seen) as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let delta = |cur: Option<i64>, prev: Option<i64>| -> i64 {
                if kind_mismatch { return 0; }
                match (cur, prev) {
                    (Some(c), Some(p)) if c >= p && !session_restarted =>
                        ((c - p) as f64 * today_fraction).round() as i64,
                    // Counter penuh hanya bila belum pernah tercatat
                    // sama sekali. Baris baseline yang counternya
                    // kosong (poll sebelumnya tak terbaca) membuktikan
                    // pengguna sudah tercatat hari ini/kemarin, jadi
                    // menghitung penuh lagi = dobel palsu.
                    (Some(c), None) if prev_day.is_none()
                        && (session_started_today || session_restarted) =>
                        c.max(0),
                    // Restart hanya menghitung counter penuh bila
                    // counter arah itu benar-benar turun. Uptime
                    // sesi ganda bisa bergantian terlihat mundur
                    // tiap poll; tanpa syarat ini counter penuh
                    // ditambah berulang (top voucher 56 GB vs sesi
                    // 3,86 GB pada audit 0.3.16).
                    (Some(c), Some(p)) if session_restarted && c < p =>
                        c.max(0),
                    (Some(c), Some(p)) if session_restarted && c >= p =>
                        ((c - p) as f64 * today_fraction).round() as i64,
                    // Counter turun tanpa bukti sesi baru, atau sesi
                    // lama baru pertama terlihat hari ini: jadikan
                    // baseline, jangan klaim seluruh counter sebagai
                    // pemakaian hari ini.
                    _ => 0,
                }
            };
            let (mut drx, mut dtx) = (delta(u.rx_bytes, prev_rx),
                                      delta(u.tx_bytes, prev_tx));
            // Delta sah dibatasi kapasitas x jendela akumulasinya:
            // uptime sesi bila restart/mulai hari ini, jarak baseline
            // bila delta biasa, minimum 15 detik untuk jitter poll.
            let bound_window = if session_restarted
                || (session_started_today && prev_day.is_none()) {
                session_secs.unwrap_or(0)
            } else {
                elapsed_secs
            }.max(15);
            let bound_bytes = capacity_bps / 8.0 * bound_window as f64;
            if drx as f64 > bound_bytes { drx = 0; }
            if dtx as f64 > bound_bytes { dtx = 0; }
            tx.execute(
                "INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx,last_seen_at,last_uptime_secs)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(mikrotik_id,day,kind,username) DO UPDATE SET
                   rx_bytes=rx_bytes+excluded.rx_bytes, tx_bytes=tx_bytes+excluded.tx_bytes,
                   last_rx=COALESCE(excluded.last_rx,last_rx),
                   last_tx=COALESCE(excluded.last_tx,last_tx),
                   last_seen_at=excluded.last_seen_at,
                   last_uptime_secs=COALESCE(excluded.last_uptime_secs,last_uptime_secs)",
                params![id, day, u.kind, uname, drx, dtx, u.rx_bytes, u.tx_bytes,
                        ts, session_secs])?;
        }
        let ram_pct = match (snap.ram_used, snap.ram_total) {
            (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
            _ => None,
        };
        let ping_conclusive = ping_result_conclusive(snap);
        if rate_valid_selected {
        tx.execute(
            "INSERT INTO mikrotik_samples(mikrotik_id,ts,rx_bps,tx_bps,cpu_load,ram_pct,ppp_active,hotspot_active,ping_ms,ping_loss)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id, ts, total_rx_bps, total_tx_bps, snap.cpu_load, ram_pct,
                    snap.ppp_active, snap.hotspot_active,
                    if ping_conclusive { snap.ping_ms } else { None },
                    if ping_conclusive { snap.ping_loss } else { None }])?;
        let hour = ts - (ts % 3600);
        tx.execute(
            "INSERT INTO mikrotik_hourly(mikrotik_id,hour_ts,rx_bps_sum,tx_bps_sum,rx_bps_max,tx_bps_max,total_bps_max,samples)
             VALUES(?1,?2,?3,?4,?3,?4,?3+?4,1)
             ON CONFLICT(mikrotik_id,hour_ts) DO UPDATE SET
               rx_bps_sum=rx_bps_sum+excluded.rx_bps_sum, tx_bps_sum=tx_bps_sum+excluded.tx_bps_sum,
               rx_bps_max=MAX(rx_bps_max,excluded.rx_bps_max), tx_bps_max=MAX(tx_bps_max,excluded.tx_bps_max),
               total_bps_max=MAX(total_bps_max,excluded.total_bps_max),
               samples=samples+1",
            params![id, hour, total_rx_bps, total_tx_bps])?;
        }
        // Pulih bersih: kejadian offline semu dari kegagalan sesaat
        // (<2 menit, mis. tercatat kode lama sebelum masa tahan ada)
        // dibuang, bukan disimpan sebagai riwayat offline. Kejadian
        // sah (rentetan gagal >=2 menit; started_at = awal rentetan)
        // ditutup dengan waktu pulihnya.
        tx.execute(
            "DELETE FROM mikrotik_events WHERE mikrotik_id=?1 AND kind='offline' AND ended_at=''
             AND started_at<>'' AND julianday(?2)-julianday(started_at) < ?3/86400.0",
            params![id, now, POLL_FAILURE_OFFLINE_SECS])?;
        tx.execute(
            "UPDATE mikrotik_events SET ended_at=?2 WHERE mikrotik_id=?1 AND kind='offline' AND ended_at=''",
            params![id, now])?;
        // Isolir: dedup nama + samakan jumlah; sumber tak terbaca
        // (None) mengosongkan daftar/aktif dan cap kesegarannya,
        // bukan menyisakan angka lama yang tampil pasti.
        let (ppp_isolir, ppp_isolir_users, ppp_isolir_active,
             ppp_isolir_active_users, ppp_isolir_offline_users) = sanitize_isolir(
                snap.ppp_isolir, &snap.ppp_isolir_users, snap.ppp_isolir_active,
                &snap.ppp_isolir_active_users, &snap.ppp_isolir_offline_users);
        let (hotspot_isolir, hotspot_isolir_users, hotspot_isolir_active,
             hotspot_isolir_active_users, hotspot_isolir_offline_users) = sanitize_isolir(
                snap.hotspot_isolir, &snap.hotspot_isolir_users, snap.hotspot_isolir_active,
                &snap.hotspot_isolir_active_users, &snap.hotspot_isolir_offline_users);
        let checked_secs = |ms: i64, present: bool| -> i64 {
            if !present { 0 }
            else if ms > 0 { (ms / 1000).min(ts) }
            else { seen_ts }
        };
        tx.execute(
            "UPDATE mikrotiks SET last_status='online',last_seen_at=?37,last_poll_at=?2,last_error='',
             fail_since_at=0,fail_count=0,
             identity=?3,board=?4,version=?5,uptime=?6,cpu_load=?7,ram_used=?8,ram_total=?9,
             temperature=?10,interfaces_json=?11,top_users_json=?12,ppp_active=?13,ppp_total=?14,
             ppp_isolir=?15,hotspot_active=?16,hotspot_total=?17,hotspot_isolir=?18,gateway=?19,
             ping_ms=CASE WHEN ?22 THEN ?20 ELSE ping_ms END,
             ping_loss=CASE WHEN ?22 THEN ?21 ELSE ping_loss END,
             ping_target_used=CASE WHEN ?22 THEN ?23 ELSE ping_target_used END,
             last_ping_at=CASE WHEN ?22 THEN ?24 ELSE last_ping_at END,
             last_ping_attempt_at=CASE WHEN ?29 THEN ?24 ELSE last_ping_attempt_at END,
             ppp_checked_at=CASE WHEN ?28>0 THEN ?28 ELSE ppp_checked_at END,
             hotspot_checked_at=CASE WHEN ?30>0 THEN ?30 ELSE hotspot_checked_at END,
             ppp_isolir_users_json=?31,ppp_isolir_active=?32,hotspot_isolir_users_json=?33,hotspot_isolir_active=?34,
             ppp_isolir_checked_at=?35,hotspot_isolir_checked_at=?36,
             ppp_secret_checked_at=?38,hotspot_user_checked_at=?39,
             ppp_isolir_active_users_json=?40,ppp_isolir_offline_users_json=?41,
             hotspot_isolir_active_users_json=?42,hotspot_isolir_offline_users_json=?43,
             traffic_checked_at=?44,
             rx_bps=?25,tx_bps=?26,
             data_since=CASE WHEN data_since='' AND ?27 THEN ?2 ELSE data_since END,updated_at=?2
             WHERE id=?1",
            params![id, now, snap.identity, snap.board, snap.version, snap.uptime,
                    snap.cpu_load, snap.ram_used, snap.ram_total, snap.temperature,
                    serde_json::to_string(&ifaces).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&top_users).unwrap_or_else(|_| "[]".into()),
                    snap.ppp_active, snap.ppp_total, ppp_isolir,
                    snap.hotspot_active, snap.hotspot_total, hotspot_isolir,
                    snap.gateway, snap.ping_ms, snap.ping_loss, ping_conclusive as i64,
                    snap.ping_target_used, ts, total_rx_bps, total_tx_bps,
                    counted_selected as i64,
                    checked_secs(snap.ppp_checked_at_ms, snap.ppp_active.is_some()),
                    (snap.ping_attempted || ping_conclusive) as i64,
                    checked_secs(snap.hotspot_checked_at_ms, snap.hotspot_active.is_some()),
                    serde_json::to_string(&ppp_isolir_users).unwrap_or_else(|_| "[]".into()), ppp_isolir_active,
                    serde_json::to_string(&hotspot_isolir_users).unwrap_or_else(|_| "[]".into()), hotspot_isolir_active,
                    if ppp_isolir.is_some() { seen_ts } else { 0 },
                    if hotspot_isolir.is_some() { seen_ts } else { 0 },
                    seen_at,
                    checked_secs(snap.ppp_secret_checked_at_ms, snap.ppp_total.is_some()),
                    checked_secs(snap.hotspot_user_checked_at_ms, snap.hotspot_total.is_some()),
                    serde_json::to_string(&ppp_isolir_active_users).unwrap_or_else(|_| "null".into()),
                    serde_json::to_string(&ppp_isolir_offline_users).unwrap_or_else(|_| "null".into()),
                    serde_json::to_string(&hotspot_isolir_active_users).unwrap_or_else(|_| "null".into()),
                    serde_json::to_string(&hotspot_isolir_offline_users).unwrap_or_else(|_| "null".into()),
                    if rate_valid_selected { seen_ts } else { 0 }])?;
        // Retensi: sampel mentah 48 jam, agregat jam/menit 35 hari.
        tx.execute("DELETE FROM mikrotik_samples WHERE ts < ?1", params![ts - 48 * 3600])?;
        tx.execute("DELETE FROM mikrotik_hourly WHERE hour_ts < ?1", params![ts - 35 * 86400])?;
        tx.execute("DELETE FROM mikrotik_iface_minute WHERE minute_ts < ?1", params![ts - 35 * 86400])?;
        tx.execute("DELETE FROM mikrotik_user_usage WHERE day < ?1", params![wib_day(ts - 35 * 86400)])?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_mikrotik_failure(&self, id: i64, error: &str) -> Result<()> {
        self.record_mikrotik_failure_at(id, error, now_ts())
    }

    /// Catat satu poll gagal. Kegagalan sesaat (mis. os error 11 /
    /// WouldBlock, timeout sekali) TIDAK menyatakan router offline
    /// dan TIDAK menolkan trafik: rentetan kegagalan dicatat
    /// (fail_since_at/fail_count), data terakhir ditahan apa adanya
    /// dengan label basi+umur di API, dan status offline + kejadian
    /// + peringatan hanya sesudah gagal beruntun >= 2 menit.
    /// Pengecualian jujur: kegagalan pertama yang datang sesudah
    /// router sudah >=2 menit tidak terbaca (poll sempat berhenti)
    /// langsung offline, karena datanya memang sudah setua itu.
    pub fn record_mikrotik_failure_at(&self, id: i64, error: &str, now: i64)
        -> Result<()> {
        let mut conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let now_rfc = OffsetDateTime::from_unix_timestamp(now)
            .ok().and_then(|t| t.format(&Rfc3339).ok())
            .unwrap_or_else(now_rfc3339);
        let err: String = error.chars().take(300).collect();
        let tx = conn.transaction()?;
        type FailRow = (String, String, String, i64, i64, String, String, f64, f64);
        let row: Option<FailRow> = tx.query_row(
            "SELECT last_status,last_seen_at,last_poll_at,fail_since_at,fail_count,
                    selected_interfaces,interfaces_json,rx_bps,tx_bps
             FROM mikrotiks WHERE id=?1", params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                    r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))).ok();
        let Some((was, last_seen_at, last_poll_at, stored_since, stored_count,
                  selected_json, interfaces_json, rx_bps, tx_bps)) = row else {
            return Ok(());
        };
        let parse = |v: &str| OffsetDateTime::parse(v, &Rfc3339)
            .ok().map(|t| t.unix_timestamp());
        let seen_ts = parse(&last_seen_at);
        // Rentetan lama dari DB sebelum fail_since_at ada: offline
        // tercatat <2 menit sesudah terakhir terbaca belum terbukti
        // gagal beruntun 2 menit; mulai hitung dari kegagalan
        // terakhir yang tercatat itu.
        let legacy_since = if stored_since <= 0 && was == "offline" {
            match (seen_ts, parse(&last_poll_at)) {
                (Some(seen), Some(poll)) if poll >= seen
                    && poll - seen < POLL_FAILURE_OFFLINE_SECS => Some(poll),
                _ => None,
            }
        } else { None };
        let (fail_since, fail_count, new_streak) = if stored_since > 0 {
            (stored_since, stored_count.max(1) + 1, false)
        } else if let Some(since) = legacy_since {
            (since, stored_count.max(1) + 1, false)
        } else {
            (now, 1, true)
        };
        let fail_secs = (now - fail_since).max(0);
        let already_stale = new_streak
            && seen_ts.map(|seen| now - seen >= POLL_FAILURE_OFFLINE_SECS)
                .unwrap_or(false);
        let declare_offline = fail_secs >= POLL_FAILURE_OFFLINE_SECS
            || already_stale;
        let status = if declare_offline {
            "offline"
        } else if seen_ts.is_some() {
            // Ditahan: status tetap online, label basi+umur yang
            // membedakannya dari data segar.
            "online"
        } else {
            "belum_dicek"
        };
        // Trafik terakhir tidak pernah dinolkan oleh kegagalan.
        // DB lama sempat menolkannya; pulihkan dari bps interface
        // terpilih pada snapshot terakhir bila terbukti bukan nol.
        let (mut keep_rx, mut keep_tx) = (rx_bps, tx_bps);
        if !declare_offline && keep_rx == 0.0 && keep_tx == 0.0 {
            let selected: Vec<String> =
                serde_json::from_str(&selected_json).unwrap_or_default();
            let ifaces: Value =
                serde_json::from_str(&interfaces_json).unwrap_or_else(|_| json!([]));
            if let Some(rows) = ifaces.as_array() {
                let (mut sum_rx, mut sum_tx) = (0f64, 0f64);
                for row in rows {
                    if row["name"].as_str()
                        .map(|n| selected.iter().any(|s| s == n)).unwrap_or(false) {
                        sum_rx += row["rx_bps"].as_f64().unwrap_or(0.0);
                        sum_tx += row["tx_bps"].as_f64().unwrap_or(0.0);
                    }
                }
                if sum_rx > 0.0 || sum_tx > 0.0 {
                    keep_rx = sum_rx;
                    keep_tx = sum_tx;
                }
            }
        }
        tx.execute(
            "UPDATE mikrotiks SET last_status=?2,last_poll_at=?3,last_error=?4,
             rx_bps=?5,tx_bps=?6,fail_since_at=?7,fail_count=?8,updated_at=?3
             WHERE id=?1",
            params![id, status, now_rfc, err, keep_rx, keep_tx,
                    fail_since, fail_count])?;
        if declare_offline {
            // Satu kejadian per rentetan, mulai dari awal rentetan
            // gagalnya (bukan dari saat ambang 2 menit tercapai).
            let started_rfc = OffsetDateTime::from_unix_timestamp(fail_since)
                .ok().and_then(|t| t.format(&Rfc3339).ok())
                .unwrap_or_else(|| now_rfc.clone());
            let open: Option<i64> = tx.query_row(
                "SELECT id FROM mikrotik_events WHERE mikrotik_id=?1
                 AND kind='offline' AND ended_at='' ORDER BY id DESC LIMIT 1",
                params![id], |r| r.get(0)).ok();
            match open {
                Some(event_id) => {
                    tx.execute(
                        "UPDATE mikrotik_events SET started_at=?2,detail=?3 WHERE id=?1",
                        params![event_id, started_rfc, err])?;
                }
                None => {
                    tx.execute(
                        "INSERT INTO mikrotik_events(mikrotik_id,kind,detail,started_at)
                         VALUES(?1,'offline',?2,?3)",
                        params![id, err, started_rfc])?;
                }
            }
        } else {
            // Belum offline: kejadian offline terbuka mana pun adalah
            // label semu dari kegagalan sesaat, buang agar riwayat
            // dan peringatan TV tidak menganggapnya kejadian nyata.
            tx.execute(
                "DELETE FROM mikrotik_events WHERE mikrotik_id=?1
                 AND kind='offline' AND ended_at=''",
                params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn mikrotik_usage(&self, conn: &Connection, m: &MikrotikRecord) -> Value {
        let id = m.id;
        let ts = now_ts();
        let today = wib_day(ts);
        let week = wib_week_start_day(ts);
        let month = format!("{}-01", &today[..7.min(today.len())]);
        let today_start = ((ts + 25200) / 86400) * 86400 - 25200;
        let wib = OffsetDateTime::from_unix_timestamp(ts + 25200)
            .unwrap_or(OffsetDateTime::UNIX_EPOCH);
        let week_start = today_start
            - wib.weekday().number_days_from_monday() as i64 * 86400;
        let month_start = today_start - (wib.day() as i64 - 1) * 86400;
        let earliest = week.as_str().min(month.as_str()).to_string();

        // Baris masa depan tidak pernah masuk periode berjalan.
        // Baris counted=0 hanya penanda cakupan sebagian, bukan
        // total 0 yang pasti. Byte negatif per baris dijepit 0 agar
        // tidak mengurangi hari lain.
        #[derive(Clone)]
        struct UsageRow { day: String, rx: i64, tx: i64, partial: bool, counted: bool }
        let mut rows: Vec<UsageRow> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT day,MAX(rx_bytes,0),MAX(tx_bytes,0),partial,counted
             FROM mikrotik_usage_day
             WHERE mikrotik_id=?1 AND day>=?2 AND day<=?3 ORDER BY day") {
            if let Ok(mapped) = stmt.query_map(params![id, earliest, today], |r| Ok(UsageRow {
                day: r.get(0)?, rx: r.get(1)?, tx: r.get(2)?,
                partial: r.get::<_, i64>(3)? != 0,
                counted: r.get::<_, i64>(4)? != 0,
            })) {
                rows.extend(mapped.flatten());
            }
        }
        let first_day: Option<String> = conn.query_row(
            "SELECT MIN(day) FROM mikrotik_usage_day
             WHERE mikrotik_id=?1 AND day<=?2 AND counted<>0",
            params![id, today], |r| r.get::<_, Option<String>>(0)).ok().flatten();

        // Kesegaran cakupan: total tercatat tetap ditampilkan saat
        // basi, tetapi ditandai partial/stale dan as_of-nya jelas.
        let reference = OffsetDateTime::parse(&m.last_seen_at, &Rfc3339)
            .map(|t| t.unix_timestamp()).ok();
        let seen_age = reference.map(|seen| ts - seen);
        let health = m.poll_health_at(ts);
        let fresh = m.enabled && health.status == "online"
            && seen_age.is_some_and(|age|
                (-PPP_FRESH_MAX_AGE_SECS..=PPP_FRESH_MAX_AGE_SECS).contains(&age));
        // Terpilih hilang/nonaktif/counter null = cakupan sebagian;
        // total tercatat tidak boleh tampil lengkap atau 0 pasti.
        let selected_missing = m.selected_interfaces.is_empty()
            || m.selected_interfaces.iter().any(|name| {
                !m.interfaces.as_array().map(|items| items.iter().any(|i| {
                    i["name"].as_str() == Some(name.as_str())
                        && i["disabled"].as_bool() != Some(true)
                        && i["rx_bytes"].as_i64().is_some_and(|v| v >= 0)
                        && i["tx_bytes"].as_i64().is_some_and(|v| v >= 0)
                })).unwrap_or(false)
            });
        // Batas kapasitas periode hanya bila kapasitas uplink memang
        // diisi; batas kewajaran per interface bukan kapasitas total.
        let capacity_bps = if m.capacity_mbps.is_finite() && m.capacity_mbps > 0.0 {
            Some((m.capacity_mbps * 1_000_000.0).min(MAX_PLAUSIBLE_BPS))
        } else { None };

        // Batas fisik periode: counter interface bila uptime menutupi
        // periode, dan kapasitas uplink x lama periode sampai router
        // terakhir terlihat. Kelebihan adalah catatan rusak lama
        // (audit: 69,71 TB vs counter ether1 5,67 TB), dijepit dan
        // ditandai outlier_corrected, bukan ditampilkan pasti.
        // Batas dihitung dari awal cakupan tercatat, bukan awal
        // periode kalender: bulan yang baru tercatat sejak tgl 20
        // tidak boleh lolos batas counter hanya karena uptime
        // router tidak menutupi sejak tgl 1 (audit 0.3.16: bulan
        // 77 TB vs counter ether1 6,5 TB).
        let period_bound = |period_start: i64, coverage_start: i64| -> (Option<i64>, Option<i64>) {
            let period_start = period_start.max(coverage_start);
            let Some(reference) = reference.map(|seen| seen.min(ts)) else {
                return (None, None);
            };
            if reference < period_start {
                // Total tercatat tidak dihapus jadi 0 hanya karena
                // router basi; label partial/stale yang menandainya.
                return (None, None);
            }
            let elapsed = (reference - period_start).max(0) as f64;
            let capacity_bound = capacity_bps
                .map(|bps| (bps / 8.0 * (elapsed + 2.0)) as i64);
            let mut bound_rx = capacity_bound;
            let mut bound_tx = capacity_bound;
            if let Some(uptime) = parse_router_uptime_secs(&m.uptime) {
                if uptime >= reference - period_start
                    && !m.selected_interfaces.is_empty() {
                    let mut seen = std::collections::HashSet::new();
                    let (mut rx, mut txb) = (0i64, 0i64);
                    let mut complete = true;
                    let items = m.interfaces.as_array().cloned().unwrap_or_default();
                    for name in &m.selected_interfaces {
                        if !seen.insert(name.clone()) { continue; }
                        let Some(iface) = items.iter()
                            .find(|i| i["name"].as_str() == Some(name.as_str()))
                        else { complete = false; break };
                        let (irx, itx) = (iface["rx_bytes"].as_i64().unwrap_or(-1),
                                          iface["tx_bytes"].as_i64().unwrap_or(-1));
                        if irx < 0 || itx < 0 { complete = false; break; }
                        rx = rx.saturating_add(irx);
                        txb = txb.saturating_add(itx);
                    }
                    if complete {
                        // Counter 0 satu arah lebih mungkin field tak
                        // terbaca; batas kapasitas tetap berlaku.
                        if rx > 0 {
                            bound_rx = Some(bound_rx.map_or(rx, |b| b.min(rx)));
                        }
                        if txb > 0 {
                            bound_tx = Some(bound_tx.map_or(txb, |b| b.min(txb)));
                        }
                    }
                }
            }
            (bound_rx, bound_tx)
        };
        let cap = |raw: (i64, i64), period_start: i64, first: &Option<String>| -> (i64, i64, bool) {
            let coverage_start = first.as_deref()
                .and_then(|d| {
                    // Hari WIB "YYYY-MM-DD" -> unix tengah malam WIB
                    // (algoritma days-from-civil, tanpa kalender lokal).
                    let y: i64 = d.get(0..4)?.parse().ok()?;
                    let mo: i64 = d.get(5..7)?.parse().ok()?;
                    let da: i64 = d.get(8..10)?.parse().ok()?;
                    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) { return None; }
                    let yy = if mo <= 2 { y - 1 } else { y };
                    let era = yy.div_euclid(400);
                    let yoe = yy - era * 400;
                    let mp = (mo + 9) % 12;
                    let doy = (153 * mp + 2) / 5 + da - 1;
                    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
                    let days = era * 146097 + doe - 719468;
                    Some(days * 86400 - 25200)
                }).unwrap_or(period_start);
            let (bound_rx, bound_tx) = period_bound(period_start, coverage_start);
            let rx = bound_rx.map(|b| raw.0.min(b)).unwrap_or(raw.0);
            let txb = bound_tx.map(|b| raw.1.min(b)).unwrap_or(raw.1);
            (rx, txb, rx != raw.0 || txb != raw.1)
        };

        struct PeriodAgg {
            raw: (i64, i64), recorded_days: i64, expected_days: i64,
            first: Option<String>, last: Option<String>, any_partial: bool,
        }
        let aggregate = |from: &str, period_start: i64| -> PeriodAgg {
            let mut agg = PeriodAgg {
                raw: (0, 0), recorded_days: 0,
                expected_days: ((today_start - period_start) / 86400 + 1).max(1),
                first: None, last: None, any_partial: false,
            };
            for row in rows.iter().filter(|r| r.day.as_str() >= from) {
                if row.partial { agg.any_partial = true; }
                if !row.counted { continue; }
                agg.raw.0 = agg.raw.0.saturating_add(row.rx);
                agg.raw.1 = agg.raw.1.saturating_add(row.tx);
                agg.recorded_days += 1;
                if agg.first.is_none() { agg.first = Some(row.day.clone()); }
                agg.last = Some(row.day.clone());
            }
            agg
        };
        let today_agg = aggregate(&today, today_start);
        let (today_rx, today_tx, today_corrected) = cap(today_agg.raw, today_start, &today_agg.first);
        // Koreksi hari ini ikut mengoreksi minggu/bulan yang memuat
        // hari yang sama, lalu batas periode itu sendiri diterapkan.
        let corrected = |agg: &PeriodAgg, period_start: i64| -> (i64, i64, bool) {
            let adjusted = ((agg.raw.0 - today_agg.raw.0 + today_rx).max(0),
                            (agg.raw.1 - today_agg.raw.1 + today_tx).max(0));
            let (rx, txb, capped) = cap(adjusted, period_start, &agg.first);
            // Periode yang memuat hari ini tidak boleh lebih kecil
            // daripada komponen hari ini yang sudah dikoreksi.
            let rx = rx.max(today_rx);
            let txb = txb.max(today_tx);
            (rx, txb, capped || rx != agg.raw.0 || txb != agg.raw.1)
        };
        let week_agg = aggregate(&week, week_start);
        let month_agg = aggregate(&month, month_start);
        let (week_rx, week_tx, week_corrected) = corrected(&week_agg, week_start);
        let (month_rx, month_tx, month_corrected) = corrected(&month_agg, month_start);

        let period_json = |agg: &PeriodAgg, rx: i64, txb: i64, corrected_flag: bool| -> Value {
            let missing_days = (agg.expected_days - agg.recorded_days).max(0);
            let partial = agg.recorded_days == 0 || missing_days > 0
                || agg.any_partial || !fresh || selected_missing || corrected_flag;
            json!({
                // Belum ada interval terhitung = belum diketahui,
                // bukan 0 B pasti. Hari sepi terhitung tetap 0.
                "rx_bytes": if agg.recorded_days > 0 { json!(rx) } else { Value::Null },
                "tx_bytes": if agg.recorded_days > 0 { json!(txb) } else { Value::Null },
                "total_bytes": if agg.recorded_days > 0 {
                    json!(rx.saturating_add(txb))
                } else { Value::Null },
                "since": agg.first,
                "coverage_start": agg.first,
                "coverage_end": agg.last,
                "recorded_days": agg.recorded_days,
                "expected_days": agg.expected_days,
                "missing_days": missing_days,
                "partial": partial,
                "complete": !partial,
                "fresh": fresh,
                "stale": !fresh,
                "held": health.held && health.seen_ts.is_some(),
                "data_age_secs": health.data_age_secs,
                "as_of": if m.last_seen_at.is_empty() {
                    Value::Null
                } else { json!(m.last_seen_at) },
                "outlier_corrected": corrected_flag,
            })
        };
        json!({
            "today": period_json(&today_agg, today_rx, today_tx, today_corrected),
            "week": period_json(&week_agg, week_rx, week_tx, week_corrected),
            "month": period_json(&month_agg, month_rx, month_tx, month_corrected),
            "data_since_day": first_day,
            "fresh": fresh,
            "stale": !fresh,
            "held": health.held && health.seen_ts.is_some(),
            "data_age_secs": health.data_age_secs,
            "partial": today_agg.recorded_days == 0 || !fresh || selected_missing,
        })
    }

    fn mikrotik_alerts(&self, conn: &Connection, m: &MikrotikRecord) -> Vec<Value> {
        let mut alerts = Vec::new();
        let health = m.poll_health_at(now_ts());
        // Masa tahan kegagalan sesaat (<2 menit): tidak ada
        // peringatan apa pun dari data terakhir yang basi. Bila
        // rentetan mencapai 2 menit, peringatan offline di bawah
        // yang muncul; bila pulih, peringatan segar dinilai lagi.
        if health.held {
            return alerts;
        }
        if health.offline {
            alerts.push(json!({"level":"kritis","kind":"offline",
                "title": format!("MikroTik {} offline", m.name),
                "detail": if m.last_error.is_empty() { "Tidak terhubung ke API RouterOS".to_string() } else { m.last_error.clone() }}));
        }
        let telemetry_fresh = m.enabled && health.status == "online"
            && OffsetDateTime::parse(&m.last_seen_at, &Rfc3339)
                .map(|t| (-PPP_FRESH_MAX_AGE_SECS..=PPP_FRESH_MAX_AGE_SECS)
                    .contains(&(now_ts() - t.unix_timestamp()))).unwrap_or(false);
        if let Some(cpu) = m.cpu_load {
            if telemetry_fresh && cpu >= 85.0 {
                alerts.push(json!({"level":"sedang","kind":"cpu",
                    "title": format!("CPU MikroTik {} tinggi ({:.0}%)", m.name, cpu),
                    "detail": "Periksa beban router; trafik/queue bisa ikut lambat"}));
            }
        }
        if let (Some(u), Some(t)) = (m.ram_used, m.ram_total) {
            if telemetry_fresh && t > 0 && (u as f64 / t as f64) >= 0.90 {
                alerts.push(json!({"level":"sedang","kind":"ram",
                    "title": format!("RAM MikroTik {} hampir penuh ({:.0}%)", m.name, u as f64 / t as f64 * 100.0),
                    "detail": "Periksa proses/queue di router"}));
            }
        }
        let traffic_now_usable = m.to_api_json_at(now_ts())["traffic_usable"]
            .as_bool().unwrap_or(false);
        if telemetry_fresh && traffic_now_usable {
            // Trafik turun drastis: sekarang <20% rata-rata 1 jam
            // sebelumnya (di luar 5 menit terakhir), baseline >1 Mbps.
            let ts = now_ts();
            let baseline: Option<f64> = conn.query_row(
                "SELECT AVG(rx_bps+tx_bps) FROM mikrotik_samples WHERE mikrotik_id=?1 AND ts>=?2 AND ts<?3 AND rx_bps<=25000000000 AND tx_bps<=25000000000",
                params![m.id, ts - 3600, ts - 300], |r| r.get::<_, Option<f64>>(0)).ok().flatten();
            if let Some(base) = baseline {
                let current = m.rx_bps + m.tx_bps;
                if base > 1_000_000.0 && current < base * 0.2 {
                    alerts.push(json!({"level":"sedang","kind":"traffic_drop",
                        "title": format!("Trafik MikroTik {} turun drastis", m.name),
                        "detail": format!("Sekarang {:.1} Mbps, rata-rata sejam sebelumnya {:.1} Mbps",
                            current / 1e6, base / 1e6)}));
                }
            }
        }
        if m.enabled && health.status == "online" && !m.selected_interfaces.is_empty() {
            let present: Vec<String> = m.interfaces.as_array().map(|a| a.iter()
                .filter_map(|i| i["name"].as_str().map(|n| n.to_string())).collect())
                .unwrap_or_default();
            let missing: Vec<&String> = m.selected_interfaces.iter()
                .filter(|sel| !present.contains(sel)).collect();
            if !missing.is_empty() {
                alerts.push(json!({"level":"sedang","kind":"interface_missing",
                    "title": format!("Interface uplink MikroTik {} tidak ditemukan: {}",
                        m.name, missing.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")),
                    "detail": "Grafik dan total trafik interface itu berhenti dihitung sampai interface kembali atau pilihan diganti. Periksa nama interface di router."}));
            }
        }
        if telemetry_fresh && m.last_ping_at > 0
            && (-30..=120).contains(&(now_ts() - m.last_ping_at)) {
            if let Some(loss) = m.ping_loss {
                if loss >= 20.0 {
                    alerts.push(json!({"level":"sedang","kind":"ping_loss",
                        "title": format!("Ping MikroTik {} banyak hilang ({:.0}%)", m.name, loss),
                        "detail": format!("Target {}", m.ping_target_used)}));
                }
            }
        }
        alerts
    }

    /// Deret grafik satu router (atau gabungan bila id None).
    /// range_secs: 3600 / 86400 / 604800 / 2592000.
    pub fn mikrotik_series(&self, id: Option<i64>, range_secs: i64, interface: Option<&str>) -> Result<Value> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        let ts = now_ts();
        let from = ts - range_secs;
        let routers_expected: i64 = if id.is_some() { 1 } else {
            conn.query_row("SELECT COUNT(*) FROM mikrotiks WHERE enabled<>0",
                [], |r| r.get(0)).unwrap_or(0)
        };
        let mut points: Vec<Value> = Vec::new();
        if let (Some(mid), Some(iface)) = (id, interface.filter(|s| !s.is_empty())) {
            let bucket = if range_secs <= 3600 { 60 } else if range_secs <= 86400 { 300 }
                else if range_secs <= 604800 { 3600 } else { 21600 };
            let mut stmt = conn.prepare(
                "SELECT (minute_ts/?4)*?4 AS b, SUM(rx_bps_sum)/SUM(samples), SUM(tx_bps_sum)/SUM(samples)
                 FROM mikrotik_iface_minute WHERE mikrotik_id=?1 AND interface=?2 AND minute_ts>=?3 AND samples>0 AND rx_bps_sum/samples<=25000000000 AND tx_bps_sum/samples<=25000000000
                 GROUP BY b ORDER BY b")?;
            let rows = stmt.query_map(params![mid, iface, from, bucket],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?)))?;
            for row in rows { let (t, rx, txb) = row?;
                points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb,
                    "routers_reporting":1,"routers_expected":1,"partial":false})); }
            return Ok(json!({"points": points, "bucket_secs": bucket, "interface": iface,
                "routers_expected": 1, "partial": false}));
        }
        if range_secs <= 86400 {
            let bucket = if range_secs <= 3600 { 15 } else { 300 };
            let stmt = conn.prepare(
                "SELECT (ts/?3)*?3 AS b, AVG(rx_bps), AVG(tx_bps) FROM mikrotik_samples
                 WHERE (?1 IS NULL OR mikrotik_id=?1) AND ts>=?2 GROUP BY b ORDER BY b")?;
            // Gabungan: jumlah antar router per bucket perlu subquery.
            drop(stmt);
            let mut stmt = conn.prepare(
                "SELECT b, SUM(rx), SUM(txb), COUNT(*) FROM (
                   SELECT (ts/?3)*?3 AS b, mikrotik_id, AVG(rx_bps) AS rx, AVG(tx_bps) AS txb
                   FROM mikrotik_samples WHERE (?1 IS NULL OR mikrotik_id=?1) AND ts>=?2 AND rx_bps<=25000000000 AND tx_bps<=25000000000
                   GROUP BY b, mikrotik_id) GROUP BY b ORDER BY b")?;
            let rows = stmt.query_map(params![id, from, bucket],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?, r.get::<_, i64>(3)?)))?;
            for row in rows { let (t, rx, txb, reporting) = row?;
                points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb,
                    "routers_reporting":reporting,
                    "routers_expected":routers_expected,
                    "partial":reporting < routers_expected})); }
            let partial = points.iter().any(|pt| pt["partial"].as_bool().unwrap_or(false));
            return Ok(json!({"points": points, "bucket_secs": bucket,
                "routers_expected": routers_expected, "partial": partial}));
        }
        let bucket = if range_secs <= 604800 { 3600 } else { 21600 };
        let mut stmt = conn.prepare(
            "SELECT b, SUM(rx), SUM(txb), COUNT(*) FROM (
               SELECT (hour_ts/?3)*?3 AS b, mikrotik_id,
                      SUM(rx_bps_sum)/MAX(SUM(samples),1) AS rx,
                      SUM(tx_bps_sum)/MAX(SUM(samples),1) AS txb
               FROM mikrotik_hourly WHERE (?1 IS NULL OR mikrotik_id=?1) AND hour_ts>=?2 AND samples>0 AND rx_bps_sum/samples<=25000000000 AND tx_bps_sum/samples<=25000000000
               GROUP BY b, mikrotik_id) GROUP BY b ORDER BY b")?;
        let rows = stmt.query_map(params![id, from, bucket],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?, r.get::<_, i64>(3)?)))?;
        for row in rows { let (t, rx, txb, reporting) = row?;
            points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb,
                "routers_reporting":reporting,
                "routers_expected":routers_expected,
                "partial":reporting < routers_expected})); }
        let partial = points.iter().any(|pt| pt["partial"].as_bool().unwrap_or(false));
        Ok(json!({"points": points, "bucket_secs": bucket,
            "routers_expected": routers_expected, "partial": partial}))
    }

    /// Prediksi dari puncak harian (x=hari kalender, y=Mbps) yang
    /// tahan artefak: hari berjalan parsial tidak dipakai pemanggil,
    /// puncak >5x median dibuang sebagai artefak counter lama,
    /// tren = median kemiringan antar pasangan hari (Theil-Sen),
    /// puncak sekarang = puncak hari penuh terakhir (bukan
    /// ekstrapolasi regresi yang bisa 0/negatif), tren dijepit
    /// sebesar puncak terakhir per hari. Kurang dari 3 hari penuh
    /// bersih = belum cukup data, bukan angka mustahil.
    fn prediction_from_daily(daily_peak: &[(f64, f64)], capacity_mbps: f64) -> Value {
        let mut days: Vec<(f64, f64)> = daily_peak.iter()
            .copied()
            .filter(|(x, y)| x.is_finite() && y.is_finite() && *y > 0.0)
            .collect();
        days.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let median = |mut values: Vec<f64>| -> f64 {
            values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = values.len();
            if n == 0 { 0.0 }
            else if n % 2 == 1 { values[n / 2] }
            else { (values[n / 2 - 1] + values[n / 2]) / 2.0 }
        };
        if days.len() >= 3 {
            let med = median(days.iter().map(|p| p.1).collect());
            if med > 0.0 {
                let clean: Vec<(f64, f64)> = days.iter()
                    .copied().filter(|p| p.1 <= 5.0 * med).collect();
                if clean.len() >= 3 {
                    days = clean;
                }
            }
        }
        if days.len() < 3 {
            return json!({"known": false,
                "note": "Prediksi belum bisa dihitung: riwayat puncak hari penuh baru kurang dari 3 hari. Data belum cukup, bukan berarti kapasitas aman.",
                "days_of_data": days.len()});
        }
        let mut slopes: Vec<f64> = Vec::new();
        for i in 0..days.len() {
            for j in (i + 1)..days.len() {
                let dx = days[j].0 - days[i].0;
                if dx > 0.0 {
                    slopes.push((days[j].1 - days[i].1) / dx);
                }
            }
        }
        let current_peak = days.last().map(|p| p.1).unwrap_or(0.0);
        let slope = median(slopes).clamp(-current_peak, current_peak);
        let eta = |target: f64| -> Option<f64> {
            if current_peak >= target {
                Some(0.0)
            } else if slope > 0.01 {
                Some(((target - current_peak) / slope).ceil())
            } else { None }
        };
        json!({
            "known": true,
            "days_of_data": days.len(),
            "peak_mbps_now": (current_peak * 10.0).round() / 10.0,
            "growth_mbps_per_day": (slope * 100.0).round() / 100.0,
            "capacity_mbps": capacity_mbps,
            "capacity_used_pct": if capacity_mbps > 0.0 {
                json!(((current_peak / capacity_mbps) * 1000.0).round() / 10.0)
            } else { Value::Null },
            "eta_80pct_days": if capacity_mbps > 0.0 { json!(eta(capacity_mbps * 0.8)) } else { Value::Null },
            "eta_100pct_days": if capacity_mbps > 0.0 { json!(eta(capacity_mbps)) } else { Value::Null },
            "note": if capacity_mbps > 0.0 {
                "Perkiraan kasar dari tren puncak hari penuh terakhir; bukan janji. Isi kapasitas uplink yang benar agar persennya bermakna."
            } else {
                "Kapasitas uplink belum diisi di form MikroTik, jadi persen kapasitas dan perkiraan penuh belum diketahui."
            },
        })
    }

    fn mikrotik_peak_prediction(&self, conn: &Connection, m: &MikrotikRecord) -> Value {
        let ts = now_ts();
        // Awal hari WIB hari ini; jendela 7/14 hari sejajar tanggal,
        // bukan ts-7*86400 yang menyentuh 8/15 tanggal kalender.
        let today_start = ((ts + 25200) / 86400) * 86400 - 25200;
        // Puncak jam sibuk: rata-rata per jam WIB dari agregat jam 7 hari.
        // Pembagi = total sampel jam itu (rata-rata bps tertimbang).
        let mut by_hour: Vec<(i64, f64, f64)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT CAST(strftime('%H', hour_ts+25200, 'unixepoch') AS INTEGER) AS h,
                    SUM(rx_bps_sum)/MAX(SUM(samples),1), SUM(tx_bps_sum)/MAX(SUM(samples),1)
             FROM mikrotik_hourly WHERE mikrotik_id=?1 AND hour_ts>=?2 AND samples>0 AND rx_bps_sum/samples<=25000000000 AND tx_bps_sum/samples<=25000000000 GROUP BY h ORDER BY h") {
            if let Ok(rows) = stmt.query_map(params![m.id, today_start - 6 * 86400],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?))) {
                for row in rows.flatten() { by_hour.push(row); }
            }
        }
        let peak_hour = by_hour.iter()
            .max_by(|a, b| (a.1 + a.2).partial_cmp(&(b.1 + b.2)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(h, rx, txb)| json!({"hour_wib": h, "rx_bps": rx, "tx_bps": txb}));
        // Prediksi kapasitas: regresi linier puncak harian (Mbps) 14 hari.
        // x = selisih hari kalender sebenarnya dari hari pertama data,
        // BUKAN nomor urut baris: hari yang bolong tidak boleh membuat
        // tren per hari terlihat lebih curam. Puncak = total_bps_max
        // (RX+TX pada poll yang sama); baris lama tanpa kolom itu
        // memakai rx_bps_max+tx_bps_max sebagai cadangan.
        let mut daily_peak: Vec<(f64, f64)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT CAST((hour_ts+25200)/86400 AS INTEGER) AS d,
                    MAX(CASE WHEN total_bps_max>0 AND total_bps_max<=50000000000 THEN total_bps_max
                             ELSE rx_bps_max+tx_bps_max END)
             FROM mikrotik_hourly WHERE mikrotik_id=?1 AND hour_ts>=?2 AND hour_ts<?3 AND rx_bps_max<=25000000000 AND tx_bps_max<=25000000000 GROUP BY d ORDER BY d") {
            if let Ok(rows) = stmt.query_map(params![m.id, today_start - 14 * 86400, today_start],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))) {
                let rows: Vec<(i64, f64)> = rows.flatten().collect();
                if let Some(&(first_day, _)) = rows.first() {
                    daily_peak = rows.iter()
                        .map(|&(d, peak)| ((d - first_day) as f64, peak / 1e6)).collect();
                }
            }
        }
        let prediction = Self::prediction_from_daily(&daily_peak, m.capacity_mbps);
        json!({"peak_days": by_hour.len(), "peak_hour": peak_hour, "by_hour": by_hour.iter()
            .map(|(h, rx, txb)| json!({"hour_wib":h,"rx_bps":rx,"tx_bps":txb})).collect::<Vec<_>>(),
            "prediction": prediction})
    }

    /// Ringkasan lengkap halaman MikroTik.
    pub fn mikrotik_summary(&self, is_admin: bool) -> Result<Value> {
        let routers = self.list_mikrotiks()?;
        let conn = self.conn();
        let ts = now_ts();
        let today = wib_day(ts);
        let mut router_json = Vec::new();
        let mut all_alerts = Vec::new();
        let (mut online, mut offline, mut unknown_status) = (0i64, 0i64, 0i64);
        let (mut stale_routers, mut max_data_age_secs) = (0i64, None::<i64>);
        for m in &routers {
            if m.enabled {
                let health = m.poll_health_at(ts);
                if health.status == "online" { online += 1; }
                else if health.offline { offline += 1; }
                else { unknown_status += 1; }
                if health.held && health.seen_ts.is_some() {
                    stale_routers += 1;
                    max_data_age_secs = Some(max_data_age_secs
                        .map_or(health.data_age_secs.unwrap_or(0),
                                |old| old.max(health.data_age_secs.unwrap_or(0))));
                }
            }
        }
        for m in &routers {
            let alerts = self.mikrotik_alerts(&conn, m);
            for a in &alerts {
                let mut a = a.clone();
                a["mikrotik_id"] = json!(m.id);
                a["mikrotik_name"] = json!(m.name);
                all_alerts.push(a);
            }
            let events: Vec<Value> = {
                let mut v = Vec::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT kind,detail,started_at,ended_at FROM mikrotik_events WHERE mikrotik_id=?1 ORDER BY id DESC LIMIT 20") {
                    if let Ok(rows) = stmt.query_map(params![m.id], |r| Ok(json!({
                        "kind": r.get::<_, String>(0)?, "detail": r.get::<_, String>(1)?,
                        "started_at": r.get::<_, String>(2)?, "ended_at": r.get::<_, String>(3)?,
                    }))) {
                        for row in rows.flatten() { v.push(row); }
                    }
                }
                v
            };
            let backups: Vec<Value> = if is_admin {
                let mut v = Vec::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id,filename,size_bytes,kind,created_at FROM mikrotik_backups WHERE mikrotik_id=?1 ORDER BY id DESC LIMIT 20") {
                    if let Ok(rows) = stmt.query_map(params![m.id], |r| Ok(json!({
                        "id": r.get::<_, i64>(0)?, "filename": r.get::<_, String>(1)?,
                        "size_bytes": r.get::<_, i64>(2)?, "kind": r.get::<_, String>(3)?,
                        "created_at": r.get::<_, String>(4)?,
                    }))) {
                        for row in rows.flatten() { v.push(row); }
                    }
                }
                v
            } else { Vec::new() };
            let usage_value = self.mikrotik_usage(&conn, m);
            let (top_today, top_scaled): (Vec<Value>, bool) = {
                // Hanya pengguna nyata dengan pemakaian tercatat >0:
                // baris queue lama (agregat/tak cocok, mis. 363 GB)
                // dan baris 0 B tidak masuk ranking. Duplikat
                // username+jenis (varian @domain) dipilih terbesar
                // agar trafik sama tidak dobel; jenis berbeda untuk
                // username sama dijumlah sebagai campuran.
                let mut by_kind: HashMap<(String, String), (i64, i64)> = HashMap::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT kind,username,rx_bytes,tx_bytes FROM mikrotik_user_usage WHERE mikrotik_id=?1 AND day=?2") {
                    if let Ok(rows) = stmt.query_map(params![m.id, today], |r| Ok((
                        r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))) {
                        for (kind, username, rx, txb) in rows.flatten() {
                            let kind = normalize_top_kind(&kind);
                            if !is_known_top_kind(&kind) { continue; }
                            let key = normalize_top_username(&username);
                            let (rx, txb) = (rx.max(0), txb.max(0));
                            if key.is_empty() || rx + txb <= 0 { continue; }
                            let slot = by_kind.entry((key, kind)).or_insert((0, 0));
                            if rx + txb > slot.0 + slot.1 { *slot = (rx, txb); }
                        }
                    }
                }
                let mut best: HashMap<String, Value> = HashMap::new();
                for ((username, kind), (rx, txb)) in by_kind {
                    let entry = best.entry(username.clone()).or_insert_with(|| json!({
                        "kind": kind, "username": username,
                        "rx_bytes": 0, "tx_bytes": 0, "total_bytes": 0}));
                    if entry["kind"].as_str() != Some(kind.as_str()) {
                        entry["kind"] = json!("campuran");
                    }
                    entry["rx_bytes"] = json!(entry["rx_bytes"].as_i64().unwrap_or(0) + rx);
                    entry["tx_bytes"] = json!(entry["tx_bytes"].as_i64().unwrap_or(0) + txb);
                    entry["total_bytes"] = json!(entry["total_bytes"].as_i64().unwrap_or(0) + rx + txb);
                    entry["counter_complete"] = json!(true);
                }
                let mut v: Vec<Value> = best.into_values()
                    .filter(|u| u["total_bytes"].as_i64().unwrap_or(0) > 0).collect();
                // Jumlah pengguna tidak boleh melebihi total router
                // hari ini (satu sumber yang sama dengan Briefing/
                // Cindy). Catatan lama yang terinflasi diskalakan
                // proporsional, urutan tetap, ditandai partial di
                // top_users_today_partial lewat usage.
                let mut scaled = false;
                for (field, cap_field) in [("rx_bytes", "rx_bytes"), ("tx_bytes", "tx_bytes")] {
                    if let Some(cap) = usage_value["today"][cap_field].as_i64() {
                        let sum: i64 = v.iter()
                            .map(|u| u[field].as_i64().unwrap_or(0)).sum();
                        if sum > cap && sum > 0 {
                            scaled = true;
                            for u in &mut v {
                                let old = u[field].as_i64().unwrap_or(0);
                                u[field] = json!((old as i128 * cap.max(0) as i128
                                    / sum as i128) as i64);
                            }
                        }
                    }
                }
                for u in &mut v {
                    let rx = u["rx_bytes"].as_i64().unwrap_or(0);
                    let txb = u["tx_bytes"].as_i64().unwrap_or(0);
                    u["total_bytes"] = json!(rx + txb);
                }
                v.retain(|u| u["total_bytes"].as_i64().unwrap_or(0) > 0);
                v.sort_by(|a,b| b["total_bytes"].as_i64().cmp(&a["total_bytes"].as_i64()).then_with(|| a["username"].as_str().cmp(&b["username"].as_str())));
                v.truncate(10); (v, scaled)
            };
            let mut obj = m.to_api_json_at(ts);
            obj["usage"] = usage_value;
            // data_since tampil = hari pertama total tercatat (bisa
            // kosong), bukan poll pertama sebelum interface dipilih.
            obj["data_since"] = obj["usage"]["data_since_day"].clone();
            obj["alerts"] = json!(alerts);
            obj["events"] = json!(events);
            obj["backups"] = json!(backups);
            obj["top_users_today"] = json!(top_today);
            obj["top_users_today_partial"] = json!(top_scaled
                || obj["usage"]["today"]["partial"].as_bool().unwrap_or(true));
            obj["top_users_today_stale"] = obj["usage"]["today"]["stale"].clone();
            obj["top_users_today_as_of"] = obj["usage"]["today"]["as_of"].clone();
            // Isolir/hotspot hanya angka pasti bila sumbernya baru
            // terbaca, atau sedang ditahan sesaat dan sumbernya
            // segar saat kegagalan mulai (label basi+umur router).
            // Basi lama/offline/tak terbaca tampil belum diketahui
            // (null + daftar kosong). Daftar didedup, jumlah disamakan.
            type IsolirRow = (String, Option<i64>, String, String,
                              String, Option<i64>, String, String, i64, i64);
            let isolir_row: IsolirRow = conn.query_row(
                "SELECT ppp_isolir_users_json,ppp_isolir_active,
                        ppp_isolir_active_users_json,ppp_isolir_offline_users_json,
                        hotspot_isolir_users_json,hotspot_isolir_active,
                        hotspot_isolir_active_users_json,hotspot_isolir_offline_users_json,
                        ppp_isolir_checked_at,hotspot_isolir_checked_at
                 FROM mikrotiks WHERE id=?1",
                params![m.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?,
                                       r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?,
                                       r.get(8)?, r.get(9)?)))
                .unwrap_or_else(|_| ("[]".into(), None, "null".into(), "null".into(),
                                     "[]".into(), None, "null".into(), "null".into(), 0, 0));
            let (pu, pa, pau, pou, hu, ha, hau, hou, pic, hic) = isolir_row;
            let parse_users = |raw: &str| -> Vec<String> {
                serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
            };
            let parse_status_users = |raw: &str| -> Vec<String> {
                serde_json::from_str::<Option<Vec<String>>>(raw)
                    .ok().flatten().unwrap_or_default()
            };
            for (prefix, count, users, active, active_users, offline_users, checked) in [
                ("ppp", m.ppp_isolir, parse_users(&pu), pa,
                 parse_status_users(&pau), parse_status_users(&pou), pic),
                ("hotspot", m.hotspot_isolir, parse_users(&hu), ha,
                 parse_status_users(&hau), parse_status_users(&hou), hic),
            ] {
                let health = m.poll_health_at(ts);
                let fresh = fresh_at(m.enabled, health.status, checked, ts);
                let usable = m.source_usable_at(checked, ts);
                let (count, users, active, active_users, offline_users) = if usable {
                    sanitize_isolir(count, &users, active,
                                    &active_users, &offline_users)
                } else {
                    (None, Vec::new(), None, None, None)
                };
                obj[format!("{prefix}_isolir")] = json!(count);
                obj[format!("{prefix}_isolir_users")] = json!(users);
                obj[format!("{prefix}_isolir_active")] = json!(active);
                obj[format!("{prefix}_isolir_offline")] = match (count, active) {
                    (Some(t), Some(a)) => json!((t - a).max(0)),
                    _ => Value::Null,
                };
                // null = status per nama belum diketahui; [] = terbukti
                // tidak ada nama pada sisi aktif/offline itu.
                obj[format!("{prefix}_isolir_active_users")] = json!(active_users);
                obj[format!("{prefix}_isolir_offline_users")] = json!(offline_users);
                obj[format!("{prefix}_isolir_fresh")] = json!(fresh && count.is_some());
                obj[format!("{prefix}_isolir_usable")] = json!(usable && count.is_some());
                obj[format!("{prefix}_isolir_stale")] =
                    json!(usable && !fresh && count.is_some());
                obj[format!("{prefix}_isolir_checked_at")] =
                    if checked > 0 { json!(checked) } else { Value::Null };
            }
            obj["peak_prediction"] = self.mikrotik_peak_prediction(&conn, m);
            router_json.push(obj);
        }
        // Peta: MikroTik + OLT + ODP (koordinat hanya bila diisi manual).
        let mut map_nodes: Vec<Value> = routers.iter().map(|m| json!({
            "kind": "mikrotik", "name": m.name, "location": m.location,
            "latitude": m.latitude, "longitude": m.longitude,
            "status": m.poll_health_at(ts).status,
            "data_stale": m.poll_health_at(ts).held
                && m.poll_health_at(ts).seen_ts.is_some(),
            "data_age_secs": m.poll_health_at(ts).data_age_secs,
        })).collect();
        if let Ok(olts) = self.list_olts() {
            for o in olts {
                map_nodes.push(json!({"kind":"olt","name":o.name,"location":"",
                    "latitude":Value::Null,"longitude":Value::Null,
                    "status": if o.last_error.is_empty() && !o.last_success_at.is_empty() { "online" } else { "belum_diketahui" }}));
            }
        }
        {
            let mut stmt = conn.prepare(
                "SELECT d.odp_name, COUNT(*), COALESCE(l.location,''), l.latitude, l.longitude
                 FROM device_odp d LEFT JOIN odp_locations l ON l.name=d.odp_name
                 WHERE trim(d.odp_name)<>'' GROUP BY d.odp_name ORDER BY d.odp_name")?;
            let rows = stmt.query_map([], |r| Ok(json!({
                "kind": "odp", "name": r.get::<_, String>(0)?,
                "devices": r.get::<_, i64>(1)?, "location": r.get::<_, String>(2)?,
                "latitude": r.get::<_, Option<f64>>(3)?, "longitude": r.get::<_, Option<f64>>(4)?,
                "status": "belum_diketahui",
            })))?;
            for row in rows { map_nodes.push(row?); }
        }
        // Total gabungan hanya lengkap bila SEMUA MikroTik aktif
        // melaporkan sumber yang sama secara segar, atau sedang
        // ditahan sesaat dengan sumber yang segar saat kegagalan
        // mulai (total tetap masuk, dilabeli basi+umur). Satu router
        // offline/basi lama/tak terbaca membuat total itu null +
        // partial, bukan jumlah sebagian router yang tersisa.
        let enabled_routers: Vec<&MikrotikRecord> =
            routers.iter().filter(|m| m.enabled).collect();
        let enabled_json: Vec<&Value> = router_json.iter()
            .filter(|r| r["enabled"].as_bool().unwrap_or(false)).collect();
        let all_fresh = |key: &str| -> bool {
            !enabled_json.is_empty() && enabled_json.iter()
                .all(|r| r[key].as_bool().unwrap_or(false))
        };
        let some_fresh = |key: &str| -> bool {
            enabled_json.iter().any(|r| r[key].as_bool().unwrap_or(false))
        };
        let sum_fresh = |fresh_key: &str, value_key: &str| -> Option<i64> {
            if !all_fresh(fresh_key) { return None; }
            let mut total = 0i64;
            for r in &enabled_json {
                total = total.checked_add(r[value_key].as_i64()?)?;
            }
            Some(total)
        };
        let ppp_fresh = all_fresh("ppp_fresh");
        let ppp_usable = all_fresh("ppp_usable");
        let ppp_total_fresh = all_fresh("ppp_total_fresh");
        let ppp_total_usable = all_fresh("ppp_total_usable");
        let ppp_active_total = sum_fresh("ppp_usable", "ppp_active");
        let ppp_accounts_total = sum_fresh("ppp_total_usable", "ppp_total");
        let hotspot_fresh = all_fresh("hotspot_fresh");
        let hotspot_usable = all_fresh("hotspot_usable");
        let hotspot_total_fresh = all_fresh("hotspot_total_fresh");
        let hotspot_total_usable = all_fresh("hotspot_total_usable");
        let hotspot_active_total = sum_fresh("hotspot_usable", "hotspot_active");
        let hotspot_accounts_total =
            sum_fresh("hotspot_total_usable", "hotspot_total");

        // Traffic sekarang gabungan: semua router aktif harus segar
        // atau ditahan sesaat, dan semua interface terpilihnya ada.
        let traffic_reporting = enabled_json.iter()
            .filter(|r| r["traffic_usable"].as_bool().unwrap_or(false)).count() as i64;
        let traffic_usable = !enabled_json.is_empty()
            && traffic_reporting == enabled_json.len() as i64;
        let traffic_fresh = all_fresh("traffic_fresh");
        let (tot_rx, tot_tx): (Option<f64>, Option<f64>) = if traffic_usable {
            let mut rx = 0f64;
            let mut txb = 0f64;
            for r in &enabled_json {
                rx += r["rx_bps"].as_f64().unwrap_or(0.0);
                txb += r["tx_bps"].as_f64().unwrap_or(0.0);
            }
            (Some(rx), Some(txb))
        } else { (None, None) };

        // Total isolir punya kesegarannya sendiri (daftar profil/
        // address-list terbaca), terpisah dari sesi aktif.
        let isolir_total = |prefix: &str, field: &str| -> Option<i64> {
            sum_fresh(&format!("{prefix}_isolir_usable"),
                      &format!("{prefix}_isolir{field}"))
        };
        let ppp_isolir_total = isolir_total("ppp", "");
        let ppp_isolir_active_total = isolir_total("ppp", "_active");
        let hotspot_isolir_total = isolir_total("hotspot", "");
        let hotspot_isolir_active_total = isolir_total("hotspot", "_active");

        // Agregat pemakaian periode antar-router. Bila ada router
        // aktif tanpa catatan periode itu, jumlahnya null (bukan
        // jumlah sebagian). Bila semua punya catatan tetapi ada
        // yang partial/stale, jumlah tercatat tetap dikirim dengan
        // label partial/stale yang eksplisit.
        let usage_total = |period: &str| -> Value {
            let reporting: Vec<&&Value> = enabled_json.iter()
                .filter(|r| r["usage"][period]["rx_bytes"].as_i64().is_some()
                    && r["usage"][period]["tx_bytes"].as_i64().is_some())
                .collect();
            let complete_reporting = !enabled_json.is_empty()
                && reporting.len() == enabled_json.len();
            let (rx, txb) = if complete_reporting {
                (Some(reporting.iter()
                    .map(|r| r["usage"][period]["rx_bytes"].as_i64().unwrap_or(0))
                    .sum::<i64>()),
                 Some(reporting.iter()
                    .map(|r| r["usage"][period]["tx_bytes"].as_i64().unwrap_or(0))
                    .sum::<i64>()))
            } else { (None, None) };
            let partial = enabled_json.is_empty() || !complete_reporting
                || enabled_json.iter().any(|r|
                    r["usage"][period]["partial"].as_bool().unwrap_or(true));
            let stale = enabled_json.is_empty() || enabled_json.iter().any(|r|
                r["usage"][period]["stale"].as_bool().unwrap_or(true));
            let since = reporting.iter()
                .filter_map(|r| r["usage"][period]["since"].as_str())
                .max().map(|v| v.to_string());
            json!({
                "rx_bytes": rx, "tx_bytes": txb,
                "total_bytes": match (rx, txb) {
                    (Some(a), Some(b)) => json!(a.saturating_add(b)),
                    _ => Value::Null,
                },
                "since": since,
                "partial": partial,
                "complete": !partial,
                "stale": stale,
                "fresh": !stale,
                "routers_reporting": reporting.len(),
                "routers_enabled": enabled_json.len(),
                "outlier_corrected": enabled_json.iter().any(|r|
                    r["usage"][period]["outlier_corrected"]
                        .as_bool().unwrap_or(false)),
            })
        };
        let usage_totals = json!({
            "today": usage_total("today"),
            "week": usage_total("week"),
            "month": usage_total("month"),
        });
        let totals = json!({
                "routers": routers.len(),
                "enabled_routers": enabled_routers.len(),
                "disabled_routers": routers.len() - enabled_routers.len(),
                "online": online, "offline": offline,
                "unknown_status": unknown_status,
                "stale_routers": stale_routers,
                "data_stale": stale_routers > 0,
                "max_data_age_secs": max_data_age_secs,
                "rx_bps": tot_rx, "tx_bps": tot_tx,
                "traffic_fresh": traffic_fresh,
                "traffic_usable": traffic_usable,
                "traffic_stale": traffic_usable && !traffic_fresh,
                "traffic_partial": !enabled_json.is_empty() && !traffic_usable,
                "traffic_routers_reporting": traffic_reporting,
                "traffic_routers_enabled": enabled_json.len(),
                "usage": usage_totals,
        });
        // Dua potong json! agar makro tidak melewati recursion limit.
        let mut totals = totals;
        if let (Some(obj), Value::Object(rest)) = (totals.as_object_mut(), json!({
                "ppp_active": ppp_active_total, "ppp_total": ppp_accounts_total,
                "ppp_offline": match (ppp_accounts_total, ppp_active_total) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
                "ppp_partial": !enabled_json.is_empty()
                    && (!ppp_usable || !ppp_total_usable),
                "ppp_total_fresh": ppp_total_fresh,
                "ppp_usable": ppp_usable,
                "ppp_total_usable": ppp_total_usable,
                "ppp_stale": ppp_usable && !ppp_fresh,
                "ppp_isolir": ppp_isolir_total, "ppp_fresh": ppp_fresh,
                "ppp_isolir_fresh": all_fresh("ppp_isolir_fresh"),
                "ppp_isolir_usable": ppp_isolir_total.is_some(),
                "ppp_isolir_stale": ppp_isolir_total.is_some()
                    && !all_fresh("ppp_isolir_fresh"),
                "ppp_isolir_partial": !enabled_json.is_empty()
                    && ppp_isolir_total.is_none() && some_fresh("ppp_isolir_usable"),
                "ppp_isolir_active": ppp_isolir_active_total,
                "ppp_isolir_offline": match (ppp_isolir_total, ppp_isolir_active_total) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
                "hotspot_active": hotspot_active_total,
                "hotspot_total": hotspot_accounts_total,
                "hotspot_offline": match (hotspot_accounts_total, hotspot_active_total) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
                "hotspot_partial": !enabled_json.is_empty()
                    && (!hotspot_usable || !hotspot_total_usable),
                "hotspot_total_fresh": hotspot_total_fresh,
                "hotspot_usable": hotspot_usable,
                "hotspot_total_usable": hotspot_total_usable,
                "hotspot_stale": hotspot_usable && !hotspot_fresh,
                "hotspot_isolir": hotspot_isolir_total, "hotspot_fresh": hotspot_fresh,
                "hotspot_isolir_fresh": all_fresh("hotspot_isolir_fresh"),
                "hotspot_isolir_usable": hotspot_isolir_total.is_some(),
                "hotspot_isolir_stale": hotspot_isolir_total.is_some()
                    && !all_fresh("hotspot_isolir_fresh"),
                "hotspot_isolir_partial": !enabled_json.is_empty()
                    && hotspot_isolir_total.is_none()
                    && some_fresh("hotspot_isolir_usable"),
                "hotspot_isolir_active": hotspot_isolir_active_total,
                "hotspot_isolir_offline": match (hotspot_isolir_total, hotspot_isolir_active_total) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
        })) {
            obj.extend(rest);
        }
        Ok(json!({
            "ok": true,
            "generated_at": now_rfc3339(),
            "routers": router_json,
            "totals": totals,
            "alerts": all_alerts,
            "map_nodes": map_nodes,
        }))
    }

    /// Ringkasan ringkas untuk Pusat Kendali + Mode TV + prioritas.
    pub fn mikrotik_insights(&self) -> (Value, Vec<(i64, Value)>) {
        let Ok(summary) = self.mikrotik_summary(false) else {
            return (json!({"routers": [], "totals": {}}), Vec::new());
        };
        let mut priorities = Vec::new();
        if let Some(alerts) = summary["alerts"].as_array() {
            for a in alerts {
                let score = match a["kind"].as_str().unwrap_or("") {
                    "offline" => 95, "traffic_drop" => 75, "ping_loss" => 70, _ => 60,
                };
                priorities.push((score, json!({
                    "kind": format!("mikrotik_{}", a["kind"].as_str().unwrap_or("alert")),
                    "level": a["level"],
                    "title": a["title"],
                    "detail": a["detail"],
                    "mikrotik_id": a["mikrotik_id"],
                })));
            }
        }
        let routers: Vec<Value> = summary["routers"].as_array().cloned().unwrap_or_default()
            .into_iter().map(|r| {
                let mut out = json!({
                    "id": r["id"], "name": r["name"], "online": r["online"],
                    "enabled": r["enabled"], "last_status": r["last_status"],
                    "rx_bps": r["rx_bps"], "tx_bps": r["tx_bps"],
                    "traffic_fresh": r["traffic_fresh"],
                    "traffic_usable": r["traffic_usable"],
                    "traffic_stale": r["traffic_stale"],
                    "traffic_partial": r["traffic_partial"],
                    "telemetry_fresh": r["telemetry_fresh"],
                    "telemetry_usable": r["telemetry_usable"],
                    "telemetry_stale": r["telemetry_stale"],
                    "poll_state": r["poll_state"],
                    "data_stale": r["data_stale"],
                    "data_age_secs": r["data_age_secs"],
                    "fail_since_at": r["fail_since_at"],
                    "fail_duration_secs": r["fail_duration_secs"],
                    "fail_count": r["fail_count"],
                    "offline_confirmed": r["offline_confirmed"],
                    "last_seen_at": r["last_seen_at"],
                    "last_error": r["last_error"],
                    "cpu_load": r["cpu_load"], "ram_pct": r["ram_pct"],
                    "uptime": r["uptime"], "temperature": r["temperature"],
                    "ping_ms": r["ping_ms"], "ping_loss": r["ping_loss"],
                    "ping_fresh": r["ping_fresh"],
                    "usage": r["usage"],
                    "usage_today": r["usage"]["today"],
                });
                for key in [
                    "ppp_active", "ppp_fresh", "ppp_usable", "ppp_stale",
                    "ppp_total", "ppp_total_fresh", "ppp_total_usable",
                    "ppp_checked_at", "hotspot_active", "hotspot_fresh",
                    "hotspot_usable", "hotspot_stale",
                    "hotspot_total", "hotspot_total_fresh",
                    "hotspot_total_usable",
                    "ppp_isolir", "ppp_isolir_active", "ppp_isolir_offline",
                    "ppp_isolir_users", "ppp_isolir_active_users",
                    "ppp_isolir_offline_users", "ppp_isolir_fresh",
                    "ppp_isolir_usable", "ppp_isolir_stale",
                    "ppp_isolir_checked_at", "hotspot_isolir",
                    "hotspot_isolir_active", "hotspot_isolir_offline",
                    "hotspot_isolir_users", "hotspot_isolir_active_users",
                    "hotspot_isolir_offline_users", "hotspot_isolir_fresh",
                    "hotspot_isolir_usable", "hotspot_isolir_stale",
                    "hotspot_isolir_checked_at",
                ] {
                    out[key] = r[key].clone();
                }
                out
            }).collect();
        (json!({"routers": routers, "totals": summary["totals"], "alerts": summary["alerts"]}),
         priorities)
    }

    pub fn add_mikrotik_backup(&self, id: i64, filename: &str, path: &str, size: i64, kind: &str) -> Result<i64> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        conn.execute(
            "INSERT INTO mikrotik_backups(mikrotik_id,filename,path,size_bytes,kind,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![id, filename, path, size, kind, now_rfc3339()])?;
        Ok(conn.last_insert_rowid())
    }
    pub fn mikrotik_backup_path(&self, id: i64, backup_id: i64) -> Result<Option<(String, String)>> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        match conn.query_row(
            "SELECT filename,path FROM mikrotik_backups WHERE mikrotik_id=?1 AND id=?2",
            params![id, backup_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn mikrotik_backup_done_today(&self, id: i64) -> bool {
        let conn = self.conn();
        let _ = conn.execute_batch(MIKROTIK_TABLES_SQL);
        ensure_mt_columns(&conn);
        let today = wib_day(now_ts());
        conn.query_row(
            "SELECT COUNT(*) FROM mikrotik_backups WHERE mikrotik_id=?1 AND kind='jadwal'
             AND date(created_at,'+7 hours')=?2",
            params![id, today], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false)
    }
    pub fn save_odp_location(&self, name: &str, location: &str, lat: Option<f64>, lng: Option<f64>) -> Result<()> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        ensure_mt_columns(&conn);
        conn.execute(
            "INSERT INTO odp_locations(name,location,latitude,longitude,updated_at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(name) DO UPDATE SET location=excluded.location,latitude=excluded.latitude,
               longitude=excluded.longitude,updated_at=excluded.updated_at",
            params![name, location, lat, lng, now_rfc3339()])?;
        Ok(())
    }
    pub fn db_dir(&self) -> std::path::PathBuf {
        let p = std::path::Path::new(&self.inner.path);
        match p.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => std::path::PathBuf::from("."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("gobesnet-mt-{tag}-{}.db", uuid::Uuid::new_v4()));
        (Db::open(path.to_str().unwrap()).unwrap(), path)
    }

    /// Sesudah satu kegagalan sesaat tercatat, mundurkan awal
    /// rentetannya melewati ambang 2 menit lalu catat kegagalan
    /// berikutnya: barulah router boleh dinyatakan offline.
    fn force_offline(db: &Db, id: i64, error: &str) {
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotiks SET fail_since_at=?1 WHERE id=?2",
                params![now_ts() - POLL_FAILURE_OFFLINE_SECS - 1, id]).unwrap();
        }
        db.record_mikrotik_failure(id, error).unwrap();
    }

    #[test]
    fn mikrotik_crud_password_tersamar_dan_delta_trafik() {
        let (db, path) = temp_db("crud");
        let input = MikrotikInput {
            name: "PPPoE Utama".into(), host: "192.168.4.1".into(), port: 8728,
            username: "acs".into(), password: Some("rahasia-router".into()),
            enabled: true, selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let created = db.create_mikrotik(&input).unwrap();
        let api = created.to_api_json();
        assert_eq!(api["password_set"], json!(true));
        assert!(api.get("password").is_none(), "password tidak boleh keluar API");
        assert!(!api.to_string().contains("rahasia-router"));
        // Edit password kosong = pertahankan.
        let mut edit = input.clone();
        edit.password = Some(String::new());
        edit.name = "PPPoE".into();
        let updated = db.update_mikrotik(created.id, &edit).unwrap().unwrap();
        assert_eq!(updated.password, "rahasia-router");
        // Poll pertama: baseline, bps 0. Poll kedua counter naik.
        let snap = |rx: i64, txb: i64, uptime: &str| PollSnapshot {
            identity: "Gobes".into(), board: "RB4011".into(), version: "7.15".into(),
            uptime: uptime.into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(txb), ..Default::default() }],
            ppp_active: Some(10), ppp_total: Some(12), ppp_isolir: None,
            ..Default::default()
        };
        db.record_mikrotik_poll(created.id, &snap(1_000_000, 500_000, "2d")).unwrap();
        // Geser counter lama 10 detik ke belakang agar delta terhitung.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10, updated_ms=updated_ms-10000", []).unwrap();
        }
        db.record_mikrotik_poll(created.id, &snap(2_000_000, 1_000_000, "2d10s")).unwrap();
        let summary = db.mikrotik_summary(true).unwrap();
        let r = &summary["routers"][0];
        assert_eq!(r["usage"]["today"]["rx_bytes"], json!(1_000_000));
        assert_eq!(r["usage"]["today"]["tx_bytes"], json!(500_000));
        assert!(r["rx_bps"].as_f64().unwrap() > 700_000.0);
        assert_eq!(summary["totals"]["ppp_offline"], json!(2));
        assert!(summary["totals"]["ppp_isolir"].is_null(), "isolir belum diketahui harus null");
        // Counter reset sesudah reboot terbukti (uptime turun):
        // delta = nilai sekarang, bukan negatif.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10, updated_ms=updated_ms-10000", []).unwrap();
        }
        db.record_mikrotik_poll(created.id, &snap(100_000, 50_000, "1m")).unwrap();
        let summary = db.mikrotik_summary(true).unwrap();
        assert_eq!(summary["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_100_000));
        // Satu kegagalan sesaat bukan offline dan bukan peringatan;
        // gagal beruntun >=2 menit barulah offline + event.
        db.record_mikrotik_failure(created.id, "timeout").unwrap();
        let summary = db.mikrotik_summary(true).unwrap();
        assert_eq!(summary["totals"]["offline"], json!(0));
        assert_eq!(summary["routers"][0]["data_stale"], json!(true));
        assert!(summary["alerts"].as_array().unwrap().is_empty());
        force_offline(&db, created.id, "timeout");
        let summary = db.mikrotik_summary(true).unwrap();
        assert_eq!(summary["totals"]["offline"], json!(1));
        assert!(!summary["alerts"].as_array().unwrap().is_empty());
        assert!(db.delete_mikrotik(created.id).unwrap().is_some());
        assert!(db.list_mikrotiks().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_simulator_trafik_offline_reset_interface_hilang() {
        // Simulator lokal: urutan poll palsu tanpa router asli.
        let (db, path) = temp_db("sim");
        let input = MikrotikInput {
            name: "Voucher Sim".into(), host: "10.0.0.2".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into(), "sfp1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let snap = |ifaces: Vec<(&str, i64, i64)>, uptime: &str| PollSnapshot {
            identity: "Sim".into(), board: "hEX".into(), version: "6.49".into(),
            uptime: uptime.into(),
            interfaces: ifaces.into_iter().map(|(name, rx, txb)| InterfaceSnapshot {
                name: name.into(), kind: "ether".into(), running: true,
                rx_bytes: Some(rx), tx_bytes: Some(txb), ..Default::default() }).collect(),
            hotspot_active: Some(5), hotspot_total: Some(20), hotspot_isolir: Some(1),
            ..Default::default()
        };
        let shift = |db: &Db| {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10, updated_ms=updated_ms-10000", []).unwrap();
        };
        // Baseline lalu trafik naik di dua interface.
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 1_000_000, 0), ("sfp1", 2_000_000, 0)], "3d")).unwrap();
        shift(&db);
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 3_000_000, 1_000_000), ("sfp1", 4_000_000, 1_000_000)], "3d10s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(4_000_000));
        assert!(s["routers"][0]["rx_bps"].as_f64().unwrap() > 3_000_000.0);
        assert_eq!(s["totals"]["hotspot_offline"], json!(15));
        // Interface sfp1 hilang: alert jelas, usage tidak negatif/tidak karangan.
        shift(&db);
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 4_000_000, 1_500_000)], "3d20s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(5_000_000));
        assert!(s["alerts"].as_array().unwrap().iter()
            .any(|a| a["kind"] == "interface_missing"), "alert interface hilang wajib ada: {}", s["alerts"]);
        // Gagal sesaat dua kali: belum offline, belum ada event,
        // peringatan interface hilang pun ditahan selama masa basi.
        db.record_mikrotik_failure(r.id, "timeout sim").unwrap();
        db.record_mikrotik_failure(r.id, "timeout sim").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(0));
        assert_eq!(s["routers"][0]["events"].as_array().unwrap().len(), 0);
        assert!(s["alerts"].as_array().unwrap().is_empty(),
            "masa tahan tidak memunculkan peringatan: {}", s["alerts"]);
        // Rentetan mencapai 2 menit: offline, satu event saja;
        // online lagi menutup event.
        force_offline(&db, r.id, "timeout sim");
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(1));
        assert_eq!(s["routers"][0]["events"].as_array().unwrap().len(), 1);
        shift(&db);
        // Counter reset sesudah reboot + interface kembali.
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 10_000, 5_000), ("sfp1", 20_000, 5_000)], "2m")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["online"], json!(1));
        assert!(!s["routers"][0]["events"][0]["ended_at"].as_str().unwrap().is_empty(),
            "event offline harus tertutup saat online lagi");
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(5_030_000),
            "delta reset = counter sekarang kedua interface");
        assert!(!s["alerts"].as_array().unwrap().iter().any(|a| a["kind"] == "interface_missing"));
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn mikrotik_duplikat_nama_dan_host_port_ditolak() {
        let (db, path) = temp_db("dup");
        let input = MikrotikInput {
            name: "PPPoE Utama".into(), host: "192.168.4.1".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            backup_time: "03:00".into(), ..Default::default()
        };
        let created = db.create_mikrotik(&input).unwrap();
        // Nama sama beda huruf/spasi, host beda -> ditolak jelas.
        let mut dup_name = input.clone();
        dup_name.name = "  pppoe   utama ".into();
        dup_name.host = "192.168.4.2".into();
        let err = db.create_mikrotik(&dup_name).unwrap_err().to_string();
        assert!(err.contains("duplikat") && err.contains("nama"), "{err}");
        // Host+port sama beda nama/huruf host -> ditolak jelas.
        let mut dup_host = input.clone();
        dup_host.name = "Voucher".into();
        dup_host.host = "192.168.4.1.".into();
        let err = db.create_mikrotik(&dup_host).unwrap_err().to_string();
        assert!(err.contains("duplikat") && err.contains("192.168.4.1:8728"), "{err}");
        // Host sama port beda boleh; edit diri sendiri boleh.
        let mut other_port = input.clone();
        other_port.name = "PPPoE API2".into();
        other_port.port = 8729;
        db.create_mikrotik(&other_port).unwrap();
        db.update_mikrotik(created.id, &input).unwrap().unwrap();
        // Edit router lain menjadi duplikat juga ditolak.
        let others = db.list_mikrotiks().unwrap();
        let second = others.iter().find(|r| r.id != created.id).unwrap();
        assert!(db.update_mikrotik(second.id, &input).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_ping_epoch_dan_data_since_jujur() {
        let (db, path) = temp_db("ping-since");
        let input = MikrotikInput {
            name: "Ping".into(), host: "10.0.0.9".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        // Belum pernah ping: null, bukan 0/epoch. Belum ada total: since null.
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["last_ping_at"].is_null(), "{}", s["routers"][0]);
        assert!(s["routers"][0]["data_since"].is_null());
        assert!(s["routers"][0]["usage"]["today"]["since"].is_null());
        let snap = |rx: i64, ping: bool| PollSnapshot {
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(0), ..Default::default() }],
            ping_ms: if ping { Some(3.5) } else { None },
            ping_loss: if ping { Some(0.0) } else { None },
            ping_done: ping,
            ..Default::default()
        };
        // Poll baseline: belum ada interval terhitung, data_since tetap kosong.
        db.record_mikrotik_poll(r.id, &snap(1_000_000, false)).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["data_since"].is_null(), "baseline bukan awal total: {}", s["routers"][0]["data_since"]);
        assert!(s["routers"][0]["last_ping_at"].is_null());
        // Interval terhitung + ping: data_since = hari ini WIB, ping detik unix.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10, updated_ms=updated_ms-10000", []).unwrap();
        }
        db.record_mikrotik_poll(r.id, &snap(2_000_000, true)).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let today = wib_day(now_ts());
        assert_eq!(s["routers"][0]["data_since"], json!(today));
        assert_eq!(s["routers"][0]["usage"]["today"]["since"], json!(today));
        assert_eq!(s["routers"][0]["usage"]["week"]["since"], json!(today),
            "minggu ini sejak hari pertama tercatat, bukan Senin sebelum data ada");
        let ping_at = s["routers"][0]["last_ping_at"].as_i64().unwrap();
        assert!((now_ts() - ping_at).abs() <= 5, "last_ping_at detik unix: {ping_at}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_prediksi_hari_bolong_pembagi_hari_sebenarnya() {
        let (db, path) = temp_db("pred");
        let input = MikrotikInput {
            name: "Prediksi".into(), host: "10.0.0.10".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            capacity_mbps: 1000.0, backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        // Puncak hari penuh -14: 100 Mbps, -7: 170, -1: 230.
        // Hari berjalan parsial tidak dipakai. Tren benar 10/hari.
        let now = now_ts();
        {
            let conn = db.conn();
            for (days_ago, peak_mbps) in [(14i64, 100.0f64), (7, 170.0), (1, 230.0), (0, 9999.0)] {
                let hour = now - days_ago * 86400;
                let hour = hour - (hour % 3600);
                conn.execute(
                    "INSERT INTO mikrotik_hourly(mikrotik_id,hour_ts,rx_bps_sum,tx_bps_sum,rx_bps_max,tx_bps_max,total_bps_max,samples)
                     VALUES(?1,?2,?3,0,?3,0,?3,1)",
                    params![r.id, hour, peak_mbps * 1e6]).unwrap();
            }
        }
        let s = db.mikrotik_summary(true).unwrap();
        let pred = &s["routers"][0]["peak_prediction"]["prediction"];
        assert_eq!(pred["known"], json!(true), "{pred}");
        assert_eq!(pred["days_of_data"], json!(3));
        assert_eq!(pred["growth_mbps_per_day"], json!(10.0), "{pred}");
        assert_eq!(pred["peak_mbps_now"], json!(230.0), "{pred}");
        assert_eq!(pred["eta_100pct_days"], json!(77.0), "{pred}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prediksi_artefak_puncak_tidak_mustahil() {
        // Temuan audit 0.3.20: "puncak sekarang 0, tren -679/hari"
        // karena puncak artefak lama menarik regresi. Artefak
        // >5x median dibuang, puncak = hari penuh terakhir.
        let pred = Db::prediction_from_daily(
            &[(0.0, 9000.0), (1.0, 120.0), (2.0, 130.0), (3.0, 140.0)], 1000.0);
        assert_eq!(pred["known"], json!(true), "{pred}");
        assert_eq!(pred["peak_mbps_now"], json!(140.0), "{pred}");
        assert_eq!(pred["growth_mbps_per_day"], json!(10.0), "{pred}");
        let kurang = Db::prediction_from_daily(&[(0.0, 100.0), (1.0, 110.0)], 1000.0);
        assert_eq!(kurang["known"], json!(false), "{kurang}");
    }

    #[test]
    fn mikrotik_timestamp_counter_ms_dan_snapshot_basi_ditolak() {
        let (db, path) = temp_db("counter-ms");
        let input = MikrotikInput {
            name: "Counter MS".into(), host: "10.0.0.20".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let base = now_ms() - 30_000;
        let snap = |rx: i64, counter_ms: i64, uptime: &str| PollSnapshot {
            uptime: uptime.into(), counter_read_at_ms: counter_ms,
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(0), ..Default::default() }],
            ..Default::default()
        };
        db.record_mikrotik_poll(r.id, &snap(1_000_000, base, "2d")).unwrap();
        db.record_mikrotik_poll(r.id, &snap(2_000_000, base + 10_000, "2d10s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["rx_bps"], json!(800_000.0),
            "1 MB dalam tepat 10 detik dari timestamp baca counter");
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000));
        // Snapshot terlambat dengan counter jauh lebih besar tidak
        // boleh menimpa baseline yang timestamp-nya lebih baru.
        db.record_mikrotik_poll(r.id, &snap(100_000_000, base + 5_000, "2d5s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["rx_bps"].is_null(),
            "snapshot terlambat bukan laju sekarang terukur");
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000));
        {
            let conn = db.conn();
            let (rx, updated_ms): (i64, i64) = conn.query_row(
                "SELECT rx_bytes,updated_ms FROM mikrotik_counters WHERE mikrotik_id=?1 AND interface='ether1'",
                params![r.id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
            assert_eq!((rx, updated_ms), (2_000_000, base + 10_000));
        }
        db.record_mikrotik_poll(r.id, &snap(3_000_000, base + 20_000, "2d20s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["rx_bps"], json!(800_000.0));
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(2_000_000));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_bps_melebihi_kapasitas_ditolak_baseline_bergeser() {
        let (db, path) = temp_db("capacity");
        let input = MikrotikInput {
            name: "Kapasitas".into(), host: "10.0.0.21".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()], capacity_mbps: 10.0,
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let base = now_ms() - 40_000;
        let snap = |rx: i64, txb: i64, counter_ms: i64, uptime: &str| PollSnapshot {
            uptime: uptime.into(), counter_read_at_ms: counter_ms,
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(txb), ..Default::default() }],
            ..Default::default()
        };
        db.record_mikrotik_poll(r.id, &snap(1_000_000, 0, base, "2d")).unwrap();
        // RX 20 MB/10 detik = 16 Mbps > kapasitas 10 Mbps: seluruh
        // interval ditolak, bukan dijepit ke 10 Mbps dan bukan masuk total.
        db.record_mikrotik_poll(r.id, &snap(21_000_000, 1_000_000, base + 10_000, "2d10s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["rx_bps"].is_null(),
            "interval ditolak bukan laju 0 yang terukur");
        assert!(s["routers"][0]["tx_bps"].is_null());
        assert!(s["routers"][0]["usage"]["today"]["rx_bytes"].is_null(),
            "belum ada interval terhitung = belum diketahui, bukan 0");
        assert_eq!(s["routers"][0]["usage"]["today"]["partial"], json!(true));
        assert!(s["routers"][0]["data_since"].is_null(),
            "interval ditolak bukan awal pencatatan total");
        // Baseline sudah bergeser: interval normal berikutnya terhitung.
        db.record_mikrotik_poll(r.id, &snap(22_000_000, 2_000_000, base + 20_000, "2d20s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["rx_bps"], json!(800_000.0));
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000));
        // Tepat sama dengan kapasitas boleh; yang ditolak hanya > kapasitas.
        db.record_mikrotik_poll(r.id, &snap(34_500_000, 2_000_000, base + 30_000, "2d30s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["rx_bps"], json!(10_000_000.0));
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(13_500_000));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_counter_turun_hanya_reset_bila_uptime_turun() {
        assert_eq!(parse_router_uptime_secs("1w2d3h4m5s"), Some(788_645));
        assert_eq!(parse_router_uptime_secs("12:34:56"), Some(45_296));
        assert_eq!(parse_router_uptime_secs(""), None);
        assert_eq!(parse_router_uptime_secs("kemarin"), None);
        let (db, path) = temp_db("counter-drop");
        let input = MikrotikInput {
            name: "Counter Turun".into(), host: "10.0.0.22".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let base = now_ms() - 50_000;
        let snap = |rx: i64, counter_ms: i64, uptime: &str| PollSnapshot {
            uptime: uptime.into(), counter_read_at_ms: counter_ms,
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(0), ..Default::default() }],
            ..Default::default()
        };
        db.record_mikrotik_poll(r.id, &snap(2_000_000, base, "2d")).unwrap();
        // Turun tetapi uptime lanjut: bukan reboot, interval ditolak.
        db.record_mikrotik_poll(r.id, &snap(100_000, base + 10_000, "2d10s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["rx_bps"].is_null(),
            "snapshot 40 detik lalu basi, bps sekarang belum diketahui");
        assert!(s["routers"][0]["usage"]["today"]["rx_bytes"].is_null());
        assert!(s["routers"][0]["data_since"].is_null());
        // Baseline bergeser ke 100 ribu, kenaikan berikutnya normal.
        db.record_mikrotik_poll(r.id, &snap(1_100_000, base + 20_000, "2d20s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000));
        // Uptime tidak terbaca juga bukan bukti reboot.
        db.record_mikrotik_poll(r.id, &snap(50_000, base + 30_000, "")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000));
        db.record_mikrotik_poll(r.id, &snap(1_050_000, base + 40_000, "")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(2_000_000));

        // Reboot lama tidak terpantau: uptime baru 1,5 jam memang
        // melewati uptime lama 1 jam, tetapi seharusnya sudah 2 jam
        // sesudah interval 1 jam, jadi reboot tetap terbukti.
        let mut input2 = input.clone();
        input2.name = "Reboot Lama".into();
        input2.host = "10.0.0.23".into();
        let r2 = db.create_mikrotik(&input2).unwrap();
        let base2 = now_ms() - 3_700_000;
        db.record_mikrotik_poll(r2.id, &snap(2_000_000, base2, "1h")).unwrap();
        db.record_mikrotik_poll(r2.id, &snap(100_000, base2 + 3_600_000, "1h30m")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router2 = s["routers"].as_array().unwrap().iter()
            .find(|v| v["id"] == json!(r2.id)).unwrap();
        // Delta reboot dibagi sejak router hidup lagi; bila melewati
        // tengah malam WIB, sebagian masuk hari kemarin.
        { let conn=db.conn();
          let total:i64=conn.query_row(
              "SELECT COALESCE(SUM(rx_bytes),0) FROM mikrotik_usage_day WHERE mikrotik_id=?1 AND counted<>0",
              params![r2.id],|x|x.get(0)).unwrap();
          assert_eq!(total,100_000); }
        assert!(router2["usage"]["today"]["rx_bytes"].as_i64()
            .is_some_and(|v| (0..=100_000).contains(&v)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_pppoe_segar_dan_ping_konklusif_saja() {
        let (db, path) = temp_db("ppp-ping-fresh");
        let input = MikrotikInput {
            name: "PPPoE Segar".into(), host: "10.0.0.24".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let snap = |ppp: Option<i64>, ping_done: bool, ping_attempted: bool,
                    ping_ms: Option<f64>, ping_loss: Option<f64>, target: &str| PollSnapshot {
            uptime: "2d".into(), counter_read_at_ms: now_ms(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(1_000_000), tx_bytes: Some(0), ..Default::default() }],
            ppp_active: ppp, ppp_total: Some(12), ppp_isolir: Some(1),
            ppp_checked_at_ms: if ppp.is_some() { now_ms() } else { 0 },
            ping_done, ping_attempted, ping_ms, ping_loss,
            ping_target_used: target.into(),
            ..Default::default()
        };
        db.record_mikrotik_poll(r.id,
            &snap(Some(10), true, true, Some(3.5), Some(0.0), "192.168.4.254")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["ppp_active"], json!(10));
        assert_eq!(s["routers"][0]["ppp_fresh"], json!(true));
        assert!(s["routers"][0]["ppp_checked_at"].as_i64().unwrap() > 0);
        assert_eq!(s["totals"]["ppp_active"], json!(10));
        assert_eq!(s["totals"]["ppp_total"], json!(12));
        assert_eq!(s["totals"]["ppp_offline"], json!(2));
        assert_eq!(s["totals"]["ppp_fresh"], json!(true));
        // Buat hasil ping lama jelas agar percobaan berikutnya terbukti
        // hanya memperbarui attempt, bukan hasil/waktu hasil.
        let old_ping = now_ts() - 100;
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotiks SET last_ping_at=?1,last_ping_attempt_at=?1 WHERE id=?2",
                params![old_ping, r.id]).unwrap();
        }
        // /ppp/active gagal + ping belum konklusif (loss karangan 100
        // pada snapshot harus diabaikan DB).
        db.record_mikrotik_poll(r.id,
            &snap(None, false, true, None, Some(100.0), "target-lain")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["ppp_active"].is_null());
        assert_eq!(s["routers"][0]["ppp_fresh"], json!(false));
        assert!(s["totals"]["ppp_active"].is_null());
        // Secret tetap terbaca pada snapshot ini, jadi total akun
        // diketahui terpisah dari sesi aktif yang gagal dibaca.
        assert_eq!(s["totals"]["ppp_total"], json!(12));
        assert!(s["totals"]["ppp_offline"].is_null());
        assert_eq!(s["totals"]["ppp_partial"], json!(true));
        assert_eq!(s["routers"][0]["ping_ms"], json!(3.5));
        assert_eq!(s["routers"][0]["ping_loss"], json!(0.0));
        assert_eq!(s["routers"][0]["ping_target_used"], json!("192.168.4.254"));
        assert_eq!(s["routers"][0]["last_ping_at"], json!(old_ping));
        assert!(s["routers"][0]["last_ping_attempt_at"].as_i64().unwrap() > old_ping);
        // ping_done tanpa loss lengkap juga belum konklusif.
        db.record_mikrotik_poll(r.id,
            &snap(Some(9), true, true, None, None, "target-lain")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["ppp_active"], json!(9));
        assert_eq!(s["routers"][0]["ping_ms"], json!(3.5));
        assert_eq!(s["routers"][0]["last_ping_at"], json!(old_ping));
        // Gagal sesaat: angka PPPoE terakhir ditahan berlabel basi
        // dan tetap masuk total; offline terkonfirmasi barulah
        // angka itu tidak lagi disebut sekarang.
        db.record_mikrotik_failure(r.id, "timeout").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["ppp_active"], json!(9));
        assert_eq!(s["totals"]["ppp_active"], json!(9));
        assert_eq!(s["routers"][0]["data_stale"], json!(true));
        force_offline(&db, r.id, "timeout");
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["ppp_active"].is_null());
        assert!(s["totals"]["ppp_active"].is_null());
        assert_eq!(s["totals"]["ppp_fresh"], json!(false));
        // Online lagi tetapi checked_at sudah lewat 30 detik = basi.
        db.record_mikrotik_poll(r.id,
            &snap(Some(8), false, false, None, None, "")).unwrap();
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotiks SET ppp_checked_at=?1 WHERE id=?2",
                params![now_ts() - PPP_FRESH_MAX_AGE_SECS - 1, r.id]).unwrap();
        }
        // Router kedua segar tidak boleh membuat total sebagian
        // tampil seolah total semua router.
        let mut input2 = input.clone();
        input2.name = "PPPoE Kedua".into();
        input2.host = "10.0.0.25".into();
        let r2 = db.create_mikrotik(&input2).unwrap();
        db.record_mikrotik_poll(r2.id,
            &snap(Some(5), false, false, None, None, "")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["totals"]["ppp_active"].is_null(),
            "satu router basi membuat total PPPoE belum diketahui: {}", s["totals"]);
        // Sesudah router pertama segar lagi, total lengkap kembali.
        db.record_mikrotik_poll(r.id,
            &snap(Some(8), false, false, None, None, "")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["ppp_active"], json!(13));
        assert_eq!(s["totals"]["ppp_total"], json!(24));
        assert_eq!(s["totals"]["ppp_fresh"], json!(true));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_db_lama_kolom_baru_dan_counter_detik_migrasi() {
        let (db, path) = temp_db("legacy-columns");
        let input = MikrotikInput {
            name: "DB Lama".into(), host: "10.0.0.26".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let snap = |rx: i64, uptime: &str| PollSnapshot {
            uptime: uptime.into(), counter_read_at_ms: now_ms(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: Some(rx), tx_bytes: Some(0), ..Default::default() }],
            ppp_active: Some(3), ppp_total: Some(4), ppp_checked_at_ms: now_ms(),
            ..Default::default()
        };
        db.record_mikrotik_poll(r.id, &snap(1_000_000, "2d")).unwrap();
        // Simulasikan DB sebelum kolom baru ada; counter lama hanya
        // punya updated_ts detik yang digeser 10 detik ke belakang.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10", []).unwrap();
            conn.execute_batch(
                "ALTER TABLE mikrotiks DROP COLUMN last_ping_attempt_at;
                 ALTER TABLE mikrotiks DROP COLUMN ppp_checked_at;
                 ALTER TABLE mikrotiks DROP COLUMN hotspot_checked_at;
                 ALTER TABLE mikrotiks DROP COLUMN ppp_secret_checked_at;
                 ALTER TABLE mikrotiks DROP COLUMN hotspot_user_checked_at;
                 ALTER TABLE mikrotiks DROP COLUMN traffic_checked_at;
                 ALTER TABLE mikrotiks DROP COLUMN ppp_isolir_active_users_json;
                 ALTER TABLE mikrotiks DROP COLUMN ppp_isolir_offline_users_json;
                 ALTER TABLE mikrotiks DROP COLUMN hotspot_isolir_active_users_json;
                 ALTER TABLE mikrotiks DROP COLUMN hotspot_isolir_offline_users_json;
                 ALTER TABLE mikrotik_usage_day DROP COLUMN partial;
                 ALTER TABLE mikrotik_usage_day DROP COLUMN counted;
                 ALTER TABLE mikrotik_user_usage DROP COLUMN last_seen_at;
                 ALTER TABLE mikrotik_user_usage DROP COLUMN last_uptime_secs;
                 ALTER TABLE mikrotik_counters DROP COLUMN updated_ms;").unwrap();
        }
        let listed = db.list_mikrotiks().unwrap();
        assert_eq!(listed[0].ppp_checked_at, 0, "DB lama belum membuktikan kesegaran PPPoE");
        db.record_mikrotik_poll(r.id, &snap(2_000_000, "2d10s")).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_000_000),
            "baseline detik lama tetap terbaca sebagai cadangan ms");
        assert_eq!(s["routers"][0]["ppp_active"], json!(3));
        assert_eq!(s["routers"][0]["ppp_fresh"], json!(true));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_outlier_gap_dan_top_duplikat_ditolak() {
        let (db, path) = temp_db("outlier-gap");
        let input = MikrotikInput { name:"Outlier".into(), host:"10.0.0.30".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(), ..Default::default() };
        let r=db.create_mikrotik(&input).unwrap(); let base=now_ms()-600_000;
        let snap=|rx:i64,ms:i64,users:Vec<UserSnapshot>| PollSnapshot{uptime:format!("2d{}s",(ms-base)/1000),counter_read_at_ms:ms,
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),running:true,rx_bytes: Some(rx),tx_bytes: Some(0),..Default::default()}],
            top_users:users,..Default::default()};
        db.record_mikrotik_poll(r.id,&snap(1_000_000,base,vec![])).unwrap();
        // 100 GB dalam 5 detik = 160 Gbps, outlier walau kapasitas kosong.
        db.record_mikrotik_poll(r.id,&snap(100_000_000_000,base+5_000,vec![])).unwrap();
        let s=db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["usage"]["today"]["rx_bytes"].is_null());
        // Gap 10 menit: delta total sah, tetapi tidak jadi sampel 0.
        db.record_mikrotik_poll(r.id,&snap(100_600_000_000,base+605_000,vec![
            UserSnapshot{kind:"voucher".into(),username:"budi".into(),uptime:"2d".into(),rx_bytes:Some(1_000_000),tx_bytes:Some(0),..Default::default()},
            UserSnapshot{kind:"queue".into(),username:"<hotspot-budi>".into(),rx_bytes:Some(2_000_000),tx_bytes:Some(0),..Default::default()},
        ])).unwrap();
        let _s=db.mikrotik_summary(true).unwrap();
        { let conn=db.conn();
          let total:i64=conn.query_row(
              "SELECT COALESCE(SUM(rx_bytes),0) FROM mikrotik_usage_day WHERE mikrotik_id=?1 AND counted<>0",
              params![r.id],|x|x.get(0)).unwrap();
          assert_eq!(total,600_000_000,"delta gap terbagi antarhari bila melewati tengah malam"); }
        { let conn=db.conn(); let n:i64=conn.query_row("SELECT COUNT(*) FROM mikrotik_samples WHERE mikrotik_id=?1",params![r.id],|x|x.get(0)).unwrap(); assert_eq!(n,0,"gap/outlier tidak jadi sampel"); }
        // Queue bukan pengguna hari ini dan baris 0 B tidak masuk
        // ranking: budi baru baseline, queue tidak dihitung sama sekali.
        db.record_mikrotik_poll(r.id,&snap(100_610_000_000,base+610_000,vec![
            UserSnapshot{kind:"queue".into(),username:"<hotspot-budi>".into(),rx_bytes:Some(500_000),tx_bytes:Some(0),..Default::default()},
        ])).unwrap();
        let s=db.mikrotik_summary(true).unwrap();
        let top=s["routers"][0]["top_users_today"].as_array().unwrap();
        assert!(top.is_empty(), "queue/0 B tidak tampil di top hari ini: {top:?}");
        let _=std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_interface_hilang_sesaat_bukan_reboot_dan_top_basi_offline() {
        let (db, path) = temp_db("iface-hilang");
        let input = MikrotikInput { name:"Hilang".into(), host:"10.0.0.31".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(), ..Default::default() };
        let r=db.create_mikrotik(&input).unwrap(); let base=now_ms();
        let snap=|ifaces:Vec<InterfaceSnapshot>,ms:i64,up:&str| PollSnapshot{uptime:up.into(),counter_read_at_ms:ms,
            interfaces:ifaces, ppp_active:Some(1), ppp_checked_at_ms:ms,
            top_users:vec![UserSnapshot{kind:"pppoe".into(),username:"budi".into(),
                uptime:"2d".into(),rx_bytes:Some(1000),tx_bytes:Some(0),..Default::default()}],..Default::default()};
        let ether=|rx:i64| InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),running:true,rx_bytes: Some(rx),tx_bytes: Some(0),..Default::default()};
        db.record_mikrotik_poll(r.id,&snap(vec![ether(10_000_000)],base,"2d")).unwrap();
        // Interface hilang 590 detik, poll router tetap sukses.
        db.record_mikrotik_poll(r.id,&snap(vec![],base+590_000,"2d590s")).unwrap();
        { let conn=db.conn();
          let poll_at=OffsetDateTime::from_unix_timestamp(base/1000+590).unwrap().format(&Rfc3339).unwrap();
          conn.execute("UPDATE mikrotiks SET last_poll_at=?1 WHERE id=?2",params![poll_at,r.id]).unwrap(); }
        // Kembali dengan counter lebih kecil (interface dibuat ulang),
        // uptime router normal lanjut: BUKAN reboot, delta ditolak.
        db.record_mikrotik_poll(r.id,&snap(vec![ether(1_000_000)],base+600_000,"2d600s")).unwrap();
        let s=db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["usage"]["today"]["rx_bytes"].is_null(),
            "counter interface hilang sesaat tidak dihitung sebagai reboot");
        assert_eq!(s["routers"][0]["top_users_fresh"],json!(true));
        assert_eq!(s["routers"][0]["top_users"].as_array().unwrap().len(),1);
        // Gagal sesaat menahan top sesi terakhir; offline
        // terkonfirmasi barulah top sesi tidak tampil lagi.
        db.record_mikrotik_failure(r.id,"timeout").unwrap();
        let s=db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["top_users_usable"],json!(true));
        assert_eq!(s["routers"][0]["top_users"].as_array().unwrap().len(),1);
        force_offline(&db, r.id, "timeout");
        let s=db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["top_users_fresh"],json!(false));
        assert!(s["routers"][0]["top_users"].as_array().unwrap().is_empty(),
            "top sesi basi tidak tampil saat offline");
        let _=std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_top_queue_nol_dedup_isolir_basi_dan_total_outlier() {
        // Regresi audit live 0.3.14: total hari ini 69,71 TB vs
        // counter ether1 5,67 TB, top aktif sesi 0 B + queue
        // bypass-icmp, top harian queue agregat 363 GB, isolir basi.
        let (db, path) = temp_db("audit0312");
        let input = MikrotikInput { name:"PPPoE Audit".into(), host:"10.0.0.40".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(), ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let user = |kind:&str, name:&str, rx:i64| UserSnapshot {
            kind:kind.into(), username:name.into(), uptime:"2d".into(),
            rx_bytes:Some(rx), tx_bytes:Some(0), ..Default::default() };
        let snap = |rx:i64, txb:i64, uptime:&str, users:Vec<UserSnapshot>| PollSnapshot {
            uptime:uptime.into(), counter_read_at_ms:now_ms(),
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:true,rx_bytes: Some(rx),tx_bytes: Some(txb),..Default::default()}],
            ppp_active:Some(10), ppp_total:Some(12), ppp_checked_at_ms:now_ms(),
            hotspot_active:Some(5), hotspot_total:Some(20), hotspot_checked_at_ms:now_ms(),
            ppp_isolir:Some(3), ppp_isolir_users:vec!["Budi@gobes".into(),"budi".into(),"Eka".into()],
            ppp_isolir_active:Some(2),
            hotspot_isolir:Some(2), hotspot_isolir_users:vec!["v1".into(),"V1@gobes".into()],
            hotspot_isolir_active:Some(1),
            top_users:users, ..Default::default() };
        db.record_mikrotik_poll(r.id, &snap(5_670_000_000_000, 1_000_000_000_000, "30d", vec![
            user("pppoe","budi",1_000_000), user("pppoe","budi@gobes",900_000),
            user("queue","bypass-icmp",363_000_000_000), user("queue","budi",500_000_000),
            user("pppoe","cici",0), user("voucher","dodi",2_000_000),
        ])).unwrap();
        { let conn=db.conn();
          conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10,updated_ms=updated_ms-10000",[]).unwrap(); }
        db.record_mikrotik_poll(r.id, &snap(5_670_010_000_000, 1_000_005_000_000, "30d10s", vec![
            user("pppoe","budi",3_000_000),
            user("queue","bypass-icmp",400_000_000_000),
            user("pppoe","cici",0), user("voucher","dodi",5_000_000),
        ])).unwrap();
        // Baris lama beracun yang sudah terlanjur tersimpan.
        { let conn=db.conn(); let today=wib_day(now_ts());
          conn.execute("UPDATE mikrotik_usage_day SET rx_bytes=69710000000000,tx_bytes=7280000000000 WHERE mikrotik_id=?1 AND day=?2",
              params![r.id,today]).unwrap();
          conn.execute("INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx) VALUES(?1,?2,'queue','bypass-icmp',363000000000,0,363000000000,0)",
              params![r.id,today]).unwrap();
          conn.execute("INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx) VALUES(?1,?2,'pppoe','budi@gobes',1000000,0,1000000,0)",
              params![r.id,today]).unwrap();
          conn.execute("INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx) VALUES(?1,?2,'pppoe','nol',0,0,0,0)",
              params![r.id,today]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        // Total mustahil dijepit ke counter ether1 sejak boot.
        assert_eq!(router["usage"]["today"]["rx_bytes"], json!(5_670_010_000_000i64), "{}", router["usage"]);
        assert_eq!(router["usage"]["today"]["tx_bytes"], json!(1_000_005_000_000i64));
        assert_eq!(router["usage"]["today"]["outlier_corrected"], json!(true));
        assert_eq!(router["usage"]["week"]["rx_bytes"], json!(5_670_010_000_000i64),
            "koreksi hari ini ikut ke minggu ini");
        assert_eq!(router["usage"]["month"]["rx_bytes"], json!(5_670_010_000_000i64),
            "koreksi hari ini ikut ke bulan ini");
        // Top hari ini: hanya dodi (3 MB) dan budi (2 MB, sekali).
        let top = router["top_users_today"].as_array().unwrap();
        assert_eq!(top.len(), 2, "{top:?}");
        assert_eq!(top[0]["username"], json!("dodi"));
        assert_eq!(top[0]["total_bytes"], json!(3_000_000));
        assert_eq!(top[1]["username"], json!("budi"));
        assert_eq!(top[1]["total_bytes"], json!(2_000_000));
        // Top sesi sekarang: tanpa queue bypass-icmp dan sesi 0 B.
        let session = router["top_users"].as_array().unwrap();
        assert_eq!(session.len(), 2, "{session:?}");
        assert!(session.iter().all(|u| u["username"] != "bypass-icmp" && u["username"] != "cici"));
        // Isolir segar didedup: 3 nama varian -> 2 pengguna.
        assert_eq!(router["ppp_isolir"], json!(2));
        assert_eq!(router["ppp_isolir_users"].as_array().unwrap().len(), 2);
        assert_eq!(router["ppp_isolir_active"], json!(2));
        assert_eq!(router["ppp_isolir_offline"], json!(0));
        assert_eq!(router["ppp_isolir_fresh"], json!(true));
        assert_eq!(router["hotspot_isolir"], json!(1));
        assert_eq!(s["totals"]["ppp_isolir"], json!(2));
        assert_eq!(s["totals"]["ppp_isolir_active"], json!(2));
        assert_eq!(s["totals"]["hotspot_isolir"], json!(1));
        // Gagal sesaat: isolir/hotspot terakhir ditahan berlabel
        // basi dan tetap masuk total. Offline terkonfirmasi
        // barulah angka lama tidak tampil pasti lagi; top hari ini
        // tetap data historis.
        db.record_mikrotik_failure(r.id, "timeout").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["ppp_isolir"], json!(2));
        assert_eq!(s["totals"]["ppp_isolir"], json!(2));
        assert_eq!(s["routers"][0]["data_stale"], json!(true));
        force_offline(&db, r.id, "timeout");
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert!(router["ppp_isolir"].is_null(), "{}", router);
        assert!(router["ppp_isolir_users"].as_array().unwrap().is_empty());
        assert!(router["ppp_isolir_active"].is_null());
        assert!(router["hotspot_isolir"].is_null());
        assert!(router["hotspot_active"].is_null());
        assert_eq!(router["ppp_isolir_fresh"], json!(false));
        assert!(s["totals"]["ppp_isolir"].is_null());
        assert!(s["totals"]["hotspot_isolir"].is_null());
        assert_eq!(router["top_users_today"].as_array().unwrap().len(), 2);
        assert_eq!(router["usage"]["today"]["rx_bytes"], json!(5_670_010_000_000i64),
            "koreksi total tidak lepas sesudah offline");
        // Online lagi tetapi cap isolir sudah basi: tetap belum diketahui.
        { let conn=db.conn();
          conn.execute("UPDATE mikrotiks SET last_status='online',fail_since_at=0,fail_count=0,ppp_isolir_checked_at=?1,hotspot_isolir_checked_at=?1 WHERE id=?2",
              params![now_ts()-3600, r.id]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["ppp_isolir"].is_null());
        assert!(s["routers"][0]["hotspot_isolir"].is_null());
        assert_eq!(s["routers"][0]["ppp_isolir_fresh"], json!(false));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_agregat_interface_dan_delta_pengguna_outlier_ditolak() {
        let (db, path) = temp_db("aggregate-outlier");
        let input = MikrotikInput { name:"Agregat".into(), host:"10.0.0.41".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into(),"sfp1".into()], capacity_mbps:10.0,
            backup_time:"03:00".into(), ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let base = now_ms() - 40_000;
        let snap = |each:i64, ms:i64, uptime:&str, user_rx:i64| PollSnapshot {
            uptime:uptime.into(), counter_read_at_ms:ms,
            interfaces:vec!["ether1","sfp1"].into_iter().map(|name| InterfaceSnapshot{
                name:name.into(),kind:"ether".into(),running:true,
                rx_bytes: Some(each),tx_bytes: Some(0),..Default::default()}).collect(),
            top_users:vec![UserSnapshot{kind:"pppoe".into(),username:"budi".into(),
                uptime:"2d".into(),rx_bytes:Some(user_rx),tx_bytes:Some(0),..Default::default()}],
            ..Default::default() };
        db.record_mikrotik_poll(r.id, &snap(1_000_000, base, "2d", 0)).unwrap();
        // Tiap interface tepat 10 Mbps, jumlahnya 20 Mbps > kapasitas
        // uplink 10 Mbps (terhitung ganda): total+sampel ditolak.
        // Delta pengguna 100 MB sesaat juga outlier ditolak.
        db.record_mikrotik_poll(r.id, &snap(13_500_000, base+10_000, "2d10s", 100_000_000)).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["usage"]["today"]["rx_bytes"].is_null());
        assert!(s["routers"][0]["rx_bps"].is_null());
        assert!(s["routers"][0]["top_users_today"].as_array().unwrap().is_empty(),
            "delta pengguna outlier tidak masuk top hari ini");
        // Baseline bergeser: interval normal berikutnya terhitung.
        db.record_mikrotik_poll(r.id, &snap(14_500_000, base+20_000, "2d20s", 101_000_000)).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(2_000_000));
        let top = s["routers"][0]["top_users_today"].as_array().unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0]["total_bytes"], json!(1_000_000));
        { let conn=db.conn();
          let n:i64=conn.query_row("SELECT COUNT(*) FROM mikrotik_samples WHERE mikrotik_id=?1",
              params![r.id],|x|x.get(0)).unwrap();
          assert_eq!(n,1,"hanya interval normal yang jadi sampel"); }
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn mikrotik_periode_sebagian_basi_dan_total_gabungan_jujur() {
        let (db, path) = temp_db("period-partial-stale");
        let input = MikrotikInput { name:"Periode".into(), host:"10.0.0.50".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(),
            ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let base = now_ms() - 10_000;
        let snap = |rx:i64, ms:i64| PollSnapshot {
            uptime:"2d".into(), counter_read_at_ms:ms,
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:true,rx_bytes: Some(rx),tx_bytes: Some(rx/2),..Default::default()}],
            ppp_active:Some(2), ppp_total:Some(3), ppp_checked_at_ms:now_ms(),
            hotspot_active:Some(1), hotspot_total:Some(4),
            hotspot_checked_at_ms:now_ms(), ..Default::default() };
        db.record_mikrotik_poll(r.id, &snap(1_000_000, base)).unwrap();
        db.record_mikrotik_poll(r.id, &snap(2_000_000, base + 10_000)).unwrap();
        // Catatan periode terkendali: hari ini lengkap, kemarin ada,
        // besok masa depan tidak boleh ikut total mana pun.
        let today = wib_day(now_ts());
        let yesterday = wib_day(now_ts() - 86400);
        let tomorrow = wib_day(now_ts() + 86400);
        { let conn=db.conn();
          conn.execute("DELETE FROM mikrotik_usage_day WHERE mikrotik_id=?1",
              params![r.id]).unwrap();
          for (day, rx) in [(&today, 100i64), (&yesterday, 1000), (&tomorrow, 999_999)] {
              conn.execute(
                  "INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes,partial,counted)
                   VALUES(?1,?2,?3,?4,0,1)",
                  params![r.id, day, rx, rx/2]).unwrap();
          } }
        let s = db.mikrotik_summary(true).unwrap();
        let usage = &s["routers"][0]["usage"];
        assert_eq!(usage["today"]["rx_bytes"], json!(100));
        assert_eq!(usage["today"]["total_bytes"], json!(150));
        assert_eq!(usage["today"]["partial"], json!(false), "{usage}");
        assert_eq!(usage["today"]["complete"], json!(true));
        let yesterday_in_week = wib_week_start_day(now_ts()) <= yesterday;
        assert_eq!(usage["week"]["rx_bytes"],
            json!(if yesterday_in_week { 1100 } else { 100 }));
        let yesterday_in_month = format!("{}-01", &today[..7]) <= yesterday;
        assert_eq!(usage["month"]["rx_bytes"],
            json!(if yesterday_in_month { 1100 } else { 100 }));
        assert_eq!(s["totals"]["usage"]["today"]["rx_bytes"], json!(100));
        assert_eq!(s["totals"]["usage"]["today"]["partial"], json!(false));
        assert!(s["totals"]["rx_bps"].as_f64().is_some());
        assert_eq!(s["totals"]["traffic_partial"], json!(false));

        // Router aktif kedua belum punya catatan/laaju terukur:
        // total gabungan null + partial, bukan jumlah router pertama.
        let mut input2 = input.clone();
        input2.name = "Periode Kedua".into();
        input2.host = "10.0.0.51".into();
        let r2 = db.create_mikrotik(&input2).unwrap();
        db.record_mikrotik_poll(r2.id, &snap(1_000_000, now_ms())).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["totals"]["usage"]["today"]["rx_bytes"].is_null(), "{}", s["totals"]);
        assert_eq!(s["totals"]["usage"]["today"]["partial"], json!(true));
        assert_eq!(s["totals"]["usage"]["today"]["routers_reporting"], json!(1));
        assert_eq!(s["totals"]["usage"]["today"]["routers_enabled"], json!(2));
        assert!(s["totals"]["rx_bps"].is_null(),
            "baseline router kedua bukan laju 0 terukur");
        assert_eq!(s["totals"]["traffic_partial"], json!(true));
        assert_eq!(s["totals"]["traffic_routers_reporting"], json!(1));

        // Router pertama basi: total tercatatnya tetap ada, tetapi
        // dilabeli partial/stale dan tidak ikut total sekarang.
        { let conn=db.conn();
          let old = OffsetDateTime::from_unix_timestamp(now_ts()-3600).unwrap()
              .format(&Rfc3339).unwrap();
          conn.execute("UPDATE mikrotiks SET last_seen_at=?1 WHERE id=?2",
              params![old, r.id]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        let first = s["routers"].as_array().unwrap().iter()
            .find(|v| v["id"] == json!(r.id)).unwrap();
        assert_eq!(first["usage"]["today"]["rx_bytes"], json!(100));
        assert_eq!(first["usage"]["today"]["partial"], json!(true));
        assert_eq!(first["usage"]["today"]["stale"], json!(true));
        assert!(first["rx_bps"].is_null());
        assert!(first["cpu_load"].is_null() || first["telemetry_stale"] == json!(true));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_top_alias_sesi_mulai_hari_ini_dan_status_isolir_nama() {
        let (db, path) = temp_db("top-alias-isolir-status");
        let input = MikrotikInput { name:"Top Alias".into(), host:"10.0.0.52".into(), port:8728,
            username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(),
            ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let user = |kind:&str, name:&str, rx:i64, uptime:&str| UserSnapshot {
            kind:kind.into(), username:name.into(), uptime:uptime.into(),
            rx_bytes:Some(rx), tx_bytes:Some(rx/10), ..Default::default() };
        let base = now_ms() - 10_000;
        let snap = |ms:i64, users:Vec<UserSnapshot>| PollSnapshot {
            uptime:"2d".into(), counter_read_at_ms:ms,
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:true,rx_bytes: Some(1_000_000 + (ms-base)/10),tx_bytes: Some(500_000),
                ..Default::default()}],
            ppp_active:Some(3), ppp_total:Some(5), ppp_checked_at_ms:now_ms(),
            hotspot_active:Some(1), hotspot_total:Some(4),
            hotspot_checked_at_ms:now_ms(),
            ppp_isolir:Some(2),
            ppp_isolir_users:vec!["budi".into(), "eka".into()],
            ppp_isolir_active:Some(1),
            ppp_isolir_active_users:vec!["budi".into()],
            ppp_isolir_offline_users:vec!["eka".into()],
            hotspot_isolir:Some(1),
            hotspot_isolir_users:vec!["dodi".into()],
            hotspot_isolir_active:Some(1),
            hotspot_isolir_active_users:vec!["dodi".into()],
            top_users:users, ..Default::default() };
        db.record_mikrotik_poll(r.id, &snap(base, vec![
            user("", "budi", 100, "1s"),
            user("pppoe", "budi@gobes", 100, "1s"),
            user("hotspot", "dodi", 200, "1s"),
            user("voucher", "dodi", 200, "1s"),
            user("pppoe", "eka", 50, "2d"),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        let session = router["top_users"].as_array().unwrap();
        assert_eq!(session.len(), 3, "{session:?}");
        assert_eq!(session.iter().find(|u| u["username"]=="budi").unwrap()["rx_bytes"],
            json!(100), "alias kosong/pppoe bukan dua sesi");
        assert_eq!(session.iter().find(|u| u["username"]=="dodi").unwrap()["rx_bytes"],
            json!(200), "alias hotspot/voucher bukan dua sesi");
        let today_top = router["top_users_today"].as_array().unwrap();
        assert_eq!(today_top.iter().find(|u| u["username"]=="budi").unwrap()["rx_bytes"],
            json!(100), "sesi mulai hari ini counternya pemakaian hari ini");
        assert_eq!(today_top.iter().find(|u| u["username"]=="dodi").unwrap()["rx_bytes"],
            json!(200));
        assert!(!today_top.iter().any(|u| u["username"]=="eka"),
            "sesi lama pertama terlihat hanya baseline");
        assert_eq!(router["ppp_isolir_active_users"], json!(["budi"]));
        assert_eq!(router["ppp_isolir_offline_users"], json!(["eka"]));
        assert_eq!(router["hotspot_isolir_active_users"], json!(["dodi"]));
        assert_eq!(router["hotspot_isolir_offline_users"], json!([]));

        // Poll berikutnya sesi yang sama hanya delta, bukan counter
        // penuh lagi; sesi lama mulai terhitung dari baseline.
        db.record_mikrotik_poll(r.id, &snap(base + 10_000, vec![
            user("pppoe", "budi", 150, "11s"),
            user("voucher", "dodi", 260, "11s"),
            user("pppoe", "eka", 80, "2d10s"),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let today_top = s["routers"][0]["top_users_today"].as_array().unwrap();
        assert_eq!(today_top.iter().find(|u| u["username"]=="budi").unwrap()["rx_bytes"],
            json!(150));
        assert_eq!(today_top.iter().find(|u| u["username"]=="dodi").unwrap()["rx_bytes"],
            json!(260));
        assert_eq!(today_top.iter().find(|u| u["username"]=="eka").unwrap()["rx_bytes"],
            json!(30));

        // Cap isolir basi: nama/status lama tidak tampil pasti.
        { let conn=db.conn();
          conn.execute("UPDATE mikrotiks SET ppp_isolir_checked_at=?1 WHERE id=?2",
              params![now_ts()-3600, r.id]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["ppp_isolir"].is_null());
        assert!(s["routers"][0]["ppp_isolir_active_users"].is_null());
        assert!(s["routers"][0]["ppp_isolir_offline_users"].is_null());
        assert!(s["totals"]["ppp_isolir"].is_null());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn poll_gagal_sesaat_ditahan_basi_offline_hanya_dua_menit_dan_pulih_bersih() {
        // Regresi: satu kegagalan poll sesaat (os error 11) pernah
        // langsung melabeli MikroTik offline, menolkan trafik, dan
        // mengeluarkan PPPoE/voucher/isolir dari total Pusat/TV.
        let (db, path) = temp_db("gagal-sesaat");
        let input = MikrotikInput { name:"PPPoE Utama".into(), host:"10.0.0.60".into(),
            port:8728, username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(),
            ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let snap = |rx:i64, txb:i64, ms:i64| PollSnapshot {
            identity:"Gobes".into(), uptime:"2d".into(), counter_read_at_ms:ms,
            cpu_load:Some(20.0), ram_used:Some(50), ram_total:Some(100),
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:true,rx_bytes: Some(rx),tx_bytes: Some(txb),..Default::default()}],
            ppp_active:Some(229), ppp_total:Some(234), ppp_checked_at_ms:ms,
            ppp_secret_checked_at_ms:ms,
            hotspot_active:Some(153), hotspot_total:Some(400),
            hotspot_checked_at_ms:ms, hotspot_user_checked_at_ms:ms,
            ppp_isolir:Some(5), ppp_isolir_active:Some(4),
            hotspot_isolir:Some(2), hotspot_isolir_active:Some(1),
            top_users:vec![UserSnapshot{kind:"pppoe".into(),username:"budi".into(),
                uptime:"2d".into(),rx_bytes:Some(1_000_000),tx_bytes:Some(500_000),
                ..Default::default()}],
            ..Default::default() };
        let base_ms = now_ms() - 10_000;
        db.record_mikrotik_poll(r.id, &snap(1_000_000, 500_000, base_ms)).unwrap();
        db.record_mikrotik_poll(r.id, &snap(11_000_000, 5_500_000, base_ms + 10_000)).unwrap();
        let before = db.mikrotik_summary(true).unwrap();
        let rx_before = before["totals"]["rx_bps"].as_f64().unwrap();
        assert!(rx_before > 7_000_000.0, "{before}");

        // Satu kegagalan sesaat: bukan offline, trafik tidak 0,
        // semua total tetap masuk, label basi + umur, tanpa alert.
        db.record_mikrotik_failure(r.id,
            "Koneksi API MikroTik terputus saat membaca (Resource temporarily unavailable (os error 11))").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert_eq!(router["last_status"], json!("online"), "{router}");
        assert_eq!(router["poll_state"], json!("gagal_sesaat"));
        assert_eq!(router["data_stale"], json!(true));
        assert!(router["data_age_secs"].as_i64().unwrap() <= 5);
        assert_eq!(router["offline_confirmed"], json!(false));
        assert_eq!(router["ppp_active"], json!(229));
        assert_eq!(router["hotspot_active"], json!(153));
        assert_eq!(router["ppp_isolir"], json!(5));
        assert!(router["rx_bps"].as_f64().unwrap() > 7_000_000.0,
            "trafik terakhir tidak boleh jadi 0: {router}");
        assert_eq!(s["totals"]["online"], json!(1));
        assert_eq!(s["totals"]["offline"], json!(0));
        assert_eq!(s["totals"]["stale_routers"], json!(1));
        assert_eq!(s["totals"]["data_stale"], json!(true));
        assert_eq!(s["totals"]["ppp_active"], json!(229));
        assert_eq!(s["totals"]["hotspot_active"], json!(153));
        assert_eq!(s["totals"]["ppp_isolir"], json!(5));
        assert!(s["totals"]["rx_bps"].as_f64().unwrap() > 7_000_000.0);
        assert_eq!(s["totals"]["traffic_stale"], json!(false),
            "umur masih <30 detik jadi trafik masih segar: {}", s["totals"]);
        assert!(s["alerts"].as_array().unwrap().is_empty(),
            "gagal sesaat tidak memunculkan peringatan: {}", s["alerts"]);
        assert!(router["events"].as_array().unwrap().is_empty());
        // Pusat/TV membaca insights yang sama persis.
        let (insight, priorities) = db.mikrotik_insights();
        assert_eq!(insight["routers"][0]["data_stale"], json!(true));
        assert_eq!(insight["routers"][0]["last_status"], json!("online"));
        assert_eq!(insight["totals"]["ppp_active"], json!(229));
        assert!(priorities.is_empty(), "{priorities:?}");

        // Batas waktu persis: 119 detik beruntun masih ditahan
        // (data berumur 124 detik tetap usable berlabel basi),
        // 120 detik barulah offline + satu kejadian dari awal rentetan.
        let t0 = now_ts() - 130;
        { let conn = db.conn();
          let seen = OffsetDateTime::from_unix_timestamp(t0 - 5).unwrap()
              .format(&Rfc3339).unwrap();
          conn.execute(
              "UPDATE mikrotiks SET last_seen_at=?1,ppp_checked_at=?2,
               ppp_secret_checked_at=?2,hotspot_checked_at=?2,
               hotspot_user_checked_at=?2,traffic_checked_at=?2,
               ppp_isolir_checked_at=?2,hotspot_isolir_checked_at=?2,
               fail_since_at=0,fail_count=0,last_status='online' WHERE id=?3",
              params![seen, t0 - 5, r.id]).unwrap(); }
        db.record_mikrotik_failure_at(r.id, "os error 11", t0).unwrap();
        db.record_mikrotik_failure_at(r.id, "os error 11", t0 + 119).unwrap();
        let held = db.get_mikrotik(r.id).unwrap().unwrap();
        assert_eq!(held.last_status, "online");
        assert_eq!(held.fail_count, 2);
        let api = held.to_api_json_at(t0 + 119);
        assert_eq!(api["data_stale"], json!(true));
        assert_eq!(api["data_age_secs"], json!(124));
        assert_eq!(api["ppp_active"], json!(229),
            "sumber segar saat kegagalan mulai tetap ditahan: {api}");
        assert_eq!(api["ppp_fresh"], json!(false));
        assert_eq!(api["ppp_usable"], json!(true));
        assert!(api["rx_bps"].as_f64().unwrap() > 7_000_000.0);
        assert_eq!(api["traffic_stale"], json!(true));
        db.record_mikrotik_failure_at(r.id, "os error 11", t0 + 120).unwrap();
        let offline = db.get_mikrotik(r.id).unwrap().unwrap();
        assert_eq!(offline.last_status, "offline");
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(1));
        assert!(s["routers"][0]["ppp_active"].is_null());
        assert!(s["routers"][0]["rx_bps"].is_null(),
            "offline trafik belum diketahui, bukan 0");
        assert_eq!(s["routers"][0]["events"].as_array().unwrap().len(), 1);
        assert!(s["alerts"].as_array().unwrap().iter()
            .any(|a| a["kind"] == "offline"));

        // Pulih bersih: streak + error hilang, kejadian sah ditutup,
        // angka segar kembali, tidak ada peringatan sisa.
        db.record_mikrotik_poll(r.id, &snap(21_000_000, 10_500_000, now_ms())).unwrap();
        let recovered = db.get_mikrotik(r.id).unwrap().unwrap();
        assert_eq!(recovered.last_status, "online");
        assert_eq!(recovered.fail_since_at, 0);
        assert_eq!(recovered.fail_count, 0);
        assert_eq!(recovered.last_error, "");
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(0));
        assert_eq!(s["totals"]["data_stale"], json!(false));
        assert_eq!(s["totals"]["ppp_active"], json!(229));
        assert!(!s["routers"][0]["events"][0]["ended_at"].as_str().unwrap().is_empty());
        assert!(s["alerts"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn poll_gagal_belum_pernah_terbaca_dan_legacy_offline_semu() {
        let (db, path) = temp_db("gagal-legacy");
        let input = MikrotikInput { name:"Baru".into(), host:"10.0.0.61".into(),
            port:8728, username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(),
            ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        // Belum pernah terbaca + gagal sesaat = belum diketahui,
        // bukan offline dan bukan peringatan.
        db.record_mikrotik_failure(r.id, "os error 11").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["last_status"], json!("belum_dicek"));
        assert_eq!(s["totals"]["offline"], json!(0));
        assert_eq!(s["totals"]["unknown_status"], json!(1));
        assert!(s["alerts"].as_array().unwrap().is_empty());
        assert!(s["routers"][0]["rx_bps"].is_null());
        force_offline(&db, r.id, "os error 11");
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(1));
        assert!(s["alerts"].as_array().unwrap().iter()
            .any(|a| a["kind"] == "offline"));

        // DB lama: offline semu dari satu kegagalan, rx/tx sempat
        // dinolkan, kejadian terbuka. Bacaan berikutnya menahannya
        // sebagai data basi dan memulihkan trafik dari interface.
        let snap = |rx:i64, ms:i64| PollSnapshot {
            uptime:"2d".into(), counter_read_at_ms:ms,
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:true,rx_bytes: Some(rx),tx_bytes: Some(rx/2),..Default::default()}],
            ppp_active:Some(10), ppp_total:Some(12), ppp_checked_at_ms:ms,
            ppp_secret_checked_at_ms:ms, ..Default::default() };
        let base_ms = now_ms() - 10_000;
        db.record_mikrotik_poll(r.id, &snap(1_000_000, base_ms)).unwrap();
        db.record_mikrotik_poll(r.id, &snap(11_000_000, base_ms + 10_000)).unwrap();
        { let conn = db.conn();
          conn.execute("UPDATE mikrotiks SET last_status='offline',rx_bps=0,tx_bps=0,
                        fail_since_at=0,fail_count=0,last_poll_at=?2 WHERE id=?1",
              params![r.id, now_rfc3339()]).unwrap();
          conn.execute("INSERT INTO mikrotik_events(mikrotik_id,kind,detail,started_at)
                        VALUES(?1,'offline','timeout',datetime('now'))",
              params![r.id]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["last_status"], json!("online"),
            "offline semu legacy ditahan: {}", s["routers"][0]);
        assert_eq!(s["routers"][0]["data_stale"], json!(true));
        assert!(s["routers"][0]["rx_bps"].as_f64().unwrap() > 7_000_000.0,
            "trafik legacy yang dinolkan dipulihkan dari interface");
        assert_eq!(s["totals"]["offline"], json!(0));
        assert!(s["alerts"].as_array().unwrap().is_empty());
        // Kegagalan berikutnya membersihkan kejadian semu itu.
        db.record_mikrotik_failure(r.id, "os error 11").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert!(s["routers"][0]["events"].as_array().unwrap().iter()
            .all(|e| !e["ended_at"].as_str().unwrap_or("").is_empty()),
            "tidak ada kejadian offline terbuka semu: {}", s["routers"][0]["events"]);
        assert!(db.get_mikrotik(r.id).unwrap().unwrap().rx_bps > 7_000_000.0);

        // Sumber yang sudah basi SEBELUM kegagalan mulai tidak
        // dihidupkan lagi oleh masa tahan.
        { let conn = db.conn();
          conn.execute("UPDATE mikrotiks SET fail_since_at=0,fail_count=0,
                        ppp_checked_at=?1 WHERE id=?2",
              params![now_ts() - 3600, r.id]).unwrap(); }
        db.record_mikrotik_failure(r.id, "os error 11").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["data_stale"], json!(true));
        assert!(s["routers"][0]["ppp_active"].is_null(),
            "PPPoE yang sudah basi sebelum poll gagal tetap belum diketahui");
        assert!(s["totals"]["ppp_active"].is_null());
        assert!(s["routers"][0]["rx_bps"].as_f64().unwrap() > 7_000_000.0,
            "trafik yang segar saat kegagalan mulai tetap ditahan");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_counter_hilang_disabled_dan_kind_asing_tidak_jadi_nol_atau_top_palsu() {
        let (db, path) = temp_db("counter-hilang-kind-asing");
        let input = MikrotikInput { name:"Counter Hilang".into(), host:"10.0.0.60".into(),
            port:8728, username:"acs".into(), password:Some("x".into()), enabled:true,
            selected_interfaces:vec!["ether1".into()], backup_time:"03:00".into(),
            ..Default::default() };
        let r = db.create_mikrotik(&input).unwrap();
        let user = |kind:&str, name:&str, rx:Option<i64>, txb:Option<i64>| UserSnapshot {
            kind:kind.into(), username:name.into(), uptime:"1m".into(),
            rx_bytes:rx, tx_bytes:txb, ..Default::default() };
        let base = now_ms() - 50_000;
        let snap = |ms:i64, rx:Option<i64>, disabled:bool, users:Vec<UserSnapshot>| PollSnapshot {
            uptime:format!("2d{}s", (ms - base) / 1000), counter_read_at_ms:ms,
            interfaces:vec![InterfaceSnapshot{name:"ether1".into(),kind:"ether".into(),
                running:!disabled, disabled, rx_bytes:rx, tx_bytes:Some(0),
                ..Default::default()}],
            ppp_active:Some(2), ppp_total:Some(3), ppp_checked_at_ms:now_ms(),
            hotspot_active:Some(1), hotspot_total:Some(2),
            hotspot_checked_at_ms:now_ms(),
            top_users:users, ..Default::default() };
        // Poll 1 baseline. Kind bebas/queue bukan pengguna top.
        db.record_mikrotik_poll(r.id, &snap(base, Some(1_000_000), false, vec![
            user("pppoe", "budi", Some(100), Some(10)),
            user("campuran", "cici", Some(200), Some(20)),
            user("bebas", "hantu", Some(999_999), Some(0)),
            user("queue", "bypass-icmp", Some(999_999), Some(0)),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert!(router["usage"]["today"]["rx_bytes"].is_null(),
            "baseline bukan pemakaian 0 pasti: {}", router["usage"]);
        let session = router["top_users"].as_array().unwrap();
        assert_eq!(session.len(), 2, "kind asing/queue dibuang: {session:?}");
        let today = router["top_users_today"].as_array().unwrap();
        assert_eq!(today.len(), 2, "{today:?}");

        // Poll 2 counter interface hilang + rx budi hilang + cici
        // campuran->pppoe. Tidak ada nol palsu, tidak ada hitung ulang.
        db.record_mikrotik_poll(r.id, &snap(base + 10_000, None, false, vec![
            user("pppoe", "budi", None, Some(20)),
            user("pppoe", "cici", Some(150), Some(15)),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert!(router["interfaces"][0]["rx_bytes"].is_null(),
            "counter hilang tampil belum diketahui, bukan 0");
        assert!(router["usage"]["today"]["rx_bytes"].is_null(),
            "interval tak terbaca bukan total 0: {}", router["usage"]);
        assert_eq!(router["traffic_usable"], json!(false));
        assert!(router["rx_bps"].is_null(), "trafik sekarang belum diketahui");
        let today = router["top_users_today"].as_array().unwrap();
        assert_eq!(today.iter().find(|u| u["username"]=="budi").unwrap()["rx_bytes"],
            json!(100));
        assert_eq!(today.iter().find(|u| u["username"]=="cici").unwrap()["rx_bytes"],
            json!(200), "transisi kind tidak menghitung counter penuh lagi");

        // Waktu catat poll 2 di dunia nyata ~= waktu counter-nya;
        // samakan agar selang uptime tidak terlihat lebih panjang.
        { let conn = db.conn();
          let at = OffsetDateTime::from_unix_timestamp((base + 10_000) / 1000)
              .unwrap().format(&Rfc3339).unwrap();
          conn.execute("UPDATE mikrotiks SET last_poll_at=?1 WHERE id=?2",
              params![at, r.id]).unwrap(); }
        // Poll 3 counter kembali: delta interface dari baseline poll 1,
        // delta budi dari baseline sebelum rx-nya hilang.
        db.record_mikrotik_poll(r.id, &snap(base + 20_000, Some(1_100_000), false, vec![
            user("pppoe", "budi", Some(150), Some(20)),
            user("pppoe", "cici", Some(170), Some(17)),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert_eq!(router["usage"]["today"]["rx_bytes"], json!(100_000),
            "counter hilang sesaat tidak mengklaim sejak-boot");
        let today = router["top_users_today"].as_array().unwrap();
        assert_eq!(today.iter().find(|u| u["username"]=="budi").unwrap()["rx_bytes"],
            json!(150), "baseline rx budi tidak terhapus poll tak terbaca");
        assert_eq!(today.iter().find(|u| u["username"]=="cici").unwrap()["rx_bytes"],
            json!(220));

        // Poll 4 interface terpilih nonaktif: pemakaian tidak bertambah
        // dan trafik sekarang belum diketahui, bukan 0.
        db.record_mikrotik_poll(r.id, &snap(base + 30_000, Some(1_200_000), true, vec![
            user("pppoe", "budi", Some(150), Some(20)),
        ])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert_eq!(router["usage"]["today"]["rx_bytes"], json!(100_000));
        assert_eq!(router["usage"]["today"]["partial"], json!(true));
        assert_eq!(router["traffic_usable"], json!(false));
        assert!(router["rx_bps"].is_null());

        // Poll 5 aktif lagi: hanya delta sesudah baseline nonaktif.
        db.record_mikrotik_poll(r.id, &snap(base + 40_000, Some(1_300_000), false, vec![
            user("pppoe", "budi", Some(150), Some(20)),
        ])).unwrap();
        // Baris lama kind asing di DB tidak masuk ranking hari ini/sesi.
        { let conn = db.conn();
          conn.execute("INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx) VALUES(?1,?2,'bebas','hantu',12345,0,12345,0)",
              params![r.id, wib_day(now_ts())]).unwrap();
          conn.execute("UPDATE mikrotiks SET top_users_json=?1 WHERE id=?2",
              params![r#"[{"kind":"bebas","username":"hantu","rx_bytes":999999,"tx_bytes":0},{"kind":"pppoe","username":"budi","rx_bytes":150,"tx_bytes":20}]"#, r.id]).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert_eq!(router["usage"]["today"]["rx_bytes"], json!(200_000));
        assert!(!router["top_users_today"].as_array().unwrap()
            .iter().any(|u| u["username"] == "hantu"), "kind asing lama dibuang");
        assert_eq!(router["top_users"].as_array().unwrap().len(), 1,
            "sesi kind asing lama dibuang: {}", router["top_users"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mikrotik_audit_0317_bulan_mustahil_top_dan_restart_semu() {
        let (db, path) = temp_db("audit0317");
        let input = MikrotikInput {
            name: "PPPoE Audit".into(), host: "10.0.0.9".into(), port: 8728,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        };
        let r = db.create_mikrotik(&input).unwrap();
        let user = |rx: i64, uptime: &str| UserSnapshot {
            kind: "hotspot".into(), username: "voucher1".into(),
            rx_bytes: Some(rx), tx_bytes: Some(0), uptime: uptime.into(),
            ..Default::default() };
        let snap = |users: Vec<UserSnapshot>| PollSnapshot {
            identity: "Audit".into(), uptime: "1d20h".into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(),
                kind: "ether".into(), running: true,
                rx_bytes: Some(6_000_000), tx_bytes: Some(600_000),
                ..Default::default() }],
            top_users: users, hotspot_active: Some(1), ..Default::default() };
        // Sesi mulai hari ini: counter penuh sah sekali.
        db.record_mikrotik_poll(r.id, &snap(vec![user(1_000_000, "10m")])).unwrap();
        // Uptime terlihat mundur (sesi ganda bergantian) tetapi
        // counter naik: hanya delta, bukan counter penuh lagi.
        { let conn = db.conn();
          conn.execute("UPDATE mikrotik_user_usage SET last_seen_at=last_seen_at-600", []).unwrap(); }
        db.record_mikrotik_poll(r.id, &snap(vec![user(1_100_000, "5m")])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        let top = &s["routers"][0]["top_users_today"][0];
        assert_eq!(top["rx_bytes"], json!(1_100_000),
            "restart semu tidak menambah counter penuh berulang: {top}");
        // Catatan lama mustahil: bulan tercatat sejak kemarin
        // 77 TB padahal counter ether1 hanya 6 MB dan uptime
        // menutupi cakupan tercatat -> dijepit ke counter.
        { let conn = db.conn();
          let yesterday = wib_day(now_ts() - 86400);
          conn.execute("INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes,partial,counted)
                        VALUES(?1,?2,77000000000000,7000000000000,0,1)
                        ON CONFLICT(mikrotik_id,day) DO UPDATE SET rx_bytes=77000000000000,tx_bytes=7000000000000,counted=1",
              params![r.id, yesterday]).unwrap();
          conn.execute("INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes,partial,counted)
                        VALUES(?1,?2,1000000,100000,0,1)
                        ON CONFLICT(mikrotik_id,day) DO UPDATE SET rx_bytes=1000000,tx_bytes=100000,counted=1",
              params![r.id, wib_day(now_ts())]).unwrap();
          // Top lama terinflasi melebihi total router hari ini.
          conn.execute("UPDATE mikrotik_user_usage SET rx_bytes=50000000", []).unwrap(); }
        let s = db.mikrotik_summary(true).unwrap();
        let router = &s["routers"][0];
        assert!(router["usage"]["month"]["rx_bytes"].as_i64().unwrap() <= 6_000_000,
            "bulan dijepit counter: {}", router["usage"]["month"]);
        assert_eq!(router["usage"]["month"]["outlier_corrected"], json!(true));
        let top_sum: i64 = router["top_users_today"].as_array().unwrap().iter()
            .map(|u| u["rx_bytes"].as_i64().unwrap_or(0)).sum();
        assert!(top_sum <= router["usage"]["today"]["rx_bytes"].as_i64().unwrap(),
            "jumlah top tidak melebihi total router: {top_sum}");
        assert_eq!(router["top_users_today_partial"], json!(true));
        let _ = std::fs::remove_file(&path);
    }
}
