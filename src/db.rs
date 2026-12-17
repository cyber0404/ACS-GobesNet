//! SQLite: devices, device_params, tasks, audit_log, users.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::sync::Mutex;

pub struct Db {
    pub conn: Mutex<Connection>,
    /// Cache snapshot daftar semua modem (dashboard panel + NBI Billing
    /// memanggil bersamaan; tanpa ini tiap panggilan memindai ulang
    /// device_params di bawah satu lock dan saling mengantre dengan
    /// inform 60 detik 227 modem -> loading lama, Billing kadang
    /// tidak terbaca walau LAN lokal).
    list_cache: Mutex<Option<(std::time::Instant, i64, Vec<Value>)>>,
    /// Throttle cek otomatis per modem (summon/CR) agar inform
    /// 60 detik tidak menjalankan query cek yang sama tiap menit.
    auto_check: Mutex<std::collections::HashMap<String, i64>>,
}

/// Ambang online: modem inform tiap 600 detik, jadi online = inform
/// terakhir dalam 20 menit (2x interval + toleransi). Lebih pendek dari
/// itu modem sehat terlihat offline bergantian.
pub const ONLINE_WINDOW_SEC: i64 = 1200;

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Jarak lurus dua koordinat (meter) untuk jarak ONU-ODP.
pub fn haversine_m(lat1:f64,lon1:f64,lat2:f64,lon2:f64)->i64{
    let r=6371000.0f64; let dlat=(lat2-lat1).to_radians(); let dlon=(lon2-lon1).to_radians();
    let a=(dlat/2.0).sin().powi(2)+lat1.to_radians().cos()*lat2.to_radians().cos()*(dlon/2.0).sin().powi(2);
    (2.0*r*a.sqrt().asin()).round() as i64
}

/// Indeks WLAN hanya dari daun Enable/Status ANAK LANGSUNG
/// WLANConfiguration.{i} (TR-098) atau Device.WiFi.SSID/AccessPoint.{i}
/// (TR-181). Subtree WLAN Huawei juga memuat daun Enable bersarang
/// (mis. WLANConfiguration.1.WPS.Enable=0); daun itu BUKAN status SSID
/// dan sebelumnya menimpa enabled=0 sehingga semua SSID HG8145V5
/// tersaring kosong. Virtual WlanSSID GenieACS lama juga persis
/// WLANConfiguration.1.SSID tanpa gerbang Enable bersarang.
fn wlan_direct_index(name: &str) -> Option<i64> {
    let seg: Vec<&str> = name.split('.').collect();
    let idx = match seg.as_slice() {
        ["InternetGatewayDevice", "LANDevice", _, "WLANConfiguration", i, leaf]
            if matches!(*leaf, "Enable" | "Status") => i.parse::<i64>().ok(),
        ["Device", "WiFi", kind, i, leaf]
            if matches!(*kind, "SSID" | "AccessPoint")
                && matches!(*leaf, "Enable" | "Status") => i.parse::<i64>().ok(),
        _ => None,
    }?;
    (1..=8).contains(&idx).then_some(idx)
}

/// Nilai Enable/Status modem -> 1 aktif, 0 nonaktif, -1 belum jelas.
/// Format tidak dikenal TIDAK boleh menyaring SSID (tampil sebagai
/// belum diketahui), sesuai WlanSSID lama yang membaca SSID langsung.
fn wlan_enabled_value(name: &str, value: &str) -> i64 {
    let v = value.trim().to_ascii_lowercase();
    if name.ends_with(".Status") {
        return match v.as_str() {
            "up" | "enabled" | "enable" | "1" | "true" => 1,
            "disabled" | "disable" | "0" | "false" => 0,
            _ => -1,
        };
    }
    match v.as_str() {
        "1" | "true" | "enable" | "enabled" | "on" | "up" | "yes" => 1,
        "0" | "false" | "disable" | "disabled" | "off" | "down" | "no" => 0,
        _ => -1,
    }
}

impl Db {
    /// Kunci DB tahan poison: satu thread panik saat memegang lock
    /// tidak boleh mematikan semua query selamanya (health tetap ok
    /// tapi panel/NBI mati = ACS tampak offline).
    pub fn lock_conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Buka penuh (uji/alat): migrasi berat langsung selesai.
    pub fn open(path: &str) -> rusqlite::Result<Db> {
        let db = Self::open_fast(path)?;
        db.migrate_heavy();
        Ok(db)
    }

