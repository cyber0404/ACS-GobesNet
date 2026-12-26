pub mod xml;

use crate::db::{Db, DeviceRecord};
use crate::vendor::VendorEngine;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};
use base64::Engine as _;
use reqwest::header::WWW_AUTHENTICATE;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tracing::{info, warn};

static GLOBAL_CR_CREDS: OnceLock<RwLock<(String, String)>> = OnceLock::new();

/// Ringkasan log error simpan inform: kegagalan sesudah retry
/// dicatat paling sering sekali per menit beserta jumlahnya,
/// bukan satu baris WARN per modem (spam log membakar CPU/disk).
static INFORM_DB_ERRORS: AtomicU64 = AtomicU64::new(0);
static INFORM_DB_ERROR_LAST_LOG: AtomicU64 = AtomicU64::new(0);

fn log_inform_db_error(err: &anyhow::Error) {
    let count = INFORM_DB_ERRORS.fetch_add(1, Ordering::Relaxed) + 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs()).unwrap_or(0);
    let last = INFORM_DB_ERROR_LAST_LOG.load(Ordering::Relaxed);
    if last == 0 || now.saturating_sub(last) >= 60 {
        if INFORM_DB_ERROR_LAST_LOG
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            INFORM_DB_ERRORS.store(0, Ordering::Relaxed);
            warn!("DB upsert_device_inform gagal sesudah retry: {count} kejadian sejak ringkasan terakhir, contoh terakhir: {err}");
        }
    }
}

pub fn set_global_cr_creds(user: &str, pass: &str) {
    let lock = GLOBAL_CR_CREDS.get_or_init(|| RwLock::new(("acs".into(), "acs123".into())));
    if let Ok(mut g) = lock.write() {
        *g = (user.to_string(), pass.to_string());
    }
}

pub fn get_global_cr_creds() -> (String, String) {
    let lock = GLOBAL_CR_CREDS.get_or_init(|| RwLock::new(("acs".into(), "acs123".into())));
    lock.read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| ("acs".into(), "acs123".into()))
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CwmpSession {
    pub device_id: String,
    pub active_task_id: Option<String>,
    pub active_task_type: Option<String>,
    pub active_task_paths: Vec<String>,
    pub active_task_payload: Option<serde_json::Value>,
    pub data_model: String,
    pub vendor_profile: String,
    pub last_seen: i64,
}

fn unsupported_key(device_id: &str) -> String {
    format!("unsupported_subtrees::{}", device_id)
}

pub fn get_unsupported_subtrees(db: &Db, device_id: &str) -> std::collections::HashSet<String> {
    let key = unsupported_key(device_id);
    db.get_all_settings()
        .ok()
        .and_then(|m| m.get(&key).cloned())
        .unwrap_or_default()
        .split('|')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn resolve_superuser_params(
    vendor_profile: &str,
    pmap: &HashMap<String, String>,
    username: &str,
    password: &str,
) -> Vec<serde_json::Value> {
    let pick = |cands: &[&str]| -> String {
        for &c in cands {
            if pmap.contains_key(c) {
                return c.to_string();
            }
        }
        cands[0].to_string()
    };

    let (u_cands, p_cands): (&[&str], &[&str]) = match vendor_profile {
        "huawei" => (
            &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName"],
            &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password"],
        ),
        "fiberhome" => (
            &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername"],
            &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword"],
        ),
        _ => (
            &[
                "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminName",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName",
                "InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.UserName",
                "InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Username",
                "InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username",
                "InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName",
                "InternetGatewayDevice.X_CU_Function.Web.AdminName",
                "InternetGatewayDevice.User.1.Username",
            ],
            &[
                "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminPassword",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password",
                "InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Password",
                "InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password",
                "InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword",
                "InternetGatewayDevice.X_CU_Function.Web.AdminPassword",
                "InternetGatewayDevice.User.1.Password",
            ],
        ),
    };

    let mut updates = Vec::new();
    if !username.is_empty() {
        updates.push(serde_json::json!({
            "name": pick(u_cands),
            "value": username,
            "type": "xsd:string"
        }));
    }
    if !password.is_empty() {
        updates.push(serde_json::json!({
            "name": pick(p_cands),
            "value": password,
            "type": "xsd:string"
        }));
    }
    updates
}

pub fn resolve_regular_user_params(
    vendor_profile: &str,
    pmap: &HashMap<String, String>,
    username: &str,
    password: &str,
) -> Vec<serde_json::Value> {
    let pick = |cands: &[&str]| -> String {
        for &c in cands {
            if pmap.contains_key(c) {
                return c.to_string();
            }
        }
        cands[0].to_string()
    };

    let (u_cands, p_cands): (&[&str], &[&str]) = match vendor_profile {
        "huawei" => (
            &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName"],
            &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password"],
        ),
        "fiberhome" => (
            &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebUsername"],
            &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebPassword"],
        ),
        _ => (
            &[
                "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserName",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName",
                "InternetGatewayDevice.X_CT-COM_UserInfo.UserName",
                "InternetGatewayDevice.X_CU_Function.Web.UserName",
                "InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName",
                "InternetGatewayDevice.User.2.Username",
            ],
            &[
                "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserPassword",
                "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password",
                "InternetGatewayDevice.X_CU_Function.Web.UserPassword",
                "InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword",
                "InternetGatewayDevice.User.2.Password",
            ],
        ),
    };

    let mut updates = Vec::new();
    if !username.is_empty() {
        updates.push(serde_json::json!({
            "name": pick(u_cands),
            "value": username,
            "type": "xsd:string"
        }));
    }
    if !password.is_empty() {
        updates.push(serde_json::json!({
            "name": pick(p_cands),
            "value": password,
            "type": "xsd:string"
        }));
    }
    updates
}

/// WAN Remote Access account (Tenda/TDTC). Only queued when the device exposes the TDTC WebUserInfo paths.
pub fn resolve_wan_user_params(
    _vendor_profile: &str,
    pmap: &HashMap<String, String>,
    username: &str,
    password: &str,
) -> Vec<serde_json::Value> {
    let user_path = "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserName";
    let pass_path = "InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserPassword";
    // Tenda/TDTC dikenali dari parameter DeviceInfo.X_TDTC_* walau subtree
    // X_TDTC_UserInterface belum sempat di-refresh pada perangkat baru.
    let is_tenda = pmap
        .keys()
        .any(|k| k.contains("X_TDTC_") || k.contains("X_TDTC-"));
    let supported = pmap.contains_key(user_path) || pmap.contains_key(pass_path) || is_tenda;
    if !supported {
        return Vec::new();
    }

    let mut updates = Vec::new();
    if !username.is_empty() {
        updates.push(serde_json::json!({
            "name": user_path,
            "value": username,
            "type": "xsd:string"
        }));
    }
    if !password.is_empty() {
        updates.push(serde_json::json!({
            "name": pass_path,
            "value": password,
            "type": "xsd:string"
        }));
    }
    updates
}

fn mark_unsupported_subtrees(db: &Db, device_id: &str, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let mut set = get_unsupported_subtrees(db, device_id);
    for p in paths {
        if !p.trim().is_empty() {
            set.insert(p.trim().to_string());
        }
    }
    let mut list: Vec<String> = set.into_iter().collect();
    list.sort();
    let mut items = HashMap::new();
    items.insert(unsupported_key(device_id), list.join("|"));
    let _ = db.save_settings(&items);
}

fn unsupported_params_key(device_id: &str) -> String {
    format!("unsupported_set_params::{}", device_id)
}

/// Parameter names that a specific ONT has rejected with 9005 "Invalid parameter name".
pub fn get_unsupported_set_params(
    db: &Db,
    device_id: &str,
) -> std::collections::HashSet<String> {
    let key = unsupported_params_key(device_id);
    db.get_all_settings()
        .ok()
        .and_then(|m| m.get(&key).cloned())
        .unwrap_or_default()
        .split('|')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn mark_unsupported_set_params(db: &Db, device_id: &str, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let mut set = get_unsupported_set_params(db, device_id);
    for name in names {
        if !name.trim().is_empty() {
            set.insert(name.trim().to_string());
        }
    }
    let mut list: Vec<String> = set.into_iter().collect();
    list.sort();
    let mut items = HashMap::new();
    items.insert(unsupported_params_key(device_id), list.join("|"));
    let _ = db.save_settings(&items);
}

#[derive(Clone)]
pub struct CwmpState {
    pub db: Db,
    pub vendor: VendorEngine,
    pub sessions: Arc<Mutex<HashMap<String, CwmpSession>>>,
    /// Batas konkurensi pemrosesan CWMP. Seluruh isi handler CWMP
    /// sinkron (SQLite + antrean penulis): menjalankannya langsung
    /// di worker async membuat 227 inform bersamaan sesudah restart
    /// memarkir semua worker tokio di mutex/DB dan panel admin
    /// (GET / statis sekalipun) timeout >15 detik di STB
    /// (0.3.30/0.3.34, rollback 0.3.28 panel hidup). Sekarang isi
    /// handler jalan di blocking pool dengan gerbang ini; antrean
    /// modem menunggu di sisi async yang murah, worker async bebas
    /// untuk panel/NBI.
    pub gate: Arc<tokio::sync::Semaphore>,
}

impl CwmpState {
    pub fn new(db: Db, vendor: VendorEngine) -> Self {
        let permits = std::env::var("CWMP_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|n| n.clamp(1, 32))
            .unwrap_or(8);
        Self {
            db,
            vendor,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            gate: Arc::new(tokio::sync::Semaphore::new(permits)),
        }
    }
}

/// Anggaran fleet untuk tugas baca otomatis (refresh RX/telemetri):
/// sesudah restart semua modem serentak basi dan mengantre tugas
/// get_params dalam menit yang sama (gelombang tugas + respons
/// parameter besar). Batasi enqueue otomatis per menit; modem yang
/// belum kebagian mencoba lagi pada inform berikutnya (60 detik),
/// jadi redaman tetap segar dalam beberapa menit tanpa badai.
static AUTO_TASK_BUDGET: Mutex<[(i64, u32); 2]> = Mutex::new([(0, 0), (0, 0)]);
fn auto_task_budget(kind: usize, limit_per_minute: u32) -> bool {
    let minute = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 60) as i64)
        .unwrap_or(0);
    auto_task_budget_at(kind, limit_per_minute, minute)
}
fn auto_task_budget_at(kind: usize, limit_per_minute: u32, minute: i64) -> bool {
    match AUTO_TASK_BUDGET.lock() {
        Ok(mut g) => {
            let slot = &mut g[kind.min(1)];
            if slot.0 != minute {
                *slot = (minute, 0);
            }
            if slot.1 >= limit_per_minute {
                false
            } else {
                slot.1 += 1;
                true
            }
        }
        Err(_) => true,
    }
}

fn extract_sid(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        let trimmed = part.trim();
        if let Some(v) = trimmed.strip_prefix("RUST_ACS_SID=") {
            return Some(v.to_string());
        }
    }
    None
}

