use crate::cwmp;
use crate::db::{AcsFileRecord, Db, DeviceRecord, PresetRecord};
use crate::vendor::VendorEngine;
use axum::{
    body::Bytes,
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{delete, get, post, put},
    Json, Router,
};
use base64::Engine as _;
use regex::RegexBuilder;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
#[allow(dead_code)]
pub struct NbiState {
    pub db: Db,
    pub vendor: VendorEngine,
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct NbiQuery {
    pub query: Option<String>,
    pub limit: Option<usize>,
    pub skip: Option<usize>,
    pub projection: Option<String>,
    pub connection_request: Option<String>,
}

/// GenieACS-Compatible NBI Router (Default Port 7557)
pub fn nbi_router(state: NbiState) -> Router {
    Router::new()
        .route("/gobesnet/reconciliation", get(nbi_gobesnet_reconciliation))
        .route("/gobesnet/devices", get(nbi_gobesnet_devices))
        .route("/devices", get(nbi_list_devices))
        .route("/devices/", get(nbi_list_devices))
        // GET satu perangkat + PUT tag gaya GenieACS: Billing
        // memanggil keduanya; dulu hanya DELETE/POST sehingga
        // log Billing 404 saat listing/detail perangkat.
        .route("/devices/{id}", get(nbi_get_device).delete(nbi_delete_device))
        .route("/devices/{id}/tasks", post(nbi_create_task))
        .route("/devices/{id}/tags/{tag}", post(nbi_add_tag).put(nbi_add_tag).delete(nbi_delete_tag))
        .route("/tasks", get(nbi_list_tasks))
        .route("/tasks/{id}", delete(nbi_delete_task))
        .route("/faults", get(nbi_list_faults))
        .route("/faults/{id}", delete(nbi_delete_fault))
        .route("/presets", get(nbi_list_presets))
        .route("/presets/{id}", put(nbi_put_preset).delete(nbi_delete_preset))
        .route("/provisions", get(nbi_list_provisions))
        .route("/provisions/{id}", put(nbi_put_provision).delete(nbi_delete_provision))
        .route("/virtual_parameters", get(nbi_list_vparams))
        .route("/virtual_parameters/{id}", put(nbi_put_vparam).delete(nbi_delete_vparam))
        .route("/files", get(nbi_list_files))
        .route("/files/{id}", get(nbi_get_file).put(nbi_put_file).delete(nbi_delete_file))
        .layer(middleware::from_fn_with_state(state.clone(), require_nbi_auth))
        .with_state(state)
}

/// Nama file di disk dari hash ID: "a.b" dan "a_b" tidak lagi bertabrakan
/// (pemetaan lama replace '.'/'/' -> '_' membuat hapus satu file bisa
/// menghapus file lain).
pub fn acs_file_disk_name(id: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
fn legacy_acs_file_disk_name(id: &str) -> String { id.replace(['/', '\\', '.'], "_") }

fn basic_auth_matches(headers: &HeaderMap, expected_user: &str, expected_pass: &str) -> bool {
    if expected_user.is_empty() && expected_pass.is_empty() {
        return false;
    }
    let Some(auth_header) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim())
    else {
        return false;
    };
    let Some(encoded) = auth_header
        .strip_prefix("Basic ")
        .or_else(|| auth_header.strip_prefix("basic "))
    else {
        return false;
    };
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
        return false;
    };
    let Ok(text) = String::from_utf8(decoded) else {
        return false;
    };
    let Some((user, pass)) = text.split_once(':') else {
        return false;
    };
    let eq = |a: &str, b: &str| a.len() == b.len()
        && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0;
    eq(user, expected_user) & eq(pass, expected_pass)
}