    /// Buka cepat untuk startup service: hanya pragma + tabel + kolom.
    /// Migrasi berat (backfill leaf 100rb+ baris, indeks, perbaikan
    /// wifi) TIDAK di sini: dulu ia jalan sebelum port bind, health
    /// tidak menjawab, update rollback dan ACS offline (2026-12-17
    /// 23.44). Panggil migrate_heavy() di thread latar sesudah bind.
    pub fn open_fast(path: &str) -> rusqlite::Result<Db> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout=5000;
             PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA cache_size=-8000; PRAGMA temp_store=MEMORY; PRAGMA mmap_size=67108864;
             CREATE TABLE IF NOT EXISTS devices (
                serial TEXT PRIMARY KEY,
                manufacturer TEXT NOT NULL DEFAULT '',
                oui TEXT NOT NULL DEFAULT '',
                product_class TEXT NOT NULL DEFAULT '',
                profile TEXT NOT NULL DEFAULT '',
                firmware TEXT,
                last_inform INTEGER NOT NULL DEFAULT 0,
                last_event TEXT NOT NULL DEFAULT '',
                remote_ip TEXT NOT NULL DEFAULT '',
                connection_request_url TEXT,
                rx_power REAL,
                tx_power REAL,
                temperature REAL,
                pppoe_username TEXT,
                pppoe_status TEXT,
                wan_ip TEXT,
                ssid_24 TEXT,
                ssid_5 TEXT,
                uptime_sec INTEGER,
                name TEXT NOT NULL DEFAULT '',
                tag TEXT NOT NULL DEFAULT '',
                billing_customer_id TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS device_params (
                serial TEXT NOT NULL,
                name TEXT NOT NULL,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, name)
             );
             CREATE TABLE IF NOT EXISTS tasks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                serial TEXT NOT NULL,
                kind TEXT NOT NULL,
                payload TEXT NOT NULL DEFAULT '{}',
                status TEXT NOT NULL DEFAULT 'pending',
                result TEXT NOT NULL DEFAULT '',
                created_by TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0,
                sent_at INTEGER,
                finished_at INTEGER
             );
             CREATE INDEX IF NOT EXISTS idx_tasks_serial_status ON tasks(serial, status);
             CREATE TABLE IF NOT EXISTS rejected_paths (
                serial TEXT NOT NULL,
                profile_key TEXT NOT NULL DEFAULT '',
                path TEXT NOT NULL,
                fault_code TEXT NOT NULL DEFAULT '',
                fault_string TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, path)
             );
             CREATE INDEX IF NOT EXISTS idx_rejected_profile ON rejected_paths(profile_key, path);
             CREATE TABLE IF NOT EXISTS audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                serial TEXT NOT NULL DEFAULT '',
                detail TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_log(created_at);
             CREATE INDEX IF NOT EXISTS idx_tasks_status_finished ON tasks(status,finished_at);
             CREATE TABLE IF NOT EXISTS wifi_associations (
                serial TEXT NOT NULL,
                wlan_index INTEGER NOT NULL,
                count INTEGER NOT NULL DEFAULT 0,
                source TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, wlan_index)
             );
             CREATE TABLE IF NOT EXISTS connected_devices (
                serial TEXT NOT NULL,
                mac TEXT NOT NULL DEFAULT '',
                hostname TEXT NOT NULL DEFAULT '',
                ip TEXT NOT NULL DEFAULT '',
                interface TEXT NOT NULL DEFAULT '',
                ssid_index INTEGER,
                signal TEXT NOT NULL DEFAULT '',
                source TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, mac, hostname, ip)
             );
             CREATE TABLE IF NOT EXISTS rx_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                serial TEXT NOT NULL,
                rx_power REAL NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_rx_history_serial_time
                ON rx_history(serial, created_at);
             CREATE TABLE IF NOT EXISTS inform_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                serial TEXT NOT NULL,
                event TEXT NOT NULL DEFAULT '',
                remote_ip TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_inform_serial_time
                ON inform_log(serial, created_at);
             CREATE TABLE IF NOT EXISTS param_names (
                serial TEXT NOT NULL,
                name TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, name)
             );
             CREATE TABLE IF NOT EXISTS notifications (
                serial TEXT NOT NULL,
                kind TEXT NOT NULL,
                last_sent INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (serial, kind)
             );
             CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                salt TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'teknisi',
                created_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sessions (
                token_hash TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                last_seen INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS login_attempts (
                username TEXT NOT NULL,
                ip TEXT NOT NULL,
                failed INTEGER NOT NULL DEFAULT 0,
                locked_until INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (username, ip)
             );",
        )?;
        // Migrasi kolom tambahan (database lama tanpa kolom ini).
        for (col, ty) in [
            ("device_serial", "TEXT"), ("mac_address", "TEXT"),
            ("vlan_id", "TEXT"), ("pon_mode", "TEXT"),
            ("access_type", "TEXT"), ("pppoe_uptime_sec", "INTEGER"),
            ("pppoe_previous", "TEXT"), ("pppoe_changed_at", "INTEGER"),
            ("cr_username", "TEXT"), ("cr_password", "TEXT"),
            ("super_admin_user", "TEXT"), ("super_admin_pass", "TEXT"),
        ] {
            let exists: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('devices') WHERE name=?1",
                params![col], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !exists {
                let _ = conn.execute(&format!("ALTER TABLE devices ADD COLUMN {} {}", col, ty), []);
            }
        }
        // Migrasi kolom akun: aktif, wajib ganti sandi, area/tag tugas,
        // login terakhir.
        for (col, ty) in [
            ("active", "INTEGER NOT NULL DEFAULT 1"),
            ("must_change", "INTEGER NOT NULL DEFAULT 0"),
            ("areas", "TEXT NOT NULL DEFAULT ''"),
            ("last_login", "INTEGER"),
        ] {
            let exists: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('users') WHERE name=?1",
                params![col], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !exists {
                let _ = conn.execute(&format!("ALTER TABLE users ADD COLUMN {} {}", col, ty), []);
            }
        }
        // Prioritas tugas: retry anti-fault 9005 didahulukan dalam sesi.
        let has_priority: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('tasks') WHERE name='priority'",
            [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if !has_priority {
            let _ = conn.execute(
                "ALTER TABLE tasks ADD COLUMN priority INTEGER NOT NULL DEFAULT 0", []);
        }
        // Nama SSID per indeks WLAN (4 SSID Imam) menumpang tabel asosiasi.
        let has_ssid: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('wifi_associations') WHERE name='ssid'",
            [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if !has_ssid {
            let _ = conn.execute(
                "ALTER TABLE wifi_associations ADD COLUMN ssid TEXT NOT NULL DEFAULT ''", []);
        }
        for (col, ty) in [("latitude","REAL"),("longitude","REAL"),("olt_port","INTEGER"),("olt_status","TEXT"),("distance_m","INTEGER"),("rx_source","TEXT"),
                          ("odp","TEXT NOT NULL DEFAULT ''")] {
            let exists: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('devices') WHERE name=?1",
                params![col], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !exists {
                let _ = conn.execute(
                    &format!("ALTER TABLE devices ADD COLUMN {} {}", col, ty), []);
            }
        }
        let _ = conn.execute(
            "CREATE TABLE IF NOT EXISTS olt_devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                model TEXT NOT NULL DEFAULT '', host TEXT NOT NULL,
                port INTEGER NOT NULL DEFAULT 161, community TEXT NOT NULL DEFAULT '',
                location TEXT NOT NULL DEFAULT '', enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL DEFAULT 0)", []);
        // Sinkron OLT: PON otomatis dari polling (4/8 mengikuti OLT),
        // hasil poll terakhir + ONU terdaftar per port tersimpan agar
        // SmartOLT tampil seperti UI OLT tanpa buka OLT.
        for (col,ty) in [("pon_count","INTEGER NOT NULL DEFAULT 0"),
            ("onu_total","INTEGER NOT NULL DEFAULT 0"),("onu_online","INTEGER NOT NULL DEFAULT 0"),
            ("last_poll","INTEGER NOT NULL DEFAULT 0"),("last_error","TEXT NOT NULL DEFAULT ''"),
            ("pon_capacity","INTEGER NOT NULL DEFAULT 64"),("sys_descr","TEXT NOT NULL DEFAULT ''"),
            ("sys_name","TEXT NOT NULL DEFAULT ''"),("sys_uptime_sec","INTEGER NOT NULL DEFAULT 0"),
            ("firmware","TEXT NOT NULL DEFAULT ''"),("last_latency_ms","INTEGER NOT NULL DEFAULT 0")] {
            let exists:bool=conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('olt_devices') WHERE name=?1",
                params![col],|r|r.get::<_,i64>(0)).unwrap_or(0)>0;
            if !exists { let _=conn.execute(&format!("ALTER TABLE olt_devices ADD COLUMN {} {}",col,ty),[]); }
        }
        let _=conn.execute("CREATE TABLE IF NOT EXISTS olt_onus (
            olt_id INTEGER NOT NULL, idx TEXT NOT NULL, mac TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT '', port INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT '', rx_power REAL, tx_power REAL,
            distance_m INTEGER, serial TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(olt_id,idx))",[]);
        let _=conn.execute("CREATE TABLE IF NOT EXISTS olt_ports (
            olt_id INTEGER NOT NULL, if_index TEXT NOT NULL, name TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL DEFAULT 'other', oper_status INTEGER NOT NULL DEFAULT 0,
            speed_mbps INTEGER NOT NULL DEFAULT 0, in_octets INTEGER NOT NULL DEFAULT 0,
            out_octets INTEGER NOT NULL DEFAULT 0, in_errors INTEGER NOT NULL DEFAULT 0,
            out_errors INTEGER NOT NULL DEFAULT 0, sfp_temp_c REAL, sfp_rx REAL, sfp_tx REAL,
            updated_at INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(olt_id,if_index))",[]);
        let _=conn.execute("CREATE TABLE IF NOT EXISTS olt_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT, olt_id INTEGER NOT NULL,
            created_at INTEGER NOT NULL, reachable INTEGER NOT NULL DEFAULT 0,
            onu_total INTEGER NOT NULL DEFAULT 0, onu_online INTEGER NOT NULL DEFAULT 0,
            pon_count INTEGER NOT NULL DEFAULT 0, traffic_in_bps INTEGER,
            traffic_out_bps INTEGER, error TEXT NOT NULL DEFAULT '')",[]);
        let _=conn.execute("CREATE INDEX IF NOT EXISTS idx_olt_history ON olt_history(olt_id,created_at)",[]);
        let _ = conn.execute(
            "CREATE TABLE IF NOT EXISTS odp (
                name TEXT PRIMARY KEY, latitude REAL, longitude REAL,
                tag TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL DEFAULT 0,
                ports INTEGER NOT NULL DEFAULT 0)", []);
        // Jumlah port ODP (splitter 4/8/16/32...): 0 = belum diisi,
        // tidak dikarang untuk ODP lama.
        {
            let has_ports: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('odp') WHERE name='ports'",
                [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !has_ports {
                let _ = conn.execute(
                    "ALTER TABLE odp ADD COLUMN ports INTEGER NOT NULL DEFAULT 0", []);
            }
        }
        let has_enabled: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('wifi_associations') WHERE name='enabled'",
            [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if !has_enabled {
            // -1 = modem belum melaporkan Enable; 0 = nonaktif (disaring
            // dari semua tampilan/API/Billing); 1 = aktif.
            let _ = conn.execute(
                "ALTER TABLE wifi_associations ADD COLUMN enabled INTEGER NOT NULL DEFAULT -1", []);
        }
        let has_band: bool = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('wifi_associations') WHERE name='band'",
            [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if !has_band {
            let _ = conn.execute(
                "ALTER TABLE wifi_associations ADD COLUMN band TEXT NOT NULL DEFAULT ''", []);
        }
        // Arsip hapus Unconfigured: data modem yang dihapus disimpan
        // 30 hari dan dipulihkan otomatis bila modem inform lagi,
        // agar hapus massal tidak menghilangkan RX/PPPoE/SSID armada.
        let _ = conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS deleted_archive (
               serial TEXT PRIMARY KEY, payload TEXT NOT NULL,
               deleted_at INTEGER NOT NULL DEFAULT 0);");
        // Kolom daun parameter: cukup tambah kolomnya di sini (cepat).
        // Backfill + indeksnya di migrate_heavy() latar: backfill lama
        // meng-UPDATE 100rb+ baris satu-satu TANPA transaksi sebelum
        // port bind (rumus SQL-nya pun salah, leaf berisi titik),
        // sehingga startup berjam-jam di STB terbebani.
        {
            let has_leaf: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('device_params') WHERE name='leaf'",
                [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !has_leaf {
                let _ = conn.execute(
                    "ALTER TABLE device_params ADD COLUMN leaf TEXT NOT NULL DEFAULT ''", []);
            }
        }
        Ok(Db { conn: Mutex::new(conn), list_cache: Mutex::new(None), auto_check: Mutex::new(Default::default()) })
    }

    /// Migrasi berat di latar sesudah port bind + health menjawab.
    /// Idempoten dan per-chunk: lock DB dilepas antar chunk agar
    /// panel/NBI tetap responsif selama backfill berjalan.
    pub fn migrate_heavy(&self) {
        // Indeks tambahan (pembuatan pertama memindai tabel besar).
        {
            let conn = self.lock_conn();
            let _ = conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_devices_last_inform ON devices(last_inform DESC);
                 CREATE INDEX IF NOT EXISTS idx_wifi_ssid ON wifi_associations(ssid);
                 CREATE INDEX IF NOT EXISTS idx_connected_serial_updated ON connected_devices(serial,updated_at);
                 CREATE INDEX IF NOT EXISTS idx_inform_created ON inform_log(created_at);");
        }
        // Backfill leaf = segmen sesudah titik terakhir. Baris rusak
        // dari backfill lama (leaf berisi titik) dan baris kosong dari
        // binary lama sesudah rollback sama-sama diperbaiki.
        // Per chunk 5000 dalam SATU transaksi (bukan autocommit per
        // baris yang fsync 100rb kali di eMMC STB).
        let mut total = 0usize;
        loop {
            let n = {
                let mut conn = self.lock_conn();
                let mut rows: Vec<(i64, String)> = Vec::new();
                if let Ok(mut st) = conn.prepare(
                    "SELECT rowid,name FROM device_params
                     WHERE (leaf='' OR instr(leaf,'.')>0) AND name NOT LIKE '%.\' LIMIT 5000") {
                    if let Ok(q) = st.query_map([], |r| Ok((
                        r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                        rows = q.flatten().collect();
                    }
                }
                if rows.is_empty() { 0 } else {
                    let count = rows.len();
                    if let Ok(tx) = conn.transaction() {
                        if let Ok(mut up) = tx.prepare(
                            "UPDATE device_params SET leaf=?2 WHERE rowid=?1") {
                            for (rowid, name) in &rows {
                                let leaf = name.rsplit('.').next().unwrap_or("");
                                let _ = up.execute(params![rowid, leaf]);
                            }
                        }
                        let _ = tx.commit();
                    }
                    count
                }
            };
            if n == 0 { break; }
            total += n;
            if n == 5000 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        {
            let conn = self.lock_conn();
            let _ = conn.execute(
                "CREATE INDEX IF NOT EXISTS idx_params_leaf ON device_params(leaf,serial)", []);
        }
        if total > 0 {
            println!("Migrasi latar: leaf {} baris parameter diperbaiki.", total);
        }
        // Pulihkan baris SSID lama yang teracuni Enable bersarang:
        // SEKALI saja (tanda di settings), bukan pindai penuh tiap
        // startup. Memakai indeks leaf agar hanya daun Enable/Status.
        {
            let mut conn = self.lock_conn();
            let done: bool = conn.query_row(
                "SELECT COUNT(*) FROM settings WHERE key='wifi_enabled_fix_v1'",
                [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !done {
                let mut verdicts: std::collections::HashMap<(String,i64),i64> =
                    std::collections::HashMap::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT serial,name,value FROM device_params
                     WHERE leaf IN ('Enable','Status')
                       AND (name LIKE '%WLANConfiguration.%'
                            OR name LIKE 'Device.WiFi.%')") {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((
                        r.get::<_,String>(0)?, r.get::<_,String>(1)?,
                        r.get::<_,String>(2)?))) {
                        for (serial,name,value) in rows.flatten() {
                            if let Some(idx) = wlan_direct_index(&name) {
                                let v = wlan_enabled_value(&name,&value);
                                let e = verdicts.entry((serial,idx)).or_insert(v);
                                if name.ends_with(".Enable") { *e = v; }
                            }
                        }
                    }
                }
                if let Ok(tx) = conn.transaction() {
                    let _ = tx.execute(
                        "UPDATE wifi_associations SET enabled=-1 WHERE ssid!=''", []);
                    if let Ok(mut up) = tx.prepare(
                        "UPDATE wifi_associations SET enabled=?3
                         WHERE serial=?1 AND wlan_index=?2") {
                        for ((serial,idx),v) in &verdicts {
                            let _ = up.execute(params![serial, idx, v]);
                        }
                    }
                    let _ = tx.execute(
                        "INSERT OR REPLACE INTO settings(key,value)
                         VALUES('wifi_enabled_fix_v1','1')", []);
                    let _ = tx.commit();
                }
            }
        }
        // Perbaiki RX tersimpan salah skala dari parameter mentah
        // (audit 2026-12-18): dashboard/stats/laporan membaca kolom
        // devices.rx_power, bukan enrichment daftar, jadi nilai lama
        // besar palsu harus dibetulkan di sumbernya. Konsensus
        // antar-jalur yang sama dengan daftar; RX OLT SNMP tidak
        // ditimpa. Riwayat RX yang jauh lebih besar dari nilai
        // terkoreksi (sampel salah skala lama) dibuang agar grafik
        // tidak lagi menampilkan redaman besar yang tidak nyata.
        {
            let mut conn = self.lock_conn();
            let mut devs: Vec<(String, String, String, String, String)> = Vec::new();
            if let Ok(mut st) = conn.prepare(
                "SELECT serial,COALESCE(product_class,''),COALESCE(manufacturer,''),
                        COALESCE(profile,''),COALESCE(rx_source,'') FROM devices") {
                if let Ok(rows) = st.query_map([], |r| Ok((
                    r.get::<_,String>(0)?, r.get::<_,String>(1)?,
                    r.get::<_,String>(2)?, r.get::<_,String>(3)?,
                    r.get::<_,String>(4)?))) {
                    devs = rows.flatten().collect();
                }
            }
            let mut raw: std::collections::HashMap<String, Vec<(String,String,i64)>> =
                Default::default();
            if let Ok(mut st) = conn.prepare(
                "SELECT serial,name,value,updated_at FROM device_params
                 WHERE leaf IN ('RXPower','RxPower','RXOpticalPower','RxOpticalPower',
                                'OpticalRXPower','OpticalSignalLevel','ReceivePower',
                                'ReceivedPower','OpticalPower')") {
                if let Ok(rows) = st.query_map([], |r| Ok((
                    r.get::<_,String>(0)?, r.get::<_,String>(1)?,
                    r.get::<_,String>(2)?, r.get::<_,i64>(3)?))) {
                    for (ser, name, value, upd) in rows.flatten() {
                        let leaf = name.rsplit('.').next().unwrap_or("");
                        if leaf == "OpticalPower"
                            && !name.contains("WANCommonInterfaceConfig") { continue; }
                        raw.entry(ser).or_default().push((name, value, upd));
                    }
                }
            }
            let mut fixes: Vec<(String, f64)> = Vec::new();
            for (serial, model, manuf, prof, source) in &devs {
                if source == "OLT SNMP" { continue; }
                let Some(cands) = raw.get(serial) else { continue };
                let profile = crate::vendor::profile_by_name(prof)
                    .unwrap_or_else(|| crate::vendor::profile_for(model, manuf));
                let freshest = cands.iter().map(|c| c.2).max().unwrap_or(0);
                let pairs: Vec<(usize, f64)> = cands.iter()
                    .filter(|c| freshest - c.2 <= 86400)
                    .filter_map(|(name, value, _)| {
                        normalize_optical_path("rx_power", value, profile.name, name)
                            .map(|v| (rx_path_rank(profile, name), v))
                    }).collect();
                if let Some(v) = pick_rx_candidate(&pairs) {
                    fixes.push((serial.clone(), v));
                }
            }
            if !fixes.is_empty() {
                if let Ok(tx) = conn.transaction() {
                    if let Ok(mut up) = tx.prepare(
                        "UPDATE devices SET rx_power=?2 WHERE serial=?1") {
                        for (serial, v) in &fixes {
                            let _ = up.execute(params![serial, v]);
                        }
                    }
                    if let Ok(mut del) = tx.prepare(
                        "DELETE FROM rx_history WHERE serial=?1 AND rx_power < ?2 - 8.0") {
                        for (serial, v) in &fixes {
                            if *v >= -28.0 { let _ = del.execute(params![serial, v]); }
                        }
                    }
                    let _ = tx.commit();
                }
            }
        }
        // Snapshot daftar lama bisa basi sesudah migrasi.
        if let Ok(mut c) = self.list_cache.lock() { *c = None; }
    }

    pub fn list_olt_devices(&self) -> Vec<Value> {
        let conn=self.lock_conn();
        let mut out=Vec::new();
        if let Ok(mut st)=conn.prepare("SELECT id,name,model,host,port,location,enabled,community,pon_count,onu_total,onu_online,last_poll,last_error,pon_capacity,sys_descr,sys_name,sys_uptime_sec,firmware,last_latency_ms FROM olt_devices ORDER BY id") {
            if let Ok(rows)=st.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,"host":r.get::<_,String>(3)?,"port":r.get::<_,i64>(4)?,"location":r.get::<_,String>(5)?,"enabled":r.get::<_,i64>(6)?!=0,"community_set":!r.get::<_,String>(7)?.is_empty(),"pon_count":r.get::<_,i64>(8)?,"onu_total":r.get::<_,i64>(9)?,"onu_online":r.get::<_,i64>(10)?,"last_poll":r.get::<_,i64>(11)?,"last_error":r.get::<_,String>(12)?,"pon_capacity":r.get::<_,i64>(13)?,"sys_descr":r.get::<_,String>(14)?,"sys_name":r.get::<_,String>(15)?,"sys_uptime_sec":r.get::<_,i64>(16)?,"firmware":r.get::<_,String>(17)?,"last_latency_ms":r.get::<_,i64>(18)?}))) { out=rows.flatten().collect(); }
        }
        // Koordinat ODP untuk jarak ONU-ODP (haversine, hanya bila
        // koordinat ONU dan ODP sama-sama terisi; tidak dikarang).
        let mut odp_coord: std::collections::HashMap<String,(f64,f64)> = Default::default();
        if let Ok(mut st)=conn.prepare("SELECT name,latitude,longitude FROM odp WHERE latitude IS NOT NULL AND longitude IS NOT NULL") {
            if let Ok(rows)=st.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,f64>(1)?,r.get::<_,f64>(2)?))) {
                for (n,a,b) in rows.flatten(){ odp_coord.insert(n,(a,b)); }
            }
        }
        for o in out.iter_mut() {
            let id=o["id"].as_i64().unwrap_or(0);
            let cap=o["pon_capacity"].as_i64().unwrap_or(64).max(1);
            let pon_count=o["pon_count"].as_i64().unwrap_or(0);
            // Detail per PON + kapasitas (terpakai/sisa/persen/penuh).
            let mut by_port: std::collections::HashMap<i64,(i64,i64,i64)> = Default::default();
            if let Ok(mut st)=conn.prepare("SELECT port,COUNT(*),SUM(status='online'),SUM(CASE WHEN rx_power IS NOT NULL AND rx_power<=-28 THEN 1 ELSE 0 END) FROM olt_onus WHERE olt_id=?1 AND port>0 GROUP BY port") {
                if let Ok(rows)=st.query_map(params![id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))) {
                    for (port,t,on,crit) in rows.flatten(){ by_port.insert(port,(t,on,crit)); }
                }
            }
            let ports: Vec<Value> = (1..=pon_count).map(|port|{
                let (total,online,crit)=by_port.get(&port).copied().unwrap_or((0,0,0));
                json!({"port":port,"total":total,"online":online,"offline":total-online,
                    "rx_critical":crit,"capacity":cap,"free":(cap-total).max(0),
                    "percent":(total as f64*100.0/cap as f64*10.0).round()/10.0,
                    "full":total>=cap})
            }).collect();
            o["ports"]=json!(ports);
            // Interface SNMP: PON/uplink, status, speed, trafik, error, SFP.
            let mut ifaces=Vec::new();
            if let Ok(mut st)=conn.prepare("SELECT if_index,name,kind,oper_status,speed_mbps,in_octets,out_octets,in_errors,out_errors,sfp_temp_c,sfp_rx,sfp_tx,updated_at FROM olt_ports WHERE olt_id=?1 ORDER BY kind,name") {
                if let Ok(rows)=st.query_map(params![id],|r|Ok(json!({"if_index":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,"oper_status":r.get::<_,i64>(3)?,"up":r.get::<_,i64>(3)?==1,"speed_mbps":r.get::<_,i64>(4)?,"in_octets":r.get::<_,i64>(5)?,"out_octets":r.get::<_,i64>(6)?,"in_errors":r.get::<_,i64>(7)?,"out_errors":r.get::<_,i64>(8)?,"sfp_temp_c":r.get::<_,Option<f64>>(9)?,"sfp_rx":r.get::<_,Option<f64>>(10)?,"sfp_tx":r.get::<_,Option<f64>>(11)?,"updated_at":r.get::<_,i64>(12)?}))) { ifaces=rows.flatten().collect(); }
            }
            o["interfaces"]=json!(ifaces);
            // ONU per PON + pelanggan/ODP/jarak ODP/jarak OLT.
            let mut onus=Vec::new();
            if let Ok(mut st)=conn.prepare("SELECT u.idx,u.mac,u.name,u.port,u.status,u.rx_power,u.tx_power,u.distance_m,u.serial,u.updated_at,COALESCE(d.name,''),COALESCE(d.pppoe_username,''),COALESCE(d.odp,''),d.latitude,d.longitude FROM olt_onus u LEFT JOIN devices d ON d.serial=u.serial AND u.serial!='' WHERE u.olt_id=?1 ORDER BY u.port,u.name,u.mac LIMIT 1000") {
                if let Ok(rows)=st.query_map(params![id],|r|Ok(json!({"idx":r.get::<_,String>(0)?,"mac":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"port":r.get::<_,i64>(3)?,"status":r.get::<_,String>(4)?,"rx_power":r.get::<_,Option<f64>>(5)?,"tx_power":r.get::<_,Option<f64>>(6)?,"distance_m":r.get::<_,Option<i64>>(7)?,"distance_olt_m":r.get::<_,Option<i64>>(7)?,"serial":r.get::<_,String>(8)?,"updated_at":r.get::<_,i64>(9)?,"customer":r.get::<_,String>(10)?,"pppoe_username":r.get::<_,String>(11)?,"odp":r.get::<_,String>(12)?,"_lat":r.get::<_,Option<f64>>(13)?,"_lon":r.get::<_,Option<f64>>(14)?}))) { onus=rows.flatten().collect(); }
            }
            for u in onus.iter_mut() {
                let odp=u["odp"].as_str().unwrap_or("").to_string();
                u["distance_odp_m"]=match (u["_lat"].as_f64(),u["_lon"].as_f64(),odp_coord.get(&odp)) {
                    (Some(a),Some(b),Some(&(c,d))) => json!(haversine_m(a,b,c,d)),
                    _ => Value::Null,
                };
                u["registered"]=json!(!u["serial"].as_str().unwrap_or("").is_empty());
                if let Some(obj)=u.as_object_mut(){ obj.remove("_lat"); obj.remove("_lon"); }
            }
            let unregistered: Vec<Value> = onus.iter().filter(|u|u["registered"]!=true).cloned().collect();
            o["unregistered"]=json!(unregistered);
            o["unregistered_total"]=json!(unregistered.len());
            // Alarm OLT/LOS dari data asli poll terakhir.
            let mut alarms=Vec::new();
            let err=o["last_error"].as_str().unwrap_or("").to_string();
            if o["enabled"]==true && !err.is_empty() {
                alarms.push(json!({"severity":"critical","type":"olt_unreachable","message":format!("OLT tidak menjawab SNMP: {}",err)}));
            }
            for port in 1..=pon_count {
                let (total,online,_)=by_port.get(&port).copied().unwrap_or((0,0,0));
                let off=total-online;
                if total>0 && off>0 {
                    alarms.push(json!({"severity":if off>=5{"critical"}else{"warning"},"type":"los","port":port,
                        "message":format!("PON {}: {} ONU offline/LOS dari {}",port,off,total)}));
                }
                if total>=cap {
                    alarms.push(json!({"severity":"warning","type":"pon_full","port":port,
                        "message":format!("PON {} penuh {}/{}",port,total,cap)}));
                }
            }
            let crit_rx=onus.iter().filter(|u|u["rx_power"].as_f64().map(|v|v<=-28.0).unwrap_or(false)).count();
            if crit_rx>0 { alarms.push(json!({"severity":"critical","type":"rx_critical","message":format!("{} ONU RX kritis (≤ -28 dB) dari OLT",crit_rx)})); }
            if !unregistered.is_empty() { alarms.push(json!({"severity":"warning","type":"unregistered","message":format!("{} ONU di OLT belum terdaftar/cocok modem ACS",unregistered.len())})); }
            o["alarms"]=json!(alarms);
            o["reachable"]=json!(o["last_poll"].as_i64().unwrap_or(0)>0 && err.is_empty());
            // Histori poll + trafik (grafik) dan laporan 24 jam.
            let mut history=Vec::new();
            if let Ok(mut st)=conn.prepare("SELECT created_at,reachable,onu_total,onu_online,pon_count,traffic_in_bps,traffic_out_bps,error FROM olt_history WHERE olt_id=?1 ORDER BY created_at DESC LIMIT 288") {
                if let Ok(rows)=st.query_map(params![id],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"reachable":r.get::<_,i64>(1)?!=0,"onu_total":r.get::<_,i64>(2)?,"onu_online":r.get::<_,i64>(3)?,"pon_count":r.get::<_,i64>(4)?,"traffic_in_bps":r.get::<_,Option<i64>>(5)?,"traffic_out_bps":r.get::<_,Option<i64>>(6)?,"error":r.get::<_,String>(7)?}))) { history=rows.flatten().collect(); }
            }
            history.reverse();
            let since=now_unix()-86400;
            let day: Vec<&Value> = history.iter().filter(|h|h["at"].as_i64().unwrap_or(0)>=since).collect();
            let ok_polls=day.iter().filter(|h|h["reachable"]==true).count();
            o["report_24h"]=json!({"polls":day.len(),"reachable_polls":ok_polls,
                "availability_percent":if day.is_empty(){Value::Null}else{json!((ok_polls as f64*100.0/day.len() as f64*10.0).round()/10.0)},
                "onu_online_max":day.iter().filter_map(|h|h["onu_online"].as_i64()).max(),
                "onu_online_min":day.iter().filter(|h|h["reachable"]==true).filter_map(|h|h["onu_online"].as_i64()).min(),
                "traffic_in_bps_max":day.iter().filter_map(|h|h["traffic_in_bps"].as_i64()).max(),
                "traffic_out_bps_max":day.iter().filter_map(|h|h["traffic_out_bps"].as_i64()).max()});
            o["history"]=json!(history);
            o["onus"]=json!(onus);
        }
        out
    }
    pub fn upsert_olt_device(&self,id:i64,name:&str,model:&str,host:&str,port:i64,community:&str,location:&str,enabled:bool,pon_capacity:i64)->bool{
        if name.trim().is_empty()||host.trim().is_empty()||!(1..=65535).contains(&port)||!(1..=256).contains(&pon_capacity){return false;}
        let conn=self.lock_conn();
        if id>0 {
            if community.is_empty() {
                conn.execute("UPDATE olt_devices SET name=?2,model=?3,host=?4,port=?5,location=?6,enabled=?7,pon_capacity=?8 WHERE id=?1",params![id,name.trim(),model.trim(),host.trim(),port,location.trim(),enabled as i64,pon_capacity]).map(|n|n>0).unwrap_or(false)
            } else {
                conn.execute("UPDATE olt_devices SET name=?2,model=?3,host=?4,port=?5,community=?6,location=?7,enabled=?8,pon_capacity=?9 WHERE id=?1",params![id,name.trim(),model.trim(),host.trim(),port,community,location.trim(),enabled as i64,pon_capacity]).map(|n|n>0).unwrap_or(false)
            }
        } else {
            conn.execute("INSERT INTO olt_devices(name,model,host,port,community,location,enabled,created_at,pon_capacity) VALUES(?1,?2,?3,?4,?5,?6,?7,strftime('%s','now'),?8)",params![name.trim(),model.trim(),host.trim(),port,community,location.trim(),enabled as i64,pon_capacity]).is_ok()
        }
    }
    pub fn set_olt_host(&self,id:i64,host:&str){let conn=self.lock_conn();let _=conn.execute("UPDATE olt_devices SET host=?2 WHERE id=?1",params![id,host]);}
    pub fn save_olt_system(&self,id:i64,sys_descr:&str,sys_name:&str,uptime_sec:i64,latency_ms:i64){
        if id<=0{return;}
        // Firmware: potongan versi dari sysDescr bila ada, jujur kosong bila tidak.
        let firmware=sys_descr.split_whitespace().find(|w|{
            let w=w.trim_matches(|c:char|!c.is_ascii_alphanumeric()&&c!='.'&&c!='-'&&c!='_');
            w.chars().filter(|c|*c=='.').count()>=2 && w.chars().next().map(|c|c.is_ascii_digit()).unwrap_or(false)
        }).unwrap_or("").trim_matches(|c:char|!c.is_ascii_alphanumeric()&&c!='.'&&c!='-'&&c!='_').to_string();
        let conn=self.lock_conn();
        let _=conn.execute("UPDATE olt_devices SET sys_descr=?2,sys_name=?3,sys_uptime_sec=?4,firmware=CASE WHEN ?5!='' THEN ?5 ELSE firmware END,last_latency_ms=?6 WHERE id=?1",
            params![id,sys_descr,sys_name,uptime_sec,firmware,latency_ms]);
    }
    pub fn save_olt_ports(&self,id:i64,ports:&[Value]){
        if id<=0{return;}
        let conn=self.lock_conn();let now=now_unix();
        // Trafik bps dari selisih counter interface vs poll sebelumnya.
        let (mut prev_in,mut prev_out,mut prev_at)=(0i64,0i64,0i64);
        if let Ok(mut st)=conn.prepare("SELECT COALESCE(SUM(in_octets),0),COALESCE(SUM(out_octets),0),COALESCE(MAX(updated_at),0) FROM olt_ports WHERE olt_id=?1") {
            if let Ok(r)=st.query_row(params![id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))) { prev_in=r.0;prev_out=r.1;prev_at=r.2; }
        }
        let _=conn.execute("DELETE FROM olt_ports WHERE olt_id=?1",params![id]);
        let (mut tot_in,mut tot_out)=(0i64,0i64);
        for p in ports {
            tot_in+=p["in_octets"].as_i64().unwrap_or(0); tot_out+=p["out_octets"].as_i64().unwrap_or(0);
            let _=conn.execute("INSERT OR REPLACE INTO olt_ports(olt_id,if_index,name,kind,oper_status,speed_mbps,in_octets,out_octets,in_errors,out_errors,sfp_temp_c,sfp_rx,sfp_tx,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                params![id,p["if_index"].as_str().unwrap_or(""),p["name"].as_str().unwrap_or(""),p["kind"].as_str().unwrap_or("other"),
                p["oper_status"].as_i64().unwrap_or(0),p["speed_mbps"].as_i64().unwrap_or(0),
                p["in_octets"].as_i64().unwrap_or(0),p["out_octets"].as_i64().unwrap_or(0),
                p["in_errors"].as_i64().unwrap_or(0),p["out_errors"].as_i64().unwrap_or(0),
                p["sfp_temp_c"].as_f64(),p["sfp_rx"].as_f64(),p["sfp_tx"].as_f64(),now]);
        }
        if prev_at>0 && now>prev_at && tot_in>=prev_in && tot_out>=prev_out {
            let dt=(now-prev_at).max(1);
            let _=conn.execute("UPDATE olt_history SET traffic_in_bps=?2,traffic_out_bps=?3 WHERE id=(SELECT MAX(id) FROM olt_history WHERE olt_id=?1)",
                params![id,(tot_in-prev_in)*8/dt,(tot_out-prev_out)*8/dt]);
        }
    }
    pub fn delete_olt_device(&self,id:i64)->bool{let conn=self.lock_conn();let _=conn.execute("DELETE FROM olt_onus WHERE olt_id=?1",params![id]);let _=conn.execute("DELETE FROM olt_ports WHERE olt_id=?1",params![id]);let _=conn.execute("DELETE FROM olt_history WHERE olt_id=?1",params![id]);conn.execute("DELETE FROM olt_devices WHERE id=?1",params![id]).map(|n|n>0).unwrap_or(false)}
    pub fn olt_snmp_devices(&self)->Vec<(i64,String,u16,String)>{
        let conn=self.lock_conn();let mut out=Vec::new();
        if let Ok(mut st)=conn.prepare("SELECT id,host,port,community FROM olt_devices WHERE enabled=1 AND community!='' ORDER BY id") {
            if let Ok(rows)=st.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)? as u16,r.get::<_,String>(3)?))) { out=rows.flatten().collect(); }
        } out
    }
    pub fn olt_snmp_by_id(&self,id:i64)->Option<(String,u16,String)>{
        let conn=self.lock_conn();
        conn.query_row("SELECT host,port,community FROM olt_devices WHERE id=?1 AND community!=''",params![id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)? as u16,r.get::<_,String>(2)?))).ok()
    }
    pub fn first_olt_snmp(&self)->Option<(String,u16,String)>{
        self.olt_snmp_devices().into_iter().next().map(|(_,h,p,c)|(h,p,c))
    }
    /// Simpan hasil satu polling OLT: PON otomatis = port terbesar
    /// yang benar-benar terbaca (OLT 4 PON -> 4, 8 PON -> 8).
    /// Setiap poll dicatat ke histori (grafik/laporan/alarm).
    pub fn save_olt_poll(&self,olt_id:i64,onus:&[Value],error:&str){
        if olt_id<=0 { return; }
        let conn=self.lock_conn();let now=now_unix();
        if error.is_empty() {
            let _=conn.execute("DELETE FROM olt_onus WHERE olt_id=?1",params![olt_id]);
            for o in onus {
                let _=conn.execute("INSERT OR REPLACE INTO olt_onus(olt_id,idx,mac,name,port,status,rx_power,tx_power,distance_m,serial,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![olt_id,o["idx"].as_str().unwrap_or(""),o["mac"].as_str().unwrap_or(""),o["name"].as_str().unwrap_or(""),o["port"].as_i64().unwrap_or(0),o["status"].as_str().unwrap_or(""),o["rx_power"].as_f64(),o["tx_power"].as_f64(),o["distance_m"].as_i64(),o["serial"].as_str().unwrap_or(""),now]);
            }
            let pon=onus.iter().filter_map(|o|o["port"].as_i64()).max().unwrap_or(0);
            let online=onus.iter().filter(|o|o["status"]=="online").count() as i64;
            let _=conn.execute("UPDATE olt_devices SET pon_count=?2,onu_total=?3,onu_online=?4,last_poll=?5,last_error='' WHERE id=?1",
                params![olt_id,pon,onus.len() as i64,online,now]);
            let _=conn.execute("INSERT INTO olt_history(olt_id,created_at,reachable,onu_total,onu_online,pon_count) VALUES(?1,?2,1,?3,?4,?5)",
                params![olt_id,now,onus.len() as i64,online,pon]);
        } else {
            let _=conn.execute("UPDATE olt_devices SET last_poll=?2,last_error=?3 WHERE id=?1",params![olt_id,now,error]);
            let _=conn.execute("INSERT INTO olt_history(olt_id,created_at,reachable,error) VALUES(?1,?2,0,?3)",
                params![olt_id,now,error]);
        }
        // Histori dibatasi 30 hari agar DB STB tidak membengkak.
        let _=conn.execute("DELETE FROM olt_history WHERE olt_id=?1 AND created_at<?2",params![olt_id,now-30*86400]);
    }
    /// Gabung data ONU dari SNMP OLT HSGQ (cara KusumaVisionNMS:
    /// RX/status dari OLT, bukan TR-069) ke modem by MAC/serial.
    pub fn apply_olt_onu(&self, mac: &str, name: &str, status: i64,
                         port: i64, rx: Option<f64>, tx: Option<f64>,
                         distance: Option<i64>) -> Option<String> {
        let norm = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>().to_ascii_uppercase();
        let macn = norm(mac);
        if macn.len() < 8 { return None; }
        let conn = self.lock_conn();
        let serial: Option<String> = conn.query_row(
            "SELECT serial FROM devices WHERE
             REPLACE(REPLACE(UPPER(COALESCE(mac_address,'')),':',''),'-','')=?1
             OR UPPER(serial) LIKE '%'||?1||'%' OR UPPER(COALESCE(device_serial,'')) LIKE '%'||?1||'%'
             LIMIT 1", params![macn], |r| r.get(0)).optional().ok().flatten();
        let Some(serial) = serial else { return None };
        let _ = conn.execute(
            "UPDATE devices SET olt_port=?2, olt_status=?3, distance_m=COALESCE(?4,distance_m),
             rx_power=COALESCE(?5,rx_power), tx_power=COALESCE(?6,tx_power),
             rx_source=CASE WHEN ?5 IS NOT NULL THEN 'OLT SNMP' ELSE rx_source END,
             mac_address=COALESCE(mac_address,?7) WHERE serial=?1",
            params![serial, port, if status==1 {"online"} else {"offline"},
                    distance, rx, tx, mac]);
        if let Some(v) = rx {
            let _ = conn.execute(
                "INSERT INTO rx_history(serial,rx_power,created_at) VALUES(?1,?2,?3)",
                params![serial, v, now_unix()]);
        }
        let _ = name;
        Some(serial)
    }
    pub fn audit(&self, actor: &str, action: &str, serial: &str, detail: &str) {
        // Dedupe spam fault: entri sama per modem maks 1 per 10 menit.
        if action.contains("fault") {
            if let Ok(conn) = self.conn.lock() {
                let recent: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM audit_log WHERE action=?1 AND serial=?2 AND detail=?3 AND created_at>=?4",
                    params![action, serial, detail, now_unix()-600], |r| r.get(0)).unwrap_or(0);
                if recent > 0 { return; }
            }
        }
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO audit_log(actor,action,serial,detail,created_at) VALUES(?1,?2,?3,?4,?5)",
                params![actor, action, serial, detail, now_unix()],
            );
        }
    }

    /// Upsert dari Inform + simpan parameter mentah + petakan kolom dikenal.
    pub fn upsert_inform(
        &self,
        manufacturer: &str,
        oui: &str,
        product_class: &str,
        serial: &str,
        profile_name: &str,
        events: &[String],
        remote_ip: &str,
        params_list: &[(String, String)],
        profile: &crate::vendor::Profile,
    ) -> rusqlite::Result<()> {
        let now = now_unix();
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO devices(serial,manufacturer,oui,product_class,profile,last_inform,last_event,remote_ip,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?6,?6)
             ON CONFLICT(serial) DO UPDATE SET
               manufacturer=excluded.manufacturer, oui=excluded.oui,
               product_class=excluded.product_class, profile=excluded.profile,
               last_inform=excluded.last_inform, last_event=excluded.last_event,
               remote_ip=excluded.remote_ip, updated_at=excluded.updated_at",
            params![serial, manufacturer, oui, product_class, profile_name, now, events.join(","), remote_ip],
        )?;
        apply_params_tx(&tx, serial, params_list, profile, now)?;
        tx.commit()
    }

    /// Catat Inform apa pun yang terjadi sesudahnya (tugas fault/pending
    /// tidak boleh menghapus bukti modem pernah inform). Sekalian pastikan
    /// last_inform terbarui walau upsert parameter gagal.
    /// True bila cek otomatis `key` untuk modem ini boleh jalan lagi
    /// (maks 1x/5 menit per modem). Inform tetap dicatat tiap 60
    /// detik; yang di-throttle hanya query cek summon/CR berulang.
    fn auto_check_due(&self, key: &str, serial: &str) -> bool {
        // Summon pemulihan boleh dicek tiap menit (sweep 60 dtk);
        // throttle 5 menit lama membuat RX/SSID sisa menunggu lama
        // padahal modem inform tiap 60 detik. CR tetap 5 menit.
        let window: i64 = if key == "summon" { 60 } else { 300 };
        let now = now_unix();
        if let Ok(mut m) = self.auto_check.lock() {
            let k = format!("{}:{}", key, serial);
            if m.get(&k).map(|t| now - *t < window).unwrap_or(false) { return false; }
            m.insert(k, now);
            if m.len() > 4096 { m.retain(|_, t| now - *t < 3600); }
            return true;
        }
        true
    }

    pub fn record_inform(&self, serial: &str, product_class: &str,
                         events: &[String], remote_ip: &str) {
        let now = now_unix();
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO devices(serial,product_class,last_inform,last_event,remote_ip,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?3,?3)
                 ON CONFLICT(serial) DO UPDATE SET last_inform=excluded.last_inform,
                   last_event=excluded.last_event, remote_ip=excluded.remote_ip,
                   updated_at=excluded.updated_at",
                params![serial, product_class, now, events.join(","), remote_ip]);
            let _ = conn.execute(
                "INSERT INTO inform_log(serial,event,remote_ip,created_at) VALUES(?1,?2,?3,?4)",
                params![serial, events.join(","), remote_ip, now]);
            // Prune inform_log cukup 1x/jam, bukan tiap inform
            // (227 modem x 1/menit = DELETE terus-menerus di lock sama).
            {
                use std::sync::atomic::{AtomicI64, Ordering};
                static LAST_PRUNE: AtomicI64 = AtomicI64::new(0);
                if now - LAST_PRUNE.load(Ordering::Relaxed) > 3600 {
                    LAST_PRUNE.store(now, Ordering::Relaxed);
                    let _ = conn.execute(
                        "DELETE FROM inform_log WHERE created_at < ?1", params![now - 7*86400]);
                }
            }
            // Sampel RX tiap inform (maks 1/10 menit) agar Riwayat RX
            // 24 jam benar-benar jalan, bukan garis datar 7 sampel.
            let _ = conn.execute(
                "INSERT INTO rx_history(serial,rx_power,created_at)
                 SELECT serial,rx_power,?2 FROM devices
                 WHERE serial=?1 AND rx_power IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM rx_history
                     WHERE serial=?1 AND created_at>=?2-600)",
                params![serial, now]);
        }
    }

    pub fn inform_count_24h(&self) -> i64 {
        let conn = self.lock_conn();
        conn.query_row("SELECT COUNT(DISTINCT serial) FROM inform_log WHERE created_at>=?1",
            params![now_unix()-86400], |r| r.get(0)).unwrap_or(0)
    }

    pub fn apply_params(
        &self,
        serial: &str,
        params_list: &[(String, String)],
        profile: &crate::vendor::Profile,
    ) -> rusqlite::Result<()> {
        let now = now_unix();
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        apply_params_tx(&tx, serial, params_list, profile, now)?;
        tx.execute(
            "UPDATE devices SET updated_at=?2 WHERE serial=?1",
            params![serial, now],
        )?;
        tx.commit()
    }

    pub fn device_exists(&self, serial: &str) -> bool {
        let conn = self.lock_conn();
        conn.query_row("SELECT 1 FROM devices WHERE serial=?1", params![serial], |_| Ok(()))
            .optional()
            .map(|o| o.is_some())
            .unwrap_or(false)
    }

    pub fn device_profile_name(&self, serial: &str) -> Option<(String, String, String)> {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT product_class, manufacturer, profile FROM devices WHERE serial=?1",
            params![serial],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn create_task(
        &self,
        serial: &str,
        kind: &str,
        payload: &Value,
        created_by: &str,
    ) -> rusqlite::Result<i64> {
        let conn = self.lock_conn();
        // Dedupe: tugas terbuka identik tidak didobelkan.
        // Reboot perintah manusia/Billing harus jalan duluan, jangan
        // antre di belakang summon/refresh (prioritas 5/10) sampai
        // sesi CWMP habis — akar "test reboot tidak terreboot".
        let priority = match kind {
            "reboot" => 100, "factory_reset" => 90,
            // Portal/panel ganti SSID/password harus menyalip summon,
            // discovery, dan sinkron CR dalam sesi CWMP yang sama.
            "set_ssid" | "set_wifi_password" | "set_pppoe" | "set" => 80,
            _ => 0,
        };
        if let Ok(id) = conn.query_row(
            "SELECT id FROM tasks WHERE serial=?1 AND kind=?2 AND payload=?3 AND status IN ('pending','sent') ORDER BY id LIMIT 1",
            params![serial, kind, payload.to_string()], |r| r.get::<_, i64>(0)) {
            let _ = conn.execute(
                "UPDATE tasks SET priority=MAX(priority,?2) WHERE id=?1 AND status='pending'",
                params![id, priority]);
            return Ok(id);
        }
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority) VALUES(?1,?2,?3,'pending',?4,?5,?6)",
            params![serial, kind, payload.to_string(), created_by, now_unix(), priority],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Antrekan summon otomatis bila data detail perangkat masih kosong
    /// (perangkat baru, atau yang sudah inform sebelum fitur ini ada).
    /// Tidak dobel: dilewati bila ada tugas summon/get yang masih terbuka,
    /// dan diberi jeda 1 jam sesudah summon terakhir agar modem yang
    /// me-fault jalur tertentu tidak di-summon tiap inform (10 menit).
    /// Mengembalikan true bila tugas baru dibuat.
    pub fn ensure_auto_summon(&self, serial: &str) -> bool {
        self.ensure_auto_summon_optical(serial, true)
    }

    pub fn ensure_auto_summon_optical(&self, serial: &str, include_optical: bool) -> bool {
        self.ensure_auto_summon_force(serial, include_optical, false)
    }

    /// `force=true` untuk sweep pemulihan: throttle auto_check 60 dtk
    /// balapan dengan sweep 60 dtk + ensure dari handler Inform yang
    /// mengeset timer lebih dulu, sehingga sweep selalu kalah dan
    /// summon/CR tidak pernah jalan (RX/SSID mentok).
    pub fn ensure_auto_summon_force(&self, serial: &str, include_optical: bool,
                                    force: bool) -> bool {
        if !force && !self.auto_check_due("summon", serial) { return false; }
        let now = now_unix();
        let (detail_empty, pc, mf) = {
            let conn = self.lock_conn();
            let row = conn.query_row(
                "SELECT (rx_power IS NULL OR ssid_24 IS NULL OR pppoe_username IS NULL
                        OR temperature IS NULL OR uptime_sec IS NULL
                        OR (SELECT COUNT(*) FROM wifi_associations w
                            WHERE w.serial=devices.serial AND w.ssid!='') < 4),
                        product_class, manufacturer
                 FROM devices WHERE serial=?1",
                params![serial],
                |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
            );
            match row { Ok(v) => v, Err(_) => return false }
        };
        if !detail_empty {
            return false;
        }
        let (open, recent_done, rx_missing) = {
            let conn = self.lock_conn();
            let open: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                 AND status IN ('pending','sent')",
                params![serial], |r| r.get(0)).unwrap_or(0);
            let recent_done: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                 AND status='done' AND result NOT LIKE '%fault%' AND result NOT LIKE '%ditolak%' AND result NOT LIKE '%0 parameter%' AND finished_at >= ?2",
                params![serial, now - 3600], |r| r.get(0)).unwrap_or(0);
            let rx_missing: bool = conn.query_row(
                "SELECT rx_power IS NULL FROM devices WHERE serial=?1",
                params![serial], |r| r.get::<_, bool>(0)).unwrap_or(true);
            (open, recent_done, rx_missing)
        };
        let severe = rx_missing && {
            let conn = self.lock_conn();
            conn.query_row("SELECT pppoe_username IS NULL AND ssid_24 IS NULL FROM devices WHERE serial=?1",
                params![serial], |r| r.get::<_, bool>(0)).unwrap_or(false)
        };
        let mut made = 0;
        // Discovery/get daun terbuka wajib jalan sebelum summon baru:
        // summon 70 + continuation 69 menenggelamkan discover 68 di
        // sesi pendek, SSID HG 4/8 tidak pernah terbaca (120 belum
        // lengkap) dan summon berputar tiap 2 menit (load STB naik).
        let discover_open: i64 = { let conn = self.lock_conn();
            conn.query_row("SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('discover','get') AND status IN ('pending','sent')",
                params![serial], |r| r.get(0)).unwrap_or(0) };
        if open == 0 && discover_open == 0 && (recent_done == 0 || severe) {
            let profile = crate::vendor::profile_for(&pc, &mf);
            made += self.create_summon_groups(serial, profile, &pc, include_optical, "acs-auto");
        }
        // RX belum terbaca: temukan jalur optik asli modem lewat
        // GetParameterNames (segmen vendor tiap model beda dan kamus lama
        // hanya wildcard). Anti-dobel + jeda 1 jam sesudah discovery selesai.
        // Subtree WAN/WLAN di summon_groups sudah mengembalikan semua
        // parameter optik/SSID yang didukung; discovery terpisah tidak
        // perlu lagi (menghabiskan sesi CWMP).
        if rx_missing {
            made += self.ensure_discover(serial,
                "InternetGatewayDevice.WANDevice.1.");
        }
        // HG SSID 4/8: discovery nama WLAN asli modem (indeks yang
        // benar-benar ada), anti-dobel + jeda 1 jam di ensure_discover.
        // Discovery WLAN hanya bila SSID memang <4: discovery tiap
        // detail kosong (suhu/uptime) membuang sesi CWMP modem.
        let ssid_count: i64 = { let conn = self.lock_conn();
            conn.query_row("SELECT COUNT(*) FROM wifi_associations WHERE serial=?1 AND ssid!=''",
                params![serial], |r| r.get(0)).unwrap_or(0) };
        if ssid_count < 4 {
            made += self.ensure_discover(serial,
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.");
        }
        made > 0
    }

    /// Kunci profil per model untuk pembelajaran jalur ditolak.
    pub fn profile_key(profile_name: &str, product_class: &str) -> String {
        format!("{}|{}", profile_name, product_class.to_ascii_uppercase())
    }

    /// Jalur yang tidak boleh diminta lagi: ditolak perangkat ini sendiri,
    /// atau ditolak perangkat lain model+profil yang sama
    /// (profile_key memuat product_class; jalur sama tidak diulang).
    pub fn rejected_paths_for(&self, serial: &str, profile_key: &str) -> std::collections::HashSet<String> {
        let conn = self.lock_conn();
        let mut out = std::collections::HashSet::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT path FROM rejected_paths WHERE serial=?1
             UNION
             SELECT path FROM rejected_paths WHERE profile_key=?2
             GROUP BY path HAVING COUNT(DISTINCT serial) >= 3") {
            if let Ok(rows) = stmt.query_map(params![serial, profile_key], |r| r.get::<_, String>(0)) {
                for row in rows.flatten() {
                    // Daun SSID/Enable/TotalAssociations jangan pernah
                    // diracuni permanen: satu fault grup daun lama
                    // membuat SSID 4/8 HG/F670L hilang selamanya.
                    let seg: Vec<&str> = row.split('.').collect();
                    let wlan_leaf = seg.windows(2).any(|w| w[0]=="WLANConfiguration"
                        && w[1].parse::<i64>().is_ok())
                        && matches!(seg.last().copied().unwrap_or(""),
                            "SSID"|"Enable"|"TotalAssociations");
                    // Subtree perangkat terhubung jangan diracuni
                    // permanen per profil: satu modem fault Hosts./
                    // WLANConfiguration. membuat detail device semua
                    // modem semodel hilang selamanya di portal.
                    let connected_subtree = row.ends_with('.')
                        && (row.contains(".Hosts.") || row.contains("WLANConfiguration.")
                            || row.contains("AssociatedDevice")
                            || row.contains("WANDevice.") || row.contains("WANPPPConnection.")
                            || row.contains("WANConnectionDevice.")
                            || row.contains("InterfaceConfig."));
                    if !wlan_leaf && !connected_subtree { out.insert(row); }
                }
            }
        }
        out
    }

    pub fn record_rejected_path(&self, serial: &str, profile_key: &str, path: &str,
                                code: &str, string: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO rejected_paths(serial,profile_key,path,fault_code,fault_string,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(serial,path) DO UPDATE SET profile_key=excluded.profile_key,
                   fault_code=excluded.fault_code, fault_string=excluded.fault_string,
                   created_at=excluded.created_at",
                params![serial, profile_key, path, code, string, now_unix()]);
        }
    }

    /// Antrekan summon per kelompok (anti-fault 9005), membuang jalur yang
    /// sudah dipelajari ditolak. Anti-dobel per kelompok yang masih terbuka
    /// dengan isi jalur sama. Mengembalikan jumlah tugas dibuat.
    pub fn create_summon_groups(&self, serial: &str, profile: &crate::vendor::Profile,
                                product_class: &str, include_optical: bool,
                                created_by: &str) -> i64 {
        // Satu klik/auto = tepat SATU tugas summon per modem. Semua
        // subtree dalam satu payload; fault 9005 membelahnya saat
        // eksekusi. Cara lama 4 kelompok + 2 discovery tampil dobel
        // di riwayat (manual 2, acs-auto 4) dan mengunci antrean.
        {
            let conn = self.lock_conn();
            // Discover terbuka TIDAK memblokir summon: discovery
            // prioritas 1, summon 70 jalan duluan. Dulu discover
            // pending mengunci summon RX/SSID selamanya.
            let open: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                 AND status IN ('pending','sent')",
                params![serial], |r| r.get(0)).unwrap_or(0);
            if open > 0 { return 0; }
        }
        let key = Self::profile_key(profile.name, product_class);
        let rejected = self.rejected_paths_for(serial, &key);
        let mut paths: Vec<String> = profile.summon_paths(include_optical).into_iter()
            .filter(|x| !rejected.contains(x)).collect();
        paths.dedup();
        if paths.is_empty() { return 0; }
        let payload = json!({"kind": "summon", "group": "summon", "paths": paths,
                             "auto": created_by == "acs-auto"});
        let conn = self.lock_conn();
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority)
             VALUES(?1,'summon',?2,'pending',?3,?4,?5)",
            params![serial, payload.to_string(), created_by, now_unix(),
                    if created_by == "acs-auto" { 70 } else { 65 }])
            .map(|n| n as i64).unwrap_or(0)
    }

    /// Antrekan ulang sisa jalur kelompok sesudah fault 9005, prioritas
    /// tinggi agar dieksekusi dalam sesi CWMP yang sama.
    pub fn create_summon_retry(&self, serial: &str, group: &str, paths: &[String],
                               created_by: &str) -> bool {
        if paths.is_empty() { return false; }
        let payload = json!({"kind": "summon", "group": group, "paths": paths,
                             "retry": true, "auto": created_by == "acs-auto"});
        let conn = self.lock_conn();
        let open:i64=conn.query_row("SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='summon' AND payload=?2 AND status IN ('pending','sent')",
            params![serial,payload.to_string()],|r|r.get(0)).unwrap_or(0);
        if open>0{return false;}
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority)
             VALUES(?1,'summon',?2,'pending',?3,?4,69)",
            params![serial, payload.to_string(), created_by, now_unix()])
            .map(|n| n > 0).unwrap_or(false)
    }

    /// Antrekan GetParameterNames satu jalur parsial, anti-dobel dan
    /// jeda 1 jam sesudah discovery jalur sama selesai/gagal.
    pub fn ensure_discover(&self, serial: &str, path: &str) -> i64 {
        let payload = json!({"path": path, "next_level": true});
        let conn = self.lock_conn();
        let open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='discover'
             AND status IN ('pending','sent') AND payload=?2",
            params![serial, payload.to_string()], |r| r.get(0)).unwrap_or(0);
        if open > 0 { return 0; }
        let recent: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='discover'
             AND payload=?2 AND finished_at >= ?3",
            params![serial, payload.to_string(), now_unix() - 600], |r| r.get(0)).unwrap_or(0);
        if recent > 0 { return 0; }
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority)
             VALUES(?1,'discover',?2,'pending','acs-auto',?3,71)",
            params![serial, payload.to_string(), now_unix()])
            .map(|n| n as i64).unwrap_or(0)
    }

    pub fn wlan_indices(&self, serial: &str) -> std::collections::HashSet<i64> {
        let conn = self.lock_conn();
        let mut out = std::collections::HashSet::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name FROM param_names WHERE serial=?1 AND name LIKE '%WLANConfiguration.%'") {
            if let Ok(rows) = stmt.query_map(params![serial], |r| r.get::<_,String>(0)) {
                for n in rows.flatten() {
                    let seg: Vec<&str> = n.split('.').collect();
                    for w in seg.windows(2) {
                        if w[0]=="WLANConfiguration" {
                            if let Ok(i)=w[1].parse::<i64>() { out.insert(i); }
                        }
                    }
                }
            }
        }
        out
    }

    pub fn queue_discover(&self, serial: &str, path: &str) -> bool {
        let payload = json!({"path": path, "next_level": true});
        let conn = self.lock_conn();
        let open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='discover'
             AND status IN ('pending','sent') AND payload=?2",
            params![serial, payload.to_string()], |r| r.get(0)).unwrap_or(0);
        if open > 0 { return false; }
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority)
             VALUES(?1,'discover',?2,'pending','acs-auto',?3,71)",
            params![serial, payload.to_string(), now_unix()]).map(|n| n > 0).unwrap_or(false)
    }

    /// Simpan nama parameter hasil discovery; kembalikan jalur daun
    /// optik/SSID yang layak langsung di-Get dan objek anak yang layak
    /// di-discovery lebih dalam.
    pub fn record_param_names(&self, serial: &str, names: &[String]) -> (Vec<String>, Vec<String>) {
        let now = now_unix();
        {
            let conn = self.lock_conn();
            for n in names {
                let _ = conn.execute(
                    "INSERT INTO param_names(serial,name,updated_at) VALUES(?1,?2,?3)
                     ON CONFLICT(serial,name) DO UPDATE SET updated_at=excluded.updated_at",
                    params![serial, n, now]);
            }
        }
        let mut get_paths: Vec<String> = Vec::new();
        let mut deeper: Vec<String> = Vec::new();
        for n in names {
            let last = n.trim_end_matches('.').rsplit('.').next().unwrap_or("");
            let wlan_leaf = n.contains("WLANConfiguration.")
                && matches!(last, "SSID" | "Enable" | "TotalAssociations");
            if wlan_leaf || matches!(last, "RXPower" | "RxPower" | "TXPower" | "TxPower"
                        | "RXOpticalPower" | "TXOpticalPower" | "OpticalRXPower"
                        | "OpticalTXPower" | "RxOpticalPower" | "TxOpticalPower"
                        | "TransceiverTemperature" | "OpticalPower") {
                get_paths.push(n.clone());
            } else if n.ends_with('.') {
                let seg = n.trim_end_matches('.').rsplit('.').next().unwrap_or("");
                let up = seg.to_ascii_uppercase();
                if up.contains("PON") || up.contains("OPTIC") || up.starts_with("X_")
                    || seg.parse::<i64>().is_ok() && n.contains("WLANConfiguration") {
                    deeper.push(n.clone());
                }
            }
        }
        // Urut per daun lalu indeks: chunk WLAN sejenis (semua SSID
        // 1..8 satu RPC) bekerja; urutan leksikografis lama membuat
        // 1 RPC per daun, sesi habis sebelum SSID 4/8.
        get_paths.sort_by(|a, b| {
            let ka = (a.rsplit('.').next().unwrap_or(""), a.as_str());
            let kb = (b.rsplit('.').next().unwrap_or(""), b.as_str());
            ka.cmp(&kb)
        });
        get_paths.dedup();
        deeper.sort(); deeper.dedup();
        (get_paths, deeper)
    }

    /// Tugas sent yang tidak dijawab modem pada sesi sebelumnya:
    /// antrekan ulang yang aman (summon/get/set idempoten). Reboot tidak
    /// diulang otomatis. Dipanggil saat Inform baru masuk.
    pub fn requeue_stale_sent(&self, serial: &str) -> i64 {
        let conn = self.lock_conn();
        let n = conn.execute(
            "UPDATE tasks SET status='pending', sent_at=NULL
             WHERE serial=?1 AND status='sent' AND kind IN ('summon','get','discover','set','set_ssid','set_wifi_password','set_pppoe')",
            params![serial]).unwrap_or(0);
        let _ = conn.execute(
            "UPDATE tasks SET status='failed', result='timeout: modem inform lagi tanpa menjawab reboot',
             finished_at=?2 WHERE serial=?1 AND status='sent' AND kind='reboot'",
            params![serial, now_unix()]);
        n as i64
    }

    /// Korelasi cadangan tanpa cookie: perangkat dari IP sumber ini yang
    /// paling baru inform (jendela pendek, sesi CWMP berjalan segera
    /// sesudah Inform). IP bersama/NAT tetap berisiko; cookie tetap utama.
    pub fn serial_by_remote_ip(&self, ip: &str, within_sec: i64) -> Option<String> {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT serial FROM devices WHERE remote_ip=?1 AND last_inform >= ?2
             ORDER BY last_inform DESC LIMIT 1",
            params![ip, now_unix() - within_sec], |r| r.get(0))
            .optional().ok().flatten()
    }

    /// Korelasi respons/fault tanpa cookie: pemilik tugas sent terbaru
    /// dari IP sumber ini.
    pub fn sent_serial_by_remote_ip(&self, ip: &str) -> Option<String> {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT t.serial FROM tasks t JOIN devices d ON d.serial=t.serial
             WHERE t.status='sent' AND d.remote_ip=?1
             ORDER BY t.sent_at DESC, t.id DESC LIMIT 1",
            params![ip], |r| r.get(0))
            .optional().ok().flatten()
    }

    pub fn serial_by_unique_remote_ip(&self, ip: &str, within_sec: i64) -> Option<String> {
        let conn = self.lock_conn();
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM devices WHERE remote_ip=?1 AND last_inform>=?2",
            params![ip, now_unix()-within_sec], |r| r.get(0)).unwrap_or(0);
        if n != 1 { return None; }
        conn.query_row("SELECT serial FROM devices WHERE remote_ip=?1 AND last_inform>=?2",
            params![ip, now_unix()-within_sec], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn open_task_count(&self, serial: &str) -> i64 {
        let conn = self.lock_conn();
        conn.query_row("SELECT COUNT(*) FROM tasks WHERE serial=?1 AND status IN ('pending','sent')",
            params![serial], |r| r.get(0)).unwrap_or(0)
    }
    pub fn open_summon_count(&self, serial: &str) -> i64 {
        let conn = self.lock_conn();
        conn.query_row("SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get','discover') AND status IN ('pending','sent')",
            params![serial], |r| r.get(0)).unwrap_or(0)
    }
    /// Bersihkan antrean lama: duplikat payload sama, summon refresh
    /// lama berulang, dan pending >6 jam (bukti live 12 tugas Gobes
    /// Cell + refresh 5x mengunci summon baru selamanya).
    pub fn cleanup_duplicate_tasks(&self, serial: &str) -> i64 {
        let conn = self.lock_conn();
        let mut n = conn.execute(
            "DELETE FROM tasks WHERE serial=?1 AND status='pending' AND id NOT IN
             (SELECT MIN(id) FROM tasks WHERE serial=?1 AND status='pending'
              GROUP BY kind,payload)", params![serial]).unwrap_or(0);
        n += conn.execute(
            "UPDATE tasks SET status='failed',finished_at=?2,
             result='kedaluwarsa: antre >6 jam, dibersihkan agar summon baru jalan'
             WHERE serial=?1 AND status='pending' AND created_at<?3",
            params![serial, now_unix(), now_unix()-6*3600]).unwrap_or(0);
        // Gabung antrean summon lama (4 kelompok acs-auto / manual +
        // discovery) menjadi tepat satu tugas berisi gabungan jalur.
        let rows: Vec<(i64,String,String)> = {
            let mut out=Vec::new();
            if let Ok(mut st)=conn.prepare(
                "SELECT id,kind,payload FROM tasks WHERE serial=?1 AND status='pending'
                 AND kind IN ('summon','get','discover') ORDER BY id") {
                if let Ok(rs)=st.query_map(params![serial],|r|Ok((
                    r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))) {
                    out=rs.flatten().collect();
                }
            }
            out
        };
        if rows.len()>1 {
            let mut paths: Vec<String>=Vec::new();
            for (_,kind,payload) in &rows {
                if kind=="discover" { continue; }
                if let Ok(v)=serde_json::from_str::<Value>(payload) {
                    for k in ["paths","remaining"] {
                        if let Some(a)=v.get(k).and_then(|x|x.as_array()) {
                            paths.extend(a.iter().filter_map(|x|x.as_str().map(|y|y.to_string())));
                        }
                    }
                }
            }
            let mut seen=std::collections::HashSet::new(); paths.retain(|x| seen.insert(x.clone()));
            let keep=rows.iter().find(|(_,k,_)|k=="summon").map(|x|x.0).unwrap_or(rows[0].0);
            if !paths.is_empty() {
                let payload=json!({"kind":"summon","group":"summon","paths":paths,"merged":true});
                let _=conn.execute("UPDATE tasks SET kind='summon',payload=?2,priority=70 WHERE id=?1",
                    params![keep,payload.to_string()]);
            }
            for (id,kind,_) in &rows {
                if *id!=keep && kind=="summon" {
                    n += conn.execute("DELETE FROM tasks WHERE id=?1",params![id]).unwrap_or(0);
                }
            }
        }
        n as i64
    }
    pub fn cleanup_all_duplicate_tasks(&self) {
        let serials: Vec<String> = {
            let conn = self.lock_conn();
            let mut out = Vec::new();
            if let Ok(mut st) = conn.prepare(
                "SELECT DISTINCT serial FROM tasks WHERE status='pending'") {
                if let Ok(rows) = st.query_map([], |r| r.get::<_,String>(0)) {
                    out = rows.flatten().collect();
                }
            }
            out
        };
        for s in serials { self.cleanup_duplicate_tasks(&s); }
    }
    /// Ambil tugas pending tertua untuk perangkat dan tandai sent.
    pub fn next_task(&self, serial: &str) -> Option<(i64, String, Value)> {
        let conn = self.lock_conn();
        let row = conn
            .query_row(
                "SELECT id,kind,payload FROM tasks WHERE serial=?1 AND status='pending' ORDER BY priority DESC, id LIMIT 1",
                params![serial],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()?;
        let _ = conn.execute(
            "UPDATE tasks SET status='sent', sent_at=?2 WHERE id=?1",
            params![row.0, now_unix()],
        );
        let payload: Value = serde_json::from_str(&row.2).unwrap_or_else(|_| json!({}));
        Some((row.0, row.1, payload))
    }

    /// Tugas 'sent' tertua perangkat ini (untuk dicocokkan dengan respons).
    pub fn sent_task(&self, serial: &str) -> Option<(i64, String)> {
        self.sent_task_full(serial).map(|(id, kind, _, _)| (id, kind))
    }

    pub fn sent_task_full(&self, serial: &str) -> Option<(i64, String, Value, String)> {
        let conn = self.lock_conn();
        let row = conn.query_row(
            "SELECT id,kind,payload,created_by FROM tasks WHERE serial=?1 AND status='sent' ORDER BY id LIMIT 1",
            params![serial],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
        ).optional().ok().flatten()?;
        let payload: Value = serde_json::from_str(&row.2).unwrap_or_else(|_| json!({}));
        Some((row.0, row.1, payload, row.3))
    }

    pub fn finish_task(&self, id: i64, status: &str, result: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE tasks SET status=?2, result=?3, finished_at=?4 WHERE id=?1",
                params![id, status, result, now_unix()],
            );
        }
    }

    /// Lanjutkan tugas summon yang sama ke modul berikutnya
    /// (multi-RPC TR069-RUST): riwayat tetap SATU baris, bukan
    /// acs-auto 4x per modem.
    pub fn requeue_task_paths(&self, id: i64, payload: &Value, paths: &[String]) {
        let mut p = payload.clone();
        p["paths"] = json!(paths);
        if let Some(o) = p.as_object_mut() { o.remove("remaining"); }
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE tasks SET status='pending', payload=?2, priority=69, sent_at=NULL WHERE id=?1",
                params![id, p.to_string()]);
        }
    }
    pub fn update_task_payload(&self, id: i64, payload: &Value) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute("UPDATE tasks SET payload=?2 WHERE id=?1",
                params![id, payload.to_string()]);
        }
    }

    /// Semua serial (untuk NBI GenieACS Billing).
    pub fn all_serials(&self) -> Vec<String> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT serial FROM devices ORDER BY last_inform DESC LIMIT 5000") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    /// Parameter mentah satu modem (untuk format NBI GenieACS).
    pub fn device_params(&self, serial: &str) -> Vec<(String, String)> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT name,value FROM device_params WHERE serial=?1 ORDER BY name") {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    /// Detail device terhubung satu modem (untuk NBI portal Billing:
    /// AssociatedDevice/Hosts, bukan hanya jumlah).
    pub fn connected_devices_for(&self, serial: &str) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT mac,MAX(hostname),MAX(ip),MAX(interface),MAX(ssid_index),MAX(signal),MAX(updated_at) FROM connected_devices WHERE serial=?1 AND mac!='' GROUP BY UPPER(mac) ORDER BY hostname,mac") {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({"mac": r.get::<_, String>(0)?, "hostname": r.get::<_, String>(1)?,
                          "ip": r.get::<_, String>(2)?, "interface": r.get::<_, String>(3)?,
                          "ssid_index": r.get::<_, Option<i64>>(4)?, "signal": r.get::<_, String>(5)?,
                          "updated_at": r.get::<_, i64>(6)?}))
            }) { out = rows.flatten().collect(); }
        }
        out
    }

    /// Semua device terhubung sekaligus (batch NBI daftar Billing:
    /// projection Hosts.Host untuk 226 modem tidak boleh N+1).
    pub fn connected_devices_all(&self) -> std::collections::HashMap<String, Vec<Value>> {
        let conn = self.lock_conn();
        let mut out: std::collections::HashMap<String, Vec<Value>> = Default::default();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT serial,mac,MAX(hostname),MAX(ip),MAX(interface),MAX(ssid_index),MAX(signal),MAX(updated_at) FROM connected_devices WHERE mac!='' GROUP BY serial,UPPER(mac) ORDER BY serial,hostname,mac") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?,
                    json!({"mac": r.get::<_, String>(1)?, "hostname": r.get::<_, String>(2)?,
                           "ip": r.get::<_, String>(3)?, "interface": r.get::<_, String>(4)?,
                           "ssid_index": r.get::<_, Option<i64>>(5)?,
                           "signal": r.get::<_, String>(6)?,
                           "updated_at": r.get::<_, i64>(7)?})))
            }) {
                for row in rows.flatten() {
                    out.entry(row.0).or_default().push(row.1);
                }
            }
        }
        out
    }

    /// Hapus data satu modem dari ACS saja (panel Unconfigured /
    /// NBI): baris devices + parameter/tugas/riwayat ACS. Modem
    /// fisik tidak disentuh, tidak direset, tidak di-factory;
    /// modem yang masih mengarah ke ACS ini akan inform lagi dan
    /// muncul kembali sebagai data baru.
    pub fn delete_device(&self, serial: &str) -> bool {
        self.delete_devices(&[serial.to_string()]) == 1
    }

    /// Hapus banyak data modem ACS dalam satu transaksi (tandai
    /// satu-satu / hapus semua Unconfigured). Mengembalikan jumlah
    /// modem yang benar-benar terhapus.
    pub fn delete_devices(&self, serials: &[String]) -> usize {
        if serials.is_empty() { return 0; }
        let mut conn = self.lock_conn();
        let mut deleted = 0usize;
        if let Ok(tx) = conn.transaction() {
            for serial in serials {
                // Arsip dulu sebelum hapus (pulih otomatis saat inform).
                {
                    let cols = ["serial","manufacturer","oui","product_class","profile","firmware","last_inform","rx_power","tx_power","temperature","pppoe_username","pppoe_status","wan_ip","ssid_24","ssid_5","uptime_sec","name","tag","billing_customer_id","device_serial","mac_address","vlan_id","pon_mode","access_type","pppoe_uptime_sec","latitude","longitude","odp","connection_request_url","cr_username","cr_password","olt_port","olt_status","distance_m","rx_source"];
                    let mut dev = serde_json::Map::new();
                    if let Ok(mut st) = tx.prepare(&format!(
                        "SELECT {} FROM devices WHERE serial=?1", cols.join(","))) {
                        if let Ok(row) = st.query_row(params![serial], |r| {
                            let mut m = serde_json::Map::new();
                            for (i,c) in cols.iter().enumerate() {
                                let v: rusqlite::types::Value = r.get(i)?;
                                m.insert(c.to_string(), match v {
                                    rusqlite::types::Value::Null => Value::Null,
                                    rusqlite::types::Value::Integer(x) => json!(x),
                                    rusqlite::types::Value::Real(x) => json!(x),
                                    rusqlite::types::Value::Text(x) => json!(x),
                                    rusqlite::types::Value::Blob(_) => Value::Null,
                                });
                            }
                            Ok(m)
                        }) { dev = row; }
                    }
                    if !dev.is_empty() {
                        let params_list: Vec<Value> = tx.prepare(
                            "SELECT name,value,updated_at FROM device_params WHERE serial=?1")
                            .and_then(|mut st| st.query_map(params![serial],
                                |r| Ok(json!([r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,i64>(2)?])))
                                .map(|rows| rows.flatten().collect()))
                            .unwrap_or_default();
                        let wifi: Vec<Value> = tx.prepare(
                            "SELECT wlan_index,count,ssid,band,enabled,source,updated_at FROM wifi_associations WHERE serial=?1")
                            .and_then(|mut st| st.query_map(params![serial],
                                |r| Ok(json!([r.get::<_,i64>(0)?, r.get::<_,i64>(1)?, r.get::<_,String>(2)?, r.get::<_,String>(3)?, r.get::<_,i64>(4)?, r.get::<_,String>(5)?, r.get::<_,i64>(6)?])))
                                .map(|rows| rows.flatten().collect()))
                            .unwrap_or_default();
                        let payload = json!({"device": Value::Object(dev),
                            "params": params_list, "wifi": wifi});
                        let _ = tx.execute(
                            "INSERT OR REPLACE INTO deleted_archive(serial,payload,deleted_at)
                             VALUES(?1,?2,?3)",
                            params![serial, payload.to_string(), now_unix()]);
                    }
                }
                for table in ["device_params", "wifi_associations", "connected_devices",
                              "rx_history", "tasks", "rejected_paths", "param_names",
                              "inform_log"] {
                    let _ = tx.execute(
                        &format!("DELETE FROM {} WHERE serial=?1", table),
                        params![serial]);
                }
                // ONU OLT tetap ada di inventory OLT, hanya lepas pairing ACS.
                let _ = tx.execute(
                    "UPDATE olt_onus SET serial='' WHERE serial=?1", params![serial]);
                deleted += tx.execute(
                    "DELETE FROM devices WHERE serial=?1", params![serial])
                    .unwrap_or(0);
            }
            let _ = tx.commit();
        }
        if deleted > 0 {
            if let Ok(mut c) = self.list_cache.lock() { *c = None; }
        }
        deleted
    }

    /// Pulihkan arsip hapus bila modem inform lagi: kolom ringkasan,
    /// parameter mentah, dan SSID kembali, jadi RX/PPPoE/SSID tidak
    /// hilang sesudah hapus Unconfigured. True bila dipulihkan.
    pub fn restore_archived(&self, serial: &str) -> bool {
        let mut conn = self.lock_conn();
        let payload: Option<String> = conn.query_row(
            "SELECT payload FROM deleted_archive WHERE serial=?1",
            params![serial], |r| r.get(0)).optional().ok().flatten();
        let Some(payload) = payload else { return false };
        let Ok(v) = serde_json::from_str::<Value>(&payload) else { return false };
        let dev = &v["device"];
        if dev.is_null() { return false; }
        let Ok(tx) = conn.transaction() else { return false };
        let cols = ["manufacturer","oui","product_class","profile","firmware","rx_power","tx_power","temperature","pppoe_username","pppoe_status","wan_ip","ssid_24","ssid_5","uptime_sec","name","tag","billing_customer_id","device_serial","mac_address","vlan_id","pon_mode","access_type","pppoe_uptime_sec","latitude","longitude","odp","connection_request_url","cr_username","cr_password","olt_port","olt_status","distance_m","rx_source"];
        for c in cols {
            let val = &dev[c];
            if val.is_null() { continue; }
            let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1 AND ({} IS NULL OR {}='')", c, c, c);
            // Kolom numerik: syarat kosong teks tidak berlaku, pakai IS NULL saja.
            let sql = if matches!(c, "rx_power"|"tx_power"|"temperature"|"uptime_sec"|"pppoe_uptime_sec"|"latitude"|"longitude"|"olt_port"|"distance_m") {
                format!("UPDATE devices SET {}=?2 WHERE serial=?1 AND {} IS NULL", c, c)
            } else { sql };
            match val {
                Value::String(x) if !x.is_empty() => { let _ = tx.execute(&sql, params![serial, x]); }
                Value::Number(x) => {
                    if let Some(f) = x.as_f64() { let _ = tx.execute(&sql, params![serial, f]); }
                }
                _ => {}
            }
        }
        if let Some(arr) = v["params"].as_array() {
            for row in arr {
                if let (Some(n), Some(val)) = (row[0].as_str(), row[1].as_str()) {
                    let _ = tx.execute(
                        "INSERT OR IGNORE INTO device_params(serial,name,value,updated_at,leaf)
                         VALUES(?1,?2,?3,?4,?5)",
                        params![serial, n, val, row[2].as_i64().unwrap_or(0),
                                n.rsplit('.').next().unwrap_or("")]);
                }
            }
        }
        if let Some(arr) = v["wifi"].as_array() {
            for row in arr {
                let _ = tx.execute(
                    "INSERT OR IGNORE INTO wifi_associations(serial,wlan_index,count,ssid,band,enabled,source,updated_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![serial, row[0].as_i64().unwrap_or(0), row[1].as_i64().unwrap_or(0),
                            row[2].as_str().unwrap_or(""), row[3].as_str().unwrap_or(""),
                            row[4].as_i64().unwrap_or(-1), row[5].as_str().unwrap_or(""),
                            row[6].as_i64().unwrap_or(0)]);
            }
        }
        let _ = tx.execute("DELETE FROM deleted_archive WHERE serial=?1", params![serial]);
        let ok = tx.commit().is_ok();
        if ok { if let Ok(mut c) = self.list_cache.lock() { *c = None; } }
        ok
    }

    /// Kandidat pemulihan: modem online data kosong (RX/PPPoE/SSID
    /// hilang, mis. sesudah hapus massal) tanpa summon terbuka.
    pub fn recovery_candidates(&self, limit: i64) -> Vec<String> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut st) = conn.prepare(
            // SSID <4 wajib masuk: dulu hanya ssid_24 NULL, jadi
            // modem RX+PPPoE pulih tapi SSID baru 1-2 (132 belum
            // lengkap) tidak pernah di-sweep lagi.
            // Anti-starvation: modem yang summon-nya baru selesai
            // (<150 dtk, jeda recent_done di ensure) TIDAK menempati
            // slot kandidat — dulu urutan last_inform DESC membuat
            // 30 modem yang sama berputar di slot dan 100+ modem
            // SSID kosong lain tidak pernah kebagian summon.
            // Urutan inform terlama dulu agar semua bergiliran;
            // kasus parah (RX+PPPoE+SSID kosong) tetap didahulukan
            // dan tidak menunggu jeda.
            "SELECT serial FROM devices
             WHERE last_inform >= ?1
               AND (rx_power IS NULL OR pppoe_username IS NULL OR ssid_24 IS NULL
                    OR (SELECT COUNT(*) FROM wifi_associations w
                        WHERE w.serial=devices.serial AND w.ssid!='') < 4)
               AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.serial=devices.serial
                    AND t.kind IN ('summon','get') AND t.status IN ('pending','sent'))
               AND ((rx_power IS NULL AND pppoe_username IS NULL AND ssid_24 IS NULL)
                    OR NOT EXISTS (SELECT 1 FROM tasks t WHERE t.serial=devices.serial
                        AND t.kind IN ('summon','get') AND t.status='done' AND t.result NOT LIKE '%fault%' AND result NOT LIKE '%ditolak%' AND result NOT LIKE '%0 parameter%'
                        AND t.finished_at >= ?3))
             ORDER BY (rx_power IS NULL) DESC, (pppoe_username IS NULL) DESC,
                      last_inform ASC LIMIT ?2") {
            if let Ok(rows) = st.query_map(
                params![now_unix() - ONLINE_WINDOW_SEC, limit.clamp(1, 100),
                        now_unix() - 3600],
                |r| r.get::<_, String>(0)) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    /// Modem online dengan summon/get pending >3 menit: tugas dibuat
    /// handler Inform tetapi sesi tidak pernah men-dispatch (korelasi
    /// cookie/IP gagal) dan sweep tidak pernah CR karena kandidat
    /// mengecualikan tugas terbuka. Sweep CR daftar ini agar modem
    /// membuka sesi baru dan tugas jalan.
    pub fn stale_pending_summon(&self, limit: i64) -> Vec<String> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut st) = conn.prepare(
            "SELECT DISTINCT t.serial FROM tasks t
             JOIN devices d ON d.serial=t.serial
             WHERE t.kind IN ('summon','get') AND ((t.status='pending' AND t.created_at < ?1) OR (t.status='sent' AND COALESCE(t.sent_at,t.created_at) < ?1)) AND d.last_inform >= ?2
             ORDER BY t.created_at ASC LIMIT ?3") {
            if let Ok(rows) = st.query_map(
                params![now_unix() - 180, now_unix() - ONLINE_WINDOW_SEC,
                        limit.clamp(1, 100)],
                |r| r.get::<_, String>(0)) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    /// Tugas dengan prioritas (retry setParameterValues anti-fault).
    pub fn create_task_priority(&self, serial: &str, kind: &str, payload: &Value,
                                created_by: &str, priority: i64) -> rusqlite::Result<i64> {
        let conn = self.lock_conn();
        if let Ok(id)=conn.query_row("SELECT id FROM tasks WHERE serial=?1 AND kind=?2 AND payload=?3 AND status IN ('pending','sent') ORDER BY id LIMIT 1",
            params![serial,kind,payload.to_string()],|r|r.get::<_,i64>(0)){return Ok(id);}
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at,priority)
             VALUES(?1,?2,?3,'pending',?4,?5,?6)",
            params![serial, kind, payload.to_string(), created_by, now_unix(), priority])?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_devices(&self, query: &str) -> Vec<Value> {
        // Snapshot semua modem di-cache 4 detik: panel auto-refresh,
        // dashboard, dan polling NBI Billing yang bersamaan memakai
        // snapshot yang sama, bukan memindai DB bergantian di lock
        // yang sama dengan inform modem. Data inform 60 detik, jadi
        // basi maks 4 detik tidak terasa.
        if query.trim().is_empty() {
            // Modem baru/hapus membatalkan cache seketika (cek jumlah
            // murah), data modem lama basi maks 4 detik.
            let count: i64 = { let conn = self.lock_conn();
                conn.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
                    .unwrap_or(-1) };
            if let Ok(c) = self.list_cache.lock() {
                if let Some((at, n, v)) = &*c {
                    if *n == count
                        && at.elapsed() < std::time::Duration::from_secs(4) {
                        return v.clone();
                    }
                }
            }
            let v = self.list_devices_uncached(query);
            if let Ok(mut c) = self.list_cache.lock() {
                *c = Some((std::time::Instant::now(), count, v.clone()));
            }
            return v;
        }
        self.list_devices_uncached(query)
    }

    fn list_devices_uncached(&self, query: &str) -> Vec<Value> {
        let conn = self.lock_conn();
        // SSID voucher Imam bernama ...-VOC, bukan kata "voucher":
        // cari "voucher"/"voc" harus ketemu, bukan 0.
        let ql = query.trim().to_ascii_lowercase();
        // Nama penuh "IIS Susanti" harus ketemu PPPoE @NUS-IIS-SUSANTI:
        // kata dipisah dan pemisah -_@. dinormalkan, bukan LIKE frasa
        // persis yang selalu 0. Multi-kata: ambil semua lalu saring
        // token di Rust sesudah enrichment.
        let multiword = ql.split_whitespace().count() > 1;
        let sql_query = if multiword { "" } else { query };
        let like = if ql == "voucher" || ql == "voc" {
            "%vo%".to_string()
        } else if multiword { "%%".to_string() }
        else { format!("%{}%", query) };
        let mut stmt = match conn.prepare(
            "SELECT serial,manufacturer,product_class,profile,firmware,last_inform,rx_power,tx_power,temperature,pppoe_username,pppoe_status,wan_ip,ssid_24,ssid_5,uptime_sec,name,tag,billing_customer_id,device_serial,mac_address,vlan_id,pon_mode,access_type,pppoe_uptime_sec,(SELECT COALESCE(SUM(count),0) FROM wifi_associations w WHERE w.serial=devices.serial ),pppoe_previous,pppoe_changed_at,latitude,longitude,odp,created_at
             FROM devices
             WHERE (CASE WHEN EXISTS(SELECT 1 FROM devices e WHERE e.serial=?1) THEN serial=?1 ELSE (?1='' OR serial LIKE ?2 OR product_class LIKE ?2 OR pppoe_username LIKE ?2
                OR ssid_24 LIKE ?2 OR ssid_5 LIKE ?2 OR name LIKE ?2 OR tag LIKE ?2
                OR mac_address LIKE ?2 OR billing_customer_id LIKE ?2 OR wan_ip LIKE ?2
                OR EXISTS (SELECT 1 FROM wifi_associations w2 WHERE w2.serial=devices.serial AND w2.ssid LIKE ?2 )
                OR EXISTS (SELECT 1 FROM connected_devices c2 WHERE c2.serial=devices.serial
                           AND (c2.mac LIKE ?2 OR c2.hostname LIKE ?2 OR c2.ip LIKE ?2))) END)
             ORDER BY last_inform DESC LIMIT 500",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt.query_map(params![sql_query, like], |r| {
            Ok(json!({
                "serial": r.get::<_, String>(0)?,
                "manufacturer": r.get::<_, String>(1)?,
                "product_class": r.get::<_, String>(2)?,
                "profile": r.get::<_, String>(3)?,
                "firmware": r.get::<_, Option<String>>(4)?,
                "last_inform": r.get::<_, i64>(5)?,
                "online": now_unix() - r.get::<_, i64>(5)? <= ONLINE_WINDOW_SEC,
                "rx_power": r.get::<_, Option<f64>>(6)?,
                "tx_power": r.get::<_, Option<f64>>(7)?,
                "temperature": r.get::<_, Option<f64>>(8)?,
                "pppoe_username": r.get::<_, Option<String>>(9)?,
                "pppoe_status": r.get::<_, Option<String>>(10)?,
                "wan_ip": r.get::<_, Option<String>>(11)?,
                "ssid_24": r.get::<_, Option<String>>(12)?,
                "ssid_5": r.get::<_, Option<String>>(13)?,
                "uptime_sec": r.get::<_, Option<i64>>(14)?.filter(|v| *v > 0),
                "name": r.get::<_, String>(15)?,
                "tag": r.get::<_, String>(16)?,
                "billing_customer_id": r.get::<_, String>(17)?,
                "device_serial": r.get::<_, Option<String>>(18)?,
                "mac_address": r.get::<_, Option<String>>(19)?,
                "vlan_id": r.get::<_, Option<String>>(20)?,
                "pon_mode": r.get::<_, Option<String>>(21)?,
                "access_type": r.get::<_, Option<String>>(22)?,
                "pppoe_uptime_sec": r.get::<_, Option<i64>>(23)?.filter(|v| *v > 0),
                "wifi_clients_total": r.get::<_, i64>(24)?,
                "pppoe_previous": r.get::<_, Option<String>>(25)?,
                "pppoe_changed_at": r.get::<_, Option<i64>>(26)?,
                "latitude": r.get::<_, Option<f64>>(27)?,
                "longitude": r.get::<_, Option<f64>>(28)?,
                "odp": r.get::<_, String>(29)?,
                "created_at": r.get::<_, i64>(30)?,
            }))
        });
        let mut devices: Vec<Value> = match rows {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => return vec![],
        };
        // Enrichment hanya serial hasil pencarian, bukan semua modem:
        // detail/search 1 modem tidak boleh memindai data 227 modem.
        let serial_list: Vec<String> = devices.iter()
            .filter_map(|d| d["serial"].as_str().map(|x| x.to_string())).collect();
        let in_ph = if serial_list.is_empty() { "NULL".to_string() }
            else { vec!["?"; serial_list.len()].join(",") };
        let in_params: Vec<&dyn rusqlite::ToSql> = serial_list.iter()
            .map(|x| x as &dyn rusqlite::ToSql).collect();
        // Batch enrichment: 3 query untuk semua modem, bukan N+1 per
        // modem di bawah satu lock (akar search/dashboard timeout).
        let stale_hours:i64=conn.query_row("SELECT value FROM settings WHERE key='device_stale_hours'",[],|r|r.get::<_,String>(0)).ok().and_then(|v|v.parse().ok()).unwrap_or(24).clamp(1,720);
        let stale_before = now_unix() - stale_hours*3600;
        let mut ssid_map: std::collections::HashMap<String,Vec<Value>> = std::collections::HashMap::new();
        {
            let mut raw: std::collections::HashMap<String,std::collections::BTreeMap<i64,(String,i64,String,i64)>> = std::collections::HashMap::new();
            if let Ok(mut st)=conn.prepare(&format!("SELECT serial,wlan_index,ssid,count,band,enabled FROM wifi_associations WHERE ssid!='' AND serial IN ({}) ORDER BY serial,wlan_index", in_ph)){
                if let Ok(rows)=st.query_map(rusqlite::params_from_iter(in_params.iter().copied()),|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?))){
                    for (ser,idx,name,cnt,band,en) in rows.flatten(){ let n=name.trim().to_string(); if !n.is_empty()&&n!="."&&n!="-"{raw.entry(ser).or_default().insert(idx,(n,cnt,band,en));} }
                }
            }
            if let Ok(mut st)=conn.prepare(&format!("SELECT serial,name,value FROM device_params WHERE leaf='SSID' AND serial IN ({})", in_ph)){
                if let Ok(rows)=st.query_map(rusqlite::params_from_iter(in_params.iter().copied()),|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))){
                    for (ser,name,value) in rows.flatten(){ if let Some(idx)=crate::vendor::ssid_index(&name){ let n=value.trim().to_string(); if !n.is_empty()&&n!="."&&n!="-"{raw.entry(ser).or_default().entry(idx).or_insert((n,0,String::new(),-1));} } }
                }
            }
            for (ser,map) in raw { ssid_map.insert(ser, map.into_iter().map(|(idx,(name,cnt,stored,en))|{
                let band=if stored=="5"||stored=="2.4"{stored.as_str()}else{""};
                let label=if band.is_empty(){format!("SSID {}",idx)}else{format!("SSID {} ({} GHz)",idx,band.replace('.',","))};
                json!({"wlan_index":idx,"ssid":name,"enabled":if en==1{json!(true)}else if en==0{json!(false)}else{Value::Null},"label":label,"band":band,"clients":cnt,"slot":idx})
            }).collect()); }
        }
        let mut conn_map: std::collections::HashMap<String,(i64,i64,i64)> = std::collections::HashMap::new();
        if let Ok(mut st)=conn.prepare(&format!("SELECT serial,COUNT(DISTINCT CASE WHEN updated_at>=?1 THEN UPPER(mac) END),COUNT(DISTINCT CASE WHEN updated_at<?1 THEN UPPER(mac) END),COUNT(DISTINCT CASE WHEN ssid_index IS NOT NULL AND updated_at>=?1 THEN UPPER(mac) END) FROM connected_devices WHERE mac!='' AND serial IN ({}) GROUP BY serial",
            vec!["?"; serial_list.len()].iter().enumerate().map(|(i,_)| format!("?{}", i+2)).collect::<Vec<_>>().join(","))){
            let mut cp: Vec<&dyn rusqlite::ToSql> = vec![&stale_before];
            cp.extend(in_params.iter().copied());
            if let Ok(rows)=st.query_map(rusqlite::params_from_iter(cp),|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))){
                for (ser,a,b,c) in rows.flatten(){conn_map.insert(ser,(a,b,c));}
            }
        }
        let mut olt_map: std::collections::HashMap<String,(Option<i64>,Option<String>,Option<i64>,Option<String>)> = std::collections::HashMap::new();
        if let Ok(mut st)=conn.prepare(&format!("SELECT serial,olt_port,olt_status,distance_m,rx_source FROM devices WHERE serial IN ({})", in_ph)){
            if let Ok(rows)=st.query_map(rusqlite::params_from_iter(in_params.iter().copied()),|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<i64>>(3)?,r.get::<_,Option<String>>(4)?))){
                for (ser,a,b,c,d) in rows.flatten(){olt_map.insert(ser,(a,b,c,d));}
            }
        }
        // Pulihkan RX/PPPoE dari parameter mentah tersimpan: modem
        // yang sudah melaporkan tetapi kolomnya kosong/salah skala
        // (skala per jalur vendor) langsung terbaca sesudah update,
        // tidak menunggu summon berikutnya.
        let mut raw_rx: std::collections::HashMap<String, Vec<(String,String,i64)>> = Default::default();
        let mut raw_ppp: std::collections::HashMap<String, Vec<(String,String)>> = Default::default();
        let mut raw_status: std::collections::HashMap<String, Vec<(String,String)>> = Default::default();
        if let Ok(mut st)=conn.prepare(&format!(
            "SELECT serial,name,value,updated_at FROM device_params
             WHERE leaf IN ('RXPower','RxPower','RXOpticalPower','RxOpticalPower','OpticalRXPower','OpticalSignalLevel','ReceivePower','ReceivedPower','OpticalPower','Username','UserName','ConnectionStatus')
               AND serial IN ({})", in_ph)){
            if let Ok(rows)=st.query_map(rusqlite::params_from_iter(in_params.iter().copied()),
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))){
                for (ser,name,value,upd) in rows.flatten(){
                    let leaf = name.rsplit('.').next().unwrap_or("");
                    if matches!(leaf, "RXPower"|"RxPower"|"RXOpticalPower"|"RxOpticalPower"
                        |"OpticalRXPower"|"OpticalSignalLevel"|"ReceivePower"|"ReceivedPower")
                        || (leaf == "OpticalPower" && name.contains("WANCommonInterfaceConfig")) {
                        raw_rx.entry(ser).or_default().push((name,value,upd));
                    } else if name.ends_with("ConnectionStatus") {
                        raw_status.entry(ser).or_default().push((name,value));
                    } else {
                        raw_ppp.entry(ser).or_default().push((name,value));
                    }
                }
            }
        }
        let mut odp_coord: std::collections::HashMap<String,(f64,f64)> = Default::default();
        if let Ok(mut st)=conn.prepare("SELECT name,latitude,longitude FROM odp WHERE latitude IS NOT NULL AND longitude IS NOT NULL") {
            if let Ok(rows)=st.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,f64>(1)?,r.get::<_,f64>(2)?))) {
                for (n,a,b) in rows.flatten(){ odp_coord.insert(n,(a,b)); }
            }
        }
        for dev in devices.iter_mut() {
            let serial = dev["serial"].as_str().unwrap_or("").to_string();
            let all_ssids = ssid_map.get(&serial).cloned().unwrap_or_default();
            // Kolom lama ssid_24/ssid_5 mengikuti SSID AKTIF pertama per
            // band; SSID nonaktif tidak bocor ke API/Billing.
            dev["model"] = json!(normalize_model(dev["product_class"].as_str().unwrap_or("")));
            dev["ssid_24"] = all_ssids.iter()
                .find(|x| x["band"] == "2.4").or_else(|| all_ssids.first()).map(|x| x["ssid"].clone())
                .unwrap_or(Value::Null);
            dev["ssid_5"] = all_ssids.iter()
                .find(|x| x["band"] == "5").or_else(|| all_ssids.iter().find(|x| x["wlan_index"].as_i64().unwrap_or(0) >= 5)).map(|x| x["ssid"].clone())
                .unwrap_or(Value::Null);
            if let (Some(up),Some(pp))=(dev["uptime_sec"].as_i64(),dev["pppoe_uptime_sec"].as_i64()){
                if pp>up+300{dev["pppoe_uptime_sec"]=Value::Null;}
            }
            dev["ssids"] = json!(all_ssids);
            if matches!(dev["pppoe_username"].as_str().unwrap_or("").trim(),
                "Connected"|"Disconnected"|"Connecting"|"Unconfigured"|"Error"|""|"."|"-") {
                if dev["pppoe_status"].is_null() {
                    dev["pppoe_status"] = dev["pppoe_username"].clone();
                }
                dev["pppoe_username"] = Value::Null;
            }
            // RX dari jalur utama profil (skala per jalur) menang atas
            // nilai tersimpan salah skala; RX OLT SNMP tidak ditimpa.
            let olt_rx = olt_map.get(&serial)
                .and_then(|o| o.3.as_deref()) == Some("OLT SNMP");
            if !olt_rx {
                if let Some(cands) = raw_rx.get(&serial) {
                    // Profil tersimpan (dari OUI/manufacturer saat inform)
                    // menang atas tebakan ulang dari model saja: GM220
                    // FiberHome vs CIOT beda jalur utama RX-nya.
                    let profile = crate::vendor::profile_by_name(
                        dev["profile"].as_str().unwrap_or(""))
                        .unwrap_or_else(|| crate::vendor::profile_for(
                            dev["product_class"].as_str().unwrap_or(""),
                            dev["manufacturer"].as_str().unwrap_or("")));
                    // Jalur utama menang, kecuali kandidat lain jauh
                    // lebih segar (>1 hari): nilai lama jalur utama
                    // yang basi (mis. mentok -27) tidak boleh menimpa
                    // RX asli terbaru dari jalur lain.
                    let freshest = cands.iter().map(|c| c.2).max().unwrap_or(0);
                    let mut scored: Vec<(i64, usize, f64)> = cands.iter()
                        .filter_map(|(name, value, upd)| {
                            let v = normalize_optical_path(
                                "rx_power", value, profile.name, name)?;
                            let rank = rx_path_rank(profile, name);
                            let stale = if freshest - *upd > 86400 { 1 } else { 0 };
                            Some((stale, rank, v))
                        }).collect();
                    // Kandidat basi >1 hari dibuang bila ada yang segar,
                    // lalu konsensus antar-jalur (pick_rx_candidate):
                    // jalur utama salah skala tidak lagi menang sendiri
                    // menghasilkan redaman besar palsu.
                    if scored.iter().any(|(st, _, _)| *st == 0) {
                        scored.retain(|(st, _, _)| *st == 0);
                    }
                    let cands: Vec<(usize, f64)> = scored.iter()
                        .map(|(_, r, v)| (*r, *v)).collect();
                    if let Some(v) = pick_rx_candidate(&cands) {
                        dev["rx_power"] = json!(v);
                    }
                }
            }
            if dev["pppoe_username"].is_null() {
                if let Some(cands) = raw_ppp.get(&serial) {
                    let connected_prefixes: Vec<String> = raw_status.get(&serial)
                        .map(|v| v.iter()
                            .filter(|(_, val)| val.trim() == "Connected")
                            .filter_map(|(name, _)| name
                                .strip_suffix(".ConnectionStatus")
                                .map(|x| x.to_string()))
                            .collect())
                        .unwrap_or_default();
                    let mut scored: Vec<(i64, String)> = cands.iter()
                        .filter(|(name, value)| {
                            (name.contains(".WANPPPConnection.")
                                || name.contains(".WANConnectionDevice.")
                                || name.contains("Device.PPP.Interface."))
                            && !matches!(value.trim(), "" | "." | "-"
                                | "Connected" | "Disconnected" | "Connecting")
                        })
                        .map(|(name, value)| {
                            let pref = name.rsplit_once('.')
                                .map(|(p, _)| p.to_string()).unwrap_or_default();
                            let score = if connected_prefixes.contains(&pref) { 0 } else { 1 };
                            (score, value.trim().to_string())
                        }).collect();
                    scored.sort();
                    if let Some((_, u)) = scored.into_iter().next() {
                        dev["pppoe_username"] = json!(u);
                    }
                }
            }
            dev["rx_power"] = json!(sanitize_rx_profile(dev["rx_power"].as_f64(), dev["profile"].as_str().unwrap_or("")));
            dev["tx_power"] = json!(sanitize_optical("tx_power", dev["tx_power"].as_f64()));
            dev["temperature"] = json!(sanitize_optical("temperature", dev["temperature"].as_f64()));
            let (connected,stale_connected,connected_wifi)=conn_map.get(&serial).copied().unwrap_or((0,0,0));
            dev["connected_total"] = json!(connected);
            dev["connected_stale_total"] = json!(stale_connected);
            dev["connected_wifi_total"]=json!(connected_wifi);
            // Total WiFi harus sama jumlah device per SSID yang tampil.
            let assoc_sum:i64=all_ssids.iter()
                .filter(|x|x["enabled"].as_bool()!=Some(false)).map(|x|x["clients"].as_i64().unwrap_or(0).max(0)).sum();
            dev["wifi_clients_total"]=json!(if assoc_sum>0{assoc_sum}else{connected_wifi});
            if let Some((port,st,dist,src))=olt_map.get(&serial){dev["olt_port"]=json!(port);dev["olt_status"]=json!(st);dev["distance_m"]=json!(dist);dev["rx_source"]=json!(src);}
            // Sumber RX/Status OLT selalu tampil jujur, bukan "-":
            // RX dari modem TR-069 bila SNMP OLT belum mengisi.
            if dev["rx_source"].is_null() && !dev["rx_power"].is_null() {
                dev["rx_source"] = json!("Modem (TR-069)");
            }
            // Jarak ONU-ODP dari koordinat, jarak ONU-OLT dari SNMP.
            dev["distance_olt_m"] = dev["distance_m"].clone();
            dev["distance_odp_m"] = match (dev["latitude"].as_f64(), dev["longitude"].as_f64(),
                odp_coord.get(dev["odp"].as_str().unwrap_or(""))) {
                (Some(a),Some(b),Some(&(c,d))) => json!(haversine_m(a,b,c,d)),
                _ => Value::Null,
            };
            if dev["olt_status"].is_null() {
                dev["olt_status"] = json!(if dev["online"].as_bool()==Some(true)
                    {"Online (inform modem)"} else {"Offline (inform modem)"});
            }
            // Belum lengkap: data detail penting masih kosong + alasannya.
            let mut reasons: Vec<&str> = Vec::new();
            if dev["rx_power"].is_null() { reasons.push("RX belum terbaca"); }
            if dev["pppoe_username"].is_null() { reasons.push("PPPoE belum terbaca"); }
            if dev["ssids"].as_array().map(|a| a.len() < 4).unwrap_or(true) {
                reasons.push("SSID belum semua terbaca");
            }
            dev["incomplete"] = json!(!reasons.is_empty());
            dev["incomplete_reasons"] = json!(reasons);
            let last = dev["last_inform"].as_i64().unwrap_or(0);
            dev["offline_since"] = if dev["online"].as_bool() == Some(true) {
                Value::Null
            } else { json!(last) };
            dev["offline_duration_sec"] = if dev["online"].as_bool() == Some(true) {
                json!(0)
            } else { json!((now_unix() - last).max(0)) };
            dev["rx_display"] = match dev["rx_power"].as_f64() {
                Some(v) => json!(format!("{} dB", format!("{:.1}", v).replace('.', ","))),
                None => Value::Null,
            };
        }
        if multiword {
            let norm = |t: &str| t.to_ascii_lowercase()
                .replace(['-', '_', '@', '.'], " ");
            let tokens: Vec<String> = norm(&ql).split_whitespace()
                .map(|x| x.to_string()).collect();
            devices.retain(|d| {
                let mut hay = String::new();
                for k in ["serial","name","product_class","pppoe_username","tag",
                          "odp","mac_address","billing_customer_id","wan_ip",
                          "ssid_24","ssid_5"] {
                    hay.push_str(d[k].as_str().unwrap_or(""));
                    hay.push(' ');
                }
                if let Some(a) = d["ssids"].as_array() {
                    for x in a { hay.push_str(x["ssid"].as_str().unwrap_or("")); hay.push(' '); }
                }
                let hay = norm(&hay);
                tokens.iter().all(|t| hay.contains(t.as_str()))
            });
        }
        devices
    }

    pub fn device_detail(&self, serial: &str) -> Option<Value> {
        let list = self.list_devices(serial);
        let mut dev = list.into_iter().find(|d| d["serial"] == serial)?;
        let conn = self.lock_conn();
        // parameter mentah, TANPA nilai yang tampak seperti sandi
        let mut params_out = Vec::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT name,value FROM device_params WHERE serial=?1 ORDER BY name")
        {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for row in rows.flatten() {
                    if is_secret_param(&row.0) {
                        params_out.push(json!({"name": row.0, "value": "***"}));
                    } else {
                        params_out.push(json!({"name": row.0, "value": row.1}));
                    }
                }
            }
        }
        let mut tasks_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id,kind,status,result,created_by,created_at,finished_at FROM tasks WHERE serial=?1 ORDER BY id DESC LIMIT 50",
        ) {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?,
                    "status": r.get::<_, String>(2)?, "result": r.get::<_, String>(3)?,
                    "created_by": r.get::<_, String>(4)?, "created_at": r.get::<_, i64>(5)?,
                    "finished_at": r.get::<_, Option<i64>>(6)?,
                }))
            }) {
                tasks_out = rows.flatten().collect();
            }
        }
        let mut assoc_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT wlan_index,count,ssid,source,updated_at,enabled FROM wifi_associations WHERE serial=?1 ORDER BY wlan_index",
        ) {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({"wlan_index": r.get::<_, i64>(0)?, "count": r.get::<_, i64>(1)?,
                          "ssid": r.get::<_, String>(2)?,
                          "source": r.get::<_, String>(3)?, "updated_at": r.get::<_, i64>(4)?,
                          "enabled": match r.get::<_, i64>(5)? { 1 => json!(true), 0 => json!(false), _ => Value::Null }}))
            }) {
                assoc_out = rows.flatten().collect();
            }
        }
        dev["wifi_associations"] = json!(assoc_out);
        let ssids = ssids_for(&conn, serial);
        dev["ssids"] = json!(ssids.clone());
        dev["ssids_other"] = json!(ssids_other_for(&conn, serial));
        // Daftar per perangkat: struktur siap, jalur AssociatedDevice/Hosts
        // BELUM terbukti di modem asli (kamus lama hanya menghitung jumlah).
        let mut conn_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT mac,MAX(hostname),MAX(ip),MAX(interface),MAX(ssid_index),MAX(signal),MAX(source),MAX(updated_at) FROM connected_devices WHERE serial=?1 GROUP BY UPPER(mac) ORDER BY hostname,mac",
        ) {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({"mac": r.get::<_, String>(0)?, "hostname": r.get::<_, String>(1)?,
                          "ip": r.get::<_, String>(2)?, "interface": r.get::<_, String>(3)?,
                          "ssid_index": r.get::<_, Option<i64>>(4)?, "signal": r.get::<_, String>(5)?,
                          "source": r.get::<_, String>(6)?, "updated_at": r.get::<_, i64>(7)?}))
            }) {
                conn_out = rows.flatten().collect();
            }
        }
        // Sebut nama + label SSID asal tiap device terhubung.
        let stale_hours:i64=conn.query_row("SELECT value FROM settings WHERE key='device_stale_hours'",[],|r|r.get::<_,String>(0)).ok().and_then(|v|v.parse().ok()).unwrap_or(24).clamp(1,720); let stale_before = now_unix() - stale_hours*3600;
        for c in conn_out.iter_mut() {
            c["stale"] = json!(c["updated_at"].as_i64().unwrap_or(0) < stale_before);
            if let Some(idx) = c["ssid_index"].as_i64() {
                let all_ssids: Vec<Value> = ssids.iter().cloned()
                    .chain(ssids_other_for(&conn, serial)).collect();
                if let Some(s) = all_ssids.iter().find(|s| s["wlan_index"].as_i64() == Some(idx)) {
                    c["ssid"] = s["ssid"].clone();
                    c["ssid_label"] = s["label"].clone();
                }
            }
        }
        dev["connected_devices"] = json!(conn_out);
        let mut rx_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT rx_power,created_at FROM rx_history
             WHERE serial=?1 AND created_at>=?2 ORDER BY created_at",
        ) {
            if let Ok(rows) = stmt.query_map(params![serial, now_unix() - 86400], |r| {
                Ok(json!({"rx_power": r.get::<_, f64>(0)?, "created_at": r.get::<_, i64>(1)?}))
            }) {
                rx_out = rows.flatten().collect();
            }
        }
        dev["rx_history"] = json!(rx_out);
        dev["connected_devices_proven"] = json!(false);
        let mut inform_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT event,remote_ip,created_at FROM inform_log WHERE serial=?1 ORDER BY id DESC LIMIT 20") {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({"event": r.get::<_,String>(0)?,
                          "remote_ip": r.get::<_,String>(1)?,
                          "created_at": r.get::<_,i64>(2)?}))
            }) { inform_out = rows.flatten().collect(); }
        }
        dev["inform_history"] = json!(inform_out);
        dev["params"] = json!(params_out);
        dev["tasks"] = json!(tasks_out);
        Some(dev)
    }

    pub fn update_device_meta(
        &self,
        serial: &str,
        name: Option<&str>,
        tag: Option<&str>,
        billing_customer_id: Option<&str>,
    ) -> bool {
        self.update_device_meta_full(serial, name, tag, billing_customer_id, None, None, None)
    }

    pub fn update_device_meta_full(
        &self,
        serial: &str,
        name: Option<&str>,
        tag: Option<&str>,
        billing_customer_id: Option<&str>,
        latitude: Option<Option<f64>>,
        longitude: Option<Option<f64>>,
        odp: Option<&str>,
    ) -> bool {
        let conn = self.lock_conn();
        let mut ok = false;
        if let Some(v) = name {
            ok |= conn
                .execute("UPDATE devices SET name=?2 WHERE serial=?1", params![serial, v])
                .map(|n| n > 0)
                .unwrap_or(false);
        }
        if let Some(v) = tag {
            ok |= conn
                .execute("UPDATE devices SET tag=?2 WHERE serial=?1", params![serial, v])
                .map(|n| n > 0)
                .unwrap_or(false);
        }
        if let Some(v) = billing_customer_id {
            ok |= conn
                .execute(
                    "UPDATE devices SET billing_customer_id=?2 WHERE serial=?1",
                    params![serial, v],
                )
                .map(|n| n > 0)
                .unwrap_or(false);
        }
        if let Some(v) = latitude {
            if v.map(|x| (-90.0..=90.0).contains(&x)).unwrap_or(true) {
                ok |= conn.execute(
                    "UPDATE devices SET latitude=?2 WHERE serial=?1",
                    params![serial, v]).map(|n| n > 0).unwrap_or(false);
            }
        }
        if let Some(v) = longitude {
            if v.map(|x| (-180.0..=180.0).contains(&x)).unwrap_or(true) {
                ok |= conn.execute(
                    "UPDATE devices SET longitude=?2 WHERE serial=?1",
                    params![serial, v]).map(|n| n > 0).unwrap_or(false);
            }
        }
        if let Some(v) = odp {
            ok |= conn.execute(
                "UPDATE devices SET odp=?2 WHERE serial=?1",
                params![serial, v]).map(|n| n > 0).unwrap_or(false);
        }
        ok
    }

    pub fn list_odp(&self) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT o.name,o.latitude,o.longitude,o.tag,
                    (SELECT COUNT(*) FROM devices d WHERE d.odp=o.name),
                    (SELECT COUNT(*) FROM devices d WHERE d.odp=o.name AND d.last_inform>=?1),
                    COALESCE(o.ports,0)
             FROM odp o ORDER BY o.name") {
            if let Ok(rows) = stmt.query_map(params![now_unix() - ONLINE_WINDOW_SEC], |r| {
                let used: i64 = r.get(4)?;
                let ports: i64 = r.get(6)?;
                // Terpakai = modem terdaftar di ODP ini; sisa/penuh
                // hanya bila jumlah port sudah diisi admin.
                let free = if ports > 0 { Some((ports - used).max(0)) } else { None };
                let full = ports > 0 && used >= ports;
                Ok(json!({"name": r.get::<_, String>(0)?,
                          "latitude": r.get::<_, Option<f64>>(1)?,
                          "longitude": r.get::<_, Option<f64>>(2)?,
                          "tag": r.get::<_, String>(3)?,
                          "modem_total": used,
                          "modem_online": r.get::<_, i64>(5)?,
                          "ports": ports,
                          "port_used": used,
                          "port_free": free,
                          "port_full": full,
                          "port_over": if ports > 0 { (used - ports).max(0) } else { 0 },
                          "port_status": if ports <= 0 { "belum_diisi" }
                              else if full { "penuh" } else { "sisa" }}))
            }) { out = rows.flatten().collect(); }
        }
        out
    }

    pub fn upsert_odp(&self, name: &str, latitude: Option<f64>,
                      longitude: Option<f64>, tag: &str, ports: i64) -> bool {
        if name.trim().is_empty() { return false; }
        if !(0..=256).contains(&ports) { return false; }
        if latitude.map(|x| !(-90.0..=90.0).contains(&x)).unwrap_or(false) { return false; }
        if longitude.map(|x| !(-180.0..=180.0).contains(&x)).unwrap_or(false) { return false; }
        let conn = self.lock_conn();
        conn.execute(
            "INSERT INTO odp(name,latitude,longitude,tag,created_at,ports) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(name) DO UPDATE SET latitude=excluded.latitude,
               longitude=excluded.longitude, tag=excluded.tag, ports=excluded.ports",
            params![name.trim(), latitude, longitude, tag, now_unix(), ports])
            .map(|n| n > 0).unwrap_or(false)
    }

    pub fn delete_odp(&self, name: &str) -> bool {
        let conn = self.lock_conn();
        let _ = conn.execute("UPDATE devices SET odp='' WHERE odp=?1", params![name]);
        conn.execute("DELETE FROM odp WHERE name=?1", params![name])
            .map(|n| n > 0).unwrap_or(false)
    }

    pub fn audit_list(&self, limit: i64) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id,actor,action,serial,detail,created_at FROM audit_log
             ORDER BY id DESC LIMIT ?1") {
            if let Ok(rows) = stmt.query_map(params![limit.clamp(1, 500)], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "actor": r.get::<_, String>(1)?,
                          "action": r.get::<_, String>(2)?, "serial": r.get::<_, String>(3)?,
                          "detail": r.get::<_, String>(4)?,
                          "created_at": r.get::<_, i64>(5)?}))
            }) { out = rows.flatten().collect(); }
        }
        out
    }

    pub fn audit_list_filtered(&self, limit: i64, kind: &str, q: &str) -> Vec<Value> {
        let conn = self.lock_conn(); let mut out=Vec::new();
        let esc=q.trim().to_ascii_lowercase().replace("\\","\\\\").replace("%","\\%").replace("_","\\_"); let like = format!("%{}%", esc);
        if let Ok(mut stmt)=conn.prepare("SELECT id,actor,action,serial,detail,created_at FROM audit_log WHERE (?2='semua' OR (?2='fault' AND action LIKE '%fault%') OR (?2='tanpa_fault' AND action NOT LIKE '%fault%')) AND (?3='%%' OR lower(actor||' '||action||' '||serial||' '||detail) LIKE ?3 ESCAPE '\\') ORDER BY id DESC LIMIT ?1") {
            if let Ok(rows)=stmt.query_map(params![limit.clamp(1,500),kind,like],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"actor":r.get::<_,String>(1)?,"action":r.get::<_,String>(2)?,"serial":r.get::<_,String>(3)?,"detail":r.get::<_,String>(4)?,"created_at":r.get::<_,i64>(5)?}))) { out=rows.flatten().collect(); }
        } out
    }
    fn setting_i64(&self, conn:&Connection, key:&str, def:i64, lo:i64, hi:i64)->i64 {
        conn.query_row("SELECT value FROM settings WHERE key=?1",params![key],|r|r.get::<_,String>(0)).ok().and_then(|v|v.parse().ok()).unwrap_or(def).clamp(lo,hi)
    }
    pub fn retention_settings(&self)->(i64,i64,i64){let c=self.lock_conn();(self.setting_i64(&c,"audit_retention_days",90,7,365),self.setting_i64(&c,"task_retention_days",30,3,365),self.setting_i64(&c,"device_stale_hours",24,1,720))}
    pub fn device_stale_hours(&self)->i64{self.retention_settings().2}
    pub fn set_retention_settings(&self,a:i64,t:i64,h:i64)->bool{
        if !(7..=365).contains(&a)||!(3..=365).contains(&t)||!(1..=720).contains(&h){return false;}
        let c=self.lock_conn();
        for(k,v) in [("audit_retention_days",a),("task_retention_days",t),("device_stale_hours",h)]{
            if c.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![k,v.to_string()]).is_err(){return false;}
        } true
    }
    pub fn db_counts(&self)->Value{let c=self.lock_conn();
        let count=|t:&str|c.query_row(&format!("SELECT COUNT(*) FROM {}",t),[],|r|r.get::<_,i64>(0)).unwrap_or(0);
        let pages:i64=c.query_row("PRAGMA page_count",[],|r|r.get(0)).unwrap_or(0);
        let size:i64=c.query_row("PRAGMA page_size",[],|r|r.get(0)).unwrap_or(0);
        json!({"audit_rows":count("audit_log"),"task_rows":count("tasks"),"db_size_mb":((pages*size) as f64/1048576.0*10.0).round()/10.0})}
    pub fn prune(&self)->Value{
        let (audit_days,task_days,stale_hours)=self.retention_settings();
        let now=now_unix(); let c=self.lock_conn(); let mut deleted=json!({});
        let mut total_deleted: i64 = 0;
        // 1) PURGE FAULT DULU, tanpa peduli umur: spam fault hari ini
        //    (638 ribu baris, DB 103 MB) tidak boleh menunggu retensi
        //    7/90 hari. Sisakan 2.000 fault TERBARU saja. Ambang id
        //    (fault ke-2000 dari belakang) jauh lebih murah daripada
        //    NOT IN (...) di tabel raksasa.
        let fault_keep_from: Option<i64> = c.query_row(
            "SELECT id FROM audit_log WHERE action LIKE '%fault%' ORDER BY id DESC LIMIT 1 OFFSET 1999",
            [], |r| r.get(0)).ok();
        let fault_deleted = match fault_keep_from {
            Some(keep_from) => c.execute(
                "DELETE FROM audit_log WHERE action LIKE '%fault%' AND id<?1",
                params![keep_from]).unwrap_or(0) as i64,
            None => 0,
        };
        deleted["audit_fault_cap"]=json!(fault_deleted); total_deleted+=fault_deleted;
        let mut run=|name:&str,sql:&str,arg:i64|{
            let n=c.execute(sql,params![arg]).unwrap_or(0) as i64;
            deleted[name]=json!(n); total_deleted+=n;};
        run("audit","DELETE FROM audit_log WHERE created_at<?1",now-audit_days*86400);
        run("audit_cap","DELETE FROM audit_log WHERE id NOT IN (SELECT id FROM audit_log ORDER BY id DESC LIMIT 20000)",0);
        run("tasks","DELETE FROM tasks WHERE status IN ('done','failed') AND COALESCE(finished_at,created_at)<?1",now-task_days*86400);
        run("tasks_cap","DELETE FROM tasks WHERE status IN ('done','failed') AND id NOT IN (SELECT id FROM tasks WHERE status IN ('done','failed') ORDER BY id DESC LIMIT 10000)",0);
        run("inform_log","DELETE FROM inform_log WHERE created_at<?1",now-30*86400);
        run("rx_history","DELETE FROM rx_history WHERE created_at<?1",now-30*86400);
        run("deleted_archive","DELETE FROM deleted_archive WHERE deleted_at<?1",now-30*86400);
        run("connected_stale","DELETE FROM connected_devices WHERE updated_at<?1",now-(stale_hours.max(24)*7)*3600);
        run("sessions","DELETE FROM sessions WHERE last_seen<?1",now-30*86400);
        // Indeks dedupe fault dibuat SESUDAH purge (murah di tabel kecil;
        // di tabel 638 ribu saat startup ia menunda health update).
        let _=c.execute("CREATE INDEX IF NOT EXISTS idx_audit_action_serial_time ON audit_log(action,serial,created_at)",[]);
        // 2) VACUUM PENUH bila freelist besar. Akar DB tidak menyusut:
        //    auto_vacuum bawaan NONE sehingga incremental_vacuum(2000)
        //    tidak melakukan apa-apa; halaman bebas tetap di file.
        //    Set auto_vacuum=INCREMENTAL lalu VACUUM sekali agar file
        //    benar-benar menyusut dan incremental berikutnya bekerja.
        let freelist:i64=c.query_row("PRAGMA freelist_count",[],|r|r.get(0)).unwrap_or(0);
        let vacuumed = if freelist>1000 || total_deleted>10000 {
            c.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM;").is_ok()
        } else {
            let _=c.execute_batch("PRAGMA incremental_vacuum(2000);");
            false
        };
        let _=c.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);");
        let pages:i64=c.query_row("PRAGMA page_count",[],|r|r.get(0)).unwrap_or(0);
        let size:i64=c.query_row("PRAGMA page_size",[],|r|r.get(0)).unwrap_or(0);
        let audit_rows:i64=c.query_row("SELECT COUNT(*) FROM audit_log",[],|r|r.get(0)).unwrap_or(0);
        let fault_rows:i64=c.query_row("SELECT COUNT(*) FROM audit_log WHERE action LIKE '%fault%'",[],|r|r.get(0)).unwrap_or(0);
        json!({"ok":true,"deleted":deleted,"vacuum":vacuumed,
               "audit_rows":audit_rows,"fault_rows":fault_rows,
               "db_size_mb":((pages*size) as f64/1048576.0*10.0).round()/10.0})
    }
    pub fn rx_thresholds(&self) -> (f64, f64) {
        let conn = self.lock_conn();
        let get = |k: &str, d: f64| conn.query_row(
            "SELECT value FROM settings WHERE key=?1", params![k],
            |r| r.get::<_, String>(0)).ok()
            .and_then(|v| v.parse::<f64>().ok()).unwrap_or(d);
        // Kunci waras: ambang kritis tersimpan -45 membuat RX -31..-45
        // tampil "perhatian" padahal harus kritis (bukti live Imam).
        let att = get("rx_attention_db", -27.0).clamp(-30.0, -20.0);
        let mut crit = get("rx_critical_db", -28.0).clamp(-32.0, -25.0);
        if crit >= att { crit = att - 1.0; }
        (att, crit)
    }

    pub fn set_rx_thresholds(&self, attention: f64, critical: f64) -> bool {
        if !(-40.0..=-10.0).contains(&attention) || !(-40.0..=-10.0).contains(&critical)
            || critical > attention { return false; }
        let conn = self.lock_conn();
        for (k, v) in [("rx_attention_db", attention), ("rx_critical_db", critical)] {
            let _ = conn.execute(
                "INSERT INTO settings(key,value) VALUES(?1,?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![k, v.to_string()]);
        }
        true
    }

    /// URL + kredensial CR modem + IP WAN PPPoE (cadangan host CR bila
    /// modem melaporkan URL berhost LAN yang tidak terjangkau ACS).
    pub fn connection_request(&self, serial: &str)
        -> Option<(String, String, String, String)> {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT COALESCE(connection_request_url,''),COALESCE(cr_username,''),
                    COALESCE(cr_password,''),COALESCE(wan_ip,'')
             FROM devices WHERE serial=?1",
            params![serial], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                                     r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .optional().ok().flatten()
            .filter(|(url, _, _, _)| url.starts_with("http://"))
    }

    /// Kredensial Connection Request yang ACS provision ke semua modem
    /// (adopsi auto_cr_sync TR069-RUST): tanpa ini ACS tidak tahu sandi
    /// CR bawaan modem, summon gagal auth, dan tugas portal menunggu
    /// inform berkala ±5 menit. Env STB menang; selain itu dibuat acak
    /// sekali dan disimpan di settings (tidak pernah tampil di panel).
    pub fn cr_credentials(&self) -> (String, String) {
        let env_u = std::env::var("ACS_CR_USERNAME").unwrap_or_default();
        let env_p = std::env::var("ACS_CR_PASSWORD").unwrap_or_default();
        if !env_u.trim().is_empty() && !env_p.trim().is_empty() {
            return (env_u.trim().to_string(), env_p);
        }
        let conn = self.lock_conn();
        let get = |k: &str| conn.query_row(
            "SELECT value FROM settings WHERE key=?1", params![k],
            |r| r.get::<_, String>(0)).ok().unwrap_or_default();
        let mut user = get("cr_username");
        let mut pass = get("cr_password");
        if user.trim().is_empty() {
            user = "gobesnet".to_string();
            let _ = conn.execute(
                "INSERT INTO settings(key,value) VALUES('cr_username',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![user]);
        }
        if pass.trim().is_empty() {
            pass = crate::auth::random_password();
            let _ = conn.execute(
                "INSERT INTO settings(key,value) VALUES('cr_password',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![pass]);
        }
        (user, pass)
    }

    /// Antrekan sinkron kredensial CR + inform berkala 60 detik bila
    /// modem belum memegang kredensial ACS. Dieksekusi pada sesi inform
    /// berjalan; sesudahnya summon instan dan fallback maks 60 detik.
    pub fn ensure_cr_sync(&self, serial: &str) -> bool {
        if !self.auto_check_due("cr", serial) { return false; }
        let (user, pass) = self.cr_credentials();
        {
            let conn = self.lock_conn();
            let cur: Option<(String, String)> = conn.query_row(
                "SELECT COALESCE(cr_username,''),COALESCE(cr_password,'')
                 FROM devices WHERE serial=?1", params![serial],
                |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
            match cur {
                Some((u, p)) if u == user && p == pass => return false,
                None => return false,
                _ => {}
            }
            // Satu tugas sinkron terbuka saja; payload memuat sandi,
            // kenali dari penanda cr_sync, bukan dari isi payload.
            let open: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='set'
                 AND status IN ('pending','sent')
                 AND payload LIKE '%\"cr_sync\":true%'",
                params![serial], |r| r.get(0)).unwrap_or(0);
            if open > 0 { return false; }
            // Modem yang menolak jalur CR tidak diantrekan ulang tiap
            // inform: jeda 1 jam sesudah sinkron gagal.
            let recent_fail: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind='set'
                 AND status='failed' AND finished_at >= ?2
                 AND payload LIKE '%\"cr_sync\":true%'",
                params![serial, now_unix() - 3600], |r| r.get(0)).unwrap_or(0);
            if recent_fail > 0 { return false; }
        }
        let payload = json!({"cr_sync": true, "pairs": [
            {"name": "InternetGatewayDevice.ManagementServer.ConnectionRequestUsername",
             "value": user, "type": "xsd:string"},
            {"name": "InternetGatewayDevice.ManagementServer.ConnectionRequestPassword",
             "value": pass, "type": "xsd:string"},
            {"name": "InternetGatewayDevice.ManagementServer.PeriodicInformEnable",
             "value": "true", "type": "xsd:boolean"},
            {"name": "InternetGatewayDevice.ManagementServer.PeriodicInformInterval",
             "value": "60", "type": "xsd:unsignedInt"},
        ]});
        self.create_task_priority(serial, "set", &payload, "acs-auto", 60).is_ok()
    }

    /// Catat kredensial CR terpasang sesudah modem menerima sinkron.
    pub fn mark_cr_synced(&self, serial: &str) {
        let (user, pass) = self.cr_credentials();
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE devices SET cr_username=?2, cr_password=?3 WHERE serial=?1",
                params![serial, user, pass]);
        }
    }

    pub fn has_pending_task(&self, serial: &str) -> bool {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND status IN ('pending','sent')",
            params![serial], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0
    }

    pub fn stats(&self) -> Value {
        let (rx_attention_db, rx_critical_db) = self.rx_thresholds();
        let conn = self.lock_conn();
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
            .unwrap_or(0);
        let online: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM devices WHERE last_inform >= ?1",
                params![now_unix() - ONLINE_WINDOW_SEC],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let rx_vals: Vec<f64> = conn.prepare("SELECT rx_power,COALESCE(profile,'') FROM devices WHERE rx_power IS NOT NULL")
            .and_then(|mut st| st.query_map([], |r| Ok((r.get::<_,f64>(0)?, r.get::<_,String>(1)?)))
                .map(|rows| rows.flatten().filter_map(|(v,p)| sanitize_rx_profile(Some(v), &p)).collect()))
            .unwrap_or_default();
        let rx_critical: i64 = rx_vals.iter().filter(|v| **v <= rx_critical_db).count() as i64;
        let pending: i64 = conn
            .query_row("SELECT COUNT(*) FROM tasks WHERE status IN ('pending','sent')", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        let rx_attention: i64 = rx_vals.iter().filter(|v| **v <= rx_attention_db).count() as i64;
        // Offline bergerombol: >=5 modem offline yang terakhir informnya
        // berdekatan (rentang <=30 menit) -> dugaan gangguan area/OLT/listrik.
        let mut offline_times: Vec<i64> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT last_inform FROM devices WHERE last_inform < ?1
             AND created_at < ?2 ORDER BY last_inform",
        ) {
            if let Ok(rows) = stmt.query_map(params![now_unix() - ONLINE_WINDOW_SEC, now_unix() - 3600], |r| r.get::<_, i64>(0)) {
                offline_times = rows.flatten().collect();
            }
        }
        let mut cluster = 0i64;
        for (i, t) in offline_times.iter().enumerate() {
            let n = offline_times[i..].iter().take_while(|x| **x - t <= 1800).count() as i64;
            cluster = cluster.max(n);
        }
        json!({"total": total, "online": online, "offline": total - online,
               "rx_critical": rx_critical, "rx_attention": rx_attention,
               "offline_cluster": if cluster >= 5 { cluster } else { 0 },
               "seen_24h": conn.query_row(
                   "SELECT COUNT(*) FROM devices WHERE last_inform>=?1",
                   params![now_unix()-86400], |r| r.get::<_,i64>(0)).unwrap_or(0),
               "tasks_open": pending,
               "rx_readable": rx_vals.len(), "rx_unknown": total - rx_vals.len() as i64, "rx_attention_db": rx_attention_db, "rx_critical_db": rx_critical_db})
    }

    /// Riwayat tugas global (semua modem): berhasil/gagal, siapa, kapan.
    pub fn inform_trend_24h(&self)->Vec<Value>{
        // Per jam: modem berbeda + total kejadian inform (komplit,
        // bukan garis datar tanpa keterangan).
        let conn=self.lock_conn();let now=now_unix();
        let mut out:Vec<Value>=(0..24).map(|i|json!({"hours_ago":23-i,"modems":0,"informs":0})).collect();
        if let Ok(mut stmt)=conn.prepare("SELECT CAST((?1-created_at)/3600 AS INTEGER) h,COUNT(DISTINCT serial),COUNT(*) FROM inform_log WHERE created_at>?1-86400 AND created_at<=?1 GROUP BY h"){
            if let Ok(rows)=stmt.query_map(params![now],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))){
                for (h,m,n) in rows.flatten(){if (0..24).contains(&h){
                    out[(23-h) as usize]=json!({"hours_ago":h,"modems":m,"informs":n});}}
            }
        }out
    }
    pub fn inform_log_since(&self)->i64{
        let conn=self.lock_conn();
        conn.query_row("SELECT COALESCE(MIN(created_at),0) FROM inform_log",[],|r|r.get(0)).unwrap_or(0)
    }
    pub fn tasks_global_filtered(&self,limit:i64,q:&str,status:&str,kind:&str)->Vec<Value>{
        let q=q.trim().to_ascii_lowercase();
        self.tasks_global(limit.clamp(1,500)).into_iter().filter(|t|
            (status.is_empty()||status=="semua"||t["status"]==status)&&
            (kind.is_empty()||kind=="semua"||t["kind"]==kind)&&
            (q.is_empty()||format!("{} {} {} {} {} {}",t["serial"],t["name"],t["product_class"],t["kind"],t["created_by"],t["result"]).to_ascii_lowercase().contains(&q))
        ).collect()
    }
    pub fn tasks_global(&self, limit: i64) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT t.id,t.serial,t.kind,t.status,t.result,t.created_by,t.created_at,t.finished_at,
                    COALESCE(d.name,''),COALESCE(d.product_class,''),COALESCE(d.pppoe_username,'')
             FROM tasks t LEFT JOIN devices d ON d.serial=t.serial
             ORDER BY t.id DESC LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![limit.clamp(1, 500)], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "serial": r.get::<_, String>(1)?,
                    "kind": r.get::<_, String>(2)?, "status": r.get::<_, String>(3)?,
                    "result": r.get::<_, String>(4)?, "created_by": r.get::<_, String>(5)?,
                    "created_at": r.get::<_, i64>(6)?,
                    "finished_at": r.get::<_, Option<i64>>(7)?,
                    "name": r.get::<_, String>(8)?, "product_class": normalize_model(&r.get::<_, String>(9)?), "model": normalize_model(&r.get::<_, String>(9)?), "pppoe_username": r.get::<_, String>(10)?,
                }))
            }) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    /// Salinan database utuh (VACUUM INTO berkas sementara) untuk unduhan
    /// backup dari panel. Token diperiksa pemanggil.
    pub fn backup_bytes(&self) -> Option<Vec<u8>> {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos()).unwrap_or(0);
        let path = format!("{}/gobesnet-acs-backup-{}-{}.db",
            std::env::temp_dir().display(), std::process::id(), uniq);
        let _ = std::fs::remove_file(&path);
        {
            let conn = self.lock_conn();
            conn.execute("VACUUM INTO ?1", params![path]).ok()?;
        }
        let bytes = std::fs::read(&path).ok()
            .filter(|b| b.starts_with(b"SQLite format 3\0"));
        let _ = std::fs::remove_file(&path);
        bytes
    }

    /// Ringkasan firmware per model.
    pub fn firmware_summary(&self) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut map:std::collections::BTreeMap<(String,String),i64>=Default::default();
        if let Ok(mut stmt)=conn.prepare("SELECT product_class,COALESCE(firmware,'-'),COUNT(*) FROM devices GROUP BY product_class,firmware"){
            if let Ok(rows)=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))){
                for (pc,fw,n) in rows.flatten(){*map.entry((normalize_model(&pc),fw)).or_default()+=n;}
            }
        }
        let mut out:Vec<Value>=map.into_iter().map(|((model,firmware),count)|
            json!({"product_class":model.clone(),"model":model,"firmware":firmware,"count":count})).collect();
        out.sort_by(|a,b|a["model"].as_str().cmp(&b["model"].as_str())
            .then(b["count"].as_i64().cmp(&a["count"].as_i64())));
        out
    }

    /// Antrekan summon untuk semua modem belum lengkap (satu klik panel).
    /// Melewati yang sudah punya tugas summon/get terbuka.
    pub fn summon_incomplete(&self, actor: &str) -> (i64, i64, i64) {
        // Hanya online: modem offline tidak bisa di-summon, antreannya
        // hanya menumpuk dan membuat "belum lengkap" tidak turun.
        let serials: Vec<String> = self.list_devices("").iter()
            .filter(|d| d["incomplete"].as_bool() == Some(true)
                && d["online"].as_bool() == Some(true))
            .filter_map(|d| d["serial"].as_str().map(|s| s.to_string()))
            .collect();
        let total = serials.len() as i64;
        let mut made = 0; let mut already = 0;
        for serial in serials {
            let open: i64 = {
                let conn = self.lock_conn();
                conn.query_row(
                    "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                     AND status IN ('pending','sent')",
                    params![serial], |r| r.get(0)).unwrap_or(0)
            };
            if open > 0 { already += 1; }
            else if let Some((pc, mf, _)) = self.device_profile_name(&serial) {
                if self.create_summon_groups(&serial,
                    crate::vendor::profile_for(&pc, &mf), &pc, true, actor) > 0 {
                    made += 1;
                }
            }
        }
        (made, total, already)
    }

    /// Kandidat notifikasi: offline lama / RX kritis yang belum dikirimi
    /// dalam masa anti-spam. Menandai terkirim dilakukan pemanggil sesudah
    /// webhook benar-benar terkirim.
    pub fn notify_candidates(&self, offline_minutes: i64, cooldown_sec: i64) -> Vec<Value> {
        let conn = self.lock_conn();
        let now = now_unix();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT serial,name,product_class,last_inform,rx_power FROM devices",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?, r.get::<_, i64>(3)?,
                    r.get::<_, Option<f64>>(4)?))
            }) {
                for (serial, name, model, last, rx) in rows.flatten() {
                    let mut kinds = Vec::new();
                    if now - last >= offline_minutes.max(1) * 60 {
                        kinds.push("offline_lama");
                    }
                    if rx.map(|v| v <= -28.0).unwrap_or(false) {
                        kinds.push("rx_kritis");
                    }
                    for kind in kinds {
                        let last_sent: i64 = conn.query_row(
                            "SELECT COALESCE(MAX(last_sent),0) FROM notifications
                             WHERE serial=?1 AND kind=?2",
                            params![serial, kind], |r| r.get(0)).unwrap_or(0);
                        if now - last_sent >= cooldown_sec {
                            out.push(json!({
                                "serial": serial, "name": name, "product_class": model,
                                "kind": kind, "last_inform": last, "rx_power": rx,
                                "offline_duration_sec": (now - last).max(0),
                            }));
                        }
                    }
                }
            }
        }
        out
    }

    pub fn mark_notified(&self, serial: &str, kind: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO notifications(serial,kind,last_sent) VALUES(?1,?2,?3)
                 ON CONFLICT(serial,kind) DO UPDATE SET last_sent=excluded.last_sent",
                params![serial, kind, now_unix()],
            );
        }
    }

    /// Ringkasan per area/tag: total, online, offline, RX kritis.
    /// Tag kosong: kelompokkan dari awalan PPPoE (@MDM1-..., @BBK-...)
    /// agar tidak semua menumpuk "(belum ditag)"; ambang RX sama
    /// persis dashboard (settings + nilai tersanitasi).
    pub fn area_summary(&self) -> Vec<Value> {
        let (_, crit) = self.rx_thresholds();
        let now = now_unix(); // satu snapshot waktu, sama dashboard
        let conn = self.lock_conn();
        let mut map: std::collections::BTreeMap<String,(i64,i64,i64)> = Default::default();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT tag,COALESCE(pppoe_username,''),last_inform,rx_power FROM devices") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((
                r.get::<_,String>(0)?, r.get::<_,String>(1)?,
                r.get::<_,i64>(2)?, r.get::<_,Option<f64>>(3)?))) {
                for (tag, pppoe, last, rx) in rows.flatten() {
                    let area = if !tag.trim().is_empty() { tag }
                        else {
                            let u = pppoe.trim().trim_start_matches('@');
                            match u.split('-').next() {
                                Some(a) if a.len()>=2 && a.len()<=8
                                    && a.chars().all(|c| c.is_ascii_alphanumeric()) && u.contains('-')
                                    => format!("PPPoE {}", a.to_ascii_uppercase()),
                                _ => "(belum ditag)".to_string(),
                            }
                        };
                    let e = map.entry(area).or_default();
                    e.0 += 1;
                    if last >= now - ONLINE_WINDOW_SEC { e.1 += 1; }
                    if sanitize_optical("rx_power", rx).map(|v| v <= crit).unwrap_or(false) { e.2 += 1; }
                }
            }
        }
        map.into_iter().map(|(tag,(total,online,rx_critical))| json!({
            "tag": tag, "total": total, "online": online,
            "offline": total-online, "rx_critical": rx_critical})).collect()
    }

    /// Laporan harian ringkas untuk panel/Billing (tidak mengirim WA).
    pub fn daily_report(&self) -> Value {
        let now = now_unix();
        let devices = self.list_devices("");
        let brief = |d: &Value| json!({
            "serial": d["serial"], "name": d["name"],
            "product_class": d["product_class"], "tag": d["tag"],
            "rx_power": d["rx_power"], "last_inform": d["last_inform"],
            "offline_duration_sec": d["offline_duration_sec"],
        });
        let offline_lama: Vec<Value> = devices.iter()
            .filter(|d| d["offline_duration_sec"].as_i64().unwrap_or(0) >= 3600)
            .map(brief).collect();
        let (_, crit_db) = self.rx_thresholds();
        let rx_kritis: Vec<Value> = devices.iter()
            .filter(|d| d["rx_power"].as_f64().map(|v| v <= crit_db).unwrap_or(false))
            .map(brief).collect();
        let baru: Vec<Value> = {
            let conn = self.lock_conn();
            let mut out = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT serial,name,product_class,tag,rx_power,last_inform FROM devices
                 WHERE created_at>=?1
                   AND created_at > (SELECT COALESCE(MIN(created_at),0)+86400 FROM devices)
                 ORDER BY created_at DESC",
            ) {
                if let Ok(rows) = stmt.query_map(params![now - 86400], |r| {
                    Ok(json!({"serial": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                              "product_class": r.get::<_, String>(2)?, "tag": r.get::<_, String>(3)?,
                              "rx_power": r.get::<_, Option<f64>>(4)?,
                              "last_inform": r.get::<_, i64>(5)?,
                              "offline_duration_sec": 0}))
                }) {
                    out = rows.flatten().collect();
                }
            }
            out
        };
        let online = devices.iter().filter(|d| d["online"]==true).count();
        let (att_db, _) = self.rx_thresholds();
        json!({
            "generated_at": now,
            "stats": {"total": devices.len(), "online": online,
                      "offline": devices.len()-online,
                      "rx_critical": rx_kritis.len(),
                      "rx_attention": devices.iter().filter(|d|
                          d["rx_power"].as_f64().map(|v|v<=att_db).unwrap_or(false)).count(),
                      "rx_attention_db": att_db, "rx_critical_db": crit_db,
                      "offline_lama": offline_lama.len()},
            "offline_lama": offline_lama,
            "rx_kritis": rx_kritis,
            "modem_baru_24jam": baru,
            "per_area": self.area_summary(),
        })
    }

    /// Satu tugas refresh per modem per siklus (bukan 5-6 kelompok):
    /// anti-fault 9005 membelah/membuang jalur buruk saat eksekusi.
    pub fn create_refresh_task(&self, serial: &str, profile: &crate::vendor::Profile,
                               product_class: &str) -> bool {
        let key = Self::profile_key(profile.name, product_class);
        let rejected = self.rejected_paths_for(serial, &key);
        let paths: Vec<String> = profile.summon_paths(true).into_iter()
            .filter(|x| !rejected.contains(x)).collect();
        if paths.is_empty() { return false; }
        let payload = json!({"kind":"summon","group":"refresh","paths":paths,"auto":true});
        let conn = self.lock_conn();
        let open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
             AND status IN ('pending','sent')", params![serial], |r| r.get(0)).unwrap_or(0);
        if open > 0 { return false; }
        conn.execute("INSERT INTO tasks(serial,kind,payload,status,created_by,created_at)
                      VALUES(?1,'summon',?2,'pending','acs-refresh',?3)",
                     params![serial, payload.to_string(), now_unix()])
            .map(|n| n>0).unwrap_or(false)
    }

    /// Antrekan summon refresh berkala bertahap: modem online yang belum
    /// di-summon dalam interval, maks `limit` per putaran, anti-dobel.
    pub fn queue_periodic_refresh(&self, interval_min: i64, limit: i64) -> i64 {
        if interval_min <= 0 {
            return 0;
        }
        let now = now_unix();
        let serials: Vec<String> = {
            let conn = self.lock_conn();
            let mut out = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT serial FROM devices
                 WHERE last_inform>=?1
                   AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.serial=devices.serial
                        AND t.kind IN ('summon','get')
                        AND (t.status IN ('pending','sent') OR t.created_at>=?2))
                 ORDER BY last_inform LIMIT ?3",
            ) {
                if let Ok(rows) = stmt.query_map(
                    params![now - ONLINE_WINDOW_SEC, now - interval_min * 60, limit.clamp(1, 100)],
                    |r| r.get::<_, String>(0)) {
                    out = rows.flatten().collect();
                }
            }
            out
        };
        let mut made = 0;
        for serial in serials {
            if let Some((pc, mf, _)) = self.device_profile_name(&serial) {
                if self.create_refresh_task(&serial,
                    crate::vendor::profile_for(&pc, &mf), &pc) {
                    made += 1;
                }
            }
        }
        made
    }

    pub fn create_user(&self, username: &str, password: &str, role: &str) -> rusqlite::Result<()> {
        self.create_user_full(username, password, role, "", false)
    }

    pub fn create_user_full(
        &self, username: &str, password: &str, role: &str, areas: &str, must_change: bool,
    ) -> rusqlite::Result<()> {
        let salt = crate::auth::random_salt();
        let hash = crate::auth::hash_password_new(&salt, password);
        let conn = self.lock_conn();
        conn.execute(
            "INSERT INTO users(username,password_hash,salt,role,created_at,active,must_change,areas)
             VALUES(?1,?2,?3,?4,?5,1,?6,?7)",
            params![username, hash, salt, role, now_unix(),
                    if must_change { 1 } else { 0 }, areas],
        )?;
        Ok(())
    }

    pub fn user_count(&self) -> i64 {
        let conn = self.lock_conn();
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn list_users(&self) -> Vec<Value> {
        let conn = self.lock_conn();
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT username,role,active,must_change,areas,created_at,last_login
             FROM users ORDER BY username",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({
                    "username": r.get::<_, String>(0)?,
                    "role": r.get::<_, String>(1)?,
                    "active": r.get::<_, i64>(2)? != 0,
                    "must_change": r.get::<_, i64>(3)? != 0,
                    "areas": r.get::<_, String>(4)?,
                    "created_at": r.get::<_, i64>(5)?,
                    "last_login": r.get::<_, Option<i64>>(6)?,
                }))
            }) {
                out = rows.flatten().collect();
            }
        }
        out
    }

    pub fn get_user(&self, username: &str) -> Option<Value> {
        self.list_users().into_iter().find(|u| u["username"] == username)
    }

    fn active_admin_count(&self, conn: &Connection) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM users WHERE role='admin' AND active=1", [], |r| r.get(0),
        ).unwrap_or(0)
    }

    /// Ubah peran/area/aktif. Menolak menonaktifkan/menurunkan admin
    /// aktif terakhir. Mengembalikan pesan galat bila ditolak.
    pub fn update_user(
        &self, username: &str, role: Option<&str>, areas: Option<&str>, active: Option<bool>,
    ) -> Result<(), String> {
        let conn = self.lock_conn();
        let cur: Option<(String, i64)> = conn.query_row(
            "SELECT role,active FROM users WHERE username=?1", params![username],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).ok();
        let (cur_role, cur_active) = cur.ok_or("pengguna tidak ditemukan")?;
        let new_role = role.unwrap_or(&cur_role);
        let new_active = active.unwrap_or(cur_active != 0);
        if cur_role == "admin" && cur_active != 0
            && (new_role != "admin" || !new_active)
            && self.active_admin_count(&conn) <= 1
        {
            return Err("tidak bisa menonaktifkan/menurunkan admin aktif terakhir".into());
        }
        conn.execute(
            "UPDATE users SET role=?1, areas=COALESCE(?2,areas), active=?3 WHERE username=?4",
            params![new_role, areas, if new_active { 1 } else { 0 }, username],
        ).map_err(|e| e.to_string())?;
        if !new_active {
            let _ = conn.execute("DELETE FROM sessions WHERE username=?1", params![username]);
        }
        Ok(())
    }

    pub fn delete_user(&self, username: &str) -> Result<(), String> {
        let conn = self.lock_conn();
        let cur: Option<(String, i64)> = conn.query_row(
            "SELECT role,active FROM users WHERE username=?1", params![username],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).ok();
        let (cur_role, cur_active) = cur.ok_or("pengguna tidak ditemukan")?;
        if cur_role == "admin" && cur_active != 0 && self.active_admin_count(&conn) <= 1 {
            return Err("tidak bisa menghapus admin aktif terakhir".into());
        }
        conn.execute("DELETE FROM users WHERE username=?1", params![username])
            .map_err(|e| e.to_string())?;
        let _ = conn.execute("DELETE FROM sessions WHERE username=?1", params![username]);
        Ok(())
    }

    /// Atur sandi baru (reset oleh admin / ganti sendiri). Sesi lain
    /// pengguna itu dihapus; must_change sesuai parameter.
    pub fn set_password(&self, username: &str, password: &str, must_change: bool) -> Result<(), String> {
        let salt = crate::auth::random_salt();
        let hash = crate::auth::hash_password_new(&salt, password);
        let conn = self.lock_conn();
        let n = conn.execute(
            "UPDATE users SET password_hash=?1, salt=?2, must_change=?3 WHERE username=?4",
            params![hash, salt, if must_change { 1 } else { 0 }, username],
        ).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("pengguna tidak ditemukan".into());
        }
        let _ = conn.execute("DELETE FROM sessions WHERE username=?1", params![username]);
        // Reset password oleh admin juga membuka kunci rate-limit login.
        let _ = conn.execute("DELETE FROM login_attempts WHERE username=?1", params![username]);
        Ok(())
    }

    pub fn verify_login(&self, username: &str, password: &str) -> Option<Value> {
        let (hash, salt, role, active, must_change, areas) = {
            let conn = self.lock_conn();
            conn.query_row(
                "SELECT password_hash,salt,role,active,must_change,areas FROM users WHERE username=?1",
                params![username],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?, r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?, r.get::<_, String>(5)?)),
            ).ok()?
        };
        if active == 0 || !crate::auth::verify_password(&hash, &salt, password) {
            return None;
        }
        // Naik kelas hash lama ke PBKDF2 diam-diam sesudah login benar.
        if !hash.starts_with("pbkdf2$") {
            let _ = self.set_password_keep_sessions(username, password);
        }
        let conn = self.lock_conn();
        let _ = conn.execute(
            "UPDATE users SET last_login=?1 WHERE username=?2",
            params![now_unix(), username],
        );
        Some(json!({"username": username, "role": role,
                    "must_change": must_change != 0, "areas": areas}))
    }

    fn set_password_keep_sessions(&self, username: &str, password: &str) -> Result<(), String> {
        let salt = crate::auth::random_salt();
        let hash = crate::auth::hash_password_new(&salt, password);
        let conn = self.lock_conn();
        conn.execute(
            "UPDATE users SET password_hash=?1, salt=?2 WHERE username=?3",
            params![hash, salt, username],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    // --- Sesi login (cookie HttpOnly; yang disimpan hanya hash token) ---

    pub fn create_session(&self, username: &str) -> String {
        let token = crate::auth::random_token();
        let hash = crate::auth::sha256_hex(token.as_bytes());
        let conn = self.lock_conn();
        let now = now_unix();
        let _ = conn.execute(
            "INSERT INTO sessions(token_hash,username,created_at,last_seen) VALUES(?1,?2,?3,?3)",
            params![hash, username, now],
        );
        token
    }

    /// Pengguna dari token sesi; sesi kedaluwarsa/diam terlalu lama
    /// dihapus. Teknisi/viewer: diam >30 menit keluar; admin >12 jam.
    pub fn session_user(&self, token: &str) -> Option<Value> {
        if token.is_empty() {
            return None;
        }
        let hash = crate::auth::sha256_hex(token.as_bytes());
        let conn = self.lock_conn();
        let row: Option<(String, i64, i64, String, i64, i64, String)> = conn.query_row(
            "SELECT s.username,s.created_at,s.last_seen,u.role,u.active,u.must_change,u.areas
             FROM sessions s JOIN users u ON u.username=s.username
             WHERE s.token_hash=?1",
            params![hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?,
                    r.get(4)?, r.get(5)?, r.get(6)?)),
        ).ok();
        let (username, created, last_seen, role, active, must_change, areas) = row?;
        let now = now_unix();
        let idle_limit = if role == "admin" { 12 * 3600 } else { 30 * 60 };
        let absolute_limit = if role == "admin" { 7 * 24 * 3600 } else { 12 * 3600 };
        if active == 0 || now - last_seen > idle_limit || now - created > absolute_limit {
            let _ = conn.execute("DELETE FROM sessions WHERE token_hash=?1", params![hash]);
            return None;
        }
        if now - last_seen > 60 {
            let _ = conn.execute(
                "UPDATE sessions SET last_seen=?1 WHERE token_hash=?2", params![now, hash]);
        }
        Some(json!({"username": username, "role": role,
                    "must_change": must_change != 0, "areas": areas}))
    }

    pub fn delete_session(&self, token: &str) {
        let hash = crate::auth::sha256_hex(token.as_bytes());
        let conn = self.lock_conn();
        let _ = conn.execute("DELETE FROM sessions WHERE token_hash=?1", params![hash]);
    }

    // --- Rate limit login gagal: 5x gagal -> kunci 5 menit ---

    pub fn login_locked_for(&self, username: &str, ip: &str) -> i64 {
        let conn = self.lock_conn();
        let locked_until: i64 = conn.query_row(
            "SELECT locked_until FROM login_attempts WHERE username=?1 AND ip=?2",
            params![username, ip], |r| r.get(0),
        ).unwrap_or(0);
        (locked_until - now_unix()).max(0)
    }

    pub fn login_failed(&self, username: &str, ip: &str) {
        let conn = self.lock_conn();
        let _ = conn.execute(
            "INSERT INTO login_attempts(username,ip,failed,locked_until) VALUES(?1,?2,1,0)
             ON CONFLICT(username,ip) DO UPDATE SET failed=failed+1",
            params![username, ip],
        );
        let failed: i64 = conn.query_row(
            "SELECT failed FROM login_attempts WHERE username=?1 AND ip=?2",
            params![username, ip], |r| r.get(0),
        ).unwrap_or(0);
        if failed >= 5 {
            let _ = conn.execute(
                "UPDATE login_attempts SET locked_until=?1, failed=0
                 WHERE username=?2 AND ip=?3",
                params![now_unix() + 300, username, ip],
            );
        }
    }

    pub fn login_succeeded(&self, username: &str, ip: &str) {
        let conn = self.lock_conn();
        let _ = conn.execute(
            "DELETE FROM login_attempts WHERE username=?1 AND ip=?2",
            params![username, ip],
        );
    }

    pub fn touch_last_login(&self, username: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE users SET last_login=?2 WHERE username=?1",
                params![username, now_unix()]);
        }
    }

    pub fn device_tag(&self, serial: &str) -> Option<String> {
        let conn = self.lock_conn();
        conn.query_row(
            "SELECT tag FROM devices WHERE serial=?1", params![serial], |r| r.get(0),
        ).ok()
    }

}

