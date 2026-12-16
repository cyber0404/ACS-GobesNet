//! ACS Gobes Net — inti prototype.
//! CWMP/TR-069 di port 7547, API internal + panel di port 7557, SQLite satu file.
//! Created by Cyber 004.

mod auth;
mod cwmp;
mod logo;
mod db;
mod panel;
mod vendor;

use db::Db;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Config {
    cwmp_port: u16,
    api_port: u16,
    db_path: String,
    api_token: String,
    summon_optical: bool,
    /// Webhook notifikasi opsional (Telegram/WA relay). Kosong = mati,
    /// tidak mengirim ke mana pun.
    notify_webhook_url: String,
    notify_offline_minutes: i64,
    refresh_interval_min: i64,
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

struct State {
    db: Db,
    cfg: Config,
    /// IP -> serial terakhir yang inform dari IP itu (korelasi sesi CWMP
    /// bila modem tidak mengembalikan cookie).
    ip_serial: Mutex<HashMap<String, String>>,
    rpc_counter: Mutex<u64>,
}

impl State {
    fn next_rpc_id(&self) -> String {
        let mut c = self.rpc_counter.lock().unwrap();
        *c += 1;
        format!("gobes-{}", *c)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cfg = Config {
        cwmp_port: env_or("ACS_CWMP_PORT", "7547").parse().unwrap_or(7547),
        api_port: env_or("ACS_API_PORT", "7557").parse().unwrap_or(7557),
        db_path: env_or("ACS_DB", "gobesnet-acs.db"),
        api_token: std::env::var("ACS_API_TOKEN").unwrap_or_default(),
        summon_optical: env_or("ACS_SUMMON_OPTICAL", "1") != "0",
        notify_webhook_url: env_or("ACS_NOTIFY_WEBHOOK_URL", ""),
        notify_offline_minutes: env_or("ACS_NOTIFY_OFFLINE_MINUTES", "30")
            .parse().unwrap_or(30),
        refresh_interval_min: env_or("ACS_REFRESH_INTERVAL_MIN", "60")
            .parse().unwrap_or(60),
    };

    if args.len() > 1 && args[1] == "ensure-admin" {
        // Akun pertama: hanya dibuat bila belum ada pengguna sama sekali
        // (instal pertama / update dari versi tanpa akun). Update tidak
        // pernah menimpa akun/password yang sudah ada.
        let db = Db::open(&cfg.db_path).expect("buka database");
        if db.user_count() > 0 {
            println!("Akun sudah ada, tidak diubah.");
            return;
        }
        let username = env_or("ACS_ADMIN_USER", "admin");
        let given = std::env::var("ACS_ADMIN_PASSWORD").unwrap_or_default();
        if given.len() >= 8 {
            db.create_user_full(&username, &given, "admin", "", false)
                .expect("buat admin pertama");
            println!("Admin pertama '{}' dibuat dari ACS_ADMIN_PASSWORD.", username);
        } else {
            let password = auth::random_password();
            db.create_user_full(&username, &password, "admin", "", true)
                .expect("buat admin pertama");
            println!("============================================================");
            println!("AKUN ADMIN PERTAMA (tampil sekali ini saja, simpan baik-baik):");
            println!("  Username: {}", username);
            println!("  Password: {}", password);
            println!("Wajib ganti password saat login pertama di panel.");
            println!("============================================================");
        }
        return;
    }

    if args.len() > 1 && args[1] == "create-user" {
        // gobesnet-acs create-user <username> <role>  (sandi dibaca dari env ACS_NEW_PASSWORD)
        let username = args.get(2).map(|s| s.as_str()).unwrap_or("");
        let role = args.get(3).map(|s| s.as_str()).unwrap_or("teknisi");
        let password = std::env::var("ACS_NEW_PASSWORD").unwrap_or_default();
        if username.is_empty() || password.len() < 8 {
            eprintln!("Pakai: ACS_NEW_PASSWORD='...' gobesnet-acs create-user <username> [admin|teknisi]");
            std::process::exit(2);
        }
        let db = Db::open(&cfg.db_path).expect("buka database");
        if db.get_user(username).is_some() {
            eprintln!("Pengguna {} sudah ada; tidak ditimpa. Reset lewat menu Pengguna.", username);
            std::process::exit(2);
        }
        db.create_user(username, &password, role).expect("buat pengguna");
        println!("Pengguna {} ({}) tersimpan.", username, role);
        return;
    }

    if cfg.api_token.is_empty() {
        eprintln!(
            "PERINGATAN: ACS_API_TOKEN belum diatur — API/panel port {} menolak semua permintaan. \
             Atur token unik sebelum dipakai.",
            cfg.api_port
        );
    }

    {
        let db = Db::open(&cfg.db_path).expect("buka database SQLite");
        if db.user_count() == 0 {
            let username = env_or("ACS_ADMIN_USER", "admin");
            let given = std::env::var("ACS_ADMIN_PASSWORD").unwrap_or_default();
            if given.len() >= 8 {
                let _ = db.create_user_full(&username, &given, "admin", "", false);
                println!("Admin pertama '{}' dibuat dari ACS_ADMIN_PASSWORD.", username);
            } else {
                let password = auth::random_password();
                let _ = db.create_user_full(&username, &password, "admin", "", true);
                println!("AKUN ADMIN PERTAMA: username={} password={} (tampil sekali, wajib ganti saat login pertama)", username, password);
            }
        }
    }

    let state = Arc::new(State {
        db: Db::open(&cfg.db_path).expect("buka database SQLite"),
        cfg: cfg.clone(),
        ip_serial: Mutex::new(HashMap::new()),
        rpc_counter: Mutex::new(0),
    });

    let cwmp_listener =
        TcpListener::bind(("0.0.0.0", cfg.cwmp_port)).expect("bind port CWMP");
    let api_listener =
        TcpListener::bind(("0.0.0.0", cfg.api_port)).expect("bind port API");
    println!(
        "ACS Gobes Net jalan: CWMP :{} | API+panel :{} | DB {}",
        cfg.cwmp_port, cfg.api_port, cfg.db_path
    );

    if !cfg.notify_webhook_url.is_empty() {
        let st = state.clone();
        std::thread::spawn(move || notify_loop(st));
        println!("Notifikasi webhook aktif (offline >= {} menit / RX kritis).",
                 cfg.notify_offline_minutes);
    }
    if cfg.refresh_interval_min > 0 {
        let st = state.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            // Bertahap maks 20 modem/menit agar STB dan modem tidak terbebani.
            st.db.queue_periodic_refresh(st.cfg.refresh_interval_min, 20);
        });
        println!("Refresh data modem berkala tiap {} menit (bertahap).",
                 cfg.refresh_interval_min);
    }
    let st = state.clone();
    std::thread::spawn(move || serve(cwmp_listener, st, handle_cwmp));
    serve(api_listener, state, handle_api);
}