async fn require_nbi_auth(
    State(st): State<NbiState>,
    req: Request,
    next: Next,
) -> impl IntoResponse {
    let settings = st.db.get_all_settings().unwrap_or_default();
    let enabled = settings
        .get("nbi_auth_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if enabled {
        let user = settings.get("nbi_auth_user").cloned().unwrap_or_default();
        let pass = settings.get("nbi_auth_pass").cloned().unwrap_or_default();
        if !basic_auth_matches(req.headers(), &user, &pass) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Basic realm=\"TR-069 NBI\"")],
                Json(serde_json::json!({ "error": "Unauthorized — NBI authentication required" })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

fn vp_leaf(v: Value) -> Value {
    serde_json::json!({ "_value": v, "_type": "xsd:string" })
}

fn insert_nested(root: &mut Map<String, Value>, path: &str, val: &str, ptype: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.is_empty() {
        return;
    }
    let mut cur = root;
    for part in &parts[..parts.len() - 1] {
        let entry = cur
            .entry((*part).to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        cur = entry.as_object_mut().unwrap();
    }
    let leaf_key = parts.last().unwrap().to_string();
    cur.insert(
        leaf_key,
        serde_json::json!({ "_value": val, "_type": ptype }),
    );
}

fn device_to_genie_json(
    d: &DeviceRecord,
    params: &[(String, String, String)],
) -> Value {
    device_to_genie_json_canonical(d, params, None)
}

fn device_to_genie_json_canonical(
    d: &DeviceRecord,
    params: &[(String, String, String)],
    canonical: Option<&Value>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("_id".into(), Value::String(d.id.clone()));
    obj.insert("_lastInform".into(), Value::String(d.last_inform.clone()));
    obj.insert(
        "_tags".into(),
        Value::Array(d.tags.iter().cloned().map(Value::String).collect()),
    );
    obj.insert(
        "_deviceId".into(),
        serde_json::json!({
            "_Manufacturer": d.manufacturer,
            "_OUI": d.oui,
            "_ProductClass": d.product_class,
            "_SerialNumber": d.serial_number
        }),
    );

    // GenieACS-compatible VirtualParameters block.
    // RXPower/redaman = RX utama (OLT bila berpasangan, pembanding
    // utama Imam); RX modem basi tetap terpisah RXPowerModem agar
    // Billing/NOC tidak menampilkan redaman basi sebagai utama.
    let mut vp = Map::new();
    let primary_rx = canonical
        .and_then(|c| c["rx_primary_dbm"].as_f64())
        .or(d.rx_power);
    if let Some(rx) = primary_rx {
        vp.insert("RXPower".into(), vp_leaf(Value::String(format!("{:.2}", rx))));
        vp.insert("redaman".into(), vp_leaf(Value::String(format!("{:.2}", rx))));
    }
    if let Some(rx) = d.rx_power {
        vp.insert("RXPowerModem".into(), vp_leaf(Value::String(format!("{:.2}", rx))));
    }
    // Nama pencarian manusiawi: Billing mencari "IIS SUSANTI"
    // (spasi), sedangkan PPPoE "@NUS-IIS-SUSANTI" tidak ketemu.
    let human_name = |raw: &str| raw.trim().trim_start_matches('@')
        .replace(['-', '_', '.'], " ")
        .split_whitespace().collect::<Vec<_>>().join(" ");
    let display_name = canonical
        .and_then(|c| c["acs_name"].as_str())
        .filter(|s| !s.trim().is_empty())
        .map(human_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| human_name(&d.pppoe_username));
    if !display_name.is_empty() {
        for key in ["Name", "CustomerName", "DisplayName", "SearchName"] {
            vp.insert(key.into(), vp_leaf(Value::String(display_name.clone())));
        }
        obj.insert("_name".into(), Value::String(display_name));
    }
    if let Some(tx) = d.tx_power {
        vp.insert("TXPower".into(), vp_leaf(Value::String(format!("{:.2}", tx))));
    }
    if let Some(t) = d.temperature {
        vp.insert("temp".into(), vp_leaf(Value::String(format!("{:.1}", t))));
        vp.insert("gettemp".into(), vp_leaf(Value::String(format!("{:.1}", t))));
    }
    // Nama VirtualParameters persis patokan genieacs-multitab-mod
    // (39 VP) agar Billing yang membaca gaya GenieACS menemukan
    // IP/SSID/client/SW/uptime, bukan "Tanpa IP"/"SW -".
    // wlan_ssids tersimpan berlabel "WLAN1: nama (Aktif)"; Billing
    // butuh nama bersihnya saja.
    let clean_ssid = |raw: &str| -> String {
        let name = raw.split_once(": ").map(|(_, rest)| rest).unwrap_or(raw);
        let name = name.rsplit_once(" (").map(|(n, _)| n).unwrap_or(name).trim();
        if name.is_empty() || name == "(kosong)" || name.contains("Belum terbaca") {
            String::new()
        } else { name.to_string() }
    };
    let ssid1 = if !d.wlan_ssid.is_empty() { d.wlan_ssid.clone() }
        else { d.wlan_ssids.first().map(|s| clean_ssid(s)).unwrap_or_default() };
    if !ssid1.is_empty() {
        for key in ["WlanSSID", "WlanSSID1", "SSID"] {
            vp.insert(key.into(), vp_leaf(Value::String(ssid1.clone())));
        }
    }
    if let Some(ssid2) = d.wlan_ssids.get(1).map(|s| clean_ssid(s))
        .filter(|s| !s.is_empty()) {
        vp.insert("WlanSSID2".into(), vp_leaf(Value::String(ssid2)));
    }
    if !d.wlan_password.is_empty() {
        vp.insert("WlanPassword".into(), vp_leaf(Value::String(d.wlan_password.clone())));
        vp.insert("WlanKey1".into(), vp_leaf(Value::String(d.wlan_password.clone())));
    }
    if !d.pppoe_username.is_empty() {
        vp.insert("pppoeUsername".into(), vp_leaf(Value::String(d.pppoe_username.clone())));
        vp.insert("pppUsername".into(), vp_leaf(Value::String(d.pppoe_username.clone())));
    }
    // IP: PPPoE utama, cadangan IP manajemen/inform, terakhir host
    // ConnectionRequestURL. Dulu ip_address tidak pernah dikirim
    // ke NBI sehingga Billing menampilkan "Tanpa IP".
    let cr_host = d.connection_request_url
        .split("://").nth(1).unwrap_or_default()
        .split(['/', ':', '@']).filter(|s| !s.is_empty())
        .last().unwrap_or_default().to_string();
    let wan_ip = [&d.pppoe_ip, &d.ip_address, &cr_host].into_iter()
        .find(|s| !s.trim().is_empty()).cloned().unwrap_or_default();
    if !wan_ip.is_empty() {
        for key in ["pppoeIP", "pppIP", "WanIP", "IPAddress",
                    "ManagementIP", "ExternalIPAddress"] {
            vp.insert(key.into(), vp_leaf(Value::String(wan_ip.clone())));
        }
    }
    if !d.vlan_id.is_empty() {
        vp.insert("VlanID".into(), vp_leaf(Value::String(d.vlan_id.clone())));
        vp.insert("vlan".into(), vp_leaf(Value::String(d.vlan_id.clone())));
    }
    if !d.pon_mode.is_empty() {
        vp.insert("PonMode".into(), vp_leaf(Value::String(d.pon_mode.clone())));
    }
    if !d.software_version.is_empty() {
        for key in ["softwareVersion", "SoftwareVersion", "SWVersion"] {
            vp.insert(key.into(), vp_leaf(Value::String(d.software_version.clone())));
        }
    }
    if !d.hardware_version.is_empty() {
        for key in ["hardwareVersion", "HardwareVersion"] {
            vp.insert(key.into(), vp_leaf(Value::String(d.hardware_version.clone())));
        }
    }
    let model = if !d.model_name.is_empty() { &d.model_name } else { &d.product_class };
    if !model.is_empty() {
        vp.insert("DeviceModel".into(), vp_leaf(Value::String(model.clone())));
        vp.insert("ModelName".into(), vp_leaf(Value::String(model.clone())));
    }
    if let Some(t) = d.temperature {
        vp.insert("Suhu".into(), vp_leaf(Value::String(format!("{t:.1}"))));
    }
    for key in ["activedevices", "userconnected", "TotalAssociatedDevices",
                "ConnectedDevices", "ClientCount", "ActiveDevices"] {
        vp.insert(key.into(), vp_leaf(Value::Number(d.active_devices.into())));
    }
    for key in ["uptimeDevice", "uptime", "Uptime", "getpppuptime", "PonUptime"] {
        vp.insert(key.into(), vp_leaf(Value::Number(d.uptime_seconds.into())));
    }
    vp.insert("MacAddress".into(), vp_leaf(Value::String(d.wan_mac.clone())));
    // Identitas kanonis OLT vs ACS untuk Billing: RXPower lama tetap
    // RX modem, RX OLT/selisih/status mapping field terpisah agar
    // tidak tertukar sumbernya.
    if let Some(c) = canonical {
        let text = |key: &str| c[key].as_str().unwrap_or_default().to_string();
        let num = |key: &str| c[key].as_f64().map(|v| format!("{v:.2}")).unwrap_or_default();
        for (key, value) in [
            ("RXPowerModem", num("rx_modem_dbm")),
            ("RXPowerOLT", num("rx_olt_dbm")),
            ("RXDiff", num("rx_diff_db")),
            ("RXPrimary", num("rx_primary_dbm")),
            ("RXPrimarySource", text("rx_primary_source")),
            ("RXModemAt", text("rx_modem_at")),
            ("RXOLTAt", text("rx_olt_at")),
            ("MappingStatus", text("mapping_status")),
            ("MatchBasis", text("match_basis")),
            ("ACSName", text("acs_name")),
            ("ONUName", text("onu_name")),
            ("OLTName", text("olt_name")),
            ("ONUStatus", text("onu_status")),
            ("CandidateReason", text("candidate_reason")),
        ] {
            if !value.is_empty() {
                vp.insert(key.into(), vp_leaf(Value::String(value)));
            }
        }
        obj.insert("_gobesnet".into(), c.clone());
    }
    obj.insert("VirtualParameters".into(), Value::Object(vp));

    // Jalur standar TR-098/TR-181 ringkas dari kolom perangkat:
    // Billing gaya GenieACS membaca IP/SW/client dari jalur ini,
    // dan listing ringan 0.3.37 membuangnya sehingga tampil
    // "Tanpa IP"/"SW -"/"dev tersambung -". Parameter mentah
    // asli (detail) menimpa nilai ringkas ini di bawah.
    let wan_ip = [&d.pppoe_ip, &d.ip_address].into_iter()
        .find(|s| !s.trim().is_empty()).cloned().unwrap_or_default();
    let model = if !d.model_name.is_empty() { &d.model_name } else { &d.product_class };
    let mut synthetic: Vec<(String, String, &str)> = vec![
        ("InternetGatewayDevice.DeviceInfo.UpTime".into(),
         d.uptime_seconds.to_string(), "xsd:unsignedInt"),
        ("Device.DeviceInfo.UpTime".into(),
         d.uptime_seconds.to_string(), "xsd:unsignedInt"),
        ("InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries".into(),
         d.active_devices.to_string(), "xsd:unsignedInt"),
        ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations".into(),
         d.active_devices.to_string(), "xsd:unsignedInt"),
    ];
    for (path, value) in [
        ("InternetGatewayDevice.DeviceInfo.SoftwareVersion", &d.software_version),
        ("Device.DeviceInfo.SoftwareVersion", &d.software_version),
        ("InternetGatewayDevice.DeviceInfo.HardwareVersion", &d.hardware_version),
        ("InternetGatewayDevice.DeviceInfo.ModelName", model),
        ("InternetGatewayDevice.DeviceInfo.SerialNumber", &d.serial_number),
        ("InternetGatewayDevice.DeviceInfo.Manufacturer", &d.manufacturer),
        ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", &wan_ip),
        ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.ExternalIPAddress", &wan_ip),
        ("Device.IP.Interface.1.IPv4Address.1.IPAddress", &wan_ip),
        ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", &d.wlan_ssid),
    ] {
        if !value.is_empty() {
            synthetic.push((path.into(), value.clone(), "xsd:string"));
        }
    }
    for (p, v, t) in &synthetic {
        insert_nested(&mut obj, p, v, t);
    }
    for (p, v, t) in params {
        insert_nested(&mut obj, p, v, t);
    }

    Value::Object(obj)
}

fn build_nbi_regex(raw: &str, extra_options: &str) -> Option<regex::Regex> {
    let trimmed = raw.trim();
    let (pattern, literal_flags) = if trimmed.starts_with('/') {
        if let Some(last) = trimmed.rfind('/') {
            if last > 0 {
                (&trimmed[1..last], &trimmed[last + 1..])
            } else {
                (trimmed, "")
            }
        } else {
            (trimmed, "")
        }
    } else {
        (trimmed, "")
    };

    if pattern.len() > 512 { return None; }
    let flags = format!("{literal_flags}{extra_options}").to_ascii_lowercase();
    let cache_key = format!("{pattern}\0{flags}");

    static REGEX_CACHE: OnceLock<Mutex<HashMap<String, Option<regex::Regex>>>> = OnceLock::new();
    let cache = REGEX_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(found) = guard.get(&cache_key) {
            return found.clone();
        }
    }

    let mut builder = RegexBuilder::new(pattern);
    if flags.contains('i') {
        builder.case_insensitive(true);
    }
    if flags.contains('m') {
        builder.multi_line(true);
    }
    if flags.contains('s') {
        builder.dot_matches_new_line(true);
    }
    let built = builder.build().ok();
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 128 { guard.clear(); }
        guard.insert(cache_key, built.clone());
    }
    built
}