pub fn normalize_model(raw:&str)->String{
 let mut m=raw.trim().to_ascii_uppercase().replace('_'," ");
 for suf in [" XPON"," GPON"," EPON"]{ if let Some(x)=m.strip_suffix(suf){m=x.trim().to_string();} }
 if let Some(x)=m.strip_prefix("S-"){ if x.chars().next().map(|c|c.is_ascii_alphanumeric()).unwrap_or(false){m=x.to_string();} }
 if m.is_empty(){"Tidak diketahui".into()}else{m}
}
/// SSID terisi per modem, urut indeks WLAN, berlabel rumahan/voucher
/// menurut urutan terisi (lihat vendor::SSID_LABELS) + jumlah device
/// terhubung per SSID.
fn ssid_rows(conn: &Connection, serial: &str) -> Vec<(i64, String, i64, String, i64)> {
    use std::collections::BTreeMap;
    let mut map: BTreeMap<i64,(String,i64,String,i64)> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT wlan_index,ssid,count,band,enabled FROM wifi_associations WHERE serial=?1 ORDER BY wlan_index") {
        if let Ok(rows)=stmt.query_map(params![serial],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?))) {
            for row in rows.flatten(){ let n=row.1.trim().to_string();
                if !n.is_empty()&&n!="."&&n!="-"{map.insert(row.0,(n,row.2,row.3,row.4));} }
        }
    }
    // Pulihkan SSID dari parameter mentah apa adanya: baris asosiasi
    // bisa hilang/tertimpa (F670L voucher, HG voucher 5G) padahal modem
    // sudah melaporkan SSID-nya di device_params.
    if let Ok(mut stmt)=conn.prepare("SELECT name,value FROM device_params WHERE serial=?1 AND name LIKE '%.SSID'") {
        if let Ok(rows)=stmt.query_map(params![serial],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))) {
            for (name,value) in rows.flatten(){
                if let Some(idx)=crate::vendor::ssid_index(&name){
                    let n=value.trim().to_string();
                    if !n.is_empty()&&n!="."&&n!="-"{
                        map.entry(idx).or_insert((n,0,String::new(),-1));
                    }
                }
            }
        }
    }
    map.into_iter().map(|(i,(n,c,b,e))|(i,n,c,b,e)).collect()
}

