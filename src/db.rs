//! SQLite: devices, device_params, tasks, audit_log, users.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::sync::Mutex;

pub struct Db(pub Mutex<Connection>);

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Db {
    pub fn open(path: &str) -> rusqlite::Result<Db> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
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
             CREATE TABLE IF NOT EXISTS audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                serial TEXT NOT NULL DEFAULT '',
                detail TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0
             );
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
             CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                salt TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'teknisi',
                created_at INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        // Migrasi kolom tambahan (database lama tanpa kolom ini).
        for (col, ty) in [
            ("device_serial", "TEXT"), ("mac_address", "TEXT"),
            ("vlan_id", "TEXT"), ("pon_mode", "TEXT"),
            ("access_type", "TEXT"), ("pppoe_uptime_sec", "INTEGER"),
        ] {
            let exists: bool = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('devices') WHERE name=?1",
                params![col], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
            if !exists {
                let _ = conn.execute(&format!("ALTER TABLE devices ADD COLUMN {} {}", col, ty), []);
            }
        }
        Ok(Db(Mutex::new(conn)))
    }

    pub fn audit(&self, actor: &str, action: &str, serial: &str, detail: &str) {
        if let Ok(conn) = self.0.lock() {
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
        let mut conn = self.0.lock().unwrap();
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

    pub fn apply_params(
        &self,
        serial: &str,
        params_list: &[(String, String)],
        profile: &crate::vendor::Profile,
    ) -> rusqlite::Result<()> {
        let now = now_unix();
        let mut conn = self.0.lock().unwrap();
        let tx = conn.transaction()?;
        apply_params_tx(&tx, serial, params_list, profile, now)?;
        tx.execute(
            "UPDATE devices SET updated_at=?2 WHERE serial=?1",
            params![serial, now],
        )?;
        tx.commit()
    }

    pub fn device_exists(&self, serial: &str) -> bool {
        let conn = self.0.lock().unwrap();
        conn.query_row("SELECT 1 FROM devices WHERE serial=?1", params![serial], |_| Ok(()))
            .optional()
            .map(|o| o.is_some())
            .unwrap_or(false)
    }

    pub fn device_profile_name(&self, serial: &str) -> Option<(String, String, String)> {
        let conn = self.0.lock().unwrap();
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
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at) VALUES(?1,?2,?3,'pending',?4,?5)",
            params![serial, kind, payload.to_string(), created_by, now_unix()],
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
        let conn = self.0.lock().unwrap();
        let now = now_unix();
        let detail_empty: bool = conn
            .query_row(
                "SELECT rx_power IS NULL OR ssid_24 IS NULL OR pppoe_username IS NULL
                        OR temperature IS NULL OR uptime_sec IS NULL
                 FROM devices WHERE serial=?1",
                params![serial],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !detail_empty {
            return false;
        }
        let open: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                 AND status IN ('pending','sent')",
                params![serial],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if open > 0 {
            return false;
        }
        let recent: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE serial=?1 AND kind IN ('summon','get')
                 AND created_at >= ?2",
                params![serial, now - 3600],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if recent > 0 {
            return false;
        }
        conn.execute(
            "INSERT INTO tasks(serial,kind,payload,status,created_by,created_at)
             VALUES(?1,'summon',?2,'pending','acs-auto',?3)",
            params![serial, json!({"kind": "summon", "auto": true}).to_string(), now],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// Ambil tugas pending tertua untuk perangkat dan tandai sent.
    pub fn next_task(&self, serial: &str) -> Option<(i64, String, Value)> {
        let conn = self.0.lock().unwrap();
        let row = conn
            .query_row(
                "SELECT id,kind,payload FROM tasks WHERE serial=?1 AND status='pending' ORDER BY id LIMIT 1",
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
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT id,kind FROM tasks WHERE serial=?1 AND status='sent' ORDER BY id LIMIT 1",
            params![serial],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn finish_task(&self, id: i64, status: &str, result: &str) {
        if let Ok(conn) = self.0.lock() {
            let _ = conn.execute(
                "UPDATE tasks SET status=?2, result=?3, finished_at=?4 WHERE id=?1",
                params![id, status, result, now_unix()],
            );
        }
    }

    pub fn list_devices(&self, query: &str) -> Vec<Value> {
        let conn = self.0.lock().unwrap();
        let like = format!("%{}%", query);
        let mut stmt = match conn.prepare(
            "SELECT serial,manufacturer,product_class,profile,firmware,last_inform,rx_power,tx_power,temperature,pppoe_username,pppoe_status,wan_ip,ssid_24,ssid_5,uptime_sec,name,tag,billing_customer_id,device_serial,mac_address,vlan_id,pon_mode,access_type,pppoe_uptime_sec,(SELECT COALESCE(SUM(count),0) FROM wifi_associations w WHERE w.serial=devices.serial)
             FROM devices
             WHERE ?1='' OR serial LIKE ?2 OR product_class LIKE ?2 OR pppoe_username LIKE ?2 OR ssid_24 LIKE ?2 OR name LIKE ?2 OR tag LIKE ?2
             ORDER BY last_inform DESC LIMIT 500",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt.query_map(params![query, like], |r| {
            Ok(json!({
                "serial": r.get::<_, String>(0)?,
                "manufacturer": r.get::<_, String>(1)?,
                "product_class": r.get::<_, String>(2)?,
                "profile": r.get::<_, String>(3)?,
                "firmware": r.get::<_, Option<String>>(4)?,
                "last_inform": r.get::<_, i64>(5)?,
                "online": now_unix() - r.get::<_, i64>(5)? <= 900,
                "rx_power": r.get::<_, Option<f64>>(6)?,
                "tx_power": r.get::<_, Option<f64>>(7)?,
                "temperature": r.get::<_, Option<f64>>(8)?,
                "pppoe_username": r.get::<_, Option<String>>(9)?,
                "pppoe_status": r.get::<_, Option<String>>(10)?,
                "wan_ip": r.get::<_, Option<String>>(11)?,
                "ssid_24": r.get::<_, Option<String>>(12)?,
                "ssid_5": r.get::<_, Option<String>>(13)?,
                "uptime_sec": r.get::<_, Option<i64>>(14)?,
                "name": r.get::<_, String>(15)?,
                "tag": r.get::<_, String>(16)?,
                "billing_customer_id": r.get::<_, String>(17)?,
                "device_serial": r.get::<_, Option<String>>(18)?,
                "mac_address": r.get::<_, Option<String>>(19)?,
                "vlan_id": r.get::<_, Option<String>>(20)?,
                "pon_mode": r.get::<_, Option<String>>(21)?,
                "access_type": r.get::<_, Option<String>>(22)?,
                "pppoe_uptime_sec": r.get::<_, Option<i64>>(23)?,
                "wifi_clients_total": r.get::<_, i64>(24)?,
            }))
        });
        match rows {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => vec![],
        }
    }

    pub fn device_detail(&self, serial: &str) -> Option<Value> {
        let list = self.list_devices(serial);
        let mut dev = list.into_iter().find(|d| d["serial"] == serial)?;
        let conn = self.0.lock().unwrap();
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
            "SELECT wlan_index,count,source,updated_at FROM wifi_associations WHERE serial=?1 ORDER BY wlan_index",
        ) {
            if let Ok(rows) = stmt.query_map(params![serial], |r| {
                Ok(json!({"wlan_index": r.get::<_, i64>(0)?, "count": r.get::<_, i64>(1)?,
                          "source": r.get::<_, String>(2)?, "updated_at": r.get::<_, i64>(3)?}))
            }) {
                assoc_out = rows.flatten().collect();
            }
        }
        dev["wifi_associations"] = json!(assoc_out);
        // Daftar per perangkat: struktur siap, jalur AssociatedDevice/Hosts
        // BELUM terbukti di modem asli (kamus lama hanya menghitung jumlah).
        let mut conn_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT mac,hostname,ip,interface,ssid_index,signal,source,updated_at FROM connected_devices WHERE serial=?1 ORDER BY hostname,mac",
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
        dev["connected_devices"] = json!(conn_out);
        dev["connected_devices_proven"] = json!(false);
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
        let conn = self.0.lock().unwrap();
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
        ok
    }

    pub fn stats(&self) -> Value {
        let conn = self.0.lock().unwrap();
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
            .unwrap_or(0);
        let online: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM devices WHERE last_inform >= ?1",
                params![now_unix() - 900],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let rx_critical: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM devices WHERE rx_power IS NOT NULL AND rx_power <= -28",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let pending: i64 = conn
            .query_row("SELECT COUNT(*) FROM tasks WHERE status IN ('pending','sent')", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        json!({"total": total, "online": online, "offline": total - online,
               "rx_critical": rx_critical, "tasks_open": pending})
    }

    pub fn create_user(&self, username: &str, password: &str, role: &str) -> rusqlite::Result<()> {
        let salt = crate::auth::random_salt();
        let hash = crate::auth::hash_password(&salt, password);
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO users(username,password_hash,salt,role,created_at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash, salt=excluded.salt, role=excluded.role",
            params![username, hash, salt, role, now_unix()],
        )?;
        Ok(())
    }
}

pub fn is_secret_param(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("password") || n.contains("keypassphrase") || n.contains("presharedkey")
        || n.ends_with(".key") || n.contains("secret")
}

fn apply_params_tx(
    tx: &rusqlite::Transaction,
    serial: &str,
    params_list: &[(String, String)],
    profile: &crate::vendor::Profile,
    now: i64,
) -> rusqlite::Result<()> {
    for (name, value) in params_list {
        // Jangan simpan nilai sandi mentah dari modem.
        let stored = if is_secret_param(name) { "***".to_string() } else { value.clone() };
        tx.execute(
            "INSERT INTO device_params(serial,name,value,updated_at) VALUES(?1,?2,?3,?4)
             ON CONFLICT(serial,name) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![serial, name, stored, now],
        )?;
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
        if let Some(col) = profile.column_for(name) {
            match col {
                "rx_power" | "tx_power" | "temperature" => {
                    if let Ok(v) = parse_optical(value) {
                        let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                        tx.execute(&sql, params![serial, v])?;
                    }
                }
                "uptime_sec" | "pppoe_uptime_sec" => {
                    if let Ok(v) = value.trim().parse::<i64>() {
                        let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                        tx.execute(&sql, params![serial, v])?;
                    }
                }
                _ => {
                    let sql = format!("UPDATE devices SET {}=?2 WHERE serial=?1", col);
                    tx.execute(&sql, params![serial, value])?;
                }
            }
        }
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
        match last {
            "MACAddress" | "AssociatedDeviceMACAddress" => e.0 = value.clone(),
            "HostName" | "Hostname" | "AssociatedDeviceHostname" => e.1 = value.clone(),
            "IPAddress" | "AssociatedDeviceIPAddress" => e.2 = value.clone(),
            "InterfaceType" | "Interface" => e.3 = value.clone(),
            "SignalStrength" | "RSSI" | "X_HW_RSSI" => e.5 = value.clone(),
            _ => {}
        }
        if e.4.is_none() {
            e.4 = ssid_index;
        }
    }
    for (prefix, (mac, hostname, ip, interface, ssid_index, signal)) in groups {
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
               interface=excluded.interface, ssid_index=excluded.ssid_index,
               signal=excluded.signal, source=excluded.source, updated_at=excluded.updated_at",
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
        assert_eq!(detail["wifi_associations"].as_array().unwrap().len(), 2);
        assert_eq!(detail["connected_devices"].as_array().unwrap().len(), 2);
        assert_eq!(detail["connected_devices_proven"], false);
        assert_eq!(detail["vlan_id"], "100");
        assert_eq!(detail["pon_mode"], "GPON");
        // sandi tidak boleh tampil
        let text = detail.to_string();
        assert!(!text.contains("rahasia123"), "sandi bocor: {}", text);

        let id = db.create_task("HWTC001", "reboot", &json!({}), "uji").unwrap();
        let (tid, kind, _) = db.next_task("HWTC001").unwrap();
        assert_eq!((tid, kind.as_str()), (id, "reboot"));
        assert!(db.next_task("HWTC001").is_none());
        assert_eq!(db.sent_task("HWTC001").unwrap().0, id);
        db.finish_task(id, "done", "ok");
        assert!(db.sent_task("HWTC001").is_none());
        let _ = std::fs::remove_file(path);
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
        let (id, kind, payload) = db.next_task("AZVGSIM001").unwrap();
        assert_eq!(kind, "summon");
        assert_eq!(payload["auto"], true);
        db.finish_task(id, "done", "ok");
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
    fn optical_normalization() {
        assert_eq!(parse_optical("-23.5").unwrap(), -23.5);
        assert_eq!(parse_optical("-2350").unwrap(), -23.5);
        assert_eq!(parse_optical("2.1").unwrap(), 2.1);
    }
}