fn is_regex_literal(s: &str) -> bool {
    if !s.starts_with('/') {
        return false;
    }
    match s.rfind('/') {
        Some(last) if last > 0 => s[last + 1..].chars().all(|c| c.is_ascii_alphabetic()),
        _ => false,
    }
}

fn compare_nbi_value(value: &str, bound: &Value) -> Option<Ordering> {
    match bound {
        Value::Number(n) => {
            let b = n.as_f64()?;
            let a = value.trim().parse::<f64>().ok()?;
            a.partial_cmp(&b)
        }
        Value::String(s) => Some(value.cmp(s.as_str())),
        Value::Bool(b) => Some(value.to_ascii_lowercase().cmp(&b.to_string())),
        _ => None,
    }
}

fn matches_nbi_condition(values: &[String], cond: &Value) -> bool { matches_nbi_condition_d(values, cond, 0) }
fn matches_nbi_condition_d(values: &[String], cond: &Value, depth: usize) -> bool {
    if depth > 16 { return false; }
    match cond {
        Value::Object(ops) => {
            if ops.is_empty() {
                return false;
            }
            let options = ops.get("$options").and_then(|v| v.as_str()).unwrap_or("");
            for (op, operand) in ops {
                match op.as_str() {
                    "$options" => {}
                    "$regex" => {
                        let Some(raw) = operand.as_str() else { return false };
                        let Some(re) = build_nbi_regex(raw, options) else { return false };
                        if !values.iter().any(|v| re.is_match(v)) {
                            return false;
                        }
                    }
                    "$gt" => {
                        if !values.iter().any(|v| compare_nbi_value(v, operand) == Some(Ordering::Greater)) {
                            return false;
                        }
                    }
                    "$gte" => {
                        if !values.iter().any(|v| {
                            matches!(compare_nbi_value(v, operand), Some(Ordering::Greater | Ordering::Equal))
                        }) {
                            return false;
                        }
                    }
                    "$lt" => {
                        if !values.iter().any(|v| compare_nbi_value(v, operand) == Some(Ordering::Less)) {
                            return false;
                        }
                    }
                    "$lte" => {
                        if !values.iter().any(|v| {
                            matches!(compare_nbi_value(v, operand), Some(Ordering::Less | Ordering::Equal))
                        }) {
                            return false;
                        }
                    }
                    "$ne" => {
                        if matches_nbi_condition_d(values, operand, depth + 1) {
                            return false;
                        }
                    }
                    "$not" => {
                        if matches_nbi_condition_d(values, operand, depth + 1) {
                            return false;
                        }
                    }
                    "$in" => {
                        let Some(items) = operand.as_array() else { return false };
                        if !items.iter().any(|item| matches_nbi_condition_d(values, item, depth + 1)) {
                            return false;
                        }
                    }
                    "$nin" => {
                        let Some(items) = operand.as_array() else { return false };
                        if items.iter().any(|item| matches_nbi_condition_d(values, item, depth + 1)) {
                            return false;
                        }
                    }
                    "$all" => {
                        let Some(items) = operand.as_array() else { return false };
                        if !items.iter().all(|item| matches_nbi_condition_d(values, item, depth + 1)) {
                            return false;
                        }
                    }
                    "$exists" => {
                        let exists = operand.as_bool().unwrap_or(true);
                        if exists != !values.is_empty() {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            true
        }
        Value::String(s) => {
            if is_regex_literal(s) {
                let Some(re) = build_nbi_regex(s, "") else { return false };
                values.iter().any(|v| re.is_match(v))
            } else {
                values.iter().any(|v| v == s)
            }
        }
        Value::Number(n) => {
            let want = n.to_string();
            values.iter().any(|v| v == &want)
        }
        Value::Bool(b) => {
            let want = b.to_string();
            values.iter().any(|v| v.eq_ignore_ascii_case(&want))
        }
        Value::Null => values.is_empty(),
        Value::Array(items) => items.iter().any(|item| matches_nbi_condition_d(values, item, depth + 1)),
    }
}

fn nonempty_values(value: &str) -> Vec<String> {
    if value.is_empty() {
        Vec::new()
    } else {
        vec![value.to_string()]
    }
}

fn field_values_for_nbi(
    d: &DeviceRecord,
    params: Option<&HashMap<String, String>>,
    path: &str,
) -> Vec<String> {
    let num_values = |value: Option<f64>, digits: usize| -> Vec<String> {
        value
            .map(|v| vec![format!("{v:.digits$}")])
            .unwrap_or_default()
    };

    match path {
        "_id" => vec![d.id.clone()],
        "_lastInform" => nonempty_values(&d.last_inform),
        "_tags" => d.tags.clone(),
        "_deviceId._SerialNumber" => nonempty_values(&d.serial_number),
        "_deviceId._OUI" => nonempty_values(&d.oui),
        "_deviceId._Manufacturer" => nonempty_values(&d.manufacturer),
        "_deviceId._ProductClass" => nonempty_values(&d.product_class),
        _ => {
            if let Some(rest) = path.strip_prefix("VirtualParameters.") {
                let mapped = match rest {
                    "RXPower" | "redaman" => num_values(d.rx_power, 2),
                    "TXPower" => num_values(d.tx_power, 2),
                    "temp" | "gettemp" => num_values(d.temperature, 1),
                    "WlanSSID" | "WlanSSID1" | "SSID" | "getWlanPass24G-1" => nonempty_values(&d.wlan_ssid),
                    "WlanPassword" | "WlanKey1" => nonempty_values(&d.wlan_password),
                    "pppoeUsername" | "pppUsername" | "pppoeUsername2" => nonempty_values(&d.pppoe_username),
                    "pppoeIP" | "pppIP" | "WanIP" | "IPAddress" | "ManagementIP" | "ExternalIPAddress" => {
                        nonempty_values(if d.pppoe_ip.is_empty() { &d.ip_address } else { &d.pppoe_ip })
                    }
                    "VlanID" | "vlan" => nonempty_values(&d.vlan_id),
                    "PonMode" => nonempty_values(&d.pon_mode),
                    "activedevices" | "userconnected" | "TotalAssociatedDevices" | "ConnectedDevices" | "ClientCount" | "ActiveDevices" => {
                        if d.active_devices > 0 { vec![d.active_devices.to_string()] } else { vec!["0".to_string()] }
                    }
                    "uptimeDevice" | "uptime" | "Uptime" | "getpppuptime" | "PonUptime" => {
                        if d.uptime_seconds > 0 { vec![d.uptime_seconds.to_string()] } else { Vec::new() }
                    }
                    "MacAddress" => nonempty_values(&d.wan_mac),
                    "softwareVersion" | "SoftwareVersion" | "SWVersion" => nonempty_values(&d.software_version),
                    "hardwareVersion" | "HardwareVersion" => nonempty_values(&d.hardware_version),
                    "DeviceModel" | "ModelName" => nonempty_values(
                        if d.model_name.is_empty() { &d.product_class } else { &d.model_name }),
                    "Suhu" => num_values(d.temperature, 1),
                    _ => Vec::new(),
                };
                if !mapped.is_empty() {
                    return mapped;
                }
            }

            let lower = path.to_ascii_lowercase();
            let shortcut = if lower.ends_with(".serialnumber") || lower.ends_with("_serialnumber") {
                nonempty_values(&d.serial_number)
            } else if lower.ends_with(".manufacturer") {
                nonempty_values(&d.manufacturer)
            } else if lower.ends_with(".productclass") {
                nonempty_values(&d.product_class)
            } else if lower.ends_with(".modelname") {
                nonempty_values(&d.model_name)
            } else if lower.ends_with(".softwareversion") {
                nonempty_values(&d.software_version)
            } else if lower.ends_with(".hardwareversion") {
                nonempty_values(&d.hardware_version)
            } else if lower.ends_with(".connectionrequesturl") {
                nonempty_values(&d.connection_request_url)
            } else if lower.ends_with(".username")
                && (lower.contains("wanpppconnection") || lower.contains(".ppp.interface."))
            {
                nonempty_values(&d.pppoe_username)
            } else if lower.ends_with(".externalipaddress") || lower.ends_with(".localipaddress") {
                nonempty_values(if d.pppoe_ip.is_empty() { &d.ip_address } else { &d.pppoe_ip })
            } else if lower.ends_with(".rxpower") {
                num_values(d.rx_power, 2)
            } else if lower.ends_with(".txpower") {
                num_values(d.tx_power, 2)
            } else if lower.ends_with(".ssid") {
                nonempty_values(&d.wlan_ssid)
            } else if lower.ends_with(".macaddress") {
                nonempty_values(&d.wan_mac)
            } else if lower.ends_with(".uptime") {
                if d.uptime_seconds > 0 { vec![d.uptime_seconds.to_string()] } else { Vec::new() }
            } else {
                Vec::new()
            };
            if !shortcut.is_empty() {
                return shortcut;
            }

            // Parameter dimuat bulk sekali untuk semua perangkat
            // (get_params_for_devices), bukan query per perangkat.
            params.and_then(|map| map.get(path))
                .map(|v| nonempty_values(v))
                .unwrap_or_default()
        }
    }
}

fn matches_nbi_query(d: &DeviceRecord, params: Option<&HashMap<String, String>>, q: &Value) -> bool { matches_nbi_query_d(d, params, q, 0) }
fn matches_nbi_query_d(d: &DeviceRecord, params: Option<&HashMap<String, String>>, q: &Value, depth: usize) -> bool {
    if depth > 16 { return false; }
    let Some(map) = q.as_object() else { return true };
    for (key, cond) in map {
        match key.as_str() {
            "$or" => {
                let Some(items) = cond.as_array() else { return false };
                if !items.iter().any(|item| matches_nbi_query_d(d, params, item, depth + 1)) {
                    return false;
                }
            }
            "$and" => {
                let Some(items) = cond.as_array() else { return false };
                if !items.iter().all(|item| matches_nbi_query_d(d, params, item, depth + 1)) {
                    return false;
                }
            }
            "$nor" => {
                let Some(items) = cond.as_array() else { return false };
                if items.iter().any(|item| matches_nbi_query_d(d, params, item, depth + 1)) {
                    return false;
                }
            }
            _ => {
                let values = field_values_for_nbi(d, params, key);
                if !matches_nbi_condition(&values, cond) {
                    return false;
                }
            }
        }
    }
    true
}

/// Batas listing NBI: cukup untuk fleet GobesNet (~227 modem)
/// dalam satu halaman Billing, tetapi tidak tak terbatas.
const NBI_MAX_LIMIT: usize = 1000;

fn nbi_list_devices_sync(
    db: &Db,
    q: &NbiQuery,
) -> Result<(usize, Vec<Value>), (StatusCode, String)> {
    let err500 = |e: anyhow::Error| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let query_val: Option<Value> = match q.query.as_deref() {
        None => None,
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(v) if v.is_object() => Some(v),
            _ => return Err((StatusCode::BAD_REQUEST,
                "Query NBI harus JSON object valid".into())),
        },
    };
    let all = db.list_devices(None).map_err(err500)?;
    // Query berparameter: muat parameter semua perangkat SEKALI
    // (bulk), bukan satu query per perangkat saat pencocokan.
    let query_params: HashMap<String, HashMap<String, String>> =
        if query_val.is_some() {
            let ids: Vec<String> = all.iter().map(|d| d.id.clone()).collect();
            db.get_params_for_devices(&ids).map_err(err500)?
                .into_iter()
                .map(|(id, list)| (id, list.into_iter()
                    .map(|p| (p.path, p.value)).collect()))
                .collect()
        } else { HashMap::new() };
    let filtered: Vec<DeviceRecord> = all
        .into_iter()
        .filter(|d| query_val.as_ref()
            .map(|qv| matches_nbi_query(d, query_params.get(&d.id), qv))
            .unwrap_or(true))
        .collect();
    let total = filtered.len();
    let skip = q.skip.unwrap_or(0).min(NBI_MAX_LIMIT * 10);
    let limit = q.limit.unwrap_or(NBI_MAX_LIMIT).clamp(1, NBI_MAX_LIMIT);

    let projections: Option<Vec<String>> = q.projection.as_deref().map(|raw| {
        raw.split(',')
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect()
    });
    // Tanpa projection pun listing ringan (metadata +
    // VirtualParameters + _gobesnet): memuat semua parameter
    // 227 modem membuat respons raksasa/lambat sehingga
    // dashboard/NOC Billing menandai ACS basi/terputus.
    // Parameter lengkap tetap di GET /devices/{id}.
    let metadata_only = projections
        .as_ref()
        .map(|paths| {
            paths.iter().all(|path| {
                path.starts_with('_') || path == "VirtualParameters" || path.starts_with("VirtualParameters.")
            })
        })
        .unwrap_or(true);

    // Snapshot kanonis dari cache 10 detik: polling Billing tidak
    // menghitung ulang resolver 227x227 tiap request.
    let canonical = db.canonical_identity_snapshot_cached().unwrap_or_default();
    let canonical_by_device: HashMap<String, Value> = canonical["items"].as_array()
        .into_iter().flatten()
        .filter_map(|item| Some((item["device_id"].as_str()?.to_string(), item.clone())))
        .collect();
    let page: Vec<DeviceRecord> = filtered.into_iter().skip(skip).take(limit).collect();
    // Parameter halaman ini dalam satu query bulk (bukan N+1).
    let bulk_params = if metadata_only {
        HashMap::new()
    } else {
        let ids: Vec<String> = page.iter().map(|d| d.id.clone()).collect();
        db.get_params_for_devices(&ids).map_err(err500)?
    };
    let mut out: Vec<Value> = Vec::new();
    for d in &page {
        let value = if metadata_only {
            let default_paths = vec!["_lastInform".to_string(), "_tags".to_string(),
                "_deviceId".to_string(), "VirtualParameters".to_string()];
            let paths = projections.as_ref().unwrap_or(&default_paths);
            let mut obj = Map::new();
            obj.insert("_id".into(), Value::String(d.id.clone()));
            let mut wants_virtual_params = false;
            for path in paths {
                match path.as_str() {
                    "_lastInform" => {
                        obj.insert("_lastInform".into(), Value::String(d.last_inform.clone()));
                    }
                    "_tags" => {
                        obj.insert(
                            "_tags".into(),
                            Value::Array(d.tags.iter().cloned().map(Value::String).collect()),
                        );
                    }
                    "_deviceId" => {
                        obj.insert(
                            "_deviceId".into(),
                            serde_json::json!({
                                "_Manufacturer": d.manufacturer,
                                "_OUI": d.oui,
                                "_ProductClass": d.product_class,
                                "_SerialNumber": d.serial_number
                            }),
                        );
                    }
                    "VirtualParameters" => wants_virtual_params = true,
                    other if other.starts_with("VirtualParameters.") => wants_virtual_params = true,
                    _ => {}
                }
            }
            if wants_virtual_params {
                let full = device_to_genie_json_canonical(d, &[], canonical_by_device.get(&d.id));
                if let Some(vp) = full.get("VirtualParameters") {
                    obj.insert("VirtualParameters".into(), vp.clone());
                }
                if let Some(g) = full.get("_gobesnet") {
                    obj.insert("_gobesnet".into(), g.clone());
                }
                if let Some(n) = full.get("_name") {
                    obj.insert("_name".into(), n.clone());
                }
                // Jalur standar ringkas (IP/SW/client/uptime) ikut
                // listing ringan; tanpa ini Billing "Tanpa IP".
                for root in ["InternetGatewayDevice", "Device"] {
                    if let Some(v) = full.get(root) {
                        obj.insert(root.into(), v.clone());
                    }
                }
            }
            Value::Object(obj)
        } else {
            let plist: Vec<(String, String, String)> = bulk_params.get(&d.id)
                .map(|list| list.iter()
                    .map(|p| (p.path.clone(), p.value.clone(), p.param_type.clone()))
                    .collect())
                .unwrap_or_default();
            device_to_genie_json_canonical(d, &plist, canonical_by_device.get(&d.id))
        };
        out.push(value);
    }
    Ok((total, out))
}

async fn nbi_list_devices(
    State(st): State<NbiState>,
    Query(q): Query<NbiQuery>,
) -> impl IntoResponse {
    // Kerja DB sinkron di spawn_blocking: worker async panel/CWMP
    // tidak terparkir menghitung listing+resolver.
    let db = st.db.clone();
    match tokio::task::spawn_blocking(move || nbi_list_devices_sync(&db, &q)).await {
        Ok(Ok((total, out))) => {
            let mut headers = HeaderMap::new();
            headers.insert("Total", total.to_string().parse().unwrap());
            headers.insert("X-Total-Count", total.to_string().parse().unwrap());
            headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            (StatusCode::OK, headers, Json(out)).into_response()
        }
        Ok(Err((code, msg))) => {
            (code, Json(serde_json::json!({ "error": msg }))).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

/// GET /devices/{id} gaya GenieACS: satu objek perangkat yang sama
/// bentuknya dengan item listing (termasuk VirtualParameters
/// RXPrimary dari OLT + _gobesnet). 404 bila tidak ada.
async fn nbi_get_device(
    State(st): State<NbiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = st.db.clone();
    let result = tokio::task::spawn_blocking(move || {
        let dev = db.get_device(&id)?;
        let Some(dev) = dev else { return Ok::<_, anyhow::Error>(None) };
        let canonical = db.canonical_identity_snapshot_cached().unwrap_or_default();
        let item = canonical["items"].as_array().into_iter().flatten()
            .find(|item| item["device_id"].as_str() == Some(id.as_str()))
            .cloned();
        let plist: Vec<(String, String, String)> = db.get_device_params_list(&id)?
            .into_iter().map(|p| (p.path, p.value, p.param_type)).collect();
        Ok(Some(device_to_genie_json_canonical(&dev, &plist, item.as_ref())))
    }).await;
    match result {
        Ok(Ok(Some(v))) => (StatusCode::OK, Json(v)).into_response(),
        Ok(Ok(None)) => (StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Device not found" }))).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_gobesnet_reconciliation(State(st): State<NbiState>) -> impl IntoResponse {
    let db = st.db.clone();
    let result = tokio::task::spawn_blocking(move || db.canonical_identity_snapshot_cached()).await;
    let no_store = [(header::CACHE_CONTROL, "no-store")];
    match result {
        Ok(Ok(v)) => (StatusCode::OK, no_store, Json(serde_json::json!({
            "ok": true, "generated_at": v["generated_at"],
            "source": v["source"], "reconciliation": v["reconciliation"],
        }))).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, no_store,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, no_store,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_gobesnet_devices(State(st): State<NbiState>) -> impl IntoResponse {
    let db = st.db.clone();
    let result = tokio::task::spawn_blocking(move || db.canonical_identity_snapshot_cached()).await;
    let no_store = [(header::CACHE_CONTROL, "no-store")];
    match result {
        Ok(Ok(v)) => (StatusCode::OK, no_store, Json(v)).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, no_store,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, no_store,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_device(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_device(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Device not found" }))).into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_create_task(
    State(st): State<NbiState>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Device not found" }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))),
    };

    let name = body["name"].as_str().unwrap_or("");
    if name == "ping" {
        let summon = if q.get("connection_request").map(|v| v != "false" && v != "0").unwrap_or(false) {
            cwmp::summon_device(
                &dev.connection_request_url,
                &dev.connection_request_user,
                &dev.connection_request_pass,
            )
            .await
            .unwrap_or_else(|e| format!("Queued ({e})"))
        } else {
            "Queued".to_string()
        };
        return (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "_id": "",
                "device": id,
                "name": name,
                "status": "queued",
                "task_created": false,
                "summon": summon
            })),
        );
    }
    let (task_type, payload) = match name {
        "getParameterValues" => {
            let Some(arr) = body["parameterNames"].as_array() else {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterNames harus array" })));
            };
            if arr.iter().any(|v| v.as_str().map(|s| s.trim().is_empty()).unwrap_or(true)) {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterNames harus array string non-kosong" })));
            }
            let paths: Vec<String> = arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
            if paths.is_empty() || paths.len() > 200 {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterNames harus 1-200 item" })));
            }
            ("get_params", serde_json::json!({ "paths": paths }))
        }
        "refreshObject" => {
            let raw_obj = body["objectName"].as_str().unwrap_or("").trim();
            let obj = if raw_obj.is_empty() {
                if dev.data_model == "TR-181" { "Device." } else { "InternetGatewayDevice." }
            } else {
                raw_obj
            };
            ("get_params", serde_json::json!({ "paths": [obj] }))
        }
        "addObject" => {
            let obj = body["objectName"].as_str().unwrap_or("").trim();
            if !(obj.starts_with("InternetGatewayDevice.") || obj.starts_with("Device.")) || !obj.ends_with('.') {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "objectName harus path TR-069 berakhiran titik" })));
            }
            ("add_object", serde_json::json!({ "object_name": obj }))
        }
        "deleteObject" => {
            let obj = body["objectName"].as_str().unwrap_or("").trim();
            if !(obj.starts_with("InternetGatewayDevice.") || obj.starts_with("Device.")) || !obj.ends_with('.') {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "objectName harus path TR-069 berakhiran titik" })));
            }
            ("delete_object", serde_json::json!({ "object_name": obj }))
        }
        "setParameterValues" => {
            // GenieACS format: parameterValues: [[name, value, type], ...]
            let mut list = Vec::new();
            let Some(arr) = body["parameterValues"].as_array() else {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterValues harus array" })));
            };
            {
                let arr = arr;
                for item in arr {
                    if let Some(tuple) = item.as_array() {
                        let pname = tuple.first().and_then(|v| v.as_str()).unwrap_or("");
                        let Some(pval) = tuple.get(1).and_then(|v| match v {
                            Value::String(s) => Some(s.clone()),
                            Value::Number(n) => Some(n.to_string()),
                            Value::Bool(b) => Some(b.to_string()),
                            _ => None,
                        }) else {
                            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterValues: tiap item harus [nama, nilai, tipe]" })));
                        };
                        let ptype = tuple.get(2).and_then(|v| v.as_str()).unwrap_or("xsd:string");
                        if pname.trim().is_empty() {
                            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterValues: nama parameter kosong" })));
                        }
                        list.push(serde_json::json!({ "name": pname, "value": pval, "type": ptype }));
                    }
                }
            }
            if list.is_empty() || list.len() > 200 {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "parameterValues harus 1-200 item" })));
            }
            ("set_params", serde_json::json!({ "params": list }))
        }
        "download" => {
            let url = body["url"].as_str().unwrap_or("").trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Download url harus http/https" })));
            }
            ("download", serde_json::json!({
                "file_type": body["fileType"].as_str().unwrap_or("1 Firmware Upgrade Image"),
                "url": url,
                "size": body["fileSize"].as_u64().unwrap_or(0)
            }))
        }
        "reboot" => ("reboot", serde_json::json!({})),
        "factoryReset" => ("factory_reset", serde_json::json!({})),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("Unsupported GenieACS task: {}", name) })),
            );
        }
    };

    let tid = match st.db.enqueue_task(&id, task_type, &payload) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))),
    };
    if q.get("connection_request").map(|v| v != "false" && v != "0").unwrap_or(false) {
        let _ = cwmp::summon_device(
            &dev.connection_request_url,
            &dev.connection_request_user,
            &dev.connection_request_pass,
        )
        .await;
    }

    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({
            "_id": tid,
            "device": id,
            "name": name,
            "status": "queued"
        })),
    )
}