/// Band satu SSID: laporan modem (band tersimpan) > petunjuk nama >
/// pola indeks 8 SSID (1-4 = 2,4 GHz, 5-8 = 5 GHz).
fn ssid_band(idx: i64, name: &str, stored: &str) -> &'static str {
    if stored == "5" { return "5"; }
    if stored == "2.4" { return "2.4"; }
    if let Some(b) = crate::vendor::wifi_band(name) { return b; }
    if idx >= 5 { "5" } else { "2.4" }
}

/// Semua SSID ditampilkan apa adanya per indeks WLAN (perintah Imam:
/// jangan klasifikasi membuang/menggeser). Label hanya indeks + band
/// laporan modem bila ada; tidak ada slot rumahan/voucher yang
/// menyembunyikan SSID mana pun, aktif maupun nonaktif.
fn classify_ssids(conn: &Connection, serial: &str) -> (Vec<Value>, Vec<Value>) {
    let rows = ssid_rows(conn, serial);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (idx,name,count,stored,enabled) in &rows {
        if !seen.insert(*idx) { continue; } // anti duplikat per indeks
        let band = if stored=="5"||stored=="2.4" { stored.as_str() } else { "" };
        let label = if band.is_empty() { format!("SSID {}",idx) }
            else { format!("SSID {} ({} GHz)",idx,band.replace('.',",")) };
        out.push(json!({"wlan_index":idx,"ssid":name,"enabled":if *enabled==1{json!(true)}else if *enabled==0{json!(false)}else{Value::Null},
            "label":label,"band":band,"clients":count,"slot":idx}));
    }
    (out, Vec::new())
}

