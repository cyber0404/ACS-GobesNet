//! Endpoint MikroTik (0.3.5). Admin mengelola, teknisi/viewer hanya
//! melihat (role_allowed), backup config hanya admin. Kata sandi router
//! tidak pernah keluar API/log/audit.

use super::*;
use crate::db::{MikrotikInput, MikrotikRecord};
use serde::Deserialize;

#[derive(Deserialize, Default)]
pub struct MikrotikReq {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: Option<i64>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub selected_interfaces: Vec<String>,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub capacity_mbps: Option<f64>,
    #[serde(default)]
    pub ping_target: String,
    #[serde(default)]
    pub backup_enabled: Option<bool>,
    #[serde(default)]
    pub backup_time: String,
}

#[derive(Deserialize, Default)]
pub struct MikrotikQuery {
    pub range: Option<i64>,
    pub router: Option<i64>,
    pub interface: Option<String>,
}

fn validate(req: &MikrotikReq) -> Result<MikrotikInput, String> {
    let name: String = req.name.trim().chars().take(80).collect();
    if name.is_empty() {
        return Err("Nama MikroTik wajib diisi (bebas, mis. PPPoE Utama / Voucher)".into());
    }
    let host = req.host.trim().to_string();
    if host.is_empty() || host.len() > 253
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
        || host.contains("://") || host.contains('/') {
        return Err("Alamat MikroTik tidak valid: isi IP/host saja tanpa http:// dan tanpa port".into());
    }
    let port = req.port.unwrap_or(8728);
    if !(1..=65535).contains(&port) {
        return Err("Port API MikroTik harus 1-65535 (biasanya 8728)".into());
    }
    let username: String = req.username.trim().chars().take(64).collect();
    if username.is_empty() {
        return Err("Username MikroTik wajib diisi".into());
    }
    if let Some(lat) = req.latitude {
        if !(-90.0..=90.0).contains(&lat) {
            return Err("Latitude harus -90 sampai 90".into());
        }
    }
    if let Some(lng) = req.longitude {
        if !(-180.0..=180.0).contains(&lng) {
            return Err("Longitude harus -180 sampai 180".into());
        }
    }
    let backup_time = if req.backup_time.trim().is_empty() {
        "03:00".to_string()
    } else {
        let t = req.backup_time.trim().to_string();
        let ok = t.len() == 5 && t.as_bytes()[2] == b':'
            && t[..2].parse::<u32>().map(|h| h < 24).unwrap_or(false)
            && t[3..].parse::<u32>().map(|m| m < 60).unwrap_or(false);
        if !ok {
            return Err("Jam backup harus format HH:MM (WIB), mis. 03:00".into());
        }
        t
    };
    let ping_target = req.ping_target.trim().to_string();
    if ping_target.chars().any(|c| c.is_whitespace() || c.is_control()) || ping_target.len() > 253 {
        return Err("Target ping tidak valid: isi IP/host saja".into());
    }
    Ok(MikrotikInput {
        name,
        host,
        port,
        username,
        password: req.password.clone(),
        enabled: req.enabled.unwrap_or(true),
        selected_interfaces: req.selected_interfaces.iter()
            .map(|s| s.trim().chars().take(80).collect::<String>())
            .filter(|s| !s.is_empty())
            .take(64)
            .collect(),
        location: req.location.trim().chars().take(160).collect(),
        latitude: req.latitude,
        longitude: req.longitude,
        capacity_mbps: req.capacity_mbps.unwrap_or(0.0).clamp(0.0, 1_000_000.0),
        ping_target,
        backup_enabled: req.backup_enabled.unwrap_or(false),
        backup_time,
    })
}

fn err_json(status: StatusCode, msg: &str) -> axum::response::Response {
    (status, Json(serde_json::json!({ "ok": false, "error": msg }))).into_response()
}

pub async fn list_mikrotiks(
    State(st): State<ApiState>,
    Query(q): Query<MikrotikQuery>,
) -> impl IntoResponse {
    let is_admin = current_actor().1 == "admin";
    let db = st.db.clone();
    let range = q.range.unwrap_or(3600).clamp(300, 2592000);
    let result = run_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mut summary = db.mikrotik_summary(is_admin)?;
        summary["series"] = db.mikrotik_series(q.router, range, q.interface.as_deref())?;
        summary["combined_series"] = db.mikrotik_series(None, range, None)?;
        summary["range_secs"] = serde_json::json!(range);
        // Deret banding antar MikroTik untuk rentang yang sama.
        let routers = db.list_mikrotiks()?;
        let mut compare = Vec::new();
        for r in &routers {
            compare.push(serde_json::json!({
                "id": r.id, "name": r.name,
                "series": db.mikrotik_series(Some(r.id), range, None)?,
            }));
        }
        summary["compare"] = serde_json::json!(compare);
        Ok(summary)
    }).await;
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