fn serve<F>(listener: TcpListener, state: Arc<State>, handler: F)
where
    F: Fn(&State, &Request) -> Response + Send + Sync + 'static,
{
    let handler = Arc::new(handler);
    for stream in listener.incoming() {
        if let Ok(stream) = stream {
            let state = state.clone();
            let handler = handler.clone();
            std::thread::spawn(move || {
                let _ = handle_conn(stream, &state, &*handler);
            });
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: String,
    remote_ip: String,
}

struct Response {
    status: u16,
    content_type: String,
    body: String,
    body_bytes: Option<Vec<u8>>,
    extra_headers: Vec<(String, String)>,
}

impl Response {
    fn text(status: u16, body: &str) -> Response {
        Response {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            body: body.to_string(),
            body_bytes: None,
            extra_headers: vec![],
        }
    }
    fn json(status: u16, v: &Value) -> Response {
        Response {
            status,
            content_type: "application/json".into(),
            body: v.to_string(),
            body_bytes: None,
            extra_headers: vec![],
        }
    }
    fn xml(body: String) -> Response {
        Response {
            status: 200,
            content_type: "text/xml; charset=utf-8".into(),
            body,
            body_bytes: None,
            extra_headers: vec![],
        }
    }
    fn download(content_type: &str, filename: &str, bytes: Vec<u8>) -> Response {
        Response {
            status: 200,
            content_type: content_type.into(),
            body: String::new(),
            body_bytes: Some(bytes),
            extra_headers: vec![(
                "Content-Disposition".into(),
                format!("attachment; filename=\"{}\"", filename),
            )],
        }
    }
    fn no_content() -> Response {
        Response {
            status: 204,
            content_type: "text/plain".into(),
            body: String::new(),
            body_bytes: None,
            extra_headers: vec![],
        }
    }
}

fn handle_conn<F>(mut stream: TcpStream, state: &State, handler: &F) -> std::io::Result<()>
where
    F: Fn(&State, &Request) -> Response,
{
    stream.set_read_timeout(Some(std::time::Duration::from_secs(15)))?;
    let remote_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_default();
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let header_end;
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 65536 {
            return Ok(());
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body_bytes = buf[header_end..].to_vec();
    while body_bytes.len() < content_length && body_bytes.len() < 4_000_000 {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body_bytes.extend_from_slice(&tmp[..n]);
    }
    body_bytes.truncate(content_length);
    let req = Request {
        method,
        path,
        query,
        headers,
        body: String::from_utf8_lossy(&body_bytes).to_string(),
        remote_ip,
    };
    let resp = handler(state, &req);
    let reason = match resp.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        reason,
        resp.content_type,
        resp.body_bytes.as_ref().map(|b| b.len()).unwrap_or(resp.body.len())
    );
    for (k, v) in &resp.extra_headers {
        out.push_str(&format!("{}: {}\r\n", k, v));
    }
    out.push_str("\r\n");
    stream.write_all(out.as_bytes())?;
    match &resp.body_bytes {
        Some(bytes) => stream.write_all(bytes)?,
        None => stream.write_all(resp.body.as_bytes())?,
    }
    stream.flush()
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_param(query: &str, key: &str) -> String {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return url_decode(v);
            }
        }
    }
    String::new()
}