fn ssids_for(conn: &Connection, serial: &str) -> Vec<Value> {
    classify_ssids(conn, serial).0
}

fn ssids_other_for(_conn: &Connection, _serial: &str) -> Vec<Value> { Vec::new() }

pub fn is_secret_param(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let leaf = n.rsplit('.').next().unwrap_or("");
    // Daun kredensial vendor beragam: WPAKey, EncryptionKey, PIN,
    // Credential, Token, Community, dll. tidak boleh tampil plaintext
    // di detail/NBI. "key" sebagai substring daun menangkap semuanya
    // (daun non-rahasia berunsur key sangat jarang di TR-069).
    n.contains("password") || n.contains("passphrase") || n.contains("secret")
        || n.contains("credential") || leaf.contains("key")
        || matches!(leaf, "pin" | "token" | "community" | "authcode")
}

fn apply_params_tx(
    tx: &rusqlite::Transaction,
    serial: &str,
    params_list: &[(String, String)],
    profile: &crate::vendor::Profile,
    now: i64,
) -> rusqlite::Result<()> {
    // Subtree WAN mengembalikan banyak WANConnectionDevice sekaligus:
    // koneksi PPPoE aktif + koneksi kosong/status. Pilih prefix PPP
    // terbaik (Connected + IP valid + username terisi) agar nilai
    // kosong/"Connected" koneksi lain tidak menimpa username asli
    // (akar HG8145V5/AZV kosong dan PPPoE tampil Connected saja).
    // Satu modem bisa melaporkan beberapa jalur RX sekaligus dengan
    // skala berbeda; yang menang harus jalur utama profilnya, bukan
    // yang terakhir datang (akar RX ACS 27 padahal asli 25).
    let best_optical = |paths: &[&str], col: &str| -> Option<String> {
        let mut cands: Vec<(usize, String, f64)> = Vec::new();
        for (name, value) in params_list {
            if profile.column_for(name) == Some(col) {
                if let Some(v) = normalize_optical_path(col, value, profile.name, name) {
                    let rank = if col == "rx_power" { rx_path_rank(profile, name) }
                        else { paths.iter().position(|p| *p == name).unwrap_or(90) };
                    cands.push((rank, name.clone(), v));
                }
            }
        }
        if col == "rx_power" {
            // Konsensus antar-jalur satu batch inform (lihat
            // pick_rx_candidate): pilih jalur yang nilainya terpilih.
            let pairs: Vec<(usize, f64)> = cands.iter().map(|(r, _, v)| (*r, *v)).collect();
            if let Some(chosen) = pick_rx_candidate(&pairs) {
                cands.sort_by_key(|(r, _, _)| *r);
                return cands.into_iter().find(|(_, _, v)| *v == chosen)
                    .map(|(_, n, _)| n);
            }
            return None;
        }
        cands.sort_by_key(|(r, _, _)| *r);
        cands.into_iter().next().map(|(_, n, _)| n)
    };
    let best_rx = best_optical(profile.rx_paths, "rx_power");
    let best_tx = best_optical(profile.tx_paths, "tx_power");
    let best_temp = best_optical(profile.temperature_paths, "temperature");
    let best_ppp: Option<String> = {
        use std::collections::HashMap;
        let mut score: HashMap<String,i64> = HashMap::new();
        for (name,value) in params_list {
            if let Some(pos)=name.find(".WANPPPConnection.") {
                let rest=&name[pos+18..];
                if let Some((idx,leaf))=rest.split_once('.') {
                    let prefix=format!("{}.WANPPPConnection.{}", &name[..pos], idx);
                    let e=score.entry(prefix).or_insert(0);
                    let v=value.trim();
                    match leaf {
                        "ConnectionStatus" if v=="Connected" => *e+=100,
                        "Username" if !v.is_empty() && !matches!(v,"Connected"|"Disconnected"|"Connecting"|"."|"-") => *e+=40,
                        "ExternalIPAddress" if !v.is_empty() && v!="0.0.0.0" => *e+=30,
                        "MACAddress" if !v.is_empty() && v!="00:00:00:00:00:00" => *e+=5,
                        _ => {}
                    }
                }
            }
        }
        score.into_iter().max_by_key(|(_,v)|*v).filter(|(_,v)|*v>0).map(|(k,_)|k)
    };
    for (name, value) in params_list {
        if let Some(best)=&best_ppp {
            if name.contains(".WANPPPConnection.") && !(name.len()>best.len() && name.starts_with(best.as_str()) && name.as_bytes()[best.len()]==b'.') {
                // Tetap simpan parameter mentah di bawah, hanya kolom
                // ringkasan yang tidak boleh ditimpa koneksi lain.
            }
        }
        // Jangan simpan nilai sandi mentah dari modem.
        let stored = if is_secret_param(name) { "***".to_string() } else { value.clone() };
        tx.execute(
            "INSERT INTO device_params(serial,name,value,updated_at,leaf) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(serial,name) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at, leaf=excluded.leaf",
            params![serial, name, stored, now,
                    name.rsplit('.').next().unwrap_or("")],
        )?;
        // Nama SSID per indeks WLAN 1..8 (4 SSID Imam: rumahan/voucher
        // 2,4+5 GHz). Yang kosong tidak disimpan agar label urutan hanya
        // menghitung SSID yang benar-benar terisi.
        if let Some(idx) = crate::vendor::ssid_index(name) {
            if !matches!(value.trim(), "" | "." | "-") {
                tx.execute(
                    "INSERT INTO wifi_associations(serial,wlan_index,count,ssid,source,updated_at)
                     VALUES(?1,?2,0,?3,?4,?5)
                     ON CONFLICT(serial,wlan_index) DO UPDATE SET
                       ssid=excluded.ssid, updated_at=excluded.updated_at",
                    params![serial, idx, value, name, now],
                )?;
            }
        }
        // Status Enable SSID (koreksi Imam: hanya SSID enable yang
        // ditampilkan/dibaca; enable 2 tampil 2, enable 4 tampil 4).
        // HANYA daun langsung WLANConfiguration.{i}.Enable/Status:
        // Enable bersarang (WPS dll) di subtree Huawei bukan status
        // SSID dan tidak boleh menyaring semua SSID HG8145V5.
        if let Some(idx) = wlan_direct_index(name) {
            let enabled = wlan_enabled_value(name, value);
            tx.execute(
                "INSERT INTO wifi_associations(serial,wlan_index,count,ssid,enabled,source,updated_at)
                 VALUES(?1,?2,0,'',?3,?4,?5)
                 ON CONFLICT(serial,wlan_index) DO UPDATE SET
                   enabled=excluded.enabled, updated_at=excluded.updated_at",
                params![serial, idx, enabled, name, now])?;
        }
        // Band per indeks WLAN dari laporan modem.
        {
            let seg: Vec<&str> = name.split('.').collect();
            let last = seg.last().copied().unwrap_or("");
            if matches!(last, "Standard" | "OperatingFrequencyBand") {
                if let Some(idx) = seg.windows(2).find_map(|w| {
                    if w[0] == "WLANConfiguration" { w[1].parse::<i64>().ok() } else { None }
                }) {
                    if let Some(band) = crate::vendor::wifi_band(value) {
                        tx.execute(
                            "INSERT INTO wifi_associations(serial,wlan_index,count,ssid,band,source,updated_at)
                             VALUES(?1,?2,0,'',?3,?4,?5)
                             ON CONFLICT(serial,wlan_index) DO UPDATE SET
                               band=excluded.band, updated_at=excluded.updated_at",
                            params![serial, idx, band, name, now])?;
                    }
                }
            }
        }
        // Jumlah asosiasi WiFi per SSID (kamus: TotalAssociations WLAN
        // 1/2/3/5, AssociatedDeviceNumberOfEntries).
        if let Some(idx) = crate::vendor::association_index(name) {
            if let Ok(n) = value.trim().parse::<i64>() {
                tx.execute(
                    "INSERT INTO wifi_associations(serial,wlan_index,count,source,updated_at)
                     VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(serial,wlan_index) DO UPDATE SET
                       count=excluded.count, source=excluded.source, updated_at=excluded.updated_at",
                    params![serial, idx, n, name, now],
                )?;
            }
        }
        let non_best_ppp = best_ppp.as_ref().map(|best|
            name.contains(".WANPPPConnection.") && !(name.len()>best.len() && name.starts_with(best.as_str()) && name.as_bytes()[best.len()]==b'.')).unwrap_or(false);
        if !non_best_ppp { if let Some(col) = profile.column_for(name) {
            match col {
                "rx_power" | "tx_power" | "temperature" => {
                    let best = match col {
                        "rx_power" => &best_rx, "tx_power" => &best_tx,
                        _ => &best_temp,
                    };
                    if best.as_deref().map(|b| b != name).unwrap_or(false) {
                        continue;
                    }
                    if let Some(v) = normalize_optical_path(col, value, profile.name, name) {
                        let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                        tx.execute(&sql, params![serial, v])?;
                        if col == "rx_power" {
                            // Sampel riwayat RX (grafik 24 jam), maks 1/menit
                            // per modem agar tabel tetap ramping.
                            let recent: i64 = tx.query_row(
                                "SELECT COUNT(*) FROM rx_history WHERE serial=?1 AND created_at>=?2",
                                params![serial, now - 60], |r| r.get(0)).unwrap_or(0);
                            if recent == 0 {
                                tx.execute(
                                    "INSERT INTO rx_history(serial,rx_power,created_at) VALUES(?1,?2,?3)",
                                    params![serial, v, now])?;
                                tx.execute(
                                    "DELETE FROM rx_history WHERE serial=?1 AND created_at<?2",
                                    params![serial, now - 7 * 86400])?;
                            }
                        }
                    }
                }
                "uptime_sec" | "pppoe_uptime_sec" => {
                    if let Some(v) = value.trim().parse::<i64>().ok().filter(|v| *v > 0) {
                        let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                        tx.execute(&sql, params![serial, v])?;
                    }
                }
                _ => {
                    if col == "pppoe_username"
                        && matches!(value.trim(), "Connected" | "Disconnected" | "Connecting"
                                    | "Unconfigured" | "Error") {
                        // Nilai status PPPoE bukan username: simpan sebagai
                        // status, jangan tampil di kolom PPPoE.
                        let _ = tx.execute(
                            "UPDATE devices SET pppoe_status=?2 WHERE serial=?1",
                            params![serial, value]);
                        continue;
                    }
                    if col == "pppoe_username" && !value.trim().is_empty() {
                        // Deteksi modem ganti/pindah: serial sama, PPPoE berubah.
                        let old: Option<String> = tx.query_row(
                            "SELECT pppoe_username FROM devices WHERE serial=?1",
                            params![serial], |r| r.get(0)).ok().flatten();
                        if let Some(old) = old.filter(|o| !o.is_empty() && o != value) {
                            tx.execute(
                                "UPDATE devices SET pppoe_previous=?2, pppoe_changed_at=?3 WHERE serial=?1",
                                params![serial, old, now])?;
                            tx.execute(
                                "INSERT INTO audit_log(actor,action,serial,detail,created_at)
                                 VALUES('acs','pppoe_changed',?1,?2,?3)",
                                params![serial, format!("PPPoE berubah dari {} ke {}", old, value), now])?;
                        }
                    }
                    if matches!(value.trim(), ""|"."|"-"|"0.0.0.0"|"00:00:00:00:00:00") {
                        continue;
                    }
                    // Modem melaporkan sandi CR tersamar: jangan timpa
                    // kredensial asli tersimpan (summon jadi gagal auth
                    // dan sinkron CR berputar tiap inform).
                    if col == "cr_password"
                        && value.trim().chars().all(|c| c == '*' || c == '•') {
                        continue;
                    }
                    let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                    tx.execute(&sql, params![serial, value])?;
                }
            }
        } }
    }
    apply_connected_devices_tx(tx, serial, params_list, now)?;
    Ok(())
}