pub async fn create_mikrotik(
    State(st): State<ApiState>,
    Json(req): Json<MikrotikReq>,
) -> impl IntoResponse {
    let input = match validate(&req) {
        Ok(v) => v,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, &e),
    };
    if input.password.as_deref().unwrap_or("").is_empty() {
        return err_json(StatusCode::BAD_REQUEST,
            "Kata sandi MikroTik wajib diisi untuk router baru (tersamar, tidak pernah ditampilkan lagi)");
    }
    if let Ok(Some(msg)) = st.db.mikrotik_duplicate_message(&input, None) {
        return err_json(StatusCode::CONFLICT, &msg);
    }
    let db = st.db.clone();
    let name = input.name.clone();
    match run_blocking(move || db.create_mikrotik(&input)).await {
        Ok(m) => {
            audit(&st, "mikrotik_create", &m.id.to_string(),
                  &format!("MikroTik {name} ditambah ({}:{})", m.host, m.port));
            // Poll pertama langsung agar status/interface segera terbaca.
            let db2 = st.db.clone();
            let id = m.id;
            let _ = tokio::task::spawn_blocking(move || crate::mikrotik::poll_one(&db2, id)).await;
            let fresh = st.db.get_mikrotik(m.id).ok().flatten().unwrap_or(m);
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "router": fresh.to_api_json() }))).into_response()
        }
        Err(e) if e.contains("duplikat") => err_json(StatusCode::CONFLICT, &e),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

pub async fn update_mikrotik(
    State(st): State<ApiState>,
    Path(id): Path<i64>,
    Json(req): Json<MikrotikReq>,
) -> impl IntoResponse {
    let input = match validate(&req) {
        Ok(v) => v,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, &e),
    };
    if let Ok(Some(msg)) = st.db.mikrotik_duplicate_message(&input, Some(id)) {
        return err_json(StatusCode::CONFLICT, &msg);
    }
    let db = st.db.clone();
    let name = input.name.clone();
    match run_blocking(move || db.update_mikrotik(id, &input)).await {
        Ok(Some(m)) => {
            audit(&st, "mikrotik_update", &id.to_string(),
                  &format!("MikroTik {name} diperbarui ({}:{})", m.host, m.port));
            let db2 = st.db.clone();
            let _ = tokio::task::spawn_blocking(move || crate::mikrotik::poll_one(&db2, id)).await;
            let fresh = st.db.get_mikrotik(id).ok().flatten().unwrap_or(m);
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "router": fresh.to_api_json() }))).into_response()
        }
        Ok(None) => err_json(StatusCode::NOT_FOUND, "MikroTik tidak ditemukan"),
        Err(e) if e.contains("duplikat") => err_json(StatusCode::CONFLICT, &e),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