// ---------------- CWMP ----------------

fn serial_from_request(state: &State, req: &Request) -> Option<String> {
    if let Some(cookie) = req.headers.get("cookie") {
        for part in cookie.split(';') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("acs_serial=") {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    state
        .ip_serial
        .lock()
        .unwrap()
        .get(&req.remote_ip)
        .cloned()
}

fn handle_cwmp(state: &State, req: &Request) -> Response {
    if req.method != "POST" {
        return Response::text(200, "ACS Gobes Net — CWMP endpoint. Created by Cyber 004.");
    }
    match cwmp::parse_message(&req.body) {
        cwmp::CwmpMessage::Inform(inform) => {
            if inform.serial.is_empty() {
                return Response::text(400, "Inform tanpa SerialNumber");
            }
            let profile = vendor::profile_for(&inform.product_class, &inform.manufacturer);
            let _ = state.db.upsert_inform(
                &inform.manufacturer,
                &inform.oui,
                &inform.product_class,
                &inform.serial,
                profile.name,
                &inform.events,
                &req.remote_ip,
                &inform.params,
                profile,
            );
            state
                .ip_serial
                .lock()
                .unwrap()
                .insert(req.remote_ip.clone(), inform.serial.clone());
            // Log ringkas agar journalctl terlihat hidup (tanpa kredensial).
            println!(
                "Inform {} {} dari {}",
                inform.serial, inform.product_class, req.remote_ip
            );
            let _ = std::io::stdout().flush();
            // Perangkat baru / data detail masih kosong: summon otomatis
            // pada sesi CWMP ini juga (modem POST kosong sesudah
            // InformResponse, tugas langsung dikirim sebagai RPC).
            if state.db.ensure_auto_summon(&inform.serial) {
                println!("Summon otomatis diantrekan untuk {}", inform.serial);
                let _ = std::io::stdout().flush();
            }
            let mut resp = Response::xml(cwmp::inform_response(&state.next_rpc_id()));
            resp.extra_headers.push((
                "Set-Cookie".into(),
                format!("acs_serial={}; Path=/", inform.serial),
            ));
            resp
        }
        cwmp::CwmpMessage::Empty => {
            // Modem siap menerima RPC berikutnya.
            let serial = match serial_from_request(state, req) {
                Some(s) => s,
                None => return Response::no_content(),
            };
            dispatch_next_task(state, &serial)
        }
        cwmp::CwmpMessage::GetParameterValuesResponse(params) => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((pc, mf, _)) = state.db.device_profile_name(&serial) {
                    let profile = vendor::profile_for(&pc, &mf);
                    let _ = state.db.apply_params(&serial, &params, profile);
                }
                if let Some((id, _)) = state.db.sent_task(&serial) {
                    state.db.finish_task(id, "done", &format!("{} parameter diterima", params.len()));
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::SetParameterValuesResponse { status } => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, _)) = state.db.sent_task(&serial) {
                    state.db.finish_task(id, "done", &format!("status modem {}", status));
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::RebootResponse => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, _)) = state.db.sent_task(&serial) {
                    state.db.finish_task(id, "done", "modem menerima perintah reboot");
                }
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::Fault { code, string } => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, kind)) = state.db.sent_task(&serial) {
                    state.db.finish_task(
                        id,
                        "failed",
                        &format!("fault {} {}: {}", kind, code, string),
                    );
                    state.db.audit("acs", "task_fault", &serial, &format!("{} {}", code, string));
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::Unknown(_) => Response::no_content(),
    }
}