/// Kelompokkan parameter AssociatedDevice/Hosts menjadi baris perangkat
/// terhubung. BELUM terbukti di modem asli: kamus lama hanya menghitung
/// jumlah asosiasi, daftar hostname/MAC/IP harus dibuktikan per model.
/// Pola yang dikenali:
///   ...WLANConfiguration.{i}.AssociatedDevice.{j}.MACAddress/IPAddress/...
///   Device.WiFi.AccessPoint.{i}.AssociatedDevice.{j}.*
///   ...LANDevice.1.Hosts.Host.{j}.HostName/MACAddress/IPAddress/InterfaceType
fn apply_connected_devices_tx(
    tx: &rusqlite::Transaction,
    serial: &str,
    params_list: &[(String, String)],
    now: i64,
) -> rusqlite::Result<()> {
    use std::collections::HashMap;
    // prefix -> (mac, hostname, ip, interface, ssid_index, signal)
    let mut groups: HashMap<String, (String, String, String, String, Option<i64>, String)> =
        HashMap::new();
    for (name, value) in params_list {
        let seg: Vec<&str> = name.split('.').collect();
        let mut key: Option<(String, Option<i64>)> = None;
        for (i, w) in seg.windows(2).enumerate() {
            if w[0] == "AssociatedDevice" && w[1].parse::<i64>().is_ok() {
                let ssid_index = seg.windows(2).find_map(|x| {
                    if x[0] == "WLANConfiguration" || x[0] == "AccessPoint" {
                        x[1].parse::<i64>().ok()
                    } else {
                        None
                    }
                });
                key = Some((seg[..=i + 1].join("."), ssid_index));
            }
            if w[0] == "Hosts" && seg.get(i + 1) == Some(&"Host")
                && seg.get(i + 2).map(|v| v.parse::<i64>().is_ok()).unwrap_or(false)
            {
                key = Some((seg[..=i + 2].join("."), None));
            }
        }
        let (prefix, ssid_index) = match key {
            Some(k) => k,
            None => continue,
        };
        let last = *seg.last().unwrap_or(&"");
        let e = groups.entry(prefix).or_insert_with(|| {
            (String::new(), String::new(), String::new(), String::new(), ssid_index, String::new())
        });
        // Varian daun antar-model: TR-181 Device.Hosts.Host memakai
        // PhysAddress (bukan MACAddress), ZTE/Huawei memakai awalan
        // AssociatedDevice*/X_ZTE-COM_*/X_HW_*. Tanpa ini baris
        // terhubung tersimpan tanpa MAC lalu tersaring dari NBI,
        // portal Billing tampil "tidak ada perangkat aktif" padahal
        // TotalAssociations terbaca (F673AV9a, 3 user).
        if last == "PhysAddress" || last.ends_with("MACAddress") {
            e.0 = value.clone();
        } else if last.ends_with("HostName") || last.ends_with("Hostname") {
            e.1 = value.clone();
        } else if last.ends_with("IPAddress") {
            e.2 = value.clone();
        } else if last == "InterfaceType" || last == "Interface" {
            e.3 = value.clone();
        } else if matches!(last, "SignalStrength" | "AssociatedDeviceSignalStrength"
            | "RSSI" | "X_HW_RSSI" | "X_ZTE-COM_RSSI") {
            e.5 = value.clone();
        }
        if e.4.is_none() {
            e.4 = ssid_index;
        }
    }
    // Gabung per MAC: Hosts memberi hostname/IP, AssociatedDevice
    // memberi SSID/sinyal; terpisah keduanya tampil kosong sebagian.
    let mut merged: Vec<(String,(String,String,String,String,Option<i64>,String))> = Vec::new();
    for (prefix, v) in groups {
        if !v.0.is_empty() {
            if let Some(e) = merged.iter_mut().find(|(_, x)| x.0.eq_ignore_ascii_case(&v.0)) {
                if e.1.1.is_empty() { e.1.1 = v.1.clone(); }
                if e.1.2.is_empty() { e.1.2 = v.2.clone(); }
                if e.1.3.is_empty() { e.1.3 = v.3.clone(); }
                if e.1.4.is_none() { e.1.4 = v.4; }
                if e.1.5.is_empty() { e.1.5 = v.5.clone(); }
                continue;
            }
        }
        merged.push((prefix, v));
    }
    for (prefix, (mac, hostname, ip, interface, ssid_index, signal)) in merged {
        if mac.is_empty() && hostname.is_empty() && ip.is_empty() {
            continue;
        }
        let iface = if !interface.is_empty() {
            interface
        } else if prefix.contains("AssociatedDevice") {
            "WiFi".to_string()
        } else {
            "LAN".to_string()
        };
        tx.execute(
            "INSERT INTO connected_devices(serial,mac,hostname,ip,interface,ssid_index,signal,source,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(serial,mac,hostname,ip) DO UPDATE SET
               hostname=CASE WHEN excluded.hostname='' THEN connected_devices.hostname ELSE excluded.hostname END,
               ip=CASE WHEN excluded.ip='' THEN connected_devices.ip ELSE excluded.ip END,
               interface=excluded.interface,
               ssid_index=COALESCE(excluded.ssid_index, connected_devices.ssid_index),
               signal=CASE WHEN excluded.signal='' THEN connected_devices.signal ELSE excluded.signal END,
               source=excluded.source, updated_at=excluded.updated_at",
            params![serial, mac, hostname, ip, iface, ssid_index, signal, prefix, now],
        )?;
    }
    Ok(())
}

