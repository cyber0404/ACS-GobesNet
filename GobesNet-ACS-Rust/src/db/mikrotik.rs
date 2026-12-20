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
    rx_bps REAL NOT NULL DEFAULT 0,
    tx_bps REAL NOT NULL DEFAULT 0,
    data_since TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS mikrotik_counters (
    mikrotik_id INTEGER NOT NULL, interface TEXT NOT NULL,
    rx_bytes INTEGER NOT NULL DEFAULT 0, tx_bytes INTEGER NOT NULL DEFAULT 0,
    rx_bps REAL NOT NULL DEFAULT 0, tx_bps REAL NOT NULL DEFAULT 0,
    updated_ts INTEGER NOT NULL DEFAULT 0,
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
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub data_since: String,
    pub created_at: String,
    pub updated_at: String,
}
impl MikrotikRecord {
    pub fn password_set(&self) -> bool { !self.password.is_empty() }
    pub fn to_api_json(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        if let Some(o) = v.as_object_mut() {
            o.remove("password");
            o.insert("password_set".into(), json!(self.password_set()));
            o.insert("online".into(), json!(self.last_status == "online"));
            let ram_pct = match (self.ram_used, self.ram_total) {
                (Some(u), Some(t)) if t > 0 => Some(((u as f64 / t as f64) * 1000.0).round() / 10.0),
                _ => None,
            };
            o.insert("ram_pct".into(), json!(ram_pct));
            o.insert("ppp_offline".into(), json!(match (self.ppp_total, self.ppp_active) {
                (Some(t), Some(a)) => Some((t - a).max(0)), _ => None }));
            o.insert("hotspot_offline".into(), json!(match (self.hotspot_total, self.hotspot_active) {
                (Some(t), Some(a)) => Some((t - a).max(0)), _ => None }));
            // last_ping_at = unix detik; 0 = belum pernah dicek, kirim
            // null agar UI tidak menampilkannya sebagai tanggal epoch.
            o.insert("last_ping_at".into(),
                if self.last_ping_at > 0 { json!(self.last_ping_at) } else { Value::Null });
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
    pub rx_bytes: i64,
    pub tx_bytes: i64,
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
    pub ppp_active: Option<i64>,
    pub ppp_total: Option<i64>,
    pub ppp_isolir: Option<i64>,
    pub hotspot_active: Option<i64>,
    pub hotspot_total: Option<i64>,
    pub hotspot_isolir: Option<i64>,
    pub top_users: Vec<UserSnapshot>,
    pub gateway: String,
    pub ping_ms: Option<f64>,
    pub ping_loss: Option<f64>,
    pub ping_target_used: String,
    pub ping_done: bool,
}

const MT_COLUMNS: &str = "id,name,host,port,username,password,enabled,selected_interfaces,location,latitude,longitude,capacity_mbps,ping_target,backup_enabled,backup_time,last_status,last_seen_at,last_poll_at,last_error,identity,board,version,uptime,cpu_load,ram_used,ram_total,temperature,interfaces_json,top_users_json,ppp_active,ppp_total,ppp_isolir,hotspot_active,hotspot_total,hotspot_isolir,gateway,ping_ms,ping_loss,ping_target_used,last_ping_at,rx_bps,tx_bps,data_since,created_at,updated_at";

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
    })
}