fn dispatch_next_task(state: &State, serial: &str) -> Response {
    let (id, kind, payload) = match state.db.next_task(serial) {
        Some(t) => t,
        None => return Response::no_content(),
    };
    let (pc, mf, _) = state
        .db
        .device_profile_name(serial)
        .unwrap_or_default();
    let profile = vendor::profile_for(&pc, &mf);
    let rpc_id = state.next_rpc_id();
    let xml = match kind.as_str() {
        "summon" | "get" => {
            let paths: Vec<String> = match payload.get("paths").and_then(|v| v.as_array()) {
                Some(arr) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect(),
                None => profile
                    .summon_paths(state.cfg.summon_optical)
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            };
            cwmp::get_parameter_values(&rpc_id, &paths)
        }
        "reboot" => cwmp::reboot(&rpc_id),
        "set_ssid" => {
            let ssid = payload["ssid"].as_str().unwrap_or("");
            let idx = payload["wlan_index"].as_i64().filter(|i| (1..=8).contains(i));
            let path = match idx {
                Some(i) => format!(
                    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", i),
                None => profile.ssid_24.to_string(),
            };
            cwmp::set_parameter_values(&rpc_id, &[(path, ssid.into())])
        }
        "set_wifi_password" => {
            let pw = payload["password"].as_str().unwrap_or("");
            let idx = payload["wlan_index"].as_i64().filter(|i| (1..=8).contains(i));
            let path = match idx {
                Some(i) => format!(
                    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.PreSharedKey.1.KeyPassphrase", i),
                None => profile.wifi_password_24.to_string(),
            };
            cwmp::set_parameter_values(&rpc_id, &[(path, pw.into())])
        }
        "set_pppoe" => {
            let mut pairs = vec![(
                profile.pppoe_username.to_string(),
                payload["username"].as_str().unwrap_or("").to_string(),
            )];
            if let Some(pw) = payload["password"].as_str() {
                if !pw.is_empty() {
                    pairs.push((profile.pppoe_password.to_string(), pw.to_string()));
                }
            }
            cwmp::set_parameter_values(&rpc_id, &pairs)
        }
        "set" => {
            let pairs: Vec<(String, String)> = payload["pairs"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            Some((
                                p["name"].as_str()?.to_string(),
                                p["value"].as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            cwmp::set_parameter_values(&rpc_id, &pairs)
        }
        _ => {
            state.db.finish_task(id, "failed", "jenis tugas tidak dikenal");
            return Response::no_content();
        }
    };
    Response::xml(xml)
}

// ---------------- API + panel ----------------

/// Siapa yang meminta: manusia (sesi login) atau Billing (token API).
/// Token hanya untuk API Billing di belakang layar, bukan untuk manusia.
struct Principal {
    username: String,
    role: String, // admin | teknisi | viewer | api
    areas: Vec<String>,
    must_change: bool,
    via_token: bool,
}

impl Principal {
    fn is_admin(&self) -> bool { self.role == "admin" }
    fn can_write_devices(&self) -> bool {
        matches!(self.role.as_str(), "admin" | "teknisi" | "api")
    }
    /// Teknisi/viewer dengan area tugas hanya melihat modem tag itu.
    fn area_allowed(&self, tag: &str) -> bool {
        self.areas.is_empty() || self.areas.iter().any(|a| a == tag)
    }
    fn restricted(&self) -> bool { !self.areas.is_empty() }
}

fn session_cookie(req: &Request) -> String {
    if let Some(cookie) = req.headers.get("cookie") {
        for part in cookie.split(';') {
            if let Some(v) = part.trim().strip_prefix("acs_session=") {
                return v.to_string();
            }
        }
    }
    String::new()
}

fn principal(state: &State, req: &Request) -> Option<Principal> {
    let given = req.headers.get("x-api-token").map(|s| s.as_str()).unwrap_or("");
    if !state.cfg.api_token.is_empty() && auth::token_eq(given, &state.cfg.api_token) {
        return Some(Principal {
            username: "billing-api".into(), role: "api".into(),
            areas: vec![], must_change: false, via_token: true,
        });
    }
    let user = state.db.session_user(&session_cookie(req))?;
    Some(Principal {
        username: user["username"].as_str().unwrap_or("").to_string(),
        role: user["role"].as_str().unwrap_or("viewer").to_string(),
        areas: user["areas"].as_str().unwrap_or("")
            .split(',').map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty()).collect(),
        must_change: user["must_change"].as_bool() == Some(true),
        via_token: false,
    })
}

fn forbidden(msg: &str) -> Response {
    Response::json(403, &json!({"error": msg}))
}

fn valid_username(u: &str) -> bool {
    (3..=32).contains(&u.len())
        && u.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn valid_role(r: &str) -> bool {
    matches!(r, "admin" | "teknisi" | "viewer")
}

/// Pesan notifikasi satu modem (teks untuk Telegram/WA webhook).
fn notify_text(c: &Value) -> String {
    let nama = c["name"].as_str().filter(|n| !n.is_empty())
        .unwrap_or_else(|| c["serial"].as_str().unwrap_or("-"));
    match c["kind"].as_str() {
        Some("rx_kritis") => format!(
            "ACS Gobes Net: RX kritis {} ({}) {} dB. Periksa redaman/ODP.",
            nama, c["product_class"].as_str().unwrap_or("-"),
            c["rx_power"].as_f64().map(|v| format!("{:.1}", v).replace('.', ","))
                .unwrap_or_else(|| "-".into())),
        _ => format!(
            "ACS Gobes Net: modem {} ({}) offline {} menit.",
            nama, c["product_class"].as_str().unwrap_or("-"),
            c["offline_duration_sec"].as_i64().unwrap_or(0) / 60),
    }
}

/// POST JSON {"text": ...} ke webhook http://. HTTPS belum didukung binary
/// ramping ini (tanpa TLS): arahkan webhook ke relay lokal/LAN yang
/// meneruskan ke Telegram/WA, atau kosongkan untuk mematikan.
fn post_webhook(url: &str, text: &str) -> Result<(), String> {
    let rest = url.strip_prefix("http://")
        .ok_or_else(|| "webhook harus http:// (relay lokal untuk HTTPS)".to_string())?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{}", p)),
        None => (rest, "/".to_string()),
    };
    let body = json!({"text": text}).to_string();
    let mut stream = TcpStream::connect(hostport).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(std::time::Duration::from_secs(5))).ok();
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        path, hostport, body.len(), body);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    if resp.starts_with("HTTP/1.1 2") || resp.starts_with("HTTP/1.0 2") {
        Ok(())
    } else {
        Err(resp.lines().next().unwrap_or("webhook menolak").to_string())
    }
}

/// Cek berkala modem offline lama / RX kritis, kirim webhook anti-spam
/// (maks 1x per modem per jenis per 6 jam). Hanya jalan bila
/// ACS_NOTIFY_WEBHOOK_URL diisi Imam.
fn notify_loop(state: Arc<State>) {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        for c in state.db.notify_candidates(state.cfg.notify_offline_minutes, 6 * 3600) {
            match post_webhook(&state.cfg.notify_webhook_url, &notify_text(&c)) {
                Ok(()) => state.db.mark_notified(
                    c["serial"].as_str().unwrap_or(""), c["kind"].as_str().unwrap_or("")),
                Err(e) => eprintln!("Notifikasi webhook gagal: {}", e),
            }
        }
    }
}

fn handle_api(state: &State, req: &Request) -> Response {
    if req.method == "GET" && (req.path == "/" || req.path == "/panel") {
        let mut resp = Response::text(200, &panel::panel_html());
        resp.content_type = "text/html; charset=utf-8".into();
        return resp;
    }
    if req.path == "/api/health" {
        return Response::json(200, &json!({"ok": true, "service": "gobesnet-acs"}));
    }
    if !req.path.starts_with("/api/") {
        return Response::json(404, &json!({"error": "tidak ditemukan"}));
    }

    // --- Login manusia: username + password, sesi cookie HttpOnly ---
    if req.method == "POST" && req.path == "/api/login" {
        let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
        let username = body["username"].as_str().unwrap_or("").trim().to_string();
        let password = body["password"].as_str().unwrap_or("");
        let locked = state.db.login_locked_for(&username, &req.remote_ip);
        if locked > 0 {
            return Response::json(429, &json!({
                "error": format!("Terlalu banyak login gagal. Coba lagi dalam {} detik.", locked)}));
        }
        return match state.db.verify_login(&username, password) {
            Some(user) => {
                state.db.login_succeeded(&username, &req.remote_ip);
                state.db.audit(&username, "login", "", &req.remote_ip);
                let token = state.db.create_session(&username);
                let mut resp = Response::json(200, &json!({
                    "ok": true, "username": user["username"], "role": user["role"],
                    "must_change": user["must_change"], "areas": user["areas"],
                }));
                resp.extra_headers.push(("Set-Cookie".into(), format!(
                    "acs_session={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                    token, 7 * 24 * 3600)));
                resp
            }
            None => {
                state.db.login_failed(&username, &req.remote_ip);
                state.db.audit(&username, "login_gagal", "", &req.remote_ip);
                Response::json(401, &json!({"error": "Username atau password salah"}))
            }
        };
    }

    let me = match principal(state, req) {
        Some(p) => p,
        None => return Response::json(401, &json!({"error": "belum login"})),
    };
    let actor = me.username.clone();

    if req.method == "POST" && req.path == "/api/logout" {
        state.db.delete_session(&session_cookie(req));
        state.db.audit(&actor, "logout", "", "");
        let mut resp = Response::json(200, &json!({"ok": true}));
        resp.extra_headers.push(("Set-Cookie".into(),
            "acs_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0".into()));
        return resp;
    }
    if req.method == "GET" && req.path == "/api/me" {
        return Response::json(200, &json!({
            "username": me.username, "role": me.role,
            "must_change": me.must_change, "areas": me.areas.join(","),
            "via_token": me.via_token,
        }));
    }
    if req.method == "POST" && req.path == "/api/change-password" {
        if me.via_token {
            return forbidden("token API tidak bisa mengganti password");
        }
        let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
        let current = body["current"].as_str().unwrap_or("");
        let new = body["new"].as_str().unwrap_or("");
        if new.len() < 8 {
            return Response::json(400, &json!({"error": "password baru minimal 8 karakter"}));
        }
        if state.db.verify_login(&me.username, current).is_none() {
            state.db.audit(&actor, "ganti_password_gagal", "", "");
            return Response::json(401, &json!({"error": "password sekarang salah"}));
        }
        return match state.db.set_password(&me.username, new, false) {
            Ok(()) => {
                state.db.audit(&actor, "ganti_password", "", "");
                // Sesi lama dihapus set_password; buat sesi baru agar
                // pengguna tidak terlempar keluar sesudah ganti password.
                let token = state.db.create_session(&me.username);
                let mut resp = Response::json(200, &json!({"ok": true}));
                resp.extra_headers.push(("Set-Cookie".into(), format!(
                    "acs_session={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                    token, 7 * 24 * 3600)));
                resp
            }
            Err(e) => Response::json(500, &json!({"error": e})),
        };
    }
    // Wajib ganti password awal sebelum memakai panel.
    if me.must_change {
        return Response::json(403, &json!({
            "error": "wajib ganti password dulu", "must_change": true}));
    }

    // --- Menu Pengguna: khusus admin manusia ---
    if req.path == "/api/users" || req.path.starts_with("/api/users/") {
        if !me.is_admin() {
            return forbidden("menu Pengguna khusus admin");
        }
        if req.method == "GET" && req.path == "/api/users" {
            return Response::json(200, &Value::Array(state.db.list_users()));
        }
        if req.method == "POST" && req.path == "/api/users" {
            let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
            let username = body["username"].as_str().unwrap_or("").trim().to_string();
            let password = body["password"].as_str().unwrap_or("");
            let role = body["role"].as_str().unwrap_or("teknisi");
            let areas = body["areas"].as_str().unwrap_or("").trim().to_string();
            if !valid_username(&username) {
                return Response::json(400, &json!({"error": "username 3-32 karakter: huruf, angka, titik, strip, garis bawah"}));
            }
            if password.len() < 8 {
                return Response::json(400, &json!({"error": "password minimal 8 karakter"}));
            }
            if !valid_role(role) {
                return Response::json(400, &json!({"error": "peran harus admin, teknisi, atau viewer"}));
            }
            if state.db.get_user(&username).is_some() {
                return Response::json(409, &json!({"error": "username sudah dipakai"}));
            }
            return match state.db.create_user_full(&username, password, role, &areas, true) {
                Ok(()) => {
                    state.db.audit(&actor, "buat_pengguna", "",
                                   &format!("{} ({})", username, role));
                    Response::json(201, &json!({"ok": true, "username": username}))
                }
                Err(e) => Response::json(500, &json!({"error": e.to_string()})),
            };
        }
        let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
        if segments.len() >= 3 {
            let target = url_decode(segments[2]);
            if req.method == "PATCH" && segments.len() == 3 {
                let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
                if let Some(role) = body["role"].as_str() {
                    if !valid_role(role) {
                        return Response::json(400, &json!({"error": "peran tidak valid"}));
                    }
                }
                if target == me.username && body["active"].as_bool() == Some(false) {
                    return Response::json(400, &json!({"error": "tidak bisa menonaktifkan akun sendiri"}));
                }
                return match state.db.update_user(
                    &target, body["role"].as_str(),
                    body["areas"].as_str().map(|a| a.trim()),
                    body["active"].as_bool(),
                ) {
                    Ok(()) => {
                        state.db.audit(&actor, "ubah_pengguna", "", &target);
                        Response::json(200, &json!({"ok": true}))
                    }
                    Err(e) => Response::json(400, &json!({"error": e})),
                };
            }
            if req.method == "POST" && segments.len() == 4 && segments[3] == "reset-password" {
                let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
                let password = body["password"].as_str().unwrap_or("");
                if password.len() < 8 {
                    return Response::json(400, &json!({"error": "password minimal 8 karakter"}));
                }
                return match state.db.set_password(&target, password, true) {
                    Ok(()) => {
                        state.db.audit(&actor, "reset_password", "", &target);
                        Response::json(200, &json!({"ok": true}))
                    }
                    Err(e) => Response::json(404, &json!({"error": e})),
                };
            }
            if req.method == "DELETE" && segments.len() == 3 {
                if target == me.username {
                    return Response::json(400, &json!({"error": "tidak bisa menghapus akun sendiri"}));
                }
                return match state.db.delete_user(&target) {
                    Ok(()) => {
                        state.db.audit(&actor, "hapus_pengguna", "", &target);
                        Response::json(200, &json!({"ok": true}))
                    }
                    Err(e) => Response::json(400, &json!({"error": e})),
                };
            }
        }
        return Response::json(404, &json!({"error": "tidak ditemukan"}));
    }

    if req.method == "GET" && req.path == "/api/stats" {
        if me.restricted() {
            let devices: Vec<Value> = state.db.list_devices("").into_iter()
                .filter(|d| me.area_allowed(d["tag"].as_str().unwrap_or(""))).collect();
            let online = devices.iter().filter(|d| d["online"] == true).count();
            let rx_critical = devices.iter()
                .filter(|d| d["rx_power"].as_f64().map(|v| v <= -28.0).unwrap_or(false)).count();
            let rx_attention = devices.iter()
                .filter(|d| d["rx_power"].as_f64().map(|v| v <= -27.0).unwrap_or(false)).count();
            return Response::json(200, &json!({
                "total": devices.len(), "online": online,
                "offline": devices.len() - online, "rx_critical": rx_critical,
                "rx_attention": rx_attention, "offline_cluster": 0, "tasks_open": 0,
            }));
        }
        return Response::json(200, &state.db.stats());
    }
    if req.method == "GET" && req.path == "/api/devices" {
        let q = query_param(&req.query, "q");
        let devices: Vec<Value> = state.db.list_devices(&q).into_iter()
            .filter(|d| me.area_allowed(d["tag"].as_str().unwrap_or(""))).collect();
        return Response::json(200, &Value::Array(devices));
    }
    if req.method == "GET" && req.path == "/api/area-summary" {
        return Response::json(200, &Value::Array(state.db.area_summary()));
    }
    if req.method == "GET" && req.path == "/api/daily-report" {
        return Response::json(200, &state.db.daily_report());
    }
    if req.method == "GET" && req.path == "/api/firmware-summary" {
        return Response::json(200, &Value::Array(state.db.firmware_summary()));
    }
    if req.method == "POST" && req.path == "/api/summon-incomplete" {
        if !me.can_write_devices() {
            return forbidden("peran viewer hanya bisa melihat");
        }
        if me.restricted() {
            return forbidden("summon semua hanya untuk akun tanpa batas area");
        }
        let made = state.db.summon_incomplete(&actor);
        state.db.audit(&actor, "summon_incomplete", "", &format!("{} modem", made));
        return Response::json(201, &json!({"ok": true, "queued": made}));
    }
    if req.method == "GET" && req.path == "/api/tasks" {
        let limit: i64 = query_param(&req.query, "limit").parse().unwrap_or(100);
        let tasks: Vec<Value> = state.db.tasks_global(limit).into_iter()
            .filter(|t| me.area_allowed(
                state.db.device_tag(t["serial"].as_str().unwrap_or(""))
                    .as_deref().unwrap_or("")))
            .collect();
        return Response::json(200, &Value::Array(tasks));
    }
    if req.method == "GET" && req.path == "/api/export.csv" {
        if !me.is_admin() {
            return forbidden("export CSV khusus admin");
        }
        let esc = |v: &Value| {
            let t = match v {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            format!("\"{}\"", t.replace('"', "\"\""))
        };
        let mut csv = String::from(
            "serial,model,nama,pppoe,status,rx_db,ssid_rumahan_24,ssid_rumahan_5,ssid_voucher_24,ssid_voucher_5,device_wifi,terakhir_inform\r\n");
        for d in state.db.list_devices("") {
            let ssids = d["ssids"].as_array().cloned().unwrap_or_default();
            let ssid_at = |i: usize| ssids.get(i)
                .map(|x| x["ssid"].clone()).unwrap_or(Value::Null);
            csv.push_str(&[
                esc(&d["serial"]), esc(&d["product_class"]), esc(&d["name"]),
                esc(&d["pppoe_username"]),
                esc(&json!(if d["online"].as_bool() == Some(true) { "online" } else { "offline" })),
                esc(&d["rx_power"]), esc(&ssid_at(0)), esc(&ssid_at(1)),
                esc(&ssid_at(2)), esc(&ssid_at(3)),
                esc(&d["wifi_clients_total"]), esc(&d["last_inform"]),
            ].join(","));
            csv.push_str("\r\n");
        }
        state.db.audit(&actor, "export_csv", "", "");
        return Response::download("text/csv; charset=utf-8", "acs-gobesnet-modem.csv", csv.into_bytes());
    }
    if req.method == "GET" && req.path == "/api/backup.db" {
        if !me.is_admin() {
            return forbidden("unduh backup khusus admin");
        }
        return match state.db.backup_bytes() {
            Some(bytes) => {
                state.db.audit(&actor, "backup_db", "", "");
                Response::download("application/octet-stream", "gobesnet-acs-backup.db", bytes)
            }
            None => Response::json(500, &json!({"error": "backup gagal dibuat"})),
        };
    }
    // /api/devices/{serial} dan /api/devices/{serial}/tasks
    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    if segments.len() >= 3 && segments[0] == "api" && segments[1] == "devices" {
        let serial = url_decode(segments[2]);
        if req.method == "GET" && segments.len() == 3 {
            if let Some(tag) = state.db.device_tag(&serial) {
                if !me.area_allowed(&tag) {
                    return forbidden("modem ini di luar area tugas Anda");
                }
            }
            return match state.db.device_detail(&serial) {
                Some(mut d) => {
                    if let Some((pc, mf, _)) = state.db.device_profile_name(&serial) {
                        d["optical_paths_assumption"] =
                            json!(vendor::profile_for(&pc, &mf).optical_assumption);
                        // Vendor optik dari jalur RX yang benar-benar dikirim
                        // modem; bentuk jalur X_ALU/X_CT/X_ZTE belum terbukti.
                        if let Some(params) = d["params"].as_array() {
                            for p in params {
                                if let Some(name) = p["name"].as_str() {
                                    if name.ends_with(".RXPower") {
                                        if let Some((token, proven)) =
                                            vendor::optical_vendor_of(name)
                                        {
                                            d["optical_vendor"] = json!(token);
                                            d["optical_path_form_proven"] = json!(proven);
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    Response::json(200, &d)
                }
                None => Response::json(404, &json!({"error": "modem tidak ditemukan"})),
            };
        }
        if req.method == "PATCH" && segments.len() == 3 {
            if !(me.is_admin() || me.via_token) {
                return forbidden("edit nama/tag/pairing khusus admin");
            }
            let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
            let ok = state.db.update_device_meta(
                &serial,
                body["name"].as_str(),
                body["tag"].as_str(),
                body["billing_customer_id"].as_str(),
            );
            if ok {
                state.db.audit(&actor, "update_meta", &serial, "");
                return Response::json(200, &json!({"ok": true}));
            }
            return Response::json(404, &json!({"error": "modem tidak ditemukan"}));
        }
        if req.method == "POST" && segments.len() == 4 && segments[3] == "tasks" {
            if !me.can_write_devices() {
                return forbidden("peran viewer hanya bisa melihat");
            }
            if let Some(tag) = state.db.device_tag(&serial) {
                if !me.area_allowed(&tag) {
                    return forbidden("modem ini di luar area tugas Anda");
                }
            }
            if !state.db.device_exists(&serial) {
                return Response::json(404, &json!({"error": "modem tidak ditemukan"}));
            }
            let body: Value = match serde_json::from_str(&req.body) {
                Ok(v) => v,
                Err(_) => return Response::json(400, &json!({"error": "JSON tidak valid"})),
            };
            let kind = body["kind"].as_str().unwrap_or("");
            let valid = match kind {
                "summon" | "reboot" => true,
                "set_ssid" => body["ssid"].as_str().map(|s| !s.is_empty() && s.len() <= 32).unwrap_or(false),
                "set_wifi_password" => body["password"].as_str().map(|s| s.len() >= 8).unwrap_or(false),
                "set_pppoe" => body["username"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
                _ => false,
            };
            if !valid {
                return Response::json(
                    400,
                    &json!({"error": "jenis tugas/isi tidak valid (summon, reboot, set_ssid, set_wifi_password, set_pppoe)"}),
                );
            }
            if kind == "set_pppoe" && !(me.is_admin() || me.via_token) {
                return forbidden("ganti kredensial PPPoE khusus admin");
            }
            // Payload tugas menyimpan nilai yang akan dikirim ke modem
            // (termasuk sandi baru). Ia tidak pernah dikembalikan lewat API.
            match state.db.create_task(&serial, kind, &body, &actor) {
                Ok(id) => {
                    state.db.audit(&actor, &format!("task_{}", kind), &serial, &format!("tugas #{}", id));
                    return Response::json(201, &json!({"ok": true, "task_id": id, "kind": kind}));
                }
                Err(e) => {
                    return Response::json(500, &json!({"error": e.to_string()}));
                }
            }
        }
    }
    Response::json(404, &json!({"error": "tidak ditemukan"}))
}