pub async fn delete_mikrotik(
    State(st): State<ApiState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let name = st.db.get_mikrotik(id).ok().flatten().map(|m| m.name).unwrap_or_default();
    let db = st.db.clone();
    match run_blocking(move || db.delete_mikrotik(id)).await {
        Ok(Some(paths)) => {
            for path in &paths {
                let _ = std::fs::remove_file(path);
            }
            audit(&st, "mikrotik_delete", &id.to_string(),
                  &format!("MikroTik {name} dihapus beserta data trafik dan backup config-nya"));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
        }
        Ok(None) => err_json(StatusCode::NOT_FOUND, "MikroTik tidak ditemukan"),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

/// Tes koneksi dari form (belum tersimpan atau edit). Kata sandi kosong
/// saat edit memakai kata sandi tersimpan router id tersebut.
pub async fn test_mikrotik_form(
    State(st): State<ApiState>,
    Json(req): Json<MikrotikReq>,
) -> impl IntoResponse {
    let input = match validate(&req) {
        Ok(v) => v,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, &e),
    };
    let mut password = input.password.clone().unwrap_or_default();
    if password.is_empty() {
        if let Some(id) = req.id {
            if let Ok(Some(existing)) = st.db.get_mikrotik(id) {
                password = existing.password;
            }
        }
    }
    if password.is_empty() {
        return err_json(StatusCode::BAD_REQUEST, "Kata sandi MikroTik wajib diisi untuk tes koneksi");
    }
    let probe = MikrotikRecord {
        id: req.id.unwrap_or(0), name: input.name.clone(), host: input.host.clone(),
        port: input.port, username: input.username.clone(), password,
        enabled: true, selected_interfaces: input.selected_interfaces.clone(),
        location: String::new(), latitude: None, longitude: None, capacity_mbps: 0.0,
        ping_target: input.ping_target.clone(), backup_enabled: false,
        backup_time: "03:00".into(), last_status: String::new(), last_seen_at: String::new(),
        last_poll_at: String::new(), last_error: String::new(), identity: String::new(),
        board: String::new(), version: String::new(), uptime: String::new(),
        cpu_load: None, ram_used: None, ram_total: None, temperature: None,
        interfaces: serde_json::json!([]), top_users: serde_json::json!([]),
        ppp_active: None, ppp_total: None, ppp_isolir: None,
        hotspot_active: None, hotspot_total: None, hotspot_isolir: None,
        gateway: String::new(), ping_ms: None, ping_loss: None,
        ping_target_used: String::new(), last_ping_at: 0, last_ping_attempt_at: 0, ppp_checked_at: 0,
        hotspot_checked_at: 0, ppp_secret_checked_at: 0,
        hotspot_user_checked_at: 0, traffic_checked_at: 0, rx_bps: 0.0, tx_bps: 0.0,
        fail_since_at: 0, fail_count: 0,
        data_since: String::new(), created_at: String::new(), updated_at: String::new(),
    };
    let result = tokio::task::spawn_blocking(move || crate::mikrotik::fetch_snapshot(&probe, true)).await;
    match result {
        Ok(Ok(snap)) => (StatusCode::OK, Json(serde_json::json!({
            "ok": true,
            "identity": snap.identity, "board": snap.board, "version": snap.version,
            "uptime": snap.uptime, "cpu_load": snap.cpu_load,
            "ram_used": snap.ram_used, "ram_total": snap.ram_total,
            "temperature": snap.temperature,
            "interfaces": snap.interfaces,
            "ppp_active": snap.ppp_active, "ppp_total": snap.ppp_total,
            "hotspot_active": snap.hotspot_active, "hotspot_total": snap.hotspot_total,
            "gateway": snap.gateway, "ping_ms": snap.ping_ms, "ping_loss": snap.ping_loss,
        }))).into_response(),
        Ok(Err(e)) => err_json(StatusCode::UNPROCESSABLE_ENTITY, &e),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn poll_mikrotik(
    State(st): State<ApiState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let db = st.db.clone();
    match tokio::task::spawn_blocking(move || crate::mikrotik::poll_one(&db, id)).await {
        Ok(Ok(_)) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Ok(Err(e)) => {
            // Gagal sesaat (<2 menit beruntun) bukan offline:
            // data terakhir ditahan berlabel basi+umur.
            let router = st.db.get_mikrotik(id).ok().flatten()
                .map(|m| m.to_api_json());
            if let Some(r) = &router {
                if r["poll_state"].as_str() == Some("gagal_sesaat") {
                    let age = r["data_age_secs"].as_i64()
                        .map(|a| format!(" Data terakhir berumur {a} detik ditahan."))
                        .unwrap_or_default();
                    return (StatusCode::OK, Json(serde_json::json!({
                        "ok": true, "held": true, "router": r,
                        "warning": format!(
                            "Poll MikroTik gagal sesaat, belum dinyatakan offline (offline hanya sesudah gagal beruntun minimal 2 menit).{age} Penyebab: {e}"),
                    }))).into_response();
                }
            }
            (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({
                "ok": false, "error": e, "router": router,
                "offline_confirmed": router.as_ref()
                    .map(|r| r["offline_confirmed"].as_bool().unwrap_or(false))
                    .unwrap_or(false),
            }))).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn backup_mikrotik(
    State(st): State<ApiState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let db = st.db.clone();
    match tokio::task::spawn_blocking(move || crate::mikrotik::backup_config(&db, id, "manual")).await {
        Ok(Ok(filename)) => {
            audit(&st, "mikrotik_backup", &id.to_string(),
                  &format!("Backup config MikroTik dibuat: {filename}"));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "filename": filename }))).into_response()
        }
        Ok(Err(e)) => err_json(StatusCode::UNPROCESSABLE_ENTITY, &e),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn download_mikrotik_backup(
    State(st): State<ApiState>,
    Path((id, backup_id)): Path<(i64, i64)>,
) -> impl IntoResponse {
    match st.db.mikrotik_backup_path(id, backup_id) {
        Ok(Some((filename, path))) => match tokio::fs::read(&path).await {
            Ok(bytes) => {
                audit(&st, "mikrotik_backup_download", &id.to_string(),
                      &format!("Backup config MikroTik diunduh admin: {filename}"));
                let mut h = HeaderMap::new();
                h.insert(header::CONTENT_TYPE, "text/plain; charset=utf-8".parse().unwrap());
                h.insert(header::CONTENT_DISPOSITION,
                         format!("attachment; filename=\"{}\"", filename.replace('"', ""))
                             .parse().unwrap());
                (StatusCode::OK, h, bytes).into_response()
            }
            Err(_) => err_json(StatusCode::NOT_FOUND, "Berkas backup config tidak ditemukan di server"),
        },
        Ok(None) => err_json(StatusCode::NOT_FOUND, "Backup config tidak ditemukan"),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct OdpLocationReq {
    pub name: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
}

pub async fn save_odp_location(
    State(st): State<ApiState>,
    Json(req): Json<OdpLocationReq>,
) -> impl IntoResponse {
    let name: String = req.name.trim().chars().take(120).collect();
    if name.is_empty() {
        return err_json(StatusCode::BAD_REQUEST, "Nama ODP wajib diisi");
    }
    if req.latitude.map(|v| !(-90.0..=90.0).contains(&v)).unwrap_or(false)
        || req.longitude.map(|v| !(-180.0..=180.0).contains(&v)).unwrap_or(false) {
        return err_json(StatusCode::BAD_REQUEST, "Koordinat ODP tidak valid");
    }
    match st.db.save_odp_location(&name, req.location.trim(), req.latitude, req.longitude) {
        Ok(()) => {
            audit(&st, "odp_location", &name, "Lokasi ODP diperbarui");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn export_rows(summary: &serde_json::Value) -> Vec<Vec<String>> {
    let mut rows = vec![vec![
        "Nama MikroTik".into(), "Alamat".into(), "Status".into(), "Board".into(),
        "Versi RouterOS".into(), "Uptime".into(), "CPU %".into(), "RAM %".into(),
        "Download Mbps".into(), "Upload Mbps".into(),
        "Hari ini Download GB".into(), "Hari ini Upload GB".into(),
        "Minggu ini Download GB".into(), "Minggu ini Upload GB".into(),
        "Bulan ini Download GB".into(), "Bulan ini Upload GB".into(),
        "PPPoE aktif".into(), "PPPoE total".into(), "PPPoE offline".into(), "PPPoE isolir terdeteksi".into(),
        "Voucher aktif".into(), "Voucher total".into(), "Voucher offline".into(),
        "Ping ms".into(), "Ping hilang %".into(), "Terakhir terbaca".into(),
        "Status total hari ini".into(), "Status total minggu ini".into(),
        "Status total bulan ini".into(),
        "PPPoE isolir aktif".into(), "PPPoE isolir offline".into(),
        "Nama PPPoE isolir aktif".into(), "Nama PPPoE isolir offline".into(),
    ]];
    let fmt = |v: &serde_json::Value, digits: usize| -> String {
        v.as_f64().map(|n| format!("{n:.digits$}")).unwrap_or_else(|| "belum diketahui".into())
    };
    let gb = |v: &serde_json::Value| -> String {
        v.as_f64().map(|n| format!("{:.3}", n / 1e9)).unwrap_or_else(|| "belum diketahui".into())
    };
    let usage_status = |u: &serde_json::Value| -> String {
        if u["rx_bytes"].is_null() || u["tx_bytes"].is_null() {
            return "belum diketahui".into();
        }
        let mut parts = Vec::new();
        if u["partial"].as_bool().unwrap_or(false) { parts.push("sebagian"); }
        if u["stale"].as_bool().unwrap_or(false) { parts.push("basi"); }
        if u["outlier_corrected"].as_bool().unwrap_or(false) {
            parts.push("dikoreksi outlier");
        }
        if parts.is_empty() { "lengkap tercatat".into() } else { parts.join(", ") }
    };
    let names = |v: &serde_json::Value| -> String {
        match v.as_array() {
            Some(rows) => rows.iter().filter_map(|n| n.as_str())
                .collect::<Vec<_>>().join("; "),
            None => "belum diketahui".into(),
        }
    };
    if let Some(routers) = summary["routers"].as_array() {
        for r in routers {
            rows.push(vec![
                r["name"].as_str().unwrap_or("").into(),
                format!("{}:{}", r["host"].as_str().unwrap_or(""), r["port"]),
                if r["data_stale"].as_bool().unwrap_or(false) {
                    format!("{} (data terakhir basi, umur {} detik, poll gagal sesaat)",
                        r["last_status"].as_str().unwrap_or(""),
                        r["data_age_secs"].as_i64().unwrap_or(0))
                } else {
                    r["last_status"].as_str().unwrap_or("").into()
                },
                r["board"].as_str().unwrap_or("").into(),
                r["version"].as_str().unwrap_or("").into(),
                r["uptime"].as_str().unwrap_or("").into(),
                fmt(&r["cpu_load"], 0),
                fmt(&r["ram_pct"], 1),
                r["rx_bps"].as_f64().map(|v| format!("{:.2}", v / 1e6))
                    .unwrap_or_else(|| "belum diketahui".into()),
                r["tx_bps"].as_f64().map(|v| format!("{:.2}", v / 1e6))
                    .unwrap_or_else(|| "belum diketahui".into()),
                gb(&r["usage"]["today"]["rx_bytes"]), gb(&r["usage"]["today"]["tx_bytes"]),
                gb(&r["usage"]["week"]["rx_bytes"]), gb(&r["usage"]["week"]["tx_bytes"]),
                gb(&r["usage"]["month"]["rx_bytes"]), gb(&r["usage"]["month"]["tx_bytes"]),
                fmt(&r["ppp_active"], 0), fmt(&r["ppp_total"], 0),
                fmt(&r["ppp_offline"], 0), fmt(&r["ppp_isolir"], 0),
                fmt(&r["hotspot_active"], 0), fmt(&r["hotspot_total"], 0),
                fmt(&r["hotspot_offline"], 0),
                fmt(&r["ping_ms"], 1), fmt(&r["ping_loss"], 0),
                r["last_seen_at"].as_str().unwrap_or("").into(),
                usage_status(&r["usage"]["today"]),
                usage_status(&r["usage"]["week"]),
                usage_status(&r["usage"]["month"]),
                fmt(&r["ppp_isolir_active"], 0),
                fmt(&r["ppp_isolir_offline"], 0),
                names(&r["ppp_isolir_active_users"]),
                names(&r["ppp_isolir_offline_users"]),
            ]);
        }
    }
    rows
}

pub async fn export_mikrotik_csv(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.mikrotik_summary(false)).await {
        Ok(summary) => {
            let mut out = String::from("\u{feff}");
            for row in export_rows(&summary) {
                out.push_str(&row.iter().map(|v| csv_cell(v)).collect::<Vec<_>>().join(","));
                out.push_str("\r\n");
            }
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "text/csv; charset=utf-8".parse().unwrap());
            h.insert(header::CONTENT_DISPOSITION,
                     "attachment; filename=\"gobesnet-mikrotik.csv\"".parse().unwrap());
            (StatusCode::OK, h, out).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

pub async fn export_mikrotik_xls(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.mikrotik_summary(false)).await {
        Ok(summary) => {
            let esc = |v: &str| v.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let mut out = String::from(
                "<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><head><meta charset=\"utf-8\"></head><body><table border=\"1\">");
            for (i, row) in export_rows(&summary).iter().enumerate() {
                out.push_str("<tr>");
                for cell in row {
                    if i == 0 {
                        out.push_str(&format!("<th>{}</th>", esc(cell)));
                    } else {
                        out.push_str(&format!("<td>{}</td>", esc(cell)));
                    }
                }
                out.push_str("</tr>");
            }
            out.push_str("</table></body></html>");
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "application/vnd.ms-excel; charset=utf-8".parse().unwrap());
            h.insert(header::CONTENT_DISPOSITION,
                     "attachment; filename=\"gobesnet-mikrotik.xls\"".parse().unwrap());
            (StatusCode::OK, h, out).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}