pub fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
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
fn delta_bytes(cur: i64, prev: i64) -> i64 {
    // Counter reset/reboot: counter turun -> anggap mulai dari 0 lagi,
    // delta = nilai sekarang (trafik saat router mati tidak diketahui).
    if cur >= prev { cur - prev } else { cur.max(0) }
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
        ensure_mt_hourly_total(&conn);
        let mut stmt = conn.prepare(&format!("SELECT {MT_COLUMNS} FROM mikrotiks ORDER BY id"))?;
        let rows = stmt.query_map([], map_mt_row)?;
        let mut out = Vec::new();
        for r in rows { out.push(r?); }
        Ok(out)
    }
    pub fn get_mikrotik(&self, id: i64) -> Result<Option<MikrotikRecord>> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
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
        let ts = now_ts();
        let now = now_rfc3339();
        let day = wib_day(ts);
        let selected: Vec<String> = conn.query_row(
            "SELECT selected_interfaces FROM mikrotiks WHERE id=?1", params![id],
            |r| r.get::<_, String>(0))
            .map(|s| serde_json::from_str(&s).unwrap_or_default())
            .unwrap_or_default();
        // Counter sebelumnya per interface.
        let mut prev: HashMap<String, (i64, i64, i64)> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT interface,rx_bytes,tx_bytes,updated_ts FROM mikrotik_counters WHERE mikrotik_id=?1")?;
            let rows = stmt.query_map(params![id], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?;
            for row in rows { let (n, rx, txb, t) = row?; prev.insert(n, (rx, txb, t)); }
        }
        ensure_mt_hourly_total(&conn);
        let mut ifaces = snap.interfaces.clone();
        let (mut total_rx_bps, mut total_tx_bps) = (0f64, 0f64);
        let (mut usage_rx, mut usage_tx) = (0i64, 0i64);
        // Interval yang benar-benar terhitung: interface terpilih ada
        // dan counter sebelumnya valid. Poll pertama (baseline) atau
        // poll tanpa interface terpilih bukan awal pencatatan total.
        let mut counted_selected = false;
        let tx = conn.transaction()?;
        for iface in ifaces.iter_mut() {
            let (rx_bps, tx_bps, d_rx, d_tx) = match prev.get(&iface.name) {
                Some(&(prx, ptx, pts)) if ts > pts && ts - pts <= 3600 => {
                    let dt = (ts - pts) as f64;
                    let drx = delta_bytes(iface.rx_bytes, prx);
                    let dtx = delta_bytes(iface.tx_bytes, ptx);
                    ((drx as f64 * 8.0) / dt, (dtx as f64 * 8.0) / dt, drx, dtx)
                }
                _ => (0.0, 0.0, 0, 0),
            };
            iface.rx_bps = rx_bps;
            iface.tx_bps = tx_bps;
            tx.execute(
                "INSERT INTO mikrotik_counters(mikrotik_id,interface,rx_bytes,tx_bytes,rx_bps,tx_bps,updated_ts)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(mikrotik_id,interface) DO UPDATE SET rx_bytes=excluded.rx_bytes,
                   tx_bytes=excluded.tx_bytes,rx_bps=excluded.rx_bps,tx_bps=excluded.tx_bps,updated_ts=excluded.updated_ts",
                params![id, iface.name, iface.rx_bytes, iface.tx_bytes, rx_bps, tx_bps, ts])?;
            // Agregat menit per interface (grafik per interface, 30 hari).
            let minute = ts - (ts % 60);
            tx.execute(
                "INSERT INTO mikrotik_iface_minute(mikrotik_id,interface,minute_ts,rx_bps_sum,tx_bps_sum,samples)
                 VALUES(?1,?2,?3,?4,?5,1)
                 ON CONFLICT(mikrotik_id,interface,minute_ts) DO UPDATE SET
                   rx_bps_sum=rx_bps_sum+excluded.rx_bps_sum, tx_bps_sum=tx_bps_sum+excluded.tx_bps_sum,
                   samples=samples+1",
                params![id, iface.name, minute, rx_bps, tx_bps])?;
            if selected.iter().any(|s| s == &iface.name) {
                total_rx_bps += rx_bps;
                total_tx_bps += tx_bps;
                usage_rx += d_rx;
                usage_tx += d_tx;
                if prev.get(&iface.name)
                    .map(|&(_, _, pts)| ts > pts && ts - pts <= 3600).unwrap_or(false) {
                    counted_selected = true;
                }
            }
        }
        // Catat baris hari juga saat delta 0 asal interval terhitung,
        // agar "sejak" jujur dan hari sepi tidak dianggap belum ada data.
        if counted_selected {
            tx.execute(
                "INSERT INTO mikrotik_usage_day(mikrotik_id,day,rx_bytes,tx_bytes) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(mikrotik_id,day) DO UPDATE SET rx_bytes=rx_bytes+excluded.rx_bytes,
                   tx_bytes=tx_bytes+excluded.tx_bytes",
                params![id, day, usage_rx, usage_tx])?;
        }
        // Pemakaian per pengguna (delta counter sesi, tahan reset sesi).
        for u in &snap.top_users {
            if u.username.is_empty() || (u.rx_bytes.is_none() && u.tx_bytes.is_none()) { continue; }
            let last: Option<(Option<i64>, Option<i64>)> = tx.query_row(
                "SELECT last_rx,last_tx FROM mikrotik_user_usage WHERE mikrotik_id=?1 AND day=?2 AND kind=?3 AND username=?4",
                params![id, day, u.kind, u.username], |r| Ok((r.get(0)?, r.get(1)?))).ok();
            let (drx, dtx) = match last {
                Some((lrx, ltx)) => (
                    u.rx_bytes.zip(lrx).map(|(c, p)| delta_bytes(c, p)).unwrap_or(0),
                    u.tx_bytes.zip(ltx).map(|(c, p)| delta_bytes(c, p)).unwrap_or(0),
                ),
                None => (0, 0),
            };
            tx.execute(
                "INSERT INTO mikrotik_user_usage(mikrotik_id,day,kind,username,rx_bytes,tx_bytes,last_rx,last_tx)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(mikrotik_id,day,kind,username) DO UPDATE SET
                   rx_bytes=rx_bytes+excluded.rx_bytes, tx_bytes=tx_bytes+excluded.tx_bytes,
                   last_rx=excluded.last_rx, last_tx=excluded.last_tx",
                params![id, day, u.kind, u.username, drx, dtx, u.rx_bytes, u.tx_bytes])?;
        }
        let ram_pct = match (snap.ram_used, snap.ram_total) {
            (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
            _ => None,
        };
        tx.execute(
            "INSERT INTO mikrotik_samples(mikrotik_id,ts,rx_bps,tx_bps,cpu_load,ram_pct,ppp_active,hotspot_active,ping_ms,ping_loss)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id, ts, total_rx_bps, total_tx_bps, snap.cpu_load, ram_pct,
                    snap.ppp_active, snap.hotspot_active, snap.ping_ms, snap.ping_loss])?;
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
        // Tutup kejadian offline yang terbuka.
        tx.execute(
            "UPDATE mikrotik_events SET ended_at=?2 WHERE mikrotik_id=?1 AND kind='offline' AND ended_at=''",
            params![id, now])?;
        tx.execute(
            "UPDATE mikrotiks SET last_status='online',last_seen_at=?2,last_poll_at=?2,last_error='',
             identity=?3,board=?4,version=?5,uptime=?6,cpu_load=?7,ram_used=?8,ram_total=?9,
             temperature=?10,interfaces_json=?11,top_users_json=?12,ppp_active=?13,ppp_total=?14,
             ppp_isolir=?15,hotspot_active=?16,hotspot_total=?17,hotspot_isolir=?18,gateway=?19,
             ping_ms=CASE WHEN ?22 THEN ?20 ELSE ping_ms END,
             ping_loss=CASE WHEN ?22 THEN ?21 ELSE ping_loss END,
             ping_target_used=CASE WHEN ?22 THEN ?23 ELSE ping_target_used END,
             last_ping_at=CASE WHEN ?22 THEN ?24 ELSE last_ping_at END,
             rx_bps=?25,tx_bps=?26,
             data_since=CASE WHEN data_since='' AND ?27 THEN ?2 ELSE data_since END,updated_at=?2
             WHERE id=?1",
            params![id, now, snap.identity, snap.board, snap.version, snap.uptime,
                    snap.cpu_load, snap.ram_used, snap.ram_total, snap.temperature,
                    serde_json::to_string(&ifaces).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&snap.top_users).unwrap_or_else(|_| "[]".into()),
                    snap.ppp_active, snap.ppp_total, snap.ppp_isolir,
                    snap.hotspot_active, snap.hotspot_total, snap.hotspot_isolir,
                    snap.gateway, snap.ping_ms, snap.ping_loss, snap.ping_done as i64,
                    snap.ping_target_used, ts, total_rx_bps, total_tx_bps,
                    counted_selected as i64])?;
        // Retensi: sampel mentah 48 jam, agregat jam/menit 35 hari.
        tx.execute("DELETE FROM mikrotik_samples WHERE ts < ?1", params![ts - 48 * 3600])?;
        tx.execute("DELETE FROM mikrotik_hourly WHERE hour_ts < ?1", params![ts - 35 * 86400])?;
        tx.execute("DELETE FROM mikrotik_iface_minute WHERE minute_ts < ?1", params![ts - 35 * 86400])?;
        tx.execute("DELETE FROM mikrotik_user_usage WHERE day < ?1", params![wib_day(ts - 35 * 86400)])?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_mikrotik_failure(&self, id: i64, error: &str) -> Result<()> {
        let mut conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        let now = now_rfc3339();
        let err: String = error.chars().take(300).collect();
        let tx = conn.transaction()?;
        let was: String = tx.query_row(
            "SELECT last_status FROM mikrotiks WHERE id=?1", params![id],
            |r| r.get::<_, String>(0)).unwrap_or_default();
        tx.execute(
            "UPDATE mikrotiks SET last_status='offline',last_poll_at=?2,last_error=?3,rx_bps=0,tx_bps=0,updated_at=?2 WHERE id=?1",
            params![id, now, err])?;
        if was != "offline" {
            tx.execute(
                "INSERT INTO mikrotik_events(mikrotik_id,kind,detail,started_at) VALUES(?1,'offline',?2,?3)",
                params![id, err, now])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn mikrotik_usage(&self, conn: &Connection, id: i64) -> Value {
        let ts = now_ts();
        let today = wib_day(ts);
        let week = wib_week_start_day(ts);
        let month = format!("{}-01", &today[..7.min(today.len())]);
        let sum = |from: &str| -> (i64, i64) {
            conn.query_row(
                "SELECT COALESCE(SUM(rx_bytes),0),COALESCE(SUM(tx_bytes),0) FROM mikrotik_usage_day WHERE mikrotik_id=?1 AND day>=?2",
                params![id, from], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
                .unwrap_or((0, 0))
        };
        // Hari pertama total benar-benar tercatat. data_since lama bisa
        // lebih awal (poll sebelum interface dipilih), jadi jangan
        // pakai itu untuk mengklaim cakupan total.
        let first_day: Option<String> = conn.query_row(
            "SELECT MIN(day) FROM mikrotik_usage_day WHERE mikrotik_id=?1",
            params![id], |r| r.get::<_, Option<String>>(0)).ok().flatten();
        // "Sejak" tiap periode = yang paling akhir antara awal periode
        // dan hari pertama tercatat; belum ada catatan = null.
        let since = |period_start: &str| -> Value {
            match &first_day {
                Some(first) => json!(if first.as_str() > period_start { first.clone() } else { period_start.to_string() }),
                None => Value::Null,
            }
        };
        let (drx, dtx) = sum(&today);
        let (wrx, wtx) = sum(&week);
        let (mrx, mtx) = sum(&month);
        json!({
            "today": {"rx_bytes": drx, "tx_bytes": dtx, "since": since(&today)},
            "week": {"rx_bytes": wrx, "tx_bytes": wtx, "since": since(&week)},
            "month": {"rx_bytes": mrx, "tx_bytes": mtx, "since": since(&month)},
            "data_since_day": first_day,
        })
    }

    fn mikrotik_alerts(&self, conn: &Connection, m: &MikrotikRecord) -> Vec<Value> {
        let mut alerts = Vec::new();
        if m.enabled && m.last_status == "offline" {
            alerts.push(json!({"level":"kritis","kind":"offline",
                "title": format!("MikroTik {} offline", m.name),
                "detail": if m.last_error.is_empty() { "Tidak terhubung ke API RouterOS".to_string() } else { m.last_error.clone() }}));
        }
        if let Some(cpu) = m.cpu_load {
            if m.last_status == "online" && cpu >= 85.0 {
                alerts.push(json!({"level":"sedang","kind":"cpu",
                    "title": format!("CPU MikroTik {} tinggi ({:.0}%)", m.name, cpu),
                    "detail": "Periksa beban router; trafik/queue bisa ikut lambat"}));
            }
        }
        if let (Some(u), Some(t)) = (m.ram_used, m.ram_total) {
            if m.last_status == "online" && t > 0 && (u as f64 / t as f64) >= 0.90 {
                alerts.push(json!({"level":"sedang","kind":"ram",
                    "title": format!("RAM MikroTik {} hampir penuh ({:.0}%)", m.name, u as f64 / t as f64 * 100.0),
                    "detail": "Periksa proses/queue di router"}));
            }
        }
        if m.last_status == "online" && !m.selected_interfaces.is_empty() {
            // Trafik turun drastis: sekarang <20% rata-rata 1 jam
            // sebelumnya (di luar 5 menit terakhir), baseline >1 Mbps.
            let ts = now_ts();
            let baseline: Option<f64> = conn.query_row(
                "SELECT AVG(rx_bps+tx_bps) FROM mikrotik_samples WHERE mikrotik_id=?1 AND ts>=?2 AND ts<?3",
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
        if m.enabled && m.last_status == "online" && !m.selected_interfaces.is_empty() {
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
        if m.last_status == "online" {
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
        let ts = now_ts();
        let from = ts - range_secs;
        let mut points: Vec<Value> = Vec::new();
        if let (Some(mid), Some(iface)) = (id, interface.filter(|s| !s.is_empty())) {
            let bucket = if range_secs <= 3600 { 60 } else if range_secs <= 86400 { 300 }
                else if range_secs <= 604800 { 3600 } else { 21600 };
            let mut stmt = conn.prepare(
                "SELECT (minute_ts/?4)*?4 AS b, SUM(rx_bps_sum)/SUM(samples), SUM(tx_bps_sum)/SUM(samples)
                 FROM mikrotik_iface_minute WHERE mikrotik_id=?1 AND interface=?2 AND minute_ts>=?3
                 GROUP BY b ORDER BY b")?;
            let rows = stmt.query_map(params![mid, iface, from, bucket],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?)))?;
            for row in rows { let (t, rx, txb) = row?; points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb})); }
            return Ok(json!({"points": points, "bucket_secs": bucket, "interface": iface}));
        }
        if range_secs <= 86400 {
            let bucket = if range_secs <= 3600 { 15 } else { 300 };
            let stmt = conn.prepare(
                "SELECT (ts/?3)*?3 AS b, AVG(rx_bps), AVG(tx_bps) FROM mikrotik_samples
                 WHERE (?1 IS NULL OR mikrotik_id=?1) AND ts>=?2 GROUP BY b ORDER BY b")?;
            // Gabungan: jumlah antar router per bucket perlu subquery.
            drop(stmt);
            let mut stmt = conn.prepare(
                "SELECT b, SUM(rx), SUM(txb) FROM (
                   SELECT (ts/?3)*?3 AS b, mikrotik_id, AVG(rx_bps) AS rx, AVG(tx_bps) AS txb
                   FROM mikrotik_samples WHERE (?1 IS NULL OR mikrotik_id=?1) AND ts>=?2
                   GROUP BY b, mikrotik_id) GROUP BY b ORDER BY b")?;
            let rows = stmt.query_map(params![id, from, bucket],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?)))?;
            for row in rows { let (t, rx, txb) = row?; points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb})); }
            return Ok(json!({"points": points, "bucket_secs": bucket}));
        }
        let bucket = if range_secs <= 604800 { 3600 } else { 21600 };
        let mut stmt = conn.prepare(
            "SELECT b, SUM(rx), SUM(txb) FROM (
               SELECT (hour_ts/?3)*?3 AS b, mikrotik_id,
                      SUM(rx_bps_sum)/MAX(SUM(samples),1) AS rx,
                      SUM(tx_bps_sum)/MAX(SUM(samples),1) AS txb
               FROM mikrotik_hourly WHERE (?1 IS NULL OR mikrotik_id=?1) AND hour_ts>=?2
               GROUP BY b, mikrotik_id) GROUP BY b ORDER BY b")?;
        let rows = stmt.query_map(params![id, from, bucket],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?)))?;
        for row in rows { let (t, rx, txb) = row?; points.push(json!({"ts":t,"rx_bps":rx,"tx_bps":txb})); }
        Ok(json!({"points": points, "bucket_secs": bucket}))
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
             FROM mikrotik_hourly WHERE mikrotik_id=?1 AND hour_ts>=?2 GROUP BY h ORDER BY h") {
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
                    MAX(CASE WHEN total_bps_max>0 THEN total_bps_max
                             ELSE rx_bps_max+tx_bps_max END)
             FROM mikrotik_hourly WHERE mikrotik_id=?1 AND hour_ts>=?2 GROUP BY d ORDER BY d") {
            if let Ok(rows) = stmt.query_map(params![m.id, today_start - 13 * 86400],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))) {
                let rows: Vec<(i64, f64)> = rows.flatten().collect();
                if let Some(&(first_day, _)) = rows.first() {
                    daily_peak = rows.iter()
                        .map(|&(d, peak)| ((d - first_day) as f64, peak / 1e6)).collect();
                }
            }
        }
        let prediction = if daily_peak.len() < 3 {
            json!({"known": false,
                   "note": "Prediksi belum bisa dihitung: riwayat puncak harian baru kurang dari 3 hari. Data belum cukup, bukan berarti kapasitas aman.",
                   "days_of_data": daily_peak.len()})
        } else {
            let n = daily_peak.len() as f64;
            let (sx, sy) = daily_peak.iter().fold((0.0, 0.0), |(x, y), p| (x + p.0, y + p.1));
            let (sxx, sxy) = daily_peak.iter().fold((0.0, 0.0), |(xx, xy), p| (xx + p.0 * p.0, xy + p.0 * p.1));
            let denom = n * sxx - sx * sx;
            let slope = if denom.abs() > f64::EPSILON { (n * sxy - sx * sy) / denom } else { 0.0 };
            let intercept = (sy - slope * sx) / n;
            let last_x = daily_peak.last().map(|p| p.0).unwrap_or(0.0);
            let current_peak = (intercept + slope * last_x).max(0.0);
            let eta = |target: f64| -> Option<f64> {
                if current_peak >= target {
                    Some(0.0) // sudah mencapai/melewati ambang
                } else if slope > 0.01 {
                    Some(((target - current_peak) / slope).ceil())
                } else { None }
            };
            json!({
                "known": true,
                "days_of_data": daily_peak.len(),
                "peak_mbps_now": (current_peak * 10.0).round() / 10.0,
                "growth_mbps_per_day": (slope * 100.0).round() / 100.0,
                "capacity_mbps": m.capacity_mbps,
                "capacity_used_pct": if m.capacity_mbps > 0.0 {
                    json!(((current_peak / m.capacity_mbps) * 1000.0).round() / 10.0)
                } else { Value::Null },
                "eta_80pct_days": if m.capacity_mbps > 0.0 { json!(eta(m.capacity_mbps * 0.8)) } else { Value::Null },
                "eta_100pct_days": if m.capacity_mbps > 0.0 { json!(eta(m.capacity_mbps)) } else { Value::Null },
                "note": if m.capacity_mbps > 0.0 {
                    "Perkiraan kasar dari tren puncak harian; bukan janji. Isi kapasitas uplink yang benar agar persennya bermakna."
                } else {
                    "Kapasitas uplink belum diisi di form MikroTik, jadi persen kapasitas dan perkiraan penuh belum diketahui."
                },
            })
        };
        json!({"peak_hour": peak_hour, "by_hour": by_hour.iter()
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
        let (mut tot_rx, mut tot_tx) = (0f64, 0f64);
        let (mut online, mut offline) = (0i64, 0i64);
        for m in &routers {
            if m.enabled {
                if m.last_status == "online" { online += 1; tot_rx += m.rx_bps; tot_tx += m.tx_bps; }
                else if m.last_status == "offline" { offline += 1; }
            }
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
            let top_today: Vec<Value> = {
                let mut v = Vec::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT kind,username,rx_bytes,tx_bytes FROM mikrotik_user_usage
                     WHERE mikrotik_id=?1 AND day=?2 ORDER BY (rx_bytes+tx_bytes) DESC LIMIT 10") {
                    if let Ok(rows) = stmt.query_map(params![m.id, today], |r| Ok(json!({
                        "kind": r.get::<_, String>(0)?, "username": r.get::<_, String>(1)?,
                        "rx_bytes": r.get::<_, i64>(2)?, "tx_bytes": r.get::<_, i64>(3)?,
                    }))) {
                        for row in rows.flatten() { v.push(row); }
                    }
                }
                v
            };
            let mut obj = m.to_api_json();
            obj["usage"] = self.mikrotik_usage(&conn, m.id);
            // data_since tampil = hari pertama total tercatat (bisa
            // kosong), bukan poll pertama sebelum interface dipilih.
            obj["data_since"] = obj["usage"]["data_since_day"].clone();
            obj["alerts"] = json!(alerts);
            obj["events"] = json!(events);
            obj["backups"] = json!(backups);
            obj["top_users_today"] = json!(top_today);
            obj["peak_prediction"] = self.mikrotik_peak_prediction(&conn, m);
            router_json.push(obj);
        }
        // Peta: MikroTik + OLT + ODP (koordinat hanya bila diisi manual).
        let mut map_nodes: Vec<Value> = routers.iter().map(|m| json!({
            "kind": "mikrotik", "name": m.name, "location": m.location,
            "latitude": m.latitude, "longitude": m.longitude,
            "status": m.last_status,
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
        let ppp = |key: &str| -> Option<i64> {
            let vals: Vec<i64> = routers.iter().filter(|m| m.enabled)
                .filter_map(|m| match key {
                    "ppp_active" => m.ppp_active, "ppp_total" => m.ppp_total,
                    "ppp_isolir" => m.ppp_isolir, "hotspot_active" => m.hotspot_active,
                    "hotspot_total" => m.hotspot_total, _ => m.hotspot_isolir,
                }).collect();
            if vals.is_empty() { None } else { Some(vals.iter().sum()) }
        };
        Ok(json!({
            "ok": true,
            "generated_at": now_rfc3339(),
            "routers": router_json,
            "totals": {
                "routers": routers.len(), "online": online, "offline": offline,
                "rx_bps": tot_rx, "tx_bps": tot_tx,
                "ppp_active": ppp("ppp_active"), "ppp_total": ppp("ppp_total"),
                "ppp_offline": match (ppp("ppp_total"), ppp("ppp_active")) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
                "ppp_isolir": ppp("ppp_isolir"),
                "hotspot_active": ppp("hotspot_active"), "hotspot_total": ppp("hotspot_total"),
                "hotspot_offline": match (ppp("hotspot_total"), ppp("hotspot_active")) {
                    (Some(t), Some(a)) => json!((t - a).max(0)), _ => Value::Null },
                "hotspot_isolir": ppp("hotspot_isolir"),
            },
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
            .into_iter().map(|r| json!({
                "id": r["id"], "name": r["name"], "online": r["online"],
                "enabled": r["enabled"], "last_status": r["last_status"],
                "rx_bps": r["rx_bps"], "tx_bps": r["tx_bps"],
                "cpu_load": r["cpu_load"], "ram_pct": r["ram_pct"],
                "uptime": r["uptime"], "temperature": r["temperature"],
                "ppp_active": r["ppp_active"], "hotspot_active": r["hotspot_active"],
                "ping_ms": r["ping_ms"], "ping_loss": r["ping_loss"],
                "usage_today": r["usage"]["today"],
            })).collect();
        (json!({"routers": routers, "totals": summary["totals"], "alerts": summary["alerts"]}),
         priorities)
    }

    pub fn add_mikrotik_backup(&self, id: i64, filename: &str, path: &str, size: i64, kind: &str) -> Result<i64> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
        conn.execute(
            "INSERT INTO mikrotik_backups(mikrotik_id,filename,path,size_bytes,kind,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![id, filename, path, size, kind, now_rfc3339()])?;
        Ok(conn.last_insert_rowid())
    }
    pub fn mikrotik_backup_path(&self, id: i64, backup_id: i64) -> Result<Option<(String, String)>> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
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
        let today = wib_day(now_ts());
        conn.query_row(
            "SELECT COUNT(*) FROM mikrotik_backups WHERE mikrotik_id=?1 AND kind='jadwal'
             AND date(created_at,'+7 hours')=?2",
            params![id, today], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false)
    }
    pub fn save_odp_location(&self, name: &str, location: &str, lat: Option<f64>, lng: Option<f64>) -> Result<()> {
        let conn = self.conn();
        conn.execute_batch(MIKROTIK_TABLES_SQL)?;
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
        let snap = |rx: i64, txb: i64| PollSnapshot {
            identity: "Gobes".into(), board: "RB4011".into(), version: "7.15".into(),
            interfaces: vec![InterfaceSnapshot { name: "ether1".into(), kind: "ether".into(),
                running: true, rx_bytes: rx, tx_bytes: txb, ..Default::default() }],
            ppp_active: Some(10), ppp_total: Some(12), ppp_isolir: None,
            ..Default::default()
        };
        db.record_mikrotik_poll(created.id, &snap(1_000_000, 500_000)).unwrap();
        // Geser counter lama 10 detik ke belakang agar delta terhitung.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10", []).unwrap();
        }
        db.record_mikrotik_poll(created.id, &snap(2_000_000, 1_000_000)).unwrap();
        let summary = db.mikrotik_summary(true).unwrap();
        let r = &summary["routers"][0];
        assert_eq!(r["usage"]["today"]["rx_bytes"], json!(1_000_000));
        assert_eq!(r["usage"]["today"]["tx_bytes"], json!(500_000));
        assert!(r["rx_bps"].as_f64().unwrap() > 700_000.0);
        assert_eq!(summary["totals"]["ppp_offline"], json!(2));
        assert!(summary["totals"]["ppp_isolir"].is_null(), "isolir belum diketahui harus null");
        // Counter reset (reboot): delta = nilai sekarang, bukan negatif.
        {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10", []).unwrap();
        }
        db.record_mikrotik_poll(created.id, &snap(100_000, 50_000)).unwrap();
        let summary = db.mikrotik_summary(true).unwrap();
        assert_eq!(summary["routers"][0]["usage"]["today"]["rx_bytes"], json!(1_100_000));
        // Offline event + hapus bersih.
        db.record_mikrotik_failure(created.id, "timeout").unwrap();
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
        let snap = |ifaces: Vec<(&str, i64, i64)>| PollSnapshot {
            identity: "Sim".into(), board: "hEX".into(), version: "6.49".into(),
            interfaces: ifaces.into_iter().map(|(name, rx, txb)| InterfaceSnapshot {
                name: name.into(), kind: "ether".into(), running: true,
                rx_bytes: rx, tx_bytes: txb, ..Default::default() }).collect(),
            hotspot_active: Some(5), hotspot_total: Some(20), hotspot_isolir: Some(1),
            ..Default::default()
        };
        let shift = |db: &Db| {
            let conn = db.conn();
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10", []).unwrap();
        };
        // Baseline lalu trafik naik di dua interface.
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 1_000_000, 0), ("sfp1", 2_000_000, 0)])).unwrap();
        shift(&db);
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 3_000_000, 1_000_000), ("sfp1", 4_000_000, 1_000_000)])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(4_000_000));
        assert!(s["routers"][0]["rx_bps"].as_f64().unwrap() > 3_000_000.0);
        assert_eq!(s["totals"]["hotspot_offline"], json!(15));
        // Interface sfp1 hilang: alert jelas, usage tidak negatif/tidak karangan.
        shift(&db);
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 4_000_000, 1_500_000)])).unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["routers"][0]["usage"]["today"]["rx_bytes"], json!(5_000_000));
        assert!(s["alerts"].as_array().unwrap().iter()
            .any(|a| a["kind"] == "interface_missing"), "alert interface hilang wajib ada: {}", s["alerts"]);
        // Offline dua kali: satu event saja; online lagi menutup event.
        db.record_mikrotik_failure(r.id, "timeout sim").unwrap();
        db.record_mikrotik_failure(r.id, "timeout sim").unwrap();
        let s = db.mikrotik_summary(true).unwrap();
        assert_eq!(s["totals"]["offline"], json!(1));
        assert_eq!(s["routers"][0]["events"].as_array().unwrap().len(), 1);
        shift(&db);
        // Counter reset sesudah reboot + interface kembali.
        db.record_mikrotik_poll(r.id, &snap(vec![("ether1", 10_000, 5_000), ("sfp1", 20_000, 5_000)])).unwrap();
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
                running: true, rx_bytes: rx, tx_bytes: 0, ..Default::default() }],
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
            conn.execute("UPDATE mikrotik_counters SET updated_ts=updated_ts-10", []).unwrap();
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
        // Puncak hari -13: 100 Mbps, hari -6: 170, hari ini: 230.
        // Tren benar 10 Mbps/hari; bila x=nomor urut hasilnya 65/hari.
        let now = now_ts();
        {
            let conn = db.conn();
            for (days_ago, peak_mbps) in [(13i64, 100.0f64), (6, 170.0), (0, 230.0)] {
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
}