async fn nbi_add_tag(
    State(st): State<NbiState>,
    Path((id, tag)): Path<(String, String)>,
) -> impl IntoResponse {
    if tag.trim().is_empty() || tag.chars().count() > 64 || tag.chars().any(|c| c.is_control() || c == ',') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Tag tidak valid" }))).into_response();
    }
    match st.db.get_device(&id) {
        Ok(Some(mut d)) => {
            if !d.tags.contains(&tag) {
                d.tags.push(tag);
                match st.db.update_device_tags(&id, &d.tags) {
                    Ok(0) => return StatusCode::NOT_FOUND.into_response(),
                    Ok(_) => {}
                    Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
                }
            }
            StatusCode::OK.into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_tag(
    State(st): State<NbiState>,
    Path((id, tag)): Path<(String, String)>,
) -> impl IntoResponse {
    match st.db.get_device(&id) {
        Ok(Some(mut d)) => {
            if !d.tags.iter().any(|t| t == &tag) { return StatusCode::NOT_FOUND.into_response(); }
            d.tags.retain(|t| t != &tag);
            match st.db.update_device_tags(&id, &d.tags) {
                Ok(0) => StatusCode::NOT_FOUND.into_response(),
                Ok(_) => StatusCode::OK.into_response(),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
            }
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_tasks(State(st): State<NbiState>) -> impl IntoResponse {
    let tasks = match st.db.list_tasks(None) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    };
    let out: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            let name = match t.task_type.as_str() {
                "get_params" => "getParameterValues",
                "set_params" => "setParameterValues",
                "add_object" => "addObject",
                "delete_object" => "deleteObject",
                "factory_reset" => "factoryReset",
                other => other,
            };
            serde_json::json!({
                "_id": t.id,
                "id": t.id,
                "device": t.device_id,
                "device_id": t.device_id,
                "name": name,
                "task_type": t.task_type,
                "status": t.status,
                "timestamp": t.created_at,
                "created_at": t.created_at,
                "result": t.result,
                "payload": crate::api::redact_task_payload(&t.payload),
            })
        })
        .collect();
    Json(out).into_response()
}

async fn nbi_delete_task(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_task(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_faults(State(st): State<NbiState>) -> impl IntoResponse {
    match st.db.list_faults() {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_fault(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_fault(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_presets(State(st): State<NbiState>) -> impl IntoResponse {
    match st.db.list_presets() {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_put_preset(
    State(st): State<NbiState>,
    Path(id): Path<String>,
    Json(mut body): Json<Value>,
) -> impl IntoResponse {
    let p = PresetRecord {
        id,
        channel: body["channel"].as_str().unwrap_or("").to_string(),
        weight: body["weight"].as_i64().unwrap_or(0),
        precondition: body["precondition"].as_str().unwrap_or("").to_string(),
        events: body.get_mut("events").map(|v| v.take()).unwrap_or_else(|| serde_json::json!({})),
        configurations: body.get_mut("configurations").map(|v| v.take()).unwrap_or_else(|| serde_json::json!([])),
    };
    if p.id.trim().is_empty() || !p.events.is_object() || !p.configurations.is_array() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Preset: id wajib, events object, configurations array" }))).into_response();
    }
    match st.db.upsert_preset(&p) {
        Ok(()) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_preset(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_preset(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_provisions(State(st): State<NbiState>) -> impl IntoResponse {
    match st.db.list_provisions() {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_put_provision(
    State(st): State<NbiState>,
    Path(id): Path<String>,
    body: String,
) -> impl IntoResponse {
    let script = if body.trim_start().starts_with('{') {
        match serde_json::from_str::<Value>(&body).ok().and_then(|v| v["script"].as_str().map(|s| s.to_string())) {
            Some(s) => s,
            None => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Body JSON harus memuat script string" }))).into_response(),
        }
    } else { body };
    if id.trim().is_empty() || script.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "ID dan script wajib diisi" }))).into_response();
    }
    match st.db.upsert_provision(&id, &script) {
        Ok(()) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_provision(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_provision(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_vparams(State(st): State<NbiState>) -> impl IntoResponse {
    match st.db.list_virtual_parameters() {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_put_vparam(
    State(st): State<NbiState>,
    Path(id): Path<String>,
    body: String,
) -> impl IntoResponse {
    let script = if body.trim_start().starts_with('{') {
        match serde_json::from_str::<Value>(&body).ok().and_then(|v| v["script"].as_str().map(|s| s.to_string())) {
            Some(s) => s,
            None => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Body JSON harus memuat script string" }))).into_response(),
        }
    } else { body };
    if id.trim().is_empty() || script.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "ID dan script wajib diisi" }))).into_response();
    }
    match st.db.upsert_virtual_parameter(&id, &script) {
        Ok(()) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_delete_vparam(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_virtual_parameter(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_list_files(State(st): State<NbiState>) -> impl IntoResponse {
    match st.db.list_acs_files() {
        Ok(items) => Json(items).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

async fn nbi_get_file(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.list_acs_files() {
        Ok(files) if files.iter().any(|f| f.id == id) => {}
        Ok(_) => return (StatusCode::NOT_FOUND, "Firmware file not found").into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
    let bytes = std::fs::read(format!("acs_files/{}", acs_file_disk_name(&id)))
        .or_else(|_| std::fs::read(format!("acs_files/{}", legacy_acs_file_disk_name(&id))));
    match bytes {
        Ok(bytes) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "application/octet-stream".to_string())],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Firmware file not found").into_response(),
    }
}

async fn nbi_put_file(
    State(st): State<NbiState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    if id.trim().is_empty() || body.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "ID dan isi file wajib diisi" }))).into_response();
    }
    if let Err(e) = std::fs::create_dir_all("acs_files") {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }
    let dest = format!("acs_files/{}", acs_file_disk_name(&id));
    let tmp = format!("{dest}.tmp-{}", uuid::Uuid::new_v4());
    if let Err(e) = std::fs::write(&tmp, &body).and_then(|_| std::fs::rename(&tmp, &dest)) {
        let _ = std::fs::remove_file(&tmp);
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }
    let h = |k: &str| {
        headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let rec = AcsFileRecord {
        id,
        file_type: {
            let ft = h("fileType");
            if ft.is_empty() { "1 Firmware Upgrade Image".into() } else { ft }
        },
        oui: h("oui"),
        product_class: h("productClass"),
        version: h("version"),
        size: body.len() as i64,
    };
    match st.db.upsert_acs_file(&rec) {
        Ok(()) => StatusCode::CREATED.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": format!("File tertulis tetapi record gagal disimpan: {e}") }))).into_response(),
    }
}

async fn nbi_delete_file(State(st): State<NbiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_acs_file(&id) {
        Ok(0) => StatusCode::NOT_FOUND.into_response(),
        Ok(_) => {
            for name in [acs_file_disk_name(&id), legacy_acs_file_disk_name(&id)] {
                match std::fs::remove_file(format!("acs_files/{name}")) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": format!("Record terhapus tetapi file di disk gagal dihapus: {e}") }))).into_response(),
                }
            }
            StatusCode::OK.into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

#[cfg(test)]
mod file_name_tests {
    #[test]
    fn nama_file_disk_tidak_bertabrakan() {
        assert_ne!(super::acs_file_disk_name("a.b"), super::acs_file_disk_name("a_b"));
        assert_ne!(super::acs_file_disk_name("a/b"), super::acs_file_disk_name("a_b"));
    }

    /// Fixture gaya Billing lewat HTTP asli: listing, detail satu
    /// perangkat, PUT tag GenieACS, RXPrimary dari OLT, mapping
    /// IIS nama terpotong, limit terbatas.
    #[tokio::test]
    async fn nbi_gaya_billing_listing_detail_put_tag_rxprimary_iis() {
        use crate::db::{now_rfc3339, DeviceRecord, OltOnuRecord};
        use serde_json::Value;
        use std::collections::HashMap;
        let path = std::env::temp_dir().join(format!(
            "rust-acs-nbi-{}-{}.db", std::process::id(),
            now_rfc3339().replace(':', "-")));
        let db = crate::db::Db::open(path.to_str().unwrap()).unwrap();
        let dev: DeviceRecord = serde_json::from_value(serde_json::json!({
            "id": "dev-iis", "oui": "949869", "manufacturer": "ZTE",
            "product_class": "F670L", "model_name": "F670L",
            "serial_number": "SN-IIS", "software_version": "V1",
            "hardware_version": "", "data_model": "TR-098",
            "vendor_profile": "", "connection_request_url": "",
            "connection_request_user": "", "connection_request_pass": "",
            "ip_address": "", "last_inform": now_rfc3339(),
            "inform_events": "", "tags": [], "rx_power": -26.02,
            "rx_updated_at": now_rfc3339(), "tx_power": 2.0,
            "temperature": 40.0, "pon_mode": "EPON",
            "wlan_ssid": "IIS", "wlan_password": "",
            "pppoe_username": "@NUS-IIS-SUSANTI", "pppoe_ip": "",
            "wan_mac": "AA:BB:CC:DD:EE:09", "vlan_id": "100",
            "active_devices": 1, "uptime_seconds": 3600
        })).unwrap();
        db.upsert_device_inform(&dev, &HashMap::new()).unwrap();
        let olt_id = db.list_olts().unwrap()[0].id;
        db.replace_olt_onus(olt_id, &[OltOnuRecord {
            olt_id, olt_name: String::new(), idx: "9".into(),
            name: "NUS-IIS-SUSAN-5G".into(),
            mac: "11:11:11:11:11:10".into(), pon_port: 1,
            status: "online".into(), rx_power: Some(-27.44),
            tx_power: Some(2.0), distance_m: Some(500),
            last_seen: now_rfc3339(),
        }]).unwrap();

        let app = super::nbi_router(super::NbiState {
            db: db.clone(),
            vendor: crate::vendor::VendorEngine::load(None, Some(db.clone())),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        // Listing gaya Billing (projection VirtualParameters).
        let resp = client.get(format!(
            "{base}/devices?projection=_id,_lastInform,_tags,VirtualParameters"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["x-total-count"], "1");
        let list: Value = resp.json().await.unwrap();
        let item = &list[0];
        assert_eq!(item["_id"], "dev-iis");
        // RXPrimary = bacaan OLT (pembanding utama), bukan modem.
        assert_eq!(item["VirtualParameters"]["RXPrimary"]["_value"], "-27.44");
        assert_eq!(item["VirtualParameters"]["RXPrimarySource"]["_value"], "OLT");
        assert_eq!(item["VirtualParameters"]["RXPowerModem"]["_value"], "-26.02");
        // RXPower utama = OLT kritis, bukan modem basi.
        assert_eq!(item["VirtualParameters"]["RXPower"]["_value"], "-27.44");
        assert_eq!(item["VirtualParameters"]["redaman"]["_value"], "-27.44");
        // Nama pencarian spasi untuk Billing.
        assert_eq!(item["VirtualParameters"]["CustomerName"]["_value"], "NUS IIS SUSANTI");
        assert_eq!(item["_name"], "NUS IIS SUSANTI");
        assert_eq!(item["VirtualParameters"]["MappingStatus"]["_value"], "matched");
        assert_eq!(item["VirtualParameters"]["ONUName"]["_value"], "NUS-IIS-SUSAN-5G");

        // GET satu perangkat (dulu 404).
        let resp = client.get(format!("{base}/devices/dev-iis")).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let one: Value = resp.json().await.unwrap();
        assert_eq!(one["_id"], "dev-iis");
        assert_eq!(one["_gobesnet"]["mapping_status"], "matched");
        assert_eq!(one["_gobesnet"]["rx_primary_dbm"], -27.44);
        // Tidak ada = 404 jujur.
        let resp = client.get(format!("{base}/devices/tidak-ada")).send().await.unwrap();
        assert_eq!(resp.status(), 404);

        // PUT tag gaya GenieACS (dulu hanya POST).
        let resp = client.put(format!("{base}/devices/dev-iis/tags/isolir"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert!(db.get_device("dev-iis").unwrap().unwrap()
            .tags.contains(&"isolir".to_string()));
        // PUT ulang idempoten, tidak dobel.
        let resp = client.put(format!("{base}/devices/dev-iis/tags/isolir"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(db.get_device("dev-iis").unwrap().unwrap().tags.len(), 1);

        // Listing tanpa projection tetap ringan + segar (NOC):
        // VirtualParameters/_gobesnet ada, parameter mentah tidak.
        let resp = client.get(format!("{base}/devices")).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["cache-control"], "no-store");
        let list: Value = resp.json().await.unwrap();
        assert_eq!(list[0]["VirtualParameters"]["RXPower"]["_value"], "-27.44");
        assert_eq!(list[0]["_gobesnet"]["rx_primary_dbm"], -27.44);
        assert_eq!(list[0]["InternetGatewayDevice"]["DeviceInfo"]["SoftwareVersion"]["_value"], "V1");

        // Limit raksasa dibatasi, total tetap jujur di header.
        let resp = client.get(format!("{base}/devices?limit=999999"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["x-total-count"], "1");

        // Fixture screenshot Billing 2026-12-26: BBK1-ANAN OLT
        // cache Terhubung RX -17,82 tetapi Tanpa IP/SW -/dev -.
        let anan: DeviceRecord = serde_json::from_value(serde_json::json!({
            "id": "dev-anan", "oui": "AC5474", "manufacturer": "ZTE",
            "product_class": "F670L", "model_name": "F670L",
            "serial_number": "AC:54:74:36:09:61",
            "software_version": "V9.0.10P1N12", "hardware_version": "V9.0",
            "data_model": "TR-098", "vendor_profile": "",
            "connection_request_url": "http://192.168.99.10:7547/cr",
            "connection_request_user": "", "connection_request_pass": "",
            "ip_address": "192.168.99.10", "last_inform": now_rfc3339(),
            "inform_events": "", "tags": ["BBK1-ANAN"],
            "rx_power": -17.82, "rx_updated_at": now_rfc3339(),
            "tx_power": 2.1, "temperature": 41.0, "pon_mode": "GPON",
            "wlan_ssid": "BBK1-ANAN", "wlan_ssids": ["BBK1-ANAN", "BBK1-ANAN-5G"],
            "wlan_password": "", "pppoe_username": "@BBK1-ANAN",
            "pppoe_ip": "10.10.1.5", "wan_mac": "AC:54:74:36:09:61",
            "vlan_id": "100", "active_devices": 3, "uptime_seconds": 86400
        })).unwrap();
        db.upsert_device_inform(&anan, &HashMap::from([
            ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID".into(),
             ("BBK1-ANAN".into(), "xsd:string".into())),
            ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.Enable".into(),
             ("1".into(), "xsd:boolean".into())),
            ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.SSID".into(),
             ("BBK1-ANAN-5G".into(), "xsd:string".into())),
            ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.Enable".into(),
             ("1".into(), "xsd:boolean".into())),
        ])).unwrap();
        let resp = client.get(format!("{base}/devices")).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let list: Value = resp.json().await.unwrap();
        let a = list.as_array().unwrap().iter()
            .find(|d| d["_id"] == "dev-anan").expect("BBK1-ANAN ada");
        let vp = &a["VirtualParameters"];
        assert_eq!(vp["pppoeIP"]["_value"], "10.10.1.5");
        assert_eq!(vp["WanIP"]["_value"], "10.10.1.5");
        assert_eq!(vp["SoftwareVersion"]["_value"], "V9.0.10P1N12");
        assert_eq!(vp["TotalAssociatedDevices"]["_value"], 3);
        assert_eq!(vp["WlanSSID1"]["_value"], "BBK1-ANAN");
        assert_eq!(vp["WlanSSID2"]["_value"], "BBK1-ANAN-5G");
        assert_eq!(vp["pppoeUsername"]["_value"], "@BBK1-ANAN");
        assert_eq!(vp["RXPower"]["_value"], "-17.82");
        assert_eq!(vp["getpppuptime"]["_value"], 86400);
        let igd = &a["InternetGatewayDevice"];
        assert_eq!(igd["DeviceInfo"]["SoftwareVersion"]["_value"], "V9.0.10P1N12");
        assert_eq!(igd["WANDevice"]["1"]["WANConnectionDevice"]["1"]
            ["WANPPPConnection"]["1"]["ExternalIPAddress"]["_value"], "10.10.1.5");
        assert_eq!(igd["LANDevice"]["1"]["Hosts"]["HostNumberOfEntries"]["_value"], "3");
        assert_eq!(igd["LANDevice"]["1"]["WLANConfiguration"]["1"]
            ["TotalAssociations"]["_value"], "3");

        server.abort();
        let _ = std::fs::remove_file(&path);
    }
}