/// Nilai optik modem bervariasi: "-23.5", "-2350" (x100), "32635" (0.01 dBm
/// unsigned Huawei: nilai/100 - 655.35?) — di sini hanya normalisasi aman:
/// bila |v| > 100 dan <= 10000, anggap satuan 0,01 dBm. Sisanya apa adanya.
/// Normalisasi pasti menunggu kamus export + modem nyata.
pub fn parse_optical(raw: &str) -> Result<f64, std::num::ParseFloatError> {
    let v: f64 = raw.trim().parse()?;
    if v.abs() > 100.0 && v.abs() <= 10000.0 {
        Ok(v / 100.0)
    } else {
        Ok(v)
    }
}

/// Normalisasi optik per jenis dari nilai mentah modem asli, dengan
/// pagar rentang wajar. Bukti live 2026-12-17: RX tampil positif
/// 36/83/57/27/93 dB hijau, TX 17480 dBm, suhu 12727 C.
/// - RX: redaman wajar -45..0 dB. Nilai positif <=45 = besaran
///   redaman (tanda dibalik). Skala 0,01 dB (-2350 -> -23,5) dan
///   unsigned 16-bit Huawei (63185 -> -23,5) dikenali. Di luar itu
///   ditolak (None) agar tidak tampil angka karangan.
/// - TX: wajar -10..+10 dBm; skala 0,01 dan 0,0001 (17480 -> 1,748).
/// - Suhu: wajar 0..90 C; skala 0,1 dan 0,01. 12727 ditolak.
pub fn normalize_optical(col: &str, raw: &str) -> Option<f64> { normalize_optical_profile(col, raw, "") }

/// Angka mentah optik: terima akhiran satuan ("-25.69 dBm"),
/// koma desimal Indonesia ("-25,69"), dan spasi. Tanpa ini nilai
/// asli sebagian firmware gagal parse -> RX belum terbaca / jalur
/// lain yang salah skala yang menang.
pub fn parse_optical_value(raw: &str) -> Option<f64> {
    let mut t = raw.trim().to_ascii_lowercase();
    for suf in ["dbm", "db", "mw", "uw", "µw"] {
        if let Some(x) = t.strip_suffix(suf) { t = x.trim().to_string(); break; }
    }
    if t.contains(',') && !t.contains('.') { t = t.replace(',', "."); }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Kunci jalur optik tanpa tanda hubung/garis bawah/kapital agar
/// varian ejaan vendor (X_CT-COM / X_CT_COM / X_CTCOM, WANDevice.2,
/// OpticalTransceiver.RXPower) tetap kena skala jalurnya, bukan
/// jatuh ke rumus generik yang menghasilkan redaman besar palsu.
fn optical_path_key(path: &str) -> String {
    path.chars().filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>().to_ascii_uppercase()
}

/// Skala RX mentah beda per jalur vendor (kamus AliJaya/genieacs-
/// multitab Imam): ZTE WANPON /100-100, CMCC GPON /500-40, CMCC
/// EPON /1000, CT-COM (GM220) /10000, CU /100, Huawei/FiberHome
/// centi-dBm bertanda /100. Audit 2026-12-18 (Imam: masih ada
/// redaman besar tidak sesuai kenyataan):
/// - Nilai besar pada jalur berskala dikenal yang hasil rumusnya
///   di luar rentang wajar TIDAK lagi jatuh ke rumus generik
///   (dulu ZTE mentah 2700 -> rumus jalur -73 ditolak lalu generik
///   centi -27,0 menang atas jalur lain yang benar -25,7).
///   Jalur itu dianggap tidak valid; kandidat jalur lain / konsensus
///   yang dipakai, bukan angka karangan.
/// - Varian ejaan jalur dikenali lewat optical_path_key.
pub fn normalize_optical_path(col: &str, raw: &str, profile: &str, path: &str) -> Option<f64> {
    if col == "rx_power" {
        if let Some(v) = parse_optical_value(raw) {
            let k = optical_path_key(path);
            // (rumus jalur, ambang mentah besar khas skala itu)
            let cand: Option<(f64, bool)> =
                if k.contains("ZTECOMWANPON") || k.contains("ZTEWANPON") {
                    (v > 1000.0).then_some((v / 100.0 - 100.0, true))
                } else if k.contains("CMCCGPON") {
                    (v > 1000.0).then_some((v / 500.0 - 40.0, true))
                } else if k.contains("CMCCEPON") {
                    (v.abs() > 5000.0).then_some((-v.abs() / 1000.0, true))
                } else if k.contains("CTCOMEPON") || k.contains("CTCOMGPON")
                    || k.contains("CTEPON") || k.contains("CTGPON") {
                    (v.abs() > 50000.0).then_some((-v.abs() / 10000.0, true))
                } else if k.contains("CUWANEPON") || k.contains("XCU") {
                    (v.abs() > 1000.0).then_some((-v.abs() / 100.0, true))
                } else { None };
            if let Some((x, known_scale)) = cand {
                if (-45.0..=-5.0).contains(&x) {
                    return Some((x * 100.0).round() / 100.0);
                }
                if known_scale { return None; }
            }
        }
    }
    normalize_optical_profile(col, raw, profile)
}

/// Peringkat jalur RX terhadap profil: jalur persis profil dulu,
/// lalu jalur vendor sama walau WANDevice/indeks beda, lalu
/// Device.Optical / WANCommon, terakhir jalur tak dikenal. Dulu
/// semua jalur di luar daftar profil seri di peringkat MAX dan
/// urutan alfabet nama yang menentukan -> jalur salah skala bisa
/// menang hanya karena namanya lebih awal.
pub fn rx_path_rank(profile: &crate::vendor::Profile, path: &str) -> usize {
    if let Some(i) = profile.rx_paths.iter().position(|p| *p == path) {
        return i;
    }
    let parent = |p: &str| optical_path_key(p.rsplit_once('.').map(|(a, _)| a).unwrap_or(p));
    let pk = parent(path);
    // Segmen vendor = bagian sesudah WANDevice.<n> (atau Device.Optical).
    let vendor_seg = |p: &str| -> String {
        let seg: Vec<&str> = p.split('.').collect();
        seg.iter().position(|x| x.contains("InterfaceConfig")
                || x.contains("OpticalTransceiver") || *x == "Optical")
            .map(|i| optical_path_key(seg[i]))
            .unwrap_or_default()
    };
    let vs = vendor_seg(path);
    if !vs.is_empty() {
        if let Some(i) = profile.rx_paths.iter()
            .position(|p| vendor_seg(p) == vs) {
            return 10 + i;
        }
    }
    let _ = pk;
    if path.starts_with("Device.Optical") { return 50; }
    if path.contains("WANCommonInterfaceConfig") { return 60; }
    90
}

/// Pilih RX dari kandidat (peringkat, nilai dBm) beberapa jalur
/// satu modem. Satu modem sering melaporkan 2-4 jalur RX sekaligus
/// dengan skala berbeda; jalur utama yang salah skala menghasilkan
/// redaman besar palsu (mis. -34,6) padahal jalur lain sepakat
/// -25,7. Konsensus: >=3 kandidat -> terdekat median; 2 kandidat
/// beda jauh (>4 dB) -> yang lebih dekat redaman wajar armada
/// (-23,5), kecuali keduanya kritis (<= -28, kesepakatan kritis
/// asli tidak disamarkan); beda kecil -> peringkat jalur utama.
pub fn pick_rx_candidate(cands: &[(usize, f64)]) -> Option<f64> {
    if cands.is_empty() { return None; }
    let mut sorted: Vec<(usize, f64)> = cands.to_vec();
    sorted.sort_by_key(|(r, _)| *r);
    if sorted.len() == 1 { return Some(sorted[0].1); }
    let mut vals: Vec<f64> = sorted.iter().map(|(_, v)| *v).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if sorted.len() >= 3 {
        let median = vals[vals.len() / 2];
        return sorted.iter()
            .min_by(|a, b| {
                let da = (a.1 - median).abs(); let db = (b.1 - median).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.0.cmp(&b.0))
            })
            .map(|(_, v)| *v);
    }
    let (a, b) = (sorted[0].1, sorted[1].1);
    if (a - b).abs() > 4.0 && !(a <= -28.0 && b <= -28.0) {
        let typical = -23.5;
        return Some(if (a - typical).abs() <= (b - typical).abs() { a } else { b });
    }
    Some(a)
}

pub fn normalize_optical_profile(col: &str, raw: &str, profile: &str) -> Option<f64> {
    let v = parse_optical_value(raw)?;
    let in_range = |x: f64, lo: f64, hi: f64| (lo..=hi).contains(&x);
    let round2 = |x: f64| (x * 100.0).round() / 100.0;
    match col {
        "rx_power" => {
            if v == 0.0 || v >= 65535.0 { return None; } // LOS / sentinel
            if in_range(v, -45.0, -0.1) { return Some(round2(v)); }
            // Negatif berskala: centi (-2350), milli (-23500, TR-181
            // Dbm1000 / CMCC EPON varian), per-10000 (-235000, CT-COM
            // varian). Dulu hanya /100: -25000 -> -250 ditolak, RX
            // belum terbaca atau jalur salah skala yang tampil.
            if v <= -50.0 {
                for d in [100.0, 1000.0, 10000.0] {
                    if in_range(v / d, -45.0, -5.0) { return Some(round2(v / d)); }
                }
                return None;
            }
            // Unsigned 16-bit satuan 0,01 dB: 65535 = 0 dB (63185 -> -23,5).
            if v > 45000.0 {
                let u = (v - 65535.0) / 100.0;
                if in_range(u, -45.0, -5.0) { return Some(round2(u)); }
            }
            // Milli-dBm besaran (25690 -> -25,69).
            if v > 4500.0 && in_range(v / 1000.0, 5.0, 45.0) {
                return Some(round2(-v / 1000.0));
            }
            if v > 0.0 && v < 1.0 {
                // Satuan mW (0,0027 mW = -25,69 dBm); dulu tampil -0,00 dB.
                let dbm = 10.0 * v.log10();
                if in_range(dbm, -40.0, -5.0) { return Some(round2(dbm)); }
                return None;
            }
            // Semua merek (rumus universal AliJaya/TR069-RUST): nilai
            // positif bulat kecil = SFF-8472 satuan 0,1 uW,
            // dBm=10log10(v)-40. Bukti Imam: mentah 27 = OLT -25,6864,
            // 25 -> -26,0206, 30 -> -25,2288 persis nilai OLT.
            // Mentah bulat >=1000 bukan SFF armada ini (hasilnya
            // >-10 dBm, tidak pernah terlihat; terkuat -15,8) melainkan
            // centi besaran (2700 -> -27,0) pada jalur tanpa skala
            // khusus; jalur berskala dikenal sudah ditangani di atas
            // dan tidak jatuh ke sini bila rumusnya tidak wajar.
            if v >= 1.0 && v.fract() == 0.0 {
                if v >= 1000.0 && v <= 4500.0 { return Some(round2(-v / 100.0)); }
                if v < 1000.0 {
                    let dbm = 10.0 * v.log10() - 40.0;
                    if in_range(dbm, -40.0, -8.0) { return Some(round2(dbm)); }
                }
                return None;
            }
            // Besaran desimal (25,69 -> -25,69).
            if in_range(v, 0.0, 45.0) && v != 0.0 { return Some(round2(-v)); }
            None
        }
        "tx_power" => {
            if v != 0.0 && in_range(v, -10.0, 10.0) { return Some(v); }
            for d in [100.0, 1000.0, 10000.0] {
                if in_range(v / d, -10.0, 10.0) && (v / d).abs() >= 0.1 {
                    return Some(v / d);
                }
            }
            None
        }
        "temperature" => {
            // Suhu modem wajar 5..85 C. Nilai langsung >85 atau skala
            // ambigu yang hasilnya >75 ditolak, tidak ditampilkan.
            if in_range(v, 5.0, 85.0) { return Some(v); }
            for d in [10.0, 100.0, 256.0] {
                if v >= d * 10.0 && in_range(v / d, 5.0, 75.0) { return Some(v / d); }
            }
            None
        }
        _ => parse_optical(raw).ok(),
    }
}