fn soap_response(xml_body: String, sid: &str) -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "text/xml; charset=utf-8".parse().unwrap());
    headers.insert(
        header::SET_COOKIE,
        format!("RUST_ACS_SID={}; Path=/", sid).parse().unwrap(),
    );
    (StatusCode::OK, headers, xml_body)
}

fn dispatch_next_or_close(state: &CwmpState, sid: &str) -> axum::response::Response {
    let session = state.sessions.lock().unwrap().get(sid).cloned();
    let Some(sess) = session else {
        return StatusCode::NO_CONTENT.into_response();
    };

    while let Ok(Some(task)) = state.db.pop_next_pending_task(&sess.device_id) {
        let cwmp_id = format!("task-{}", task.id.chars().take(8).collect::<String>());
        let mut payload: serde_json::Value =
            serde_json::from_str(&task.payload).unwrap_or_default();

        let mut task_paths: Vec<String> = Vec::new();
        let xml_req = match task.task_type.as_str() {
            "get_params" => {
                let paths: Vec<String> = payload["paths"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                if paths.is_empty() || paths.iter().any(|p| p.trim().is_empty()) {
                    let _ = state.db.finish_task(&task.id, "failed", "Perintah baca data modem tanpa alamat parameter yang valid");
                    continue;
                }
                task_paths = paths.clone();
                xml::build_get_parameter_values(&cwmp_id, &paths)
            }
            "set_params" => {
                let unsupported = get_unsupported_set_params(&state.db, &sess.device_id);
                let mut skipped: Vec<String> = Vec::new();
                let updates: Vec<(String, String, String)> = payload["params"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|item| {
                                let name = item["name"].as_str()?.to_string();
                                let val = item["value"].as_str().unwrap_or("").to_string();
                                let t = item["type"].as_str().unwrap_or("xsd:string").to_string();
                                if unsupported.contains(&name) {
                                    skipped.push(name);
                                    return None;
                                }
                                Some((name, val, t))
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                if updates.is_empty() {
                    let result = if skipped.is_empty() {
                        "Dilewati: tidak ada parameter yang bisa dikirim".to_string()
                    } else {
                        format!(
                            "Dilewati: parameter dikenal tidak didukung model modem ini ({})",
                            skipped.join(", ")
                        )
                    };
                    let _ = state.db.finish_task(&task.id, "failed", &result);
                    continue;
                }

                if !skipped.is_empty() {
                    // Keep only the params actually sent so response handling does not
                    // persist rejected parameters as if they were applied.
                    let filtered: Vec<serde_json::Value> = updates
                        .iter()
                        .map(|(name, value, typ)| {
                            serde_json::json!({
                                "name": name,
                                "value": value,
                                "type": typ
                            })
                        })
                        .collect();
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("params".to_string(), serde_json::Value::Array(filtered));
                        obj.insert(
                            "skipped_params".to_string(),
                            serde_json::Value::Array(
                                skipped
                                    .iter()
                                    .map(|name| serde_json::Value::String(name.clone()))
                                    .collect(),
                            ),
                        );
                    }
                    info!(
                        "CWMP skip learned unsupported set params on {}: {:?}",
                        sess.device_id, skipped
                    );
                }

                xml::build_set_parameter_values(&cwmp_id, &updates)
            }
            "add_object" => {
                let obj = payload["object_name"].as_str().unwrap_or("").trim();
                if !(obj.starts_with("InternetGatewayDevice.") || obj.starts_with("Device.")) || !obj.ends_with('.') {
                    let _ = state.db.finish_task(&task.id, "failed", "Perintah tambah objek tanpa nama objek yang valid");
                    continue;
                }
                xml::build_add_object(&cwmp_id, obj)
            }
            "delete_object" => {
                let obj = payload["object_name"].as_str().unwrap_or("").trim();
                if !(obj.starts_with("InternetGatewayDevice.") || obj.starts_with("Device.")) || !obj.ends_with('.') {
                    let _ = state.db.finish_task(&task.id, "failed", "Perintah hapus objek tanpa nama objek yang valid");
                    continue;
                }
                xml::build_delete_object(&cwmp_id, obj)
            }
            "download" => {
                let ft = payload["file_type"].as_str().unwrap_or("1 Firmware Upgrade Image");
                let url = payload["url"].as_str().unwrap_or("").trim();
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    let _ = state.db.finish_task(&task.id, "failed", "Perintah unduh firmware tanpa alamat unduhan yang valid");
                    continue;
                }
                let sz = payload["size"].as_u64().unwrap_or(0);
                xml::build_download(&cwmp_id, ft, url, sz)
            }
            "reboot" => xml::build_reboot(&cwmp_id),
            "factory_reset" => xml::build_factory_reset(&cwmp_id),
            _ => {
                let _ = state.db.finish_task(&task.id, "failed", "Jenis perintah tidak didukung");
                continue;
            }
        };

        if let Some(s) = state.sessions.lock().unwrap().get_mut(sid) {
            s.active_task_id = Some(task.id.clone());
            s.active_task_type = Some(task.task_type.clone());
            s.active_task_paths = task_paths;
            s.active_task_payload = Some(payload);
        }
        info!("CWMP Dispatch {} -> {}", task.task_type, sess.device_id);
        return soap_response(xml_req, sid).into_response();
    }

    state.sessions.lock().unwrap().remove(sid);
    StatusCode::NO_CONTENT.into_response()
}

fn cwmp_basic_auth_matches(headers: &HeaderMap, expected_user: &str, expected_pass: &str) -> bool {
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
    user == expected_user && pass == expected_pass
}

pub async fn cwmp_handler(
    State(state): State<CwmpState>,
    headers: HeaderMap,
    body: String,
) -> axum::response::Response {
    // Gerbang + blocking pool: lihat catatan di CwmpState::gate.
    // Menunggu gerbang di sisi async tidak memarkir worker; isi
    // handler yang sinkron tidak pernah jalan di worker async.
    let permit = match state.gate.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let blocking_state = state.clone();
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        cwmp_handler_blocking(&blocking_state, headers, body)
    })
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            warn!("CWMP worker gagal: {err}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn cwmp_handler_blocking(
    state: &CwmpState,
    headers: HeaderMap,
    body: String,
) -> axum::response::Response {
    let settings = state.db.get_all_settings().unwrap_or_default();
    let cwmp_auth_enabled = settings
        .get("cwmp_auth_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if cwmp_auth_enabled {
        let user = settings.get("cwmp_auth_user").cloned().unwrap_or_default();
        let pass = settings.get("cwmp_auth_pass").cloned().unwrap_or_default();
        if !cwmp_basic_auth_matches(&headers, &user, &pass) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Basic realm=\"TR-069 ACS\"")],
                "Unauthorized — CWMP authentication required",
            )
                .into_response();
        }
    }

    let msg = xml::parse_cwmp_xml(&body);
    let existing_sid = extract_sid(&headers);
    if let Some(sid) = &existing_sid {
        if let Ok(mut sessions) = state.sessions.lock() {
            if let Some(sess) = sessions.get_mut(sid) {
                sess.last_seen = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
            }
        }
    }

    match msg {
        xml::CwmpMessage::Inform(inf) => {
            let oui = if inf.oui.is_empty() { "000000".to_string() } else { inf.oui.clone() };
            let pc = if inf.product_class.is_empty() { "ONU".to_string() } else { inf.product_class.clone() };
            let sn = if inf.serial_number.is_empty() { "UNKNOWN".to_string() } else { inf.serial_number.clone() };
            let device_id = format!("{}-{}-{}", oui, pc, sn);
            // Tombstone: perangkat yang sengaja dihapus admin tidak
            // didaftarkan lagi oleh Inform berikutnya. Balas normal agar
            // modem tidak retry agresif; admin bisa memulihkan dari
            // Pengaturan > Data & Audit bila memang mau didaftarkan lagi.
            if state.db.is_deleted_device(&device_id) {
                let sid = existing_sid.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                return soap_response(xml::build_inform_response(&inf.cwmp_id), &sid).into_response();
            }

            let data_model = if inf.params.keys().any(|k| k.starts_with("Device."))
                && !inf.params.keys().any(|k| k.starts_with("InternetGatewayDevice."))
            {
                "TR-181".to_string()
            } else {
                "TR-098".to_string()
            };

            let get_p = |suffixes: &[&str]| -> String {
                for s in suffixes {
                    if let Some((v, _)) = inf.params.get(*s) {
                        if !v.trim().is_empty() {
                            return v.trim().to_string();
                        }
                    }
                }
                String::new()
            };

            let model_name = {
                let m = get_p(&[
                    "InternetGatewayDevice.DeviceInfo.ModelName",
                    "Device.DeviceInfo.ModelName",
                ]);
                if m.is_empty() { pc.clone() } else { m }
            };
            let sw_ver = get_p(&[
                "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
                "Device.DeviceInfo.SoftwareVersion",
            ]);
            let hw_ver = get_p(&[
                "InternetGatewayDevice.DeviceInfo.HardwareVersion",
                "Device.DeviceInfo.HardwareVersion",
            ]);
            let conn_url = get_p(&[
                "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
                "Device.ManagementServer.ConnectionRequestURL",
            ]);
            let conn_user = get_p(&[
                "InternetGatewayDevice.ManagementServer.ConnectionRequestUsername",
                "Device.ManagementServer.ConnectionRequestUsername",
            ]);
            let conn_pass_raw = get_p(&[
                "InternetGatewayDevice.ManagementServer.ConnectionRequestPassword",
                "Device.ManagementServer.ConnectionRequestPassword",
            ]);
            let conn_pass = if is_masked_or_empty(&conn_pass_raw) {
                String::new()
            } else {
                conn_pass_raw
            };

            // Merge existing params + inform params to compute normalized telemetry
            let mut merged: HashMap<String, String> = state
                .db
                .get_device_params_map(&device_id)
                .unwrap_or_default();
            for (k, (v, _)) in &inf.params {
                merged.insert(k.clone(), v.clone());
            }
            let tel = state
                .vendor
                .extract_telemetry(&oui, &inf.manufacturer, &model_name, &merged);
            let existing_device = state.db.get_device(&device_id).ok().flatten();
            let prev_active_devices = existing_device
                .as_ref()
                .map(|d| d.active_devices)
                .unwrap_or(0);
            let has_client_telemetry = merged.keys().any(|k| {
                k.contains("TotalAssociations")
                    || k.contains(".AssociatedDevice.")
                    || k.contains(".Hosts.Host.")
                    || k.contains("HostNumberOfEntries")
            });

            let ip_addr = conn_url
                .strip_prefix("http://")
                .or_else(|| conn_url.strip_prefix("https://"))
                .and_then(|s| s.split(':').next())
                .and_then(|s| s.split('/').next())
                .unwrap_or("")
                .to_string();

            let record = DeviceRecord {
                id: device_id.clone(),
                oui: oui.clone(),
                manufacturer: inf.manufacturer.clone(),
                product_class: pc.clone(),
                model_name: model_name.clone(),
                serial_number: sn.clone(),
                software_version: sw_ver,
                hardware_version: hw_ver,
                data_model: data_model.clone(),
                vendor_profile: tel.vendor_profile.clone(),
                connection_request_url: conn_url,
                connection_request_user: conn_user,
                connection_request_pass: conn_pass,
                ip_address: ip_addr,
                last_inform: String::new(),
                inform_events: inf.events.join(", "),
                tags: vec![],
                rx_power: tel.rx_power,
                rx_updated_at: String::new(),
                rx_source_path: tel.rx_source_path.clone(),
                tx_power: tel.tx_power,
                temperature: tel.temperature,
                pon_mode: tel.pon_mode,
                wlan_ssid: tel.wlan_ssid,
            wlan_ssids: Vec::new(),
                wlan_password: tel.wlan_password,
                pppoe_username: tel.pppoe_username,
                pppoe_ip: tel.pppoe_ip,
                wan_mac: tel.wan_mac,
                vlan_id: tel.vlan_id,
                active_devices: if has_client_telemetry {
                    tel.active_devices
                } else {
                    prev_active_devices
                },
                uptime_seconds: tel.uptime_seconds,
                online: false,
                online_state: String::new(),
                online_label: String::new(),
                online_reason: String::new(),
                online_evidence: Vec::new(),
            };

            let is_new = existing_device.is_none();
            if let Err(e) = state.db.upsert_device_inform(&record, &inf.params) {
                log_inform_db_error(&e);
            }

            // Evaluate matching Presets & Provisions on Inform
            if let Ok(presets) = state.db.list_presets() {
                let mut set_updates = Vec::new();
                for preset in presets {
                    let event_match = if let Some(ev_map) = preset.events.as_object() {
                        ev_map.is_empty()
                            || ev_map.iter().any(|(k, v)| {
                                v.as_bool().unwrap_or(false)
                                    && inf.events.iter().any(|e| e.contains(k.as_str()))
                            })
                    } else {
                        true
                    };
                    if !event_match {
                        continue;
                    }
                    // Precondition GenieACS: objek parameter->nilai harus
                    // cocok semua; bentuk tak dikenal = jangan jalankan
                    // (fail-closed, bukan berlaku ke semua modem).
                    let precondition_json: serde_json::Value =
                        serde_json::from_str(preset.precondition.trim()).unwrap_or(serde_json::Value::Null);
                    let precondition_ok = match &precondition_json {
                        serde_json::Value::Null => preset.precondition.trim().is_empty()
                            || preset.precondition.trim() == "null",
                        serde_json::Value::Object(map) if map.is_empty() => true,
                        serde_json::Value::Object(map) => map.iter().all(|(k, v)| {
                            let want = match v {
                                serde_json::Value::String(x) => x.clone(),
                                serde_json::Value::Bool(b) => b.to_string(),
                                serde_json::Value::Number(n) => n.to_string(),
                                _ => return false,
                            };
                            if k == "_id" { return device_id == want; }
                            if k == "_tags" { return existing_device.as_ref().map(|d| d.tags.iter().any(|t| t == &want)).unwrap_or(false); }
                            merged.get(k).map(|got| got == &want).unwrap_or(false)
                        }),
                        _ => false,
                    };
                    if !precondition_ok {
                        continue;
                    }
                    if let Some(cfgs) = preset.configurations.as_array() {
                        for cfg in cfgs {
                            match cfg["type"].as_str().unwrap_or("") {
                                "value" => {
                                    if let (Some(name), Some(val)) =
                                        (cfg["name"].as_str(), cfg["value"].as_str())
                                    {
                                        set_updates.push(serde_json::json!({
                                            "name": name, "value": val, "type": "xsd:string"
                                        }));
                                    }
                                }
                                "add_tag" => {
                                    if let Some(tag) = cfg["tag"].as_str() {
                                        if let Ok(Some(mut d)) = state.db.get_device(&device_id) {
                                            if !d.tags.iter().any(|t| t == tag) {
                                                d.tags.push(tag.to_string());
                                                let _ = state.db.update_device_tags(&device_id, &d.tags);
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if !set_updates.is_empty() {
                    let _ = state.db.enqueue_task(
                        &device_id,
                        "set_params",
                        &serde_json::json!({ "params": set_updates }),
                    );
                }
            }

            // Auto-provision ConnectionRequest credentials & PeriodicInformInterval (configurable without scripts)
            // (settings dari awal handler, tidak dibaca ulang per inform)
            let auto_cr_sync = settings.get("auto_cr_sync_enabled").map(|v| v != "false").unwrap_or(true);
            let cr_user = settings.get("cr_username").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "acs".into());
            let cr_pass = settings.get("cr_password").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "acs123".into());
            // Fallback jujur: nilai kosong/tidak valid di pengaturan tidak
            // dikirim apa adanya ke modem; dipakai bawaan 60 detik.
            let inform_int = settings.get("periodic_inform_interval")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .filter(|n| (30..=86400).contains(n))
                .unwrap_or(60)
                .to_string();
            let prefix = if data_model == "TR-181" { "Device.ManagementServer" } else { "InternetGatewayDevice.ManagementServer" };

            // Nilai CR efektif sesudah upsert: dari inform bila ada,
            // selain itu nilai lama di DB (existing_device).
            let eff_cr_user = if !record.connection_request_user.is_empty() {
                record.connection_request_user.clone()
            } else {
                existing_device.as_ref().map(|d| d.connection_request_user.clone()).unwrap_or_default()
            };
            let eff_cr_pass = if !record.connection_request_pass.is_empty() {
                record.connection_request_pass.clone()
            } else {
                existing_device.as_ref().map(|d| d.connection_request_pass.clone()).unwrap_or_default()
            };
            let cr_synced = existing_device.is_some()
                && eff_cr_user == cr_user && eff_cr_pass == cr_pass;

            if auto_cr_sync && !cr_synced {
                let _ = state.db.enqueue_task(
                    &device_id,
                    "set_params",
                    &serde_json::json!({
                        "cr_sync": true,
                        "params": [
                            { "name": format!("{}.ConnectionRequestUsername", prefix), "value": cr_user, "type": "xsd:string" },
                            { "name": format!("{}.ConnectionRequestPassword", prefix), "value": cr_pass, "type": "xsd:string" },
                            { "name": format!("{}.PeriodicInformEnable", prefix), "value": "true", "type": "xsd:boolean" },
                            { "name": format!("{}.PeriodicInformInterval", prefix), "value": inform_int, "type": "xsd:unsignedInt" }
                        ]
                    }),
                );
            }

            // Optional No-Script Auto-Provision: Migrate ACS URL on Inform
            let all_params = &merged;
            let is_boot = is_new || inf.events.iter().any(|ev| ev.contains("0 BOOTSTRAP") || ev.contains("1 BOOT"));
            if settings.get("bulk_acs_url_enabled").map(|v| v == "true").unwrap_or(false)
                && settings.get("bulk_acs_url_auto").map(|v| v == "true").unwrap_or(false)
            {
                let new_url = settings.get("bulk_acs_url").map(|s| s.trim()).unwrap_or("");
                if new_url.starts_with("http://") || new_url.starts_with("https://") {
                    let cur_url = all_params.get(&format!("{}.URL", prefix)).map(|s| s.trim()).unwrap_or("");
                    if cur_url != new_url {
                        let mut url_updates = vec![
                            serde_json::json!({ "name": format!("{}.URL", prefix), "value": new_url, "type": "xsd:string" }),
                        ];
                        if let Some(u) = settings.get("bulk_acs_user").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                            url_updates.push(serde_json::json!({ "name": format!("{}.Username", prefix), "value": u, "type": "xsd:string" }));
                        }
                        if let Some(p) = settings.get("bulk_acs_pass").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                            url_updates.push(serde_json::json!({ "name": format!("{}.Password", prefix), "value": p, "type": "xsd:string" }));
                        }
                        let _ = state.db.enqueue_task(&device_id, "set_params", &serde_json::json!({ "params": url_updates }));
                    }
                }
            }

            // Optional No-Script Auto-Provision: SuperUser Web GUI on new device / BOOTSTRAP / BOOT
            if is_boot
                && settings.get("bulk_superuser_enabled").map(|v| v == "true").unwrap_or(false)
                && settings.get("bulk_superuser_auto").map(|v| v == "true").unwrap_or(false)
            {
                let su_u = settings.get("bulk_superuser_user").map(|s| s.trim()).unwrap_or("");
                let su_p = settings.get("bulk_superuser_pass").map(|s| s.trim()).unwrap_or("");
                if !su_u.is_empty() || !su_p.is_empty() {
                    let su_updates = resolve_superuser_params(&tel.vendor_profile, &all_params, su_u, su_p);
                    if !su_updates.is_empty() {
                        let _ = state.db.enqueue_task(&device_id, "set_params", &serde_json::json!({ "params": su_updates }));
                    }
                }
            }

            // Optional No-Script Auto-Provision: Regular User Web GUI on new device / BOOTSTRAP / BOOT
            if is_boot
                && settings.get("bulk_user_enabled").map(|v| v == "true").unwrap_or(false)
                && settings.get("bulk_user_auto").map(|v| v == "true").unwrap_or(false)
            {
                let ru_u = settings.get("bulk_user_user").map(|s| s.trim()).unwrap_or("");
                let ru_p = settings.get("bulk_user_pass").map(|s| s.trim()).unwrap_or("");
                if !ru_u.is_empty() || !ru_p.is_empty() {
                    let ru_updates = resolve_regular_user_params(&tel.vendor_profile, &all_params, ru_u, ru_p);
                    if !ru_updates.is_empty() {
                        let _ = state.db.enqueue_task(&device_id, "set_params", &serde_json::json!({ "params": ru_updates }));
                    }
                }
            }

            // Optional No-Script Auto-Provision: WAN Remote User (Tenda) on new device / BOOTSTRAP / BOOT
            if is_boot
                && settings.get("bulk_wan_user_enabled").map(|v| v == "true").unwrap_or(false)
                && settings.get("bulk_wan_user_auto").map(|v| v == "true").unwrap_or(false)
            {
                let wu_u = settings.get("bulk_wan_user_user").map(|s| s.trim()).unwrap_or("");
                let wu_p = settings.get("bulk_wan_user_pass").map(|s| s.trim()).unwrap_or("");
                if !wu_u.is_empty() || !wu_p.is_empty() {
                    let wu_updates = resolve_wan_user_params(&tel.vendor_profile, &all_params, wu_u, wu_p);
                    if !wu_updates.is_empty() {
                        let _ = state.db.enqueue_task(&device_id, "set_params", &serde_json::json!({ "params": wu_updates }));
                    }
                }
            }

            // Optional No-Script Auto-Provision: NTP Server on new device / BOOTSTRAP / BOOT
            if is_boot && settings.get("auto_ntp_enabled").map(|v| v == "true").unwrap_or(false) {
                let ntp1 = settings.get("auto_ntp_server").map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("id.pool.ntp.org");
                let tp = if data_model == "TR-181" { "Device.Time" } else { "InternetGatewayDevice.Time" };
                let _ = state.db.enqueue_task(
                    &device_id,
                    "set_params",
                    &serde_json::json!({
                        "params": [
                            { "name": format!("{}.Enable", tp), "value": "true", "type": "xsd:boolean" },
                            { "name": format!("{}.NTPServer1", tp), "value": ntp1, "type": "xsd:string" }
                        ]
                    }),
                );
            }

            // TR-069 diagnostics complete: fetch the final diagnostics result right away.
            // Without this, the UI keeps the pre-completion GetParameterValues snapshot
            // (DiagnosticsState=Requested, counters still 0).
            let diagnostics_complete = inf
                .events
                .iter()
                .any(|ev| ev.to_ascii_uppercase().contains("DIAGNOSTICS COMPLETE"));
            if diagnostics_complete {
                let mut diag_path: Option<String> = None;
                if let Ok(tasks) = state.db.list_tasks(Some(&device_id)) {
                    for task in tasks {
                        if task.task_type != "set_params" {
                            continue;
                        }
                        let Ok(pl) = serde_json::from_str::<serde_json::Value>(&task.payload) else {
                            continue;
                        };
                        let Some(arr) = pl["params"].as_array() else {
                            continue;
                        };
                        for item in arr {
                            let Some(name) = item["name"].as_str() else { continue; };
                            let Some(value) = item["value"].as_str() else { continue; };
                            if name.ends_with(".DiagnosticsState")
                                && value.eq_ignore_ascii_case("Requested")
                            {
                                let prefix = name.trim_end_matches(".DiagnosticsState");
                                if !prefix.is_empty() {
                                    diag_path = Some(format!("{}.", prefix));
                                }
                                break;
                            }
                        }
                        if diag_path.is_some() {
                            break;
                        }
                    }
                }
                let path = diag_path.unwrap_or_else(|| {
                    if data_model == "TR-181" {
                        "Device.IP.Diagnostics.IPPing.".to_string()
                    } else {
                        "InternetGatewayDevice.IPPingDiagnostics.".to_string()
                    }
                });
                let pending = state.db.list_tasks(Some(&device_id)).unwrap_or_default();
                let already_pending = pending.iter().any(|t| {
                    t.status == "pending"
                        && t.task_type == "get_params"
                        && t.payload.contains(&path)
                });
                if !already_pending {
                    let _ = state.db.enqueue_task(
                        &device_id,
                        "get_params",
                        &serde_json::json!({ "paths": [path] }),
                    );
                }
            }

            // Daftar tugas dibaca SEKALI per inform (dulu 3x:
            // RX, telemetri, diagnostik) — tiap list_tasks memindai
            // riwayat tugas modem ini.
            let pending_tasks = state.db.list_tasks(Some(&device_id)).unwrap_or_default();
            let mut rx_task_enqueued = false;
            // Refresh redaman ringan: repo rujukan memaksa parameter
            // RX segar tiap virtual parameter dievaluasi. Di sini
            // hanya jalur RX persis profil yang diminta ulang bila
            // sampel terakhir >5 menit, bukan subtree WAN penuh dan
            // bukan tiap inform. Modem tanpa RX dicoba maks 15 menit
            // sekali agar tidak spam.
            {
                let rx_in_inform = inf.params.keys().any(|k| {
                    let low = k.to_lowercase();
                    low.ends_with(".rxpower") || low.ends_with(".opticalsignallevel")
                });
                let rx_age = existing_device.as_ref()
                    .and_then(|d| crate::db::rfc3339_age_secs(&d.rx_updated_at));
                let rx_stale = !rx_in_inform && match rx_age {
                    Some(age) => age > 300,
                    None => true,
                };
                let has_pending_get = pending_tasks.iter().any(|t|
                    (t.status == "pending" || t.status == "running") && t.task_type == "get_params");
                let recent_rx_try = pending_tasks.iter().any(|t|
                    t.task_type == "get_params"
                    && t.payload.to_lowercase().contains("rxpower")
                    && crate::db::is_recent_rfc3339(&t.created_at, if rx_age.is_some() { 300 } else { 900 }));
                let auto_on = settings.get("auto_refresh_enabled")
                    .map(|v| v != "false").unwrap_or(true);
                if auto_on && rx_stale && !has_pending_get && !recent_rx_try {
                    let paths = state.vendor.rx_refresh_paths(&oui, &inf.manufacturer, &model_name);
                    if !paths.is_empty() && auto_task_budget(0, 45) {
                        rx_task_enqueued = state.db.enqueue_task(&device_id, "get_params",
                            &serde_json::json!({ "paths": paths, "auto": true })).is_ok();
                    }
                }
            }

            // Auto-enqueue telemetry refresh based on user-configured modules:
            // - Full subtrees on new device / BOOTSTRAP / BOOT / missing RXPower
            // - Configurable telemetry modules (default: wan,wlan) on every Periodic Inform
            let auto_refresh_on = settings
                .get("auto_refresh_enabled")
                .map(|v| v != "false")
                .unwrap_or(true);
            let pending = &pending_tasks;
            let has_pending_get = rx_task_enqueued
                || pending.iter().any(|t| (t.status == "pending" || t.status == "running") && t.task_type == "get_params");
            // RX belum terbaca bukan alasan melewati throttle tiap
            // inform: modem tanpa parameter optik akan mengantre
            // subtree penuh tiap 60 detik selamanya (spam telemetri).
            // Ia tetap dapat subtree penuh, tetapi hanya pada giliran
            // refresh rutin berikutnya.
            let missing_rx = record.rx_power.is_none();
            let full_refresh = is_new
                || inf.events.iter().any(|ev| ev.contains("0 BOOTSTRAP") || ev.contains("1 BOOT"));
            // Throttle telemetri rutin: inform 60 detik tidak boleh mengantre
            // get_params subtree penuh tiap menit untuk semua modem sekaligus
            // (gelombang antrean + lonjakan RAM/CPU). Maksimal sekali per
            // 15 menit per perangkat (audit 0.3.16: 25 tugas/27 detik,
            // 400-1.300 parameter per tugas pada jeda 5 menit);
            // full/boot tetap segera, missing-RX ikut giliran rutin.
            // Jitter deterministik per modem: refresh rutin tersebar,
            // tidak menumpuk di detik yang sama untuk 228 modem.
            let jitter = settings.get("refresh_jitter_secs")
                .and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(120).clamp(0, 900);
            let jitter_offset = if jitter > 0 {
                (device_id.bytes().fold(0i64, |a, b| (a * 31 + b as i64) % 100000) % jitter).abs()
            } else { 0 };
            let recent_get = pending.iter().any(|t| {
                t.task_type == "get_params"
                    && crate::db::is_recent_rfc3339(&t.created_at, 900 + jitter_offset)
            });
            if !has_pending_get && auto_refresh_on && (full_refresh || !recent_get) {
                let subtrees = if full_refresh || missing_rx {
                    state.vendor.refresh_subtrees_for(&data_model)
                } else {
                    let mods_csv = settings
                        .get("auto_refresh_modules")
                        .map(|s| s.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("wan,wlan");
                    let mods: Vec<&str> = mods_csv.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                    let mut list = Vec::new();
                    if data_model == "TR-181" {
                        if mods.contains(&"wan") {
                            list.push("Device.Optical.".into());
                            list.push("Device.PPP.".into());
                            list.push("Device.IP.".into());
                        }
                        if mods.contains(&"wlan") { list.push("Device.WiFi.".into()); }
                        if mods.contains(&"lan") { list.push("Device.Ethernet.".into()); list.push("Device.DHCPv4.".into()); }
                        if mods.contains(&"hosts") { list.push("Device.Hosts.".into()); }
                        if mods.contains(&"device_info") { list.push("Device.DeviceInfo.".into()); }
                    } else {
                        if mods.contains(&"wan") { list.push("InternetGatewayDevice.WANDevice.1.".into()); }
                        if mods.contains(&"wlan") { list.push("InternetGatewayDevice.LANDevice.1.WLANConfiguration.".into()); }
                        if mods.contains(&"lan") {
                            list.push("InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.".into());
                            list.push("InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.".into());
                        }
                        if mods.contains(&"hosts") { list.push("InternetGatewayDevice.LANDevice.1.Hosts.".into()); }
                        if mods.contains(&"device_info") { list.push("InternetGatewayDevice.DeviceInfo.".into()); }
                        if mods.contains(&"user") {
                            list.push("InternetGatewayDevice.UserInterface.".into());
                            list.push("InternetGatewayDevice.X_TDTC_UserInterface.".into());
                        }
                    }
                    list
                };
                let unsupported = get_unsupported_subtrees(&state.db, &device_id);
                let mut effective_paths: Vec<String> = Vec::new();
                for subtree in subtrees {
                    let effective = if unsupported.contains(&subtree) {
                        // Fallback untuk ONT yang menolak parent WLANConfiguration. (coba .1. lalu .1.SSID)
                        if subtree == "InternetGatewayDevice.LANDevice.1.WLANConfiguration." {
                            let fb1 = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.".to_string();
                            let fb2 = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID".to_string();
                            if !unsupported.contains(&fb1) {
                                fb1
                            } else if !unsupported.contains(&fb2) {
                                fb2
                            } else {
                                continue;
                            }
                        } else {
                            continue;
                        }
                    } else {
                        subtree
                    };
                    if !effective_paths.contains(&effective) {
                        effective_paths.push(effective);
                    }
                }
                if !effective_paths.is_empty() && (full_refresh || auto_task_budget(1, 24)) {
                    let _ = state.db.enqueue_task(
                        &device_id,
                        "get_params",
                        &serde_json::json!({ "paths": effective_paths, "auto": true }),
                    );
                }
            }

            let sid = existing_sid.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            state.sessions.lock().unwrap().insert(
                sid.clone(),
                CwmpSession {
                    device_id: device_id.clone(),
                    active_task_id: None,
                    active_task_type: None,
                    active_task_paths: Vec::new(),
                    active_task_payload: None,
                    data_model,
                    vendor_profile: tel.vendor_profile,
                    last_seen: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
                },
            );

            info!("CWMP Inform from {} [{}] events={:?}", device_id, model_name, inf.events);
            soap_response(xml::build_inform_response(&inf.cwmp_id), &sid).into_response()
        }

        xml::CwmpMessage::Empty => {
            let Some(sid) = existing_sid else {
                return StatusCode::NO_CONTENT.into_response();
            };
            dispatch_next_or_close(&state, &sid)
        }

        xml::CwmpMessage::GetParameterValuesResponse { params, .. } => {
            if let Some(sid) = existing_sid.clone() {
                let sess_opt = state.sessions.lock().unwrap().get(&sid).cloned();
                if let Some(sess) = sess_opt {
                    if let Some(tid) = sess.active_task_id {
                        let _ = state.db.finish_task(
                            &tid,
                            "done",
                            &format!("{} parameter modem diperbarui", params.len()),
                        );
                    }
                    if let Ok(Some(mut dev)) = state.db.get_device(&sess.device_id) {
                        let prune_prefixes: Vec<String> = if params.is_empty() {
                            Vec::new() // empty/partial reply must not erase cached SSID/PPPoE/hosts
                        } else { sess
                            .active_task_paths
                            .iter()
                            .map(|p| p.trim().to_string())
                            .filter(|p| !p.is_empty() && p.ends_with('.'))
                            .collect()
                        };
                        let mut merged = state
                            .db
                            .get_device_params_map(&sess.device_id)
                            .unwrap_or_default();
                        if !prune_prefixes.is_empty() {
                            merged.retain(|k, _| {
                                !prune_prefixes.iter().any(|p| k.starts_with(p.as_str()))
                            });
                        }
                        for (k, (v, _)) in &params {
                            merged.insert(k.clone(), v.clone());
                        }
                        if let Some(sw) = merged.get("InternetGatewayDevice.DeviceInfo.SoftwareVersion") {
                            if !sw.is_empty() { dev.software_version = sw.clone(); }
                        }
                        if let Some(hw) = merged.get("InternetGatewayDevice.DeviceInfo.HardwareVersion") {
                            if !hw.is_empty() { dev.hardware_version = hw.clone(); }
                        }
                        if let Some(u) = merged
                            .get("InternetGatewayDevice.ManagementServer.ConnectionRequestUsername")
                            .or_else(|| merged.get("Device.ManagementServer.ConnectionRequestUsername"))
                        {
                            if !u.is_empty() { dev.connection_request_user = u.clone(); }
                        }
                        if let Some(p) = merged
                            .get("InternetGatewayDevice.ManagementServer.ConnectionRequestPassword")
                            .or_else(|| merged.get("Device.ManagementServer.ConnectionRequestPassword"))
                        {
                            if !is_masked_or_empty(p) { dev.connection_request_pass = p.clone(); }
                        }
                        let tel = state.vendor.extract_telemetry(
                            &dev.oui,
                            &dev.manufacturer,
                            &dev.model_name,
                            &merged,
                        );
                        if tel.rx_power.is_some() {
                            dev.rx_power = tel.rx_power;
                            dev.rx_source_path = tel.rx_source_path.clone();
                        }
                        dev.tx_power = tel.tx_power.or(dev.tx_power);
                        dev.temperature = tel.temperature.or(dev.temperature);
                        if !tel.pon_mode.is_empty() { dev.pon_mode = tel.pon_mode; }
                        if !tel.wlan_ssid.is_empty() { dev.wlan_ssid = tel.wlan_ssid; }
                        if !tel.wlan_password.is_empty() { dev.wlan_password = tel.wlan_password; }
                        if !tel.pppoe_username.is_empty() { dev.pppoe_username = tel.pppoe_username; }
                        if !tel.pppoe_ip.is_empty() { dev.pppoe_ip = tel.pppoe_ip; }
                        if !tel.wan_mac.is_empty() { dev.wan_mac = tel.wan_mac; }
                        if !tel.vlan_id.is_empty() { dev.vlan_id = tel.vlan_id; }
                        let refreshes_clients = sess.active_task_paths.iter().any(|p| {
                            p.contains("WLANConfiguration")
                                || p.contains(".Hosts.")
                                || p.starts_with("Device.WiFi.")
                                || p.starts_with("Device.Hosts.")
                        }) || params.keys().any(|k| {
                            k.contains("TotalAssociations")
                                || k.contains(".AssociatedDevice.")
                                || k.contains(".Hosts.Host.")
                                || k.contains("HostNumberOfEntries")
                        });
                        if refreshes_clients {
                            dev.active_devices = tel.active_devices;
                        }
                        if tel.uptime_seconds > 0 { dev.uptime_seconds = tel.uptime_seconds; }
                        if let Err(e) = state
                            .db
                            .upsert_device_inform_with_prune(&dev, &params, &prune_prefixes)
                        {
                            log_inform_db_error(&e);
                        }
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::SetParameterValuesResponse { status, .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    if let Some(tid) = sess.active_task_id {
                        let skipped: Vec<String> = sess
                            .active_task_payload
                            .as_ref()
                            .and_then(|pl| pl["skipped_params"].as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let result = if skipped.is_empty() {
                            if status == 1 { "Pengaturan diterapkan ke modem (berlaku sesudah modem restart)".to_string() } else { "Pengaturan diterapkan ke modem".to_string() }
                        } else {
                            format!(
                                "Pengaturan diterapkan ke modem — {} parameter dilewati karena tidak didukung: {}",
                                skipped.len(),
                                skipped.join(", ")
                            )
                        };
                        let _ = state.db.finish_task(&tid, if status > 1 { "failed" } else { "done" }, &result);
                        // If this task was a CR auth sync, persist applied CR username/password on device.
                        // Use the filtered session payload so parameters skipped due to learned
                        // unsupported names are never persisted as if the ONT accepted them.
                        if let Some(pl) = sess.active_task_payload.as_ref() {
                            if status == 0 && pl["cr_sync"].as_bool().unwrap_or(false) {
                                let mut applied_u = None;
                                let mut applied_p = None;
                                if let Some(arr) = pl["params"].as_array() {
                                    for item in arr {
                                        let n = item["name"].as_str().unwrap_or("");
                                        let v = item["value"].as_str().unwrap_or("");
                                        if n.ends_with(".ConnectionRequestUsername") {
                                            applied_u = Some(v.to_string());
                                        } else if n.ends_with(".ConnectionRequestPassword") {
                                            applied_p = Some(v.to_string());
                                        }
                                    }
                                }
                                match (applied_u, applied_p) {
                                    (Some(cr_u), Some(cr_p)) => {
                                        if let Ok(Some(mut dev)) = state.db.get_device(&sess.device_id) {
                                            dev.connection_request_user = cr_u;
                                            dev.connection_request_pass = cr_p;
                                            if let Err(e) = state.db.upsert_device_inform(&dev, &HashMap::new()) { log_inform_db_error(&e); }
                                        }
                                    }
                                    _ => warn!(
                                        "CWMP skip CR credential persist on {}: username/password tidak lengkap",
                                        sess.device_id
                                    ),
                                }
                            }
                        }
                    }
                    // Immediately persist successfully applied params to DB & detect touched WLAN slots
                    let mut touched_wlan_prefixes: Vec<String> = Vec::new();
                    if status == 0 { if let Some(ref pl) = sess.active_task_payload {
                        if let Some(arr) = pl["params"].as_array() {
                            let mut applied_map: HashMap<String, (String, String)> = HashMap::new();
                            for item in arr {
                                if let (Some(n), Some(v)) = (item["name"].as_str(), item["value"].as_str()) {
                                    let t = item["type"].as_str().unwrap_or("xsd:string").to_string();
                                    applied_map.insert(n.to_string(), (v.to_string(), t));
                                    if let Some(idx_pos) = n.find("WLANConfiguration.") {
                                        let rest = &n[idx_pos + "WLANConfiguration.".len()..];
                                        if let Some(dot) = rest.find('.') {
                                            let slot_num = &rest[..dot];
                                            if slot_num.chars().all(|c| c.is_ascii_digit()) && !slot_num.is_empty() {
                                                let pref = format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.", slot_num);
                                                if !touched_wlan_prefixes.contains(&pref) {
                                                    touched_wlan_prefixes.push(pref);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if !applied_map.is_empty() {
                                if let Ok(Some(dev)) = state.db.get_device(&sess.device_id) {
                                    if let Err(e) = state.db.upsert_device_inform(&dev, &applied_map) { log_inform_db_error(&e); }
                                }
                            }
                        }
                    }
                    }
                    // Refresh hanya bagian yang benar-benar diubah:
                    // set interval/CR/preset lain tidak boleh memicu
                    // get WLAN+WAN subtree tiap inform (spam telemetri).
                    let touched_wan = sess.active_task_payload.as_ref()
                        .and_then(|pl| pl["params"].as_array())
                        .map(|arr| arr.iter().any(|item| {
                            item["name"].as_str().map(|n| {
                                n.contains(".WANDevice.") || n.contains(".WANPPPConnection.")
                                    || n.starts_with("Device.PPP.") || n.starts_with("Device.IP.")
                            }).unwrap_or(false)
                        })).unwrap_or(false);
                    if status == 0 && (!touched_wlan_prefixes.is_empty() || touched_wan) {
                        let pending = state.db.list_tasks(Some(&sess.device_id)).unwrap_or_default();
                        let has_get = pending.iter().any(|t| t.status == "pending" && t.task_type == "get_params");
                        if !has_get {
                            for wp in touched_wlan_prefixes {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": [wp] }),
                                );
                            }
                            if touched_wan {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": ["InternetGatewayDevice.WANDevice.1."] }),
                                );
                            }
                        }
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::DeleteObjectResponse { status, .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    if let Some(tid) = sess.active_task_id {
                        let _ = state.db.finish_task(&tid, "done", "Objek di modem dihapus");
                    }
                    if status == 0 {
                        if let Some(ref payload) = sess.active_task_payload {
                            if let Some(raw_obj) = payload["object_name"].as_str() {
                                let mut obj = raw_obj.trim().to_string();
                                if !obj.ends_with('.') {
                                    obj.push('.');
                                }
                                // Remove stale cached parameters under the deleted object immediately.
                                let _ = state.db.delete_device_params_prefix(&sess.device_id, &obj);
                                // Refresh the parent object so the UI reflects current instances right away.
                                let trimmed = obj.trim_end_matches('.');
                                let refresh_path = match trimmed.rfind('.') {
                                    Some(pos) => format!("{}.", &trimmed[..pos]),
                                    None => "InternetGatewayDevice.WANDevice.1.".to_string(),
                                };
                                let refresh_path = if refresh_path.is_empty() {
                                    "InternetGatewayDevice.WANDevice.1.".to_string()
                                } else {
                                    refresh_path
                                };
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": [refresh_path] }),
                                );
                            }
                        }
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::DownloadResponse { .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    if let Some(tid) = sess.active_task_id {
                        let _ = state.db.finish_task(&tid, "done", "Unduhan firmware dimulai di modem");
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::AddObjectResponse { instance_number, status, .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    if instance_number == 0 || status > 1 {
                        if let Some(tid) = sess.active_task_id {
                            let _ = state.db.finish_task(&tid, "failed",
                                "Gagal membuat objek baru di modem");
                        }
                        return dispatch_next_or_close(&state, &sid);
                    }
                    if let Some(tid) = sess.active_task_id {
                        let _ = state.db.finish_task(
                            &tid,
                            "done",
                            &format!("Objek baru dibuat di modem (nomor {})", instance_number),
                        );
                    }
                    // Chained WAN creation: WANConnectionDevice.{WCD} -> WANIP/PPPConnection.{SLOT} -> SetParameterValues -> Refresh
                    if let Some(payload) = sess.active_task_payload {
                        let inst_str = instance_number.to_string();
                        if let Some(child_type) = payload["next_add_child"].as_str() {
                            let child_obj = format!(
                                "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}.{}.",
                                instance_number, child_type
                            );
                            let mut next_pl = serde_json::json!({ "object_name": child_obj });
                            if let Some(arr) = payload["next_set_params"].as_array() {
                                let resolved: Vec<serde_json::Value> = arr
                                    .iter()
                                    .map(|item| {
                                        let n = item["name"].as_str().unwrap_or("").replace("{WCD}", &inst_str);
                                        let v = item["value"].as_str().unwrap_or("").replace("{WCD}", &inst_str);
                                        let t = item["type"].as_str().unwrap_or("xsd:string");
                                        serde_json::json!({ "name": n, "value": v, "type": t })
                                    })
                                    .collect();
                                next_pl["next_set_params"] = serde_json::Value::Array(resolved);
                            }
                            let _ = state.db.enqueue_task(&sess.device_id, "add_object", &next_pl);
                        } else if let Some(arr) = payload["next_set_params"].as_array() {
                            let resolved: Vec<serde_json::Value> = arr
                                .iter()
                                .map(|item| {
                                    let n = item["name"].as_str().unwrap_or("").replace("{SLOT}", &inst_str);
                                    let v = item["value"].as_str().unwrap_or("").replace("{SLOT}", &inst_str);
                                    let t = item["type"].as_str().unwrap_or("xsd:string");
                                    serde_json::json!({ "name": n, "value": v, "type": t })
                                })
                                .collect();
                            if !resolved.is_empty() {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "set_params",
                                    &serde_json::json!({ "params": resolved }),
                                );
                            }
                            let refresh_path = payload["refresh_path"]
                                .as_str()
                                .unwrap_or("InternetGatewayDevice.WANDevice.1.");
                            let _ = state.db.enqueue_task(
                                &sess.device_id,
                                "get_params",
                                &serde_json::json!({ "paths": [refresh_path] }),
                            );
                        }
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::RebootResponse { .. } | xml::CwmpMessage::FactoryResetResponse { .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    if let Some(tid) = sess.active_task_id {
                        let _ = state.db.finish_task(&tid, "done", "Perintah diterima modem");
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::Fault { code, message, .. } => {
            if let Some(sid) = existing_sid {
                if let Some(sess) = state.sessions.lock().unwrap().get(&sid).cloned() {
                    // 9002 = internal error CPE (mis. HG8145V5 menolak subtree
                    // besar). Untuk get_params perlakukan seperti subtree
                    // opsional: pisahkan path agar yang sehat tetap terbaca,
                    // path tunggal yang gagal dipelajari sebagai unsupported,
                    // dan jangan catat fault berulang tiap inform.
                    let is_optional_get_9005 = (code.trim() == "9005" || code.trim() == "9002")
                        && sess.active_task_type.as_deref() == Some("get_params");
                    if is_optional_get_9005 {
                        // 9002 multi-path: jangan tandai semua unsupported,
                        // pecah dulu; hanya path tunggal yang gagal dipelajari.
                        if !(code.trim() == "9002" && sess.active_task_paths.len() > 1) {
                            mark_unsupported_subtrees(&state.db, &sess.device_id, &sess.active_task_paths);
                        }
                        if let Some(tid) = sess.active_task_id {
                            let _ = state.db.finish_task(
                                &tid,
                                "skipped",
                                "Dilewati: bagian data opsional tidak didukung model modem ini",
                            );
                        }
                        if code.trim() == "9002" && sess.active_task_paths.len() > 1 {
                            for path in &sess.active_task_paths {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": [path] }),
                                );
                            }
                            info!(
                                "CWMP 9002 get_params dipecah per path on {}: {:?}",
                                sess.device_id, sess.active_task_paths
                            );
                        }
                        // Instant fallback dalam sesi CWMP yang sama jika parent WLANConfiguration. ditolak
                        let unsupported = get_unsupported_subtrees(&state.db, &sess.device_id);
                        if sess.active_task_paths.iter().any(|p| p == "InternetGatewayDevice.LANDevice.1.WLANConfiguration.") {
                            let fb1 = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.".to_string();
                            if !unsupported.contains(&fb1) {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": [fb1] }),
                                );
                            }
                        } else if sess.active_task_paths.iter().any(|p| p == "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.") {
                            let fb2 = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID".to_string();
                            if !unsupported.contains(&fb2) {
                                let _ = state.db.enqueue_task(
                                    &sess.device_id,
                                    "get_params",
                                    &serde_json::json!({ "paths": [fb2] }),
                                );
                            }
                        }
                        info!(
                            "CWMP skip unsupported subtree (9005) on {}: {:?}",
                            sess.device_id, sess.active_task_paths
                        );
                    } else {
                        // SetParameterValues can reject individual parameters with
                        // 9005 "Invalid parameter name". Learn those names per device
                        // and retry only the parameters that are still valid.
                        let param_faults = xml::parse_set_parameter_faults(&body);
                        let mut invalid_names: Vec<String> = param_faults
                            .iter()
                            .filter(|pf| pf.code.trim() == "9005" && !pf.name.trim().is_empty())
                            .map(|pf| pf.name.trim().to_string())
                            .collect();
                        invalid_names.sort();
                        invalid_names.dedup();

                        let mut remaining: Vec<serde_json::Value> = Vec::new();
                        if !invalid_names.is_empty() {
                            mark_unsupported_set_params(&state.db, &sess.device_id, &invalid_names);
                            if sess.active_task_type.as_deref() == Some("set_params") {
                                if let Some(ref pl) = sess.active_task_payload {
                                    if let Some(arr) = pl["params"].as_array() {
                                        remaining = arr
                                            .iter()
                                            .filter(|item| {
                                                let name = item["name"].as_str().unwrap_or("");
                                                !invalid_names.iter().any(|bad| bad == name)
                                            })
                                            .cloned()
                                            .collect();
                                    }
                                }
                            }
                            info!(
                                "CWMP learn unsupported set params on {}: {:?}",
                                sess.device_id, invalid_names
                            );
                        }

                        if let Some(tid) = sess.active_task_id {
                            let result = if invalid_names.is_empty() {
                                format!("{}: {}", code, message)
                            } else {
                                format!(
                                    "{}: {} (parameter tidak didukung: {})",
                                    code,
                                    message,
                                    invalid_names.join(", ")
                                )
                            };
                            let _ = state.db.finish_task(&tid, "failed", &result);
                        }
                        let _ = state.db.record_fault(&sess.device_id, "cwmp", &code, &message, &body);

                        if !remaining.is_empty() {
                            let mut retry = sess
                                .active_task_payload
                                .clone()
                                .unwrap_or_else(|| serde_json::json!({}));
                            if let Some(obj) = retry.as_object_mut() {
                                obj.insert(
                                    "params".to_string(),
                                    serde_json::Value::Array(remaining.clone()),
                                );
                                obj.remove("skipped_params");
                                let has_cr_user = remaining.iter().any(|item| {
                                    item["name"]
                                        .as_str()
                                        .map(|n| n.ends_with(".ConnectionRequestUsername"))
                                        .unwrap_or(false)
                                });
                                let has_cr_pass = remaining.iter().any(|item| {
                                    item["name"]
                                        .as_str()
                                        .map(|n| n.ends_with(".ConnectionRequestPassword"))
                                        .unwrap_or(false)
                                });
                                if !(has_cr_user && has_cr_pass) {
                                    obj.remove("cr_sync");
                                }
                            }
                            let _ = state.db.enqueue_task(&sess.device_id, "set_params", &retry);
                            info!(
                                "CWMP retry set_params without learned unsupported params on {}",
                                sess.device_id
                            );
                        }
                    }
                }
                return dispatch_next_or_close(&state, &sid);
            }
            StatusCode::NO_CONTENT.into_response()
        }

        xml::CwmpMessage::Unknown { method, .. } => {
            warn!("Unknown CWMP method: {}", method);
            StatusCode::NO_CONTENT.into_response()
        }
    }
}

fn is_masked_or_empty(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t.chars().all(|c| c == '*' || c == '•')
}

fn pick_www_auth(headers: &reqwest::header::HeaderMap) -> String {
    let mut all: Vec<String> = headers
        .get_all(WWW_AUTHENTICATE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .collect();
    if let Some(dig) = all.iter().find(|h| h.to_lowercase().contains("digest")) {
        return dig.clone();
    }
    all.pop().unwrap_or_default()
}

fn digest_hash(algo: &str, input: &str) -> String {
    if algo.to_uppercase().contains("SHA-256") || algo.to_uppercase().contains("SHA256") {
        let mut h = Sha256::new();
        h.update(input.as_bytes());
        h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
    } else {
        format!("{:x}", md5::compute(input.as_bytes()))
    }
}

/// Trigger TR-069 Connection Request (Summon) supporting No-Auth, Basic Auth, and HTTP Digest Auth (MD5 / MD5-sess / SHA-256).
/// Handles Huawei Keep-Alive socket reuse, masked passwords, and anti-bruteforce nonce rotation.
pub async fn summon_device(url: &str, username: &str, password: &str) -> Result<String, String> {
    if url.trim().is_empty() {
        return Err("ConnectionRequestURL kosong pada perangkat ini".to_string());
    }
    match reqwest::Url::parse(url.trim()) {
        Ok(u) if matches!(u.scheme(), "http"|"https") && u.host_str().is_some()
            && u.username().is_empty() && u.password().is_none() && u.fragment().is_none() => {}
        _ => return Err("ConnectionRequestURL tidak valid (harus http/https tanpa kredensial tertanam)".to_string()),
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(7))
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Gagal konek ke ONU: {}", e.without_url()))?;

    if resp.status().is_success() {
        return Ok(format!("Summon OK (HTTP {})", resp.status().as_u16()));
    }

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        let mut www_auth = pick_www_auth(resp.headers());
        // CRITICAL for Huawei ONTs: consume body so reqwest reuses the SAME Keep-Alive TCP socket!
        let _ = resp.bytes().await;

        if www_auth.is_empty() {
            return Err("ONU sedang cooldown Connection Request (HTTP 401 tanpa WWW-Authenticate) — tunggu 30–60 detik lalu coba lagi".to_string());
        }

        let mut candidates: Vec<(String, String)> = Vec::new();
        let stored_pass_clean = if is_masked_or_empty(password) { "" } else { password };
        if !username.trim().is_empty() && !stored_pass_clean.is_empty() {
            candidates.push((username.trim().to_string(), stored_pass_clean.to_string()));
        }
        let (gu, gp) = get_global_cr_creds();
        if (!gu.is_empty() || !gp.is_empty())
            && !candidates.iter().any(|(cu, cp)| cu == &gu && cp == &gp)
        {
            candidates.push((gu, gp));
        }
        let uri = reqwest::Url::parse(url)
            .map(|u| {
                let p = if u.path().is_empty() { "/" } else { u.path() };
                if let Some(q) = u.query() {
                    format!("{}?{}", p, q)
                } else {
                    p.to_string()
                }
            })
            .unwrap_or_else(|_| "/".to_string());

        let mut nc_counter: u32 = 1;
        for (u, p) in candidates {
            let is_digest = www_auth.to_lowercase().contains("digest");
            let resp2 = if is_digest {
                let realm = extract_digest_field(&www_auth, "realm").unwrap_or_default();
                let nonce = extract_digest_field(&www_auth, "nonce").unwrap_or_default();
                let qop = extract_digest_field(&www_auth, "qop");
                let opaque = extract_digest_field(&www_auth, "opaque");
                let algo_opt = extract_digest_field(&www_auth, "algorithm");
                let algo_name = algo_opt.as_deref().unwrap_or("MD5");
                let cnonce = "0a4f113b";
                let nc = format!("{:08x}", nc_counter);
                nc_counter += 1;

                let base_ha1 = digest_hash(algo_name, &format!("{}:{}:{}", u, realm, p));
                let ha1 = if algo_name.to_lowercase().contains("sess") {
                    digest_hash(algo_name, &format!("{}:{}:{}", base_ha1, nonce, cnonce))
                } else {
                    base_ha1
                };
                let ha2 = digest_hash(algo_name, &format!("GET:{}", uri));

                let mut auth_header = if let Some(ref q) = qop {
                    let qop_val = q
                        .split(',')
                        .map(|s| s.trim())
                        .find(|s| s.eq_ignore_ascii_case("auth"))
                        .unwrap_or_else(|| q.split(',').next().unwrap_or("auth").trim());
                    let response = digest_hash(
                        algo_name,
                        &format!("{}:{}:{}:{}:{}:{}", ha1, nonce, nc, cnonce, qop_val, ha2),
                    );
                    format!(
                        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", cnonce=\"{}\", nc={}, qop={}, response=\"{}\"",
                        u, realm, nonce, uri, cnonce, nc, qop_val, response
                    )
                } else {
                    let response = digest_hash(algo_name, &format!("{}:{}:{}", ha1, nonce, ha2));
                    format!(
                        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{}\"",
                        u, realm, nonce, uri, response
                    )
                };
                if let Some(ref al) = algo_opt {
                    auth_header.push_str(&format!(", algorithm={}", al));
                }
                if let Some(op) = opaque {
                    auth_header.push_str(&format!(", opaque=\"{}\"", op));
                }
                client
                    .get(url)
                    .header(reqwest::header::AUTHORIZATION, auth_header)
                    .send()
                    .await
            } else {
                client.get(url).basic_auth(&u, Some(&p)).send().await
            };

            if let Ok(r2) = resp2 {
                let st = r2.status();
                if st.is_success() {
                    let _ = r2.bytes().await;
                    return Ok(format!("Summon OK (HTTP {}, user={})", st.as_u16(), u));
                }
                // Refresh nonce if ONU rotated it on 401; stop early if ONU entered lockout (no WWW-Authenticate)
                let next_auth = pick_www_auth(r2.headers());
                let _ = r2.bytes().await;
                if next_auth.is_empty() {
                    warn!("CWMP Summon 401 lockout (no WWW-Authenticate)");
                    break;
                }
                www_auth = next_auth;
            }
        }
        warn!("CWMP Summon 401 rejected configured candidates");
        return Err("ONU menolak auth Summon (HTTP 401) — isi Connection Request Username/Password asli ONT di Tab INFO (tanpa 'Push ke Modem' jika pakai password bawaan ONT)".to_string());
    }

    Err(format!("Summon gagal (HTTP {})", resp.status().as_u16()))
}

fn extract_digest_field(header: &str, key: &str) -> Option<String> {
    let low = header.to_ascii_lowercase();
    let key_low = key.to_ascii_lowercase();
    let bytes = low.as_bytes();
    let mut pos = 0usize;
    while pos < low.len() {
        let found = low[pos..].find(&key_low)?;
        let start = pos + found;
        // Require word boundary before key (start of string, whitespace, comma)
        let prev_ok = start == 0 || matches!(bytes[start - 1], b' ' | b'\t' | b',');
        let after_key = start + key_low.len();
        if prev_ok && after_key < low.len() {
            let mut eq = after_key;
            while eq < low.len() && matches!(bytes[eq], b' ' | b'\t') {
                eq += 1;
            }
            if eq < low.len() && bytes[eq] == b'=' {
                let mut val_start = eq + 1;
                while val_start < header.len() && matches!(header.as_bytes()[val_start], b' ' | b'\t') {
                    val_start += 1;
                }
                let rest = &header[val_start..];
                if let Some(stripped) = rest.strip_prefix('"') {
                    let end = stripped.find('"')?;
                    return Some(stripped[..end].to_string());
                } else {
                    let end = rest.find(',').unwrap_or(rest.len());
                    return Some(rest[..end].trim().to_string());
                }
            }
        }
        pos = after_key;
    }
    None
}

#[cfg(test)]
mod budget_tests {
    #[test]
    fn anggaran_fleet_membatasi_enqueue_otomatis_per_menit() {
        // Kind khusus tes agar tidak berebut dengan jalur produksi
        // pada proses tes yang sama: slot 1 dipakai telemetri,
        // jadi pakai batas kecil dan hitung dari keadaan awal slot
        // itu hanya bila belum terpakai menit ini.
        // Menit jauh di masa depan agar tidak berebut slot produksi.
        let minute = 9_999_999_999i64;
        let mut allowed = 0;
        for _ in 0..10 {
            if super::auto_task_budget_at(1, 3, minute) { allowed += 1; }
        }
        assert_eq!(allowed, 3, "maks 3/menit");
        // Menit berikutnya anggaran segar lagi.
        assert!(super::auto_task_budget_at(1, 3, minute + 1));
    }
}
