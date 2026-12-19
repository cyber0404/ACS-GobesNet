-- Rust-ACS (rust-acs) SQLite Schema
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,                      -- Format: OUI-ProductClass-SerialNumber
    oui TEXT NOT NULL DEFAULT '',
    manufacturer TEXT NOT NULL DEFAULT '',
    product_class TEXT NOT NULL DEFAULT '',
    model_name TEXT NOT NULL DEFAULT '',
    serial_number TEXT NOT NULL DEFAULT '',
    software_version TEXT NOT NULL DEFAULT '',
    hardware_version TEXT NOT NULL DEFAULT '',
    data_model TEXT NOT NULL DEFAULT 'TR-098', -- TR-098 or TR-181
    vendor_profile TEXT NOT NULL DEFAULT 'generic',
    connection_request_url TEXT NOT NULL DEFAULT '',
    connection_request_user TEXT NOT NULL DEFAULT '',
    connection_request_pass TEXT NOT NULL DEFAULT '',
    ip_address TEXT NOT NULL DEFAULT '',
    last_inform TEXT NOT NULL DEFAULT '',
    last_boot TEXT NOT NULL DEFAULT '',
    inform_events TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]',          -- JSON array of string tags
    -- Cached normalized telemetry (computed via Vendor Profile Engine)
    rx_power REAL,
    tx_power REAL,
    temperature REAL,
    pon_mode TEXT NOT NULL DEFAULT '',
    pon_mac TEXT NOT NULL DEFAULT '',
    wlan_ssid TEXT NOT NULL DEFAULT '',
    wlan_password TEXT NOT NULL DEFAULT '',
    pppoe_username TEXT NOT NULL DEFAULT '',
    pppoe_ip TEXT NOT NULL DEFAULT '',
    wan_mac TEXT NOT NULL DEFAULT '',
    vlan_id TEXT NOT NULL DEFAULT '',
    active_devices INTEGER NOT NULL DEFAULT 0,
    uptime_seconds INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS device_parameters (
    device_id TEXT NOT NULL,
    path TEXT NOT NULL,
    value TEXT NOT NULL DEFAULT '',
    param_type TEXT NOT NULL DEFAULT 'xsd:string',
    writable INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (device_id, path),
    FOREIGN KEY (device_id) REFERENCES devices(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_device_params_dev ON device_parameters(device_id);
CREATE INDEX IF NOT EXISTS idx_device_params_path ON device_parameters(path);
CREATE INDEX IF NOT EXISTS idx_devices_last_inform ON devices(last_inform);
CREATE INDEX IF NOT EXISTS idx_devices_rx_power ON devices(rx_power);
CREATE INDEX IF NOT EXISTS idx_devices_manufacturer ON devices(manufacturer);
CREATE INDEX IF NOT EXISTS idx_devices_vendor_profile ON devices(vendor_profile);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    device_id TEXT NOT NULL,
    task_type TEXT NOT NULL,                  -- get_params, set_params, get_names, reboot, factory_reset, download, refresh_profile
    payload TEXT NOT NULL DEFAULT '{}',       -- JSON payload
    status TEXT NOT NULL DEFAULT 'pending',   -- pending, running, done, failed
    result TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (device_id) REFERENCES devices(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_tasks_device_status ON tasks(device_id, status);
CREATE INDEX IF NOT EXISTS idx_tasks_created_at ON tasks(created_at DESC);

CREATE TABLE IF NOT EXISTS faults (
    id TEXT PRIMARY KEY,
    device_id TEXT NOT NULL,
    channel TEXT NOT NULL DEFAULT 'cwmp',
    code TEXT NOT NULL DEFAULT '',
    message TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    retries INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_faults_created_at ON faults(created_at DESC);

CREATE TABLE IF NOT EXISTS presets (
    id TEXT PRIMARY KEY,
    channel TEXT NOT NULL DEFAULT '',
    weight INTEGER NOT NULL DEFAULT 0,
    precondition TEXT NOT NULL DEFAULT '',
    events TEXT NOT NULL DEFAULT '{}',         -- JSON object e.g. {"0 BOOTSTRAP": true}
    configurations TEXT NOT NULL DEFAULT '[]', -- JSON array of preset actions
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS provisions (
    id TEXT PRIMARY KEY,
    script TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS virtual_parameters (
    id TEXT PRIMARY KEY,
    script TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS acs_files (
    id TEXT PRIMARY KEY,                       -- filename
    file_type TEXT NOT NULL DEFAULT '1 Firmware Upgrade Image',
    oui TEXT NOT NULL DEFAULT '',
    product_class TEXT NOT NULL DEFAULT '',
    version TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Seed default GenieACS-style presets & provisions if empty
INSERT OR IGNORE INTO provisions (id, script) VALUES
    ('default', '// Default provision: refresh telemetry on inform\ndeclare("InternetGatewayDevice.DeviceInfo.SoftwareVersion", {value: Date.now()});\ndeclare("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", {value: Date.now()});'),
    ('bootstrap', '// Bootstrap provision: set PeriodicInformInterval = 60s\ndeclare("InternetGatewayDevice.ManagementServer.PeriodicInformEnable", null, {value: true});\ndeclare("InternetGatewayDevice.ManagementServer.PeriodicInformInterval", null, {value: 60});');

INSERT OR IGNORE INTO presets (id, channel, weight, precondition, events, configurations) VALUES
    ('bootstrap', '', 0, '', '{"0 BOOTSTRAP":true}', '[{"type":"provision","name":"bootstrap"}]'),
    ('default', '', 0, '', '{"2 PERIODIC":true}', '[{"type":"provision","name":"default"}]');

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL DEFAULT ''
);

-- Default settings
INSERT OR IGNORE INTO settings (key, value) VALUES
    ('brand_name', 'Gobes Net ACS'),
    ('brand_subtitle', 'Pure Rust ACS Server'),
    ('cwmp_auth_enabled', 'false'),
    ('cwmp_auth_user', 'acs'),
    ('cwmp_auth_pass', 'acs123'),
    ('nbi_auth_enabled', 'false'),
    ('nbi_auth_user', 'acs'),
    ('nbi_auth_pass', 'acs123'),
    ('cr_username', 'acs'),
    ('cr_password', 'acs123'),
    ('periodic_inform_interval', '60'),
    ('auto_refresh_modules', 'wan,wlan,lan,hosts'),
    ('admin_user', 'admin'),
    ('admin_pass', 'admin123'),
    ('auth_enabled', 'true'),
    ('rx_optimal_threshold', '-20.0'),
    ('rx_good_threshold', '-24.0'),
    ('rx_alarm_threshold', '-27.0'),
    ('alarm_webhook_enabled', 'false'),
    ('alarm_webhook_url', ''),
    ('alarm_webhook_secret', ''),
    ('alarm_webhook_cooldown_secs', '3600'),
    ('backup_auto_enabled', 'false'),
    ('backup_retention_days', '14'),
    ('refresh_jitter_secs', '120'),
    ('report_auto_enabled', 'false'),
    ('report_retention_days', '30'),
    ('olt_enabled', 'false'),
    ('olt_host', '10.243.48.8'),
    ('olt_port', '161'),
    ('olt_community', ''),
    ('olt_poll_secs', '300'),
    ('olt_last_poll_at', ''),
    ('olt_last_error', '');

CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL DEFAULT 'admin',
    action TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_audit_log_created ON audit_log(created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS rx_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL,
    rx_power REAL NOT NULL,
    tx_power REAL,
    temperature REAL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (device_id) REFERENCES devices(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_rx_history_device_time ON rx_history(device_id, created_at DESC);

CREATE TABLE IF NOT EXISTS alarm_state (
    device_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    last_sent_at TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (device_id, kind)
);

CREATE TABLE IF NOT EXISTS device_notes (
    device_id TEXT PRIMARY KEY,
    note TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS panel_users (
    username TEXT PRIMARY KEY,
    display_name TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    role TEXT NOT NULL CHECK(role IN ('admin','teknisi','viewer')),
    password_hash TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS device_status_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('online','offline')),
    started_at TEXT NOT NULL,
    ended_at TEXT NOT NULL DEFAULT '',
    uptime_seconds INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_status_history_device ON device_status_history(device_id, id DESC);
-- Multi-OLT (0.2.0): satu baris per OLT fisik. Setting olt_* lama di
-- tabel settings dimigrasi Db::open menjadi OLT pertama (penanda
-- settings.olts_migrated mencegah OLT bangkit lagi sesudah dihapus).
CREATE TABLE IF NOT EXISTS olts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL DEFAULT '',
    port INTEGER NOT NULL DEFAULT 161,
    community TEXT NOT NULL DEFAULT '',
    profile TEXT NOT NULL DEFAULT 'HSGQ_E04ID_50224',
    polling_enabled INTEGER NOT NULL DEFAULT 0,
    poll_secs INTEGER NOT NULL DEFAULT 300,
    rx_weak_threshold REAL NOT NULL DEFAULT -27.0,
    last_poll_at TEXT NOT NULL DEFAULT '',
    last_success_at TEXT NOT NULL DEFAULT '',
    last_error TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS olt_onus (
    olt_id INTEGER NOT NULL DEFAULT 0,
    idx TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    mac TEXT NOT NULL DEFAULT '',
    pon_port INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'offline',
    rx_power REAL,
    tx_power REAL,
    distance_m INTEGER,
    last_seen TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (olt_id, idx),
    FOREIGN KEY (olt_id) REFERENCES olts(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_olt_onus_mac ON olt_onus(mac);
-- idx_olt_onus_port(olt_id,pon_port): dibuat migrate_multi_olt (DB lama belum punya olt_id saat INIT jalan).
CREATE TABLE IF NOT EXISTS olt_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    olt_id INTEGER NOT NULL DEFAULT 0,
    idx TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'offline',
    rx_power REAL,
    tx_power REAL,
    distance_m INTEGER,
    created_at TEXT NOT NULL DEFAULT '',
    FOREIGN KEY (olt_id) REFERENCES olts(id) ON DELETE CASCADE
);
-- idx_olt_history_idx(olt_id,idx,id): dibuat migrate_multi_olt, alasan sama.
CREATE TABLE IF NOT EXISTS device_odp (
    device_id TEXT PRIMARY KEY,
    odp_name TEXT NOT NULL DEFAULT '',
    odp_distance_m INTEGER,
    updated_at TEXT NOT NULL DEFAULT ''
);