/// Saring nilai optik lama yang sudah tersimpan salah skala sebelum
/// tampil di API/panel/Billing.
pub fn sanitize_optical(col: &str, v: Option<f64>) -> Option<f64> {
    v.and_then(|x| normalize_optical(col, &x.to_string()))
}
/// RX tersimpan sudah dBm hasil normalize saat ingest/enrichment
/// parameter mentah. JANGAN tafsir ulang: RX kritis asli -36 dBm
/// dulu diubah rumus SFF menjadi -24,44 sehingga tampil sehat dan
/// alarm hilang. Nilai lama salah skala diperbaiki enrichment dari
/// parameter mentah / summon berikutnya, bukan tebakan di sini.
pub fn sanitize_rx_profile(v: Option<f64>, _profile: &str) -> Option<f64> {
    v.filter(|x| (-45.0..=-5.0).contains(x))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Db, String) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = format!(
            "{}/gobesnet-acs-test-{}-{}.db",
            std::env::temp_dir().display(),
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        );
        let _ = std::fs::remove_file(&path);
        (Db::open(&path).unwrap(), path)
    }

    #[test]
    fn inform_upsert_and_task_lifecycle() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        db.upsert_inform(
            "Huawei", "001E10", "HG8145V5", "HWTC001", profile.name,
            &["2 PERIODIC".into()], "192.168.4.100",
            &[
                (profile.rx_power.into(), "-23.5".into()),
                (profile.pppoe_username.into(), "pelanggan01".into()),
                (profile.ssid_24.into(), "GobesNet-Wifi".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations".into(), "3".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.TotalAssociations".into(), "2".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.SSID".into(), "GobesNet-Voucher".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID".into(), "GobesNet-Wifi-5G".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.6.SSID".into(), "GobesNet-Voucher-5G".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.MACAddress".into(), "AA:BB:CC:DD:EE:01".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.IPAddress".into(), "192.168.1.10".into()),
                ("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.HostName".into(), "hp-pelanggan".into()),
                ("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.MACAddress".into(), "AA:BB:CC:DD:EE:02".into()),
                ("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.IPAddress".into(), "192.168.1.11".into()),
                ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN".into(), "100".into()),
                ("InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode".into(), "GPON".into()),
                ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase".into(), "rahasia123".into()),
            ],
            profile,
        ).unwrap();
        let detail = db.device_detail("HWTC001").unwrap();
        assert_eq!(detail["rx_power"], -23.5);
        assert_eq!(detail["pppoe_username"], "pelanggan01");
        assert_eq!(detail["ssid_24"], "GobesNet-Wifi");
        assert_eq!(detail["online"], true);
        assert_eq!(detail["wifi_clients_total"], 5);
        let labels: Vec<&str> = detail["ssids"].as_array().unwrap().iter()
            .map(|x| x["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["SSID 1", "SSID 2", "SSID 5", "SSID 6"]);
        assert_eq!(detail["rx_display"], "-23,5 dB");
        assert_eq!(detail["wifi_associations"].as_array().unwrap().len(), 4);
        assert_eq!(detail["connected_devices"].as_array().unwrap().len(), 2);
        assert_eq!(detail["connected_devices_proven"], false);
        assert_eq!(detail["vlan_id"], "100");
        assert_eq!(detail["pon_mode"], "GPON");
        // sandi tidak boleh tampil
        let text = detail.to_string();
        assert!(!text.contains("rahasia123"), "sandi bocor: {}", text);

        // Search "voucher" ketemu SSID bernama -VOC/Voucher.
        assert_eq!(db.list_devices("voucher").len(), 1);
        // Nama penuh ketemu PPPoE berstrip: "IIS Susanti" -> @NUS-IIS-SUSANTI.
        { let c=db.lock_conn();
          let _=c.execute("UPDATE devices SET pppoe_username='@NUS-IIS-SUSANTI' WHERE serial='HWTC001'",[]); }
        assert_eq!(db.list_devices("IIS Susanti").len(), 1, "search nama penuh");
        assert_eq!(db.list_devices("susanti iis").len(), 1);
        // Reboot harus mendahului summon yang sudah antre.
        db.create_summon_groups("HWTC001", profile, "HG8145V5", true, "acs-auto");
        let id = db.create_task("HWTC001", "reboot", &json!({}), "uji").unwrap();
        let (tid, kind, _) = db.next_task("HWTC001").unwrap();
        assert_eq!((tid, kind.as_str()), (id, "reboot"));
        assert_eq!(db.sent_task("HWTC001").unwrap().0, id);
        db.finish_task(id, "done", "ok");
        assert!(db.sent_task("HWTC001").is_none());
        let _ = std::fs::remove_file(path);
    }


    #[test]
    fn startup_cepat_leaf_rusak_dimigrasi_latar() {
        // Regresi 2026-12-17 23.44: backfill leaf lama (rumus salah,
        // leaf berisi titik) di-UPDATE satu-satu tanpa transaksi
        // sebelum port bind -> health/port tidak dengar, rollback,
        // ACS offline. open_fast tidak boleh memblokir startup;
        // migrate_heavy memperbaiki per chunk transaksi.
        let (db, path) = temp_db();
        {
            let mut c = db.lock_conn();
            let tx = c.transaction().unwrap();
            tx.execute("INSERT INTO devices(serial,pppoe_username,last_inform)
                        VALUES('HWTC001','@NUS-IIS-SUSANTI',strftime('%s','now'))", []).unwrap();
            {
                let mut st = tx.prepare(
                    "INSERT INTO device_params(serial,name,value,updated_at,leaf)
                     VALUES('HWTC001',?1,'x',0,?2)").unwrap();
                for i in 0..20000 {
                    // Separuh leaf rusak berisi titik, separuh kosong.
                    let leaf = if i % 2 == 0 {
                        "LANDevice.1.WLANConfiguration.1.SSID"
                    } else { "" };
                    st.execute(params![
                        format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", i),
                        leaf]).unwrap();
                }
            }
            tx.commit().unwrap();
        }
        drop(db);
        let t = std::time::Instant::now();
        let db = Db::open_fast(&path).unwrap();
        assert!(t.elapsed() < std::time::Duration::from_secs(5),
                "open_fast memblokir startup: {:?}", t.elapsed());
        // Search nama penuh tetap jalan sebelum migrasi selesai.
        assert_eq!(db.list_devices("IIS Susanti").len(), 1);
        let t = std::time::Instant::now();
        db.migrate_heavy();
        assert!(t.elapsed() < std::time::Duration::from_secs(10),
                "migrate_heavy lambat: {:?}", t.elapsed());
        {
            let c = db.lock_conn();
            let bad: i64 = c.query_row(
                "SELECT COUNT(*) FROM device_params
                 WHERE leaf='' OR instr(leaf,'.')>0", [], |r| r.get(0)).unwrap();
            assert_eq!(bad, 0, "leaf rusak tersisa");
            let ssid: i64 = c.query_row(
                "SELECT COUNT(*) FROM device_params WHERE leaf='SSID'",
                [], |r| r.get(0)).unwrap();
            assert_eq!(ssid, 20000);
        }
        // Idempoten: migrasi kedua tidak mengerjakan apa-apa lagi.
        db.migrate_heavy();
        assert_eq!(db.list_devices("susanti iis").len(), 1);
        let _ = std::fs::remove_file(path);
    }


    #[test]
    fn normalisasi_optik_nilai_live() {
        // Bukti live: RX positif 36/83/57/27/93, TX 17480, suhu 12727.
        // Non-Huawei SFF 0,1uW: 36->-24,4 45->-23,5 (bukan -36/-45).
        assert_eq!(normalize_optical("rx_power", "36"), Some(-24.44));
        assert_eq!(normalize_optical("rx_power", "45"), Some(-23.47));
        assert_eq!(normalize_optical_profile("rx_power", "36", "huawei"), Some(-24.44));
        // Contoh Imam: mentah 27/25/30 = OLT -25,6864/-26,0206/-25,2288,
        // bukan mentok -27 besaran.
        assert_eq!(normalize_optical_profile("rx_power", "27", "huawei"), Some(-25.69));
        assert_eq!(normalize_optical_profile("rx_power", "25", "huawei"), Some(-26.02));
        assert_eq!(normalize_optical_profile("rx_power", "30", "huawei"), Some(-25.23));
        assert_eq!(sanitize_rx_profile(Some(-36.0), "zte"), Some(-36.0)); // kritis asli tidak disamarkan
        assert_eq!(sanitize_rx_profile(Some(-36.0), "huawei"), Some(-36.0));
        assert_eq!(normalize_optical("rx_power", "-23.5"), Some(-23.5));
        assert_eq!(normalize_optical("rx_power", "-2350"), Some(-23.5));
        assert_eq!(normalize_optical("tx_power", "17480"), Some(1.748));
        assert_eq!(normalize_optical("tx_power", "2.1"), Some(2.1));
        assert_eq!(normalize_optical("temperature", "12727"), Some(12727.0/256.0)); // SFF 1/256C, rumus genieacs-multitab
        assert_eq!(normalize_optical("temperature", "41.0"), Some(41.0));
        assert_eq!(normalize_optical("temperature", "415"), Some(41.5));
        assert_eq!(normalize_optical("temperature", "95"), None);
        assert_eq!(normalize_optical("temperature", "0"), None);
        // Skala per jalur vendor (kamus AliJaya): mentah besar tidak
        // lagi ditolak, 7500 = -25,0 asli (bukan 27 salah skala).
        assert_eq!(normalize_optical_path("rx_power", "7500", "zte",
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower"),
            Some(-25.0));
        assert_eq!(normalize_optical_path("rx_power", "7500", "ciot-xpon",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower"),
            Some(-25.0));
        assert_eq!(normalize_optical_path("rx_power", "-25000", "ciot-xpon",
            "InternetGatewayDevice.WANDevice.1.X_CMCC_EponInterfaceConfig.RXPower"),
            Some(-25.0));
        assert_eq!(normalize_optical_path("rx_power", "-250000", "ciot-xpon",
            "InternetGatewayDevice.WANDevice.1.X_CT-COM_EponInterfaceConfig.RXPower"),
            Some(-25.0));
        // Audit 2026-12-18: varian ejaan jalur tetap kena skala,
        // nilai besar jalur berskala yang tidak wajar tidak jatuh
        // ke generik centi (redaman besar palsu), satuan/koma/milli.
        assert_eq!(normalize_optical_path("rx_power", "-250000", "ciot-xpon",
            "InternetGatewayDevice.WANDevice.2.X_CT_COM_GponInterfaceConfig.RXPower"),
            Some(-25.0));
        assert_eq!(normalize_optical_path("rx_power", "2700", "zte",
            "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower"),
            None);
        assert_eq!(normalize_optical("rx_power", "-25,69 dBm"), Some(-25.69));
        assert_eq!(normalize_optical("rx_power", "-25690"), Some(-25.69));
        assert_eq!(normalize_optical("rx_power", "25690"), Some(-25.69));
        assert_eq!(normalize_optical("rx_power", "0.0027"), Some(-25.69));
        assert_eq!(normalize_optical("rx_power", "63185"), Some(-23.5));
        assert_eq!(normalize_optical("rx_power", "0"), None);
        assert_eq!(normalize_optical("rx_power", "65535"), None);
        // Konsensus: jalur utama salah skala -34,6 kalah dari dua
        // jalur sepakat -25,7; kritis asli sepakat tidak disamarkan.
        assert_eq!(pick_rx_candidate(&[(0,-34.6),(2,-25.69),(4,-25.68)]), Some(-25.69));
        assert_eq!(pick_rx_candidate(&[(0,-34.6),(2,-25.69)]), Some(-25.69));
        assert_eq!(pick_rx_candidate(&[(0,-36.0),(2,-31.0)]), Some(-36.0));
        assert_eq!(pick_rx_candidate(&[(0,-27.0),(2,-25.69)]), Some(-27.0));
    }

        #[test]
    fn hapus_massal_pulih_saat_inform_dan_kandidat_pemulihan() {
        // Regresi 2026-12-18: hapus semua Unconfigured (belum pairing)
        // menghapus armada, RX terbaca 4/219. Data terhapus diarsipkan
        // dan pulih saat modem inform lagi; modem data kosong online
        // masuk kandidat summon pemulihan.
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        db.upsert_inform("Huawei", "001E10", "HG8145V5", "HWTCREC1",
            profile.name, &["2 PERIODIC".into()], "192.168.4.100",
            &[(profile.rx_power.into(), "27".into()),
              (profile.pppoe_username.into(), "@MDM-REC".into()),
              (profile.ssid_24.into(), "REC-24".into())], profile).unwrap();
        assert_eq!(db.delete_devices(&["HWTCREC1".to_string()]), 1);
        assert_eq!(db.list_devices("").len(), 0);
        // Modem inform lagi (data kosong) -> kandidat pemulihan.
        db.record_inform("HWTCREC1", "HG8145V5", &["2 PERIODIC".into()], "192.168.4.100");
        assert!(db.recovery_candidates(30).contains(&"HWTCREC1".to_string()));
        // Arsip dipulihkan: RX/PPPoE/SSID kembali tanpa summon.
        assert!(db.restore_archived("HWTCREC1"));
        let d = &db.list_devices("")[0];
        assert_eq!(d["rx_power"], -25.69);
        assert_eq!(d["pppoe_username"], "@MDM-REC");
        assert_eq!(d["ssid_24"], "REC-24");
        assert!(!db.restore_archived("HWTCREC1"), "arsip sekali pakai");
        let _ = std::fs::remove_file(path);
    }

#[test]
    fn pemulihan_ssid_kurang_dari_empat_dan_discover_tidak_memblokir() {
        // Regresi 2026-12-18: RX pulih 217/222 tetapi 132 belum
        // lengkap karena SSID baru 1-2 tidak masuk sweep (hanya
        // ssid_24 NULL), dan discover pending memblokir summon.
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("F670L", "ZTE");
        db.upsert_inform("ZTE", "000000", "F670L", "RECSSID1",
            profile.name, &["2 PERIODIC".into()], "192.168.4.101",
            &[(profile.rx_power.into(), "-21.0".into()),
              (profile.pppoe_username.into(), "@REC-SSID".into()),
              (profile.ssid_24.into(), "REC-24".into())], profile).unwrap();
        db.record_inform("RECSSID1", "F670L", &["2 PERIODIC".into()], "192.168.4.101");
        assert!(db.recovery_candidates(30).contains(&"RECSSID1".to_string()),
            "SSID <4 harus masuk kandidat pemulihan walau RX/PPPoE/ssid_24 terisi");
        assert!(db.ensure_discover("RECSSID1",
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.") > 0);
        assert!(db.create_summon_groups("RECSSID1", profile, "F670L", true, "acs-auto") > 0,
            "discover terbuka tidak boleh memblokir summon");
        let _ = std::fs::remove_file(path);
    }

#[test]
    fn sweep_tidak_starvation_dan_pending_macet_terdeteksi() {
        // Regresi 2026-12-18: RX mentok 217/222, SSID 132 tidak
        // turun. Kandidat urut inform terbaru + yang baru selesai
        // summon menempati slot; throttle balapan sweep; pending
        // macet tidak pernah di-CR.
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("F670L", "ZTE");
        for serial in ["RECSTAR1", "RECSTAR2"] {
            db.upsert_inform("ZTE", "000000", "F670L", serial,
                profile.name, &["2 PERIODIC".into()], "192.168.4.102",
                &[(profile.rx_power.into(), "-21.0".into()),
                  (profile.pppoe_username.into(), "@REC".into()),
                  (profile.ssid_24.into(), "REC-24".into())], profile).unwrap();
            db.record_inform(serial, "F670L", &["2 PERIODIC".into()], "192.168.4.102");
        }
        // RECSTAR1 baru selesai summon: tidak boleh menempati slot.
        assert!(db.create_summon_groups("RECSTAR1", profile, "F670L", true, "acs-auto") > 0);
        let (tid, _, _) = db.next_task("RECSTAR1").unwrap();
        db.finish_task(tid, "done", "uji");
        let cands = db.recovery_candidates(30);
        assert!(!cands.contains(&"RECSTAR1".to_string()),
            "baru selesai summon tidak menempati slot kandidat");
        assert!(cands.contains(&"RECSTAR2".to_string()));
        // force bypass throttle: ensure biasa kedua kali tertahan,
        // force tetap membuat summon (discover/summon baru).
        assert!(db.ensure_auto_summon_force("RECSTAR2", true, true));
        // Pending macet >3 menit terdeteksi untuk di-CR sweep.
        {
            let conn = db.lock_conn();
            let _ = conn.execute(
                "UPDATE tasks SET created_at=?1 WHERE serial='RECSTAR2' AND status='pending'",
                params![now_unix() - 600]);
        }
        assert!(db.stale_pending_summon(30).contains(&"RECSTAR2".to_string()),
            "pending macet harus terdeteksi sweep");
        let _ = std::fs::remove_file(path);
    }

#[test]
    fn hapus_unconfigured_hanya_data_acs() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        for serial in ["HWTCDEL1", "HWTCDEL2"] {
            db.upsert_inform("Huawei", "001E10", "HG8145V5", serial,
                profile.name, &["2 PERIODIC".into()], "192.168.4.100",
                &[(profile.rx_power.into(), "27".into())], profile).unwrap();
        }
        assert_eq!(db.list_devices("").len(), 2);
        // Tandai satu-satu: hanya yang ditandai terhapus.
        assert_eq!(db.delete_devices(&["HWTCDEL1".to_string()]), 1);
        let left = db.list_devices("");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0]["serial"], "HWTCDEL2");
        assert_eq!(left[0]["rx_power"], -25.69);
        // Hapus semua sisa; serial tak dikenal tidak dihitung.
        assert_eq!(db.delete_devices(&["HWTCDEL2".to_string(), "TIDAKADA".to_string()]), 1);
        assert_eq!(db.list_devices("").len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn odp_port_terpakai_sisa_penuh() {
        let (db, path) = temp_db();
        assert!(db.upsert_odp("ODP-MDM-01", None, None, "RT015", 8));
        assert!(!db.upsert_odp("ODP-X", None, None, "", 999));
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        for i in 0..8 {
            let serial = format!("HWTCODP{}", i);
            db.upsert_inform("Huawei", "001E10", "HG8145V5", &serial,
                profile.name, &["2 PERIODIC".into()], "192.168.4.100",
                &[], profile).unwrap();
            assert!(db.update_device_meta_full(&serial, None, None, None, None, None,
                Some("ODP-MDM-01")));
        }
        let odp = db.list_odp();
        assert_eq!(odp.len(), 1);
        assert_eq!(odp[0]["ports"], 8);
        assert_eq!(odp[0]["port_used"], 8);
        assert_eq!(odp[0]["port_free"], 0);
        assert_eq!(odp[0]["port_full"], true);
        assert_eq!(odp[0]["port_status"], "penuh");
        // Naikkan jadi 16 port: sisa 8, tidak penuh lagi.
        assert!(db.upsert_odp("ODP-MDM-01", None, None, "RT015", 16));
        let odp = db.list_odp();
        assert_eq!(odp[0]["port_free"], 8);
        assert_eq!(odp[0]["port_status"], "sisa");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn summon_tidak_dobel() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        db.upsert_inform("Huawei", "001E10", "HG8145V5", "HWTC003", profile.name,
            &["2 PERIODIC".into()], "192.168.4.102", &[], profile).unwrap();
        let first = db.create_summon_groups("HWTC003", profile, "HG8145V5", true, "admin");
        assert_eq!(first, 1, "satu klik tepat satu tugas summon");
        assert_eq!(db.open_summon_count("HWTC003"), 1);
        // Klik kedua / auto saat set pertama masih terbuka: 0 tugas baru.
        assert_eq!(db.create_summon_groups("HWTC003", profile, "HG8145V5", true, "admin"), 0);
        assert_eq!(db.create_summon_groups("HWTC003", profile, "HG8145V5", true, "acs-auto"), 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn ssid_semua_ditampilkan() {
        // Koreksi Imam: enable 2 tampil 2, SSID nonaktif disaring dari
        // daftar/detail/API dan label mengikuti SSID aktif.
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        let w = |i: i64, leaf: &str| format!(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.{}", i, leaf);
        db.upsert_inform("Huawei", "001E10", "HG8145V5", "HWTC002", profile.name,
            &["2 PERIODIC".into()], "192.168.4.101",
            &[(w(1,"SSID"), "Rumah".into()), (w(1,"Enable"), "1".into()),
              (w(1,"TotalAssociations"), "3".into()),
              (w(2,"SSID"), "VoucherMati".into()), (w(2,"Enable"), "0".into()),
              (w(2,"TotalAssociations"), "9".into()),
              (w(5,"SSID"), "Rumah-5G".into()), (w(5,"Enable"), "true".into()),
              (w(6,"SSID"), "Voucher-5G-Mati".into()), (w(6,"Enable"), "false".into()),
              // Enable bersarang subtree Huawei (WPS mati) bukan status
              // SSID: tidak boleh menyembunyikan Rumah/Rumah-5G.
              (w(1,"WPS.Enable"), "0".into()),
              (w(5,"WPS.Enable"), "0".into()),
              (w(2,"WPS.Enable"), "1".into())],
            profile).unwrap();
        let d = db.device_detail("HWTC002").unwrap();
        let names: Vec<&str> = d["ssids"].as_array().unwrap().iter()
            .map(|x| x["ssid"].as_str().unwrap()).collect();
        assert_eq!(names, ["Rumah", "VoucherMati", "Rumah-5G", "Voucher-5G-Mati"]);
        assert_eq!(d["ssid_24"], "Rumah");
        assert_eq!(d["ssid_5"], "Rumah-5G");
        assert_eq!(d["wifi_clients_total"], 3);
        assert_eq!(d["wifi_associations"].as_array().unwrap().len(), 4);
        assert!(d.to_string().contains("VoucherMati"));
        assert!(!db.list_devices("VoucherMati").is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn olt_poll_pon_otomatis_8_dan_community_tersamar() {
        let (db,path)=temp_db();
        assert!(db.upsert_olt_device(0,"OLT-Utama","HSGQ-E08","192.168.200.2",161,"rahasia","Pusat",true,64));
        let id=db.list_olt_devices()[0]["id"].as_i64().unwrap();
        assert_eq!(db.list_olt_devices()[0]["community_set"],true);
        assert!(!db.list_olt_devices()[0].to_string().contains("rahasia"));
        let onus:Vec<Value>=(1..=8).map(|p|json!({"idx":p.to_string(),"mac":format!("AA:BB:CC:DD:EE:{:02X}",p),
            "name":format!("ONU{}",p),"port":p,"status":if p<8{"online"}else{"offline"},
            "rx_power":-20.0,"tx_power":2.0,"distance_m":100,"serial":""})).collect();
        db.save_olt_poll(id,&onus,"");
        let o=&db.list_olt_devices()[0];
        assert_eq!(o["pon_count"],8); assert_eq!(o["onu_total"],8); assert_eq!(o["onu_online"],7);
        assert_eq!(o["ports"].as_array().unwrap().len(),8);
        assert_eq!(o["onus"].as_array().unwrap().len(),8);
        // Rekomendasi SmartOLT: kapasitas, alarm LOS, unregistered,
        // histori/laporan, interface/SFP, jarak OLT.
        assert_eq!(o["ports"][0]["capacity"],64);
        assert_eq!(o["ports"][0]["free"],63);
        assert_eq!(o["unregistered_total"],8);
        assert!(o["alarms"].to_string().contains("LOS"));
        assert_eq!(o["history"].as_array().unwrap().len(),1);
        assert_eq!(o["report_24h"]["availability_percent"],100.0);
        assert_eq!(o["onus"][0]["distance_olt_m"],100);
        db.save_olt_system(id,"HSGQ EPON version 1.2.3","OLT-Pusat",3600,12);
        db.save_olt_ports(id,&[json!({"if_index":"1","name":"PON1","kind":"pon","oper_status":1,
            "speed_mbps":1250,"in_octets":1000,"out_octets":2000,"in_errors":0,"out_errors":1,
            "sfp_temp_c":45.5,"sfp_rx":null,"sfp_tx":null})]);
        let o=&db.list_olt_devices()[0];
        assert_eq!(o["firmware"],"1.2.3");
        assert_eq!(o["interfaces"][0]["sfp_temp_c"],45.5);
        // Jarak ONU-ODP haversine dari koordinat.
        assert!((haversine_m(-6.2,106.8,-6.201,106.8)-111).abs()<=2);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn audit_sisa_voucher5_model_uptime_tren() {
        assert_eq!(normalize_model("GM630 XPON"),"GM630");
        assert_eq!(normalize_model("S-F670L XPON"),"F670L");
        let (db,path)=temp_db();
        let profile=crate::vendor::profile_for("HG8145V5","Huawei");
        let w=|i:i64,leaf:&str|format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.{}",i,leaf);
        db.upsert_inform("Huawei","001E10","HG8145V5","HWTC099",profile.name,
          &["2 PERIODIC".into()],"192.168.4.109",
          &[(w(1,"SSID"),"Rumah".into()),(w(1,"Enable"),"1".into()),(w(1,"TotalAssociations"),"2".into()),
            (w(6,"SSID"),"Rumah-VOC-5G".into()),(w(6,"Enable"),"1".into()),(w(6,"TotalAssociations"),"3".into()),
            ("InternetGatewayDevice.DeviceInfo.UpTime".into(),"3600".into()),
            ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Uptime".into(),"7200".into())],
          profile).unwrap();
        let d=db.device_detail("HWTC099").unwrap();
        let labels:Vec<&str>=d["ssids"].as_array().unwrap().iter().map(|x|x["label"].as_str().unwrap()).collect();
        assert_eq!(labels,["SSID 1","SSID 6"]);
        assert_eq!(d["ssid_5"],"Rumah-VOC-5G");
        assert_eq!(d["wifi_clients_total"],5);
        assert!(d["pppoe_uptime_sec"].is_null());
        db.record_inform("HWTC099","HG8145V5",&["2 PERIODIC".into()],"192.168.4.109");
        assert_eq!(db.inform_trend_24h()[23]["modems"],1);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn auto_summon_once_until_detail_filled() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("AZV-63V9", "AZVG");
        // Inform minim seperti modem asli Imam: detail kosong.
        db.upsert_inform(
            "AZVG", "000000", "AZV-63V9", "AZVGSIM001", profile.name,
            &["2 PERIODIC".into()], "192.168.99.30",
            &[("InternetGatewayDevice.DeviceInfo.SoftwareVersion".into(), "V9.0.10PT11".into())],
            profile,
        ).unwrap();
        assert!(db.ensure_auto_summon("AZVGSIM001"), "summon pertama harus diantrekan");
        assert!(!db.ensure_auto_summon("AZVGSIM001"), "tidak boleh dobel saat masih terbuka");
        // Discovery didahulukan; lewati sampai tugas summon pertama.
        let (id, kind, payload) = loop {
            let t = db.next_task("AZVGSIM001").unwrap();
            if t.1 == "summon" { break t; }
            db.finish_task(t.0, "done", "ok");
        };
        assert_eq!(kind, "summon");
        assert_eq!(payload["auto"], true);
        assert_eq!(payload["group"], "summon");
        let paths=payload["paths"].as_array().unwrap();
        assert!(paths.iter().any(|x|x=="InternetGatewayDevice.WANDevice.1.WANConnectionDevice."));
        assert!(!paths.iter().any(|x|x=="InternetGatewayDevice.WANDevice.1."), "bukan subtree raksasa");
        assert!(paths.iter().any(|x|x.as_str().unwrap_or("").contains("InterfaceConfig.")), "AZV jalur RX vendor");
        db.finish_task(id, "done", "ok");
        while let Some((tid, _, _)) = db.next_task("AZVGSIM001") {
            db.finish_task(tid, "done", "ok");
        }
        // Detail masih kosong tapi jeda 1 jam mencegah summon tiap inform.
        assert!(!db.ensure_auto_summon("AZVGSIM001"));
        // Sesudah detail terisi, tidak ada summon otomatis lagi.
        db.apply_params("AZVGSIM001", &[
            (profile.rx_power.into(), "-21.0".into()),
            (profile.ssid_24.into(), "GobesNet-Wifi".into()),
            (profile.pppoe_username.into(), "pelanggan02".into()),
            (profile.temperature.into(), "40.0".into()),
            (profile.uptime.into(), "3600".into()),
        ], profile).unwrap();
        assert!(!db.ensure_auto_summon("AZVGSIM001"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cluster_attention_and_notify_antispam() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("F670L", "ZTE");
        // 6 modem offline berdekatan + RX perhatian/kritis.
        for i in 0..6 {
            db.upsert_inform("ZTE", "000000", "F670L", &format!("CLU{:03}", i),
                profile.name, &["2 PERIODIC".into()], "10.0.0.1",
                &[(profile.rx_power.into(), "-28.5".into())], profile).unwrap();
        }
        {
            let conn = db.lock_conn();
            conn.execute("UPDATE devices SET last_inform=?1",
                         params![now_unix() - 7200]).unwrap();
        }
        // Database baru (ACS baru hidup): banner cluster tidak boleh palsu.
        assert_eq!(db.stats()["offline_cluster"], 0);
        {
            let conn = db.lock_conn();
            conn.execute("UPDATE devices SET created_at=?1",
                         params![now_unix() - 86400]).unwrap();
        }
        let st = db.stats();
        assert_eq!(st["offline_cluster"], 6);
        assert_eq!(st["rx_attention"], 6);
        assert_eq!(st["rx_critical"], 6);
        // Kandidat notifikasi: offline lama + RX kritis, anti-spam sesudah ditandai.
        let cands = db.notify_candidates(30, 6 * 3600);
        assert_eq!(cands.len(), 12);
        for c in &cands {
            db.mark_notified(c["serial"].as_str().unwrap(), c["kind"].as_str().unwrap());
        }
        assert!(db.notify_candidates(30, 6 * 3600).is_empty(), "anti-spam harus menahan");
        // Riwayat RX tercatat + ringkasan firmware + summon belum lengkap.
        let detail = db.device_detail("CLU000").unwrap();
        assert_eq!(detail["rx_history"].as_array().unwrap().len(), 1);
        let fw = db.firmware_summary();
        assert_eq!(fw.len(), 1);
        assert_eq!(fw[0]["count"], 6);
        // Summon massal hanya modem online belum lengkap.
        { let conn=db.lock_conn();
          conn.execute("UPDATE devices SET last_inform=?1 WHERE serial='CLU000'",
              params![now_unix()]).unwrap(); }
        assert!(db.summon_incomplete("uji").0 >= 1);
        assert_eq!(db.summon_incomplete("uji").0, 0, "tidak dobel saat antrean terbuka");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn pppoe_change_area_report_and_periodic_refresh() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        db.upsert_inform("Huawei", "001E10", "HG8145V5", "CHG001", profile.name,
            &["2 PERIODIC".into()], "10.0.0.2",
            &[(profile.pppoe_username.into(), "pelanggan-lama".into())], profile).unwrap();
        db.update_device_meta("CHG001", Some("Budi"), Some("RT015"), None);
        db.apply_params("CHG001",
            &[(profile.pppoe_username.into(), "pelanggan-baru".into())], profile).unwrap();
        let d = db.device_detail("CHG001").unwrap();
        assert_eq!(d["pppoe_previous"], "pelanggan-lama");
        assert!(d["pppoe_changed_at"].as_i64().unwrap() > 0);
        let area = db.area_summary();
        assert_eq!(area[0]["tag"], "RT015");
        assert_eq!(area[0]["online"], 1);
        let report = db.daily_report();
        assert_eq!(report["modem_baru_24jam"].as_array().unwrap().len(), 0, "pendaftaran awal bukan modem baru");
        assert!(report["offline_lama"].as_array().unwrap().is_empty());
        // Refresh berkala: antre sekali, anti-dobel, 0 = mati.
        assert_eq!(db.queue_periodic_refresh(0, 20), 0);
        assert_eq!(db.queue_periodic_refresh(60, 20), 1);
        assert_eq!(db.queue_periodic_refresh(60, 20), 0);
        let refresh_tasks = db.tasks_global(50).iter()
            .filter(|t| t["created_by"]=="acs-refresh").count();
        assert_eq!(refresh_tasks, 1, "refresh harus 1 tugas/modem/siklus, bukan 5 kelompok");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn optical_normalization() {
        assert_eq!(parse_optical("-23.5").unwrap(), -23.5);
        assert_eq!(parse_optical("-2350").unwrap(), -23.5);
        assert_eq!(parse_optical("2.1").unwrap(), 2.1);
    }
    #[test]
    fn pppoe_koneksi_aktif_dan_laporan_31_baris() {
        let (db,path)=temp_db();
        for (serial,model,mf) in [("HGPPPoE","HG8145V5","Huawei"),("AZVPPPoE","AZV-63V9","AZVG")] {
            let profile=crate::vendor::profile_for(model,mf);
            db.upsert_inform(mf,"000000",model,serial,profile.name,
                &["2 PERIODIC".into()],"10.0.0.9",&[],profile).unwrap();
            let p=|conn:i64,leaf:&str|format!(
              "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}.WANPPPConnection.1.{}",conn,leaf);
            db.apply_params(serial,&[
              (p(2,"Username"),"Connected".into()),
              (p(2,"ConnectionStatus"),"Disconnected".into()),
              (p(2,"ExternalIPAddress"),"0.0.0.0".into()),
              (p(1,"Username"),"pelanggan-asli".into()),
              (p(1,"ConnectionStatus"),"Connected".into()),
              (p(1,"ExternalIPAddress"),"192.168.99.10".into()),
              ("InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower".into(),"-23.5".into()),
              ("InternetGatewayDevice.WANDevice.1.X_HW_EponInterfaceConfig.RXPower".into(),"0".into()),
            ],profile).unwrap();
            let d=db.device_detail(serial).unwrap();
            assert_eq!(d["pppoe_username"],"pelanggan-asli", "{}",model);
            assert_eq!(d["pppoe_status"],"Connected");
            assert_eq!(d["wan_ip"],"192.168.99.10");
            assert_eq!(d["rx_power"],-23.5);
        }
        // Laporan: judul dan baris sama-sama 31, statistik snapshot sama.
        let profile=crate::vendor::profile_for("HG8145V5","Huawei");
        for i in 0..31 {
            db.upsert_inform("Huawei","001E10","HG8145V5",&format!("REP{:03}",i),
              profile.name,&["2 PERIODIC".into()],"10.0.0.10",&[],profile).unwrap();
        }
        { let conn=db.lock_conn();
          conn.execute("UPDATE devices SET last_inform=?1 WHERE serial LIKE 'REP%'",
            params![now_unix()-7200]).unwrap(); }
        let r=db.daily_report();
        assert_eq!(r["offline_lama"].as_array().unwrap().len(),31);
        assert_eq!(r["stats"]["offline_lama"],31);
        assert_eq!(r["stats"]["total"],33);
        assert_eq!(r["stats"]["offline"],31);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn prune_purge_fault_hari_ini_cap2000_dan_db_menyusut() {
        // Regresi live: 638 ribu fault HARI INI, DB 103 MB tidak
        // menyusut karena retensi umur + incremental_vacuum no-op.
        let (db,path)=temp_db();
        { let mut conn=db.lock_conn();
          let tx=conn.transaction().unwrap();
          { let mut stmt=tx.prepare(
              "INSERT INTO audit_log(actor,action,serial,detail,created_at) VALUES('acs','task_fault',?1,?2,?3)").unwrap();
            for i in 0..60000 {
                stmt.execute(params![format!("SN{:04}",i%226),
                    format!("9005 Invalid parameter name jalur-{}",i), now_unix()]).unwrap();
            } }
          tx.commit().unwrap(); }
        let before=std::fs::metadata(&path).unwrap().len();
        let r=db.prune();
        assert_eq!(r["fault_rows"],2000,"fault hari ini tetap cap 2000");
        assert_eq!(r["vacuum"],true);
        let after=std::fs::metadata(&path).unwrap().len();
        assert!(after<before/2,"DB harus menyusut: {before} -> {after}");
        // Prune kedua idempoten.
        assert_eq!(db.prune()["fault_rows"],2000);
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn cr_sync_sekali_lalu_tidak_dobel() {
        let (db, path) = temp_db();
        let profile = crate::vendor::profile_for("HG8145V5", "Huawei");
        db.upsert_inform("Huawei", "001E10", "HG8145V5", "HWCR001", profile.name,
            &["2 PERIODIC".into()], "10.0.0.2",
            &[("InternetGatewayDevice.ManagementServer.ConnectionRequestURL".into(),
               "http://10.10.0.5:7547/cr".into())], profile).unwrap();
        // Sinkron diantrekan sekali, tidak dobel saat inform berikutnya.
        assert!(db.ensure_cr_sync("HWCR001"));
        assert!(!db.ensure_cr_sync("HWCR001"));
        let (id, kind, payload) = db.next_task("HWCR001").unwrap();
        assert_eq!(kind, "set");
        assert_eq!(payload["cr_sync"], true);
        let pairs = payload["pairs"].as_array().unwrap();
        assert!(pairs.iter().any(|x| x["name"].as_str().unwrap()
            .ends_with("PeriodicInformInterval") && x["value"] == "60"
            && x["type"] == "xsd:unsignedInt"));
        db.finish_task(id, "done", "ok");
        db.mark_cr_synced("HWCR001");
        assert!(!db.ensure_cr_sync("HWCR001"), "sudah sinkron, jangan antre lagi");
        // Laporan sandi tersamar tidak menimpa kredensial tersimpan.
        db.apply_params("HWCR001",
            &[("InternetGatewayDevice.ManagementServer.ConnectionRequestPassword".into(),
               "********".into())], profile).unwrap();
        let (_, _, pass, _) = db.connection_request("HWCR001").unwrap();
        assert_eq!(pass, db.cr_credentials().1);
        assert!(!db.ensure_cr_sync("HWCR001"));
        let _ = std::fs::remove_file(path);
    }
}
