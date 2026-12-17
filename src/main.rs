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
    nbi_no_auth: bool,
    nbi_user: String,
    nbi_pass: String,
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
    /// Jumlah RPC terkirim per sesi serial; sesi ditutup rapi (204)
    /// sesudah batas agar modem tidak menggantung karena antrean panjang.
    session_rpc: Mutex<HashMap<String, u32>>,
}

impl State {
    fn next_rpc_id(&self) -> String {
        let mut c = self.rpc_counter.lock().unwrap_or_else(|e| e.into_inner());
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
        refresh_interval_min: env_or("ACS_REFRESH_INTERVAL_MIN", "360")
            .parse().unwrap_or(60),
        nbi_no_auth: env_or("ACS_NBI_NO_AUTH", "0") == "1",
        nbi_user: env_or("ACS_NBI_USER", ""),
        nbi_pass: env_or("ACS_NBI_PASS", ""),
    };

    if args.len() > 1 && args[1] == "ensure-admin" {
        // Akun pertama: hanya dibuat bila belum ada pengguna sama sekali
        // (instal pertama / update dari versi tanpa akun). Update tidak
        // pernah menimpa akun/password yang sudah ada.
        let db = Db::open_fast(&cfg.db_path).expect("buka database");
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
        let db = Db::open_fast(&cfg.db_path).expect("buka database");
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

    // Bind port DULU sebelum buka DB/migrasi: port harus mendengarkan
    // dan health menjawab secepatnya. Dulu Db::open menjalankan
    // backfill 100rb+ baris sebelum bind -> port belum dengar,
    // installer gagal, update rollback, ACS offline (23.44 WIB).
    let cwmp_listener =
        TcpListener::bind(("0.0.0.0", cfg.cwmp_port)).expect("bind port CWMP");
    let api_listener =
        TcpListener::bind(("0.0.0.0", cfg.api_port)).expect("bind port API");
    println!(
        "ACS Gobes Net jalan: CWMP :{} | API+panel :{} | DB {}",
        cfg.cwmp_port, cfg.api_port, cfg.db_path
    );

    // Satu kali buka DB (dulu dua kali, migrasi jalan dua kali).
    let db = Db::open_fast(&cfg.db_path).expect("buka database SQLite");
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

    let state = Arc::new(State {
        db,
        cfg: cfg.clone(),
        ip_serial: Mutex::new(HashMap::new()),
        rpc_counter: Mutex::new(0),
        session_rpc: Mutex::new(HashMap::new()),
    });

    // Migrasi berat (backfill leaf/indeks) di latar: health tidak
    // menyentuh DB dan tetap menjawab selama migrasi berjalan.
    { let st = state.clone();
      std::thread::spawn(move || st.db.migrate_heavy()); }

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
            st.db.queue_periodic_refresh(st.cfg.refresh_interval_min, 5);
        });
        println!("Refresh data modem berkala tiap {} menit (bertahap).",
                 cfg.refresh_interval_min);
    }
    { let st = state.clone(); std::thread::spawn(move || loop {
        // Pemulihan data kosong (mis. sesudah hapus massal): tiap
        // menit antrekan summon modem online RX/PPPoE/SSID kosong
        // (maks 30, bertahap) + Connection Request bergiliran, agar
        // data kembali dalam menit, bukan menunggu refresh 6 jam.
        std::thread::sleep(std::time::Duration::from_secs(60));
        let cands = st.db.recovery_candidates(30);
        let mut made = 0;
        for (i, serial) in cands.iter().enumerate() {
            // force: throttle auto_check balapan sweep+Inform.
            if st.db.ensure_auto_summon_force(serial, st.cfg.summon_optical, true) { made += 1; }
            // CR selalu: kandidat yang summon-nya gagal dibuat pun
            // harus dibangunkan, bukan mentok tiap menit.
            let st2 = st.clone(); let serial2 = serial.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(i as u64 * 2));
                spawn_connection_request(&st2, &serial2);
            });
        }
        // Summon pending macet >3 menit (sesi Inform tidak dispatch):
        // CR agar modem membuka sesi baru, jangan menunggu selamanya.
        let stale = st.db.stale_pending_summon(30);
        for (i, serial) in stale.iter().enumerate() {
            // sent macet diantrekan ulang dulu, baru CR.
            let _ = st.db.requeue_stale_sent(serial);
            if cands.contains(serial) { continue; }
            let st2 = st.clone(); let serial2 = serial.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(i as u64 * 2));
                spawn_connection_request(&st2, &serial2);
            });
        }
        if !cands.is_empty() || !stale.is_empty() {
            println!("Pemulihan: {} kandidat, {} summon baru, {} pending macet di-CR",
                     cands.len(), made, stale.len());
            let _ = std::io::stdout().flush();
        }
    }); }
    { let st = state.clone(); std::thread::spawn(move || {
        // Tunda prune pertama: jangan berebut CPU/DB dengan startup
        // + migrasi latar + inform modem sesudah restart.
        std::thread::sleep(std::time::Duration::from_secs(180));
        loop {
        st.db.cleanup_all_duplicate_tasks();
        let r=st.db.prune();
        println!("Prune DB: fault tersisa {} baris, audit {} baris, DB {} MB, vacuum={}",
                 r["fault_rows"], r["audit_rows"], r["db_size_mb"], r["vacuum"]);
        std::thread::sleep(std::time::Duration::from_secs(3600));
        } }); }
    { let st = state.clone();
      std::thread::spawn(move || olt_poll_loop(st)); }
    let st = state.clone();
    std::thread::spawn(move || serve(cwmp_listener, st, handle_cwmp, true));
    serve(api_listener, state, handle_api, false);
}

fn serve<F>(listener: TcpListener, state: Arc<State>, handler: F, keep_alive: bool)
where
    F: Fn(&State, &Request) -> Response + Send + Sync + 'static,
{
    let handler = Arc::new(handler);
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let cap = if keep_alive { 160 } else { 64 };
    for stream in listener.incoming() {
        if let Ok(stream) = stream {
            if active.load(std::sync::atomic::Ordering::Relaxed) >= cap {
                drop(stream);
                continue;
            }
            let state = state.clone();
            let handler = handler.clone();
            let active2 = active.clone();
            active.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::spawn(move || {
                let _ = handle_conn(stream, &state, &*handler, keep_alive);
                active2.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            });
        } else {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

struct Request {
    conn_serial: std::sync::Mutex<Option<String>>,
    remote_addr: String,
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
            extra_headers: vec![
                ("Content-Disposition".into(),
                 format!("attachment; filename=\"{}\"", filename)),
                ("Cache-Control".into(), "no-store".into()),
                ("X-Content-Type-Options".into(), "nosniff".into()),
            ],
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

fn handle_conn<F>(mut stream: TcpStream, state: &State, handler: &F, keep_alive: bool) -> std::io::Result<()>
where F: Fn(&State, &Request) -> Response {
    // CWMP: satu sesi = satu koneksi TCP keep-alive (Inform -> RPC ->
    // respons -> RPC ...). Connection: close memaksa modem membuka
    // koneksi baru tiap RPC dan korelasi serial jatuh ke IP bersama
    // NAT (semua modem satu IP) sehingga tugas tertukar antar modem.
    stream.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
    // Klien yang tidak membaca respons tidak boleh menggantung thread.
    stream.set_write_timeout(Some(std::time::Duration::from_secs(30))).ok();
    let remote_addr = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let remote_ip = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let conn_serial = std::sync::Mutex::new(None::<String>);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let header_end;
        loop {
            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") { header_end = pos + 4; break; }
            let mut tmp = [0u8; 8192];
            let n = match stream.read(&mut tmp) { Ok(0) | Err(_) => return Ok(()), Ok(n) => n };
            buf.extend_from_slice(&tmp[..n]);
            if buf.len() > 65536 { return Ok(()); }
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
        let content_length: usize = headers.get("content-length")
            .and_then(|v| v.parse().ok()).unwrap_or(0);
        while buf.len() - header_end < content_length && buf.len() < 4_000_000 {
            let mut tmp = [0u8; 8192];
            let n = match stream.read(&mut tmp) { Ok(0) | Err(_) => break, Ok(n) => n };
            buf.extend_from_slice(&tmp[..n]);
        }
        let body_end = (header_end + content_length).min(buf.len());
        let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();
        buf.drain(..body_end);
        let req = Request { conn_serial: std::sync::Mutex::new(
                conn_serial.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            remote_addr: remote_addr.clone(), method, path, query, headers, body,
            remote_ip: remote_ip.clone() };
        let resp = handler(state, &req);
        if let Some(s) = req.conn_serial.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            *conn_serial.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        }
        let reason = match resp.status { 200=>"OK",201=>"Created",204=>"No Content",
            400=>"Bad Request",401=>"Unauthorized",404=>"Not Found",_=>"Error" };
        let mut out = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\n",
            resp.status, reason, resp.content_type,
            resp.body_bytes.as_ref().map(|b| b.len()).unwrap_or(resp.body.len()),
            if keep_alive { "keep-alive" } else { "close" });
        for (k, v) in &resp.extra_headers { out.push_str(&format!("{}: {}\r\n", k, v)); }
        if !keep_alive {
            // Panel/API: jangan di-cache, jangan di-frame, jangan sniff.
            out.push_str("Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n");
        }
        out.push_str("\r\n");
        stream.write_all(out.as_bytes())?;
        match &resp.body_bytes { Some(bytes) => stream.write_all(bytes)?,
            None => stream.write_all(resp.body.as_bytes())? }
        stream.flush()?;
        if !keep_alive { return Ok(()); }
    }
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
    // 1) Sesi koneksi TCP ini (paling pasti, anti IP NAT bersama).
    if let Some(s) = req.conn_serial.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Some(s); }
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
    // Cadangan 1: pemilik tugas sent dari IP ini (untuk respons/fault).
    if let Some(s) = state.db.sent_serial_by_remote_ip(&req.remote_ip) {
        return Some(s);
    }
    // Cadangan 2: peta alamat (IP:port NAT)->serial inform terakhir.
    if let Some(s) = state.ip_serial.lock().unwrap_or_else(|e| e.into_inner()).get(&req.remote_addr).cloned() {
        return Some(s);
    }
    // Cadangan 3: DB hanya bila IP ini unik satu modem baru-baru ini;
    // IP NAT bersama tidak boleh menebak serial (tugas tertukar).
    state.db.serial_by_unique_remote_ip(&req.remote_ip, 900)
}

/// Ekstrak nama parameter dari fault string 9005 modem, mis.
/// "Invalid parameter name:InternetGatewayDevice...MACAddress".
fn fault_param_name(string: &str, requested: &[String]) -> Option<String> {
    for path in requested {
        if string.contains(path.as_str()) { return Some(path.clone()); }
    }
    // Modem sering menyebut jalur varian/daun lain (RXOpticalPower,
    // OperatingFrequency, typo X_GponInterafceConfig) yang tidak persis
    // sama dengan yang diminta: tetap pelajari jalur itu dan buang
    // semua jalur diminta berdaun sama / bersegmen typo sama.
    for token in string.split(|c: char| c.is_whitespace() || c == ':' || c == ',' || c == ';') {
        let t = token.trim_matches(|c| c == '"' || c == '\'' || c == '(' || c == ')');
        if t.starts_with("InternetGatewayDevice.") || t.starts_with("Device.") {
            return Some(t.to_string());
        }
    }
    // Fault hanya menyebut nama daun, mis. "RXOpticalPower".
    for leaf in ["RXOpticalPower","TXOpticalPower","OperatingFrequency",
                 "OperatingFrequencyBand","X_GponInterafceConfig"] {
        if string.contains(leaf) { return Some(leaf.to_string()); }
    }
    None
}

/// Jalur diminta yang harus dibuang sesudah fault menyebut `bad`.
fn fault_drops(requested: &[String], bad: &str) -> Vec<String> {
    // Jalur persis yang diminta: buang itu saja, varian index lain
    // berdaun sama (WANConnectionDevice.1 vs .2) tetap dicoba.
    if requested.iter().any(|x| x == bad) {
        return requested.iter().filter(|x| x.as_str() != bad).cloned().collect();
    }
    let leaf = bad.rsplit('.').next().unwrap_or(bad);
    requested.iter().filter(|x| {
        x.as_str() != bad
            && x.rsplit('.').next().unwrap_or("") != leaf
            && !(bad.contains("X_GponInterafceConfig") && x.contains("X_GponInterafceConfig"))
            && !(leaf == "OperatingFrequency" && x.ends_with("OperatingFrequencyBand"))
            && !(leaf == "RXOpticalPower" && x.ends_with("RXPower"))
            && !(leaf == "TXOpticalPower" && x.ends_with("TXPower"))
    }).cloned().collect()
}

fn payload_paths(payload: &Value, key: &str) -> Vec<String> {
    payload.get(key).and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|x| x.to_string())).collect())
        .unwrap_or_default()
}
/// Selesaikan modul ini, lanjutkan tugas yang sama ke modul sisa.
/// true = tugas dilanjutkan (belum selesai), riwayat tetap satu baris.
fn continue_summon(state: &State, id: i64, payload: &Value, next: Vec<String>) -> bool {
    if next.is_empty() { return false; }
    state.db.requeue_task_paths(id, payload, &next);
    true
}
/// Lanjut dengan antrean sisa eksplisit (bisect fault): paths=chunk
/// berikutnya, remaining=sisa. Tanpa ini bisect mengulang daftar sama
/// selamanya (spam fault 37/detik, DB membengkak).
fn continue_summon_queue(state: &State, id: i64, payload: &Value,
                         next: Vec<String>, remaining: Vec<String>) -> bool {
    if next.is_empty() && remaining.is_empty() { return false; }
    let (paths, rem) = if next.is_empty() { (remaining, Vec::new()) } else { (next, remaining) };
    let mut p = payload.clone();
    p["remaining"] = json!(rem);
    state.db.requeue_task_paths(id, &p, &paths);
    // requeue menghapus remaining; tulis ulang payload utuh.
    let mut p2 = p.clone(); p2["paths"] = json!(paths);
    state.db.update_task_payload(id, &p2);
    true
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
            let profile = vendor::profile_for_oui(&inform.product_class, &inform.manufacturer, &inform.oui);
            // Catat Inform DULU, sebelum tugas apa pun: fault/pending
            // tidak boleh membuat modem terlihat tidak pernah inform.
            state.db.record_inform(&inform.serial, &inform.product_class,
                                   &inform.events, &req.remote_ip);
            state.session_rpc.lock().unwrap_or_else(|e| e.into_inner()).insert(inform.serial.clone(), 0);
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
            if state.db.restore_archived(&inform.serial) {
                println!("Data arsip {} dipulihkan sesudah inform lagi", inform.serial);
                let _ = std::io::stdout().flush();
            }
            *req.conn_serial.lock().unwrap_or_else(|e| e.into_inner()) = Some(inform.serial.clone());
            state.ip_serial.lock().unwrap_or_else(|e| e.into_inner())
                .insert(req.remote_addr.clone(), inform.serial.clone());
            // Log ringkas agar journalctl terlihat hidup (tanpa kredensial).
            println!(
                "Inform {} {} dari {}",
                inform.serial, inform.product_class, req.remote_ip
            );
            let _ = std::io::stdout().flush();
            // Perangkat baru / data detail masih kosong: summon otomatis
            // pada sesi CWMP ini juga (modem POST kosong sesudah
            // InformResponse, tugas langsung dikirim sebagai RPC).
            let requeued = state.db.requeue_stale_sent(&inform.serial);
            if requeued > 0 {
                println!("{} tugas macet diantrekan ulang untuk {}", requeued, inform.serial);
                let _ = std::io::stdout().flush();
            }
            if state.db.ensure_auto_summon_optical(&inform.serial, state.cfg.summon_optical) {
                println!("Summon otomatis diantrekan untuk {}", inform.serial);
                let _ = std::io::stdout().flush();
            }
            // Provision kredensial CR + inform 60 detik pada sesi ini
            // juga (adopsi auto_cr_sync TR069-RUST) agar ganti
            // SSID/password portal berikutnya instan, bukan ±5 menit.
            if state.db.ensure_cr_sync(&inform.serial) {
                println!("Sinkron kredensial CR diantrekan untuk {}", inform.serial);
                let _ = std::io::stdout().flush();
            }
            // Huawei HG8145V5 ketat: cwmp:ID InformResponse WAJIB sama persis
            // ID Inform modem (cara TR069-RUST/GenieACS). ID baru membuat
            // modem menutup sesi, summon pending selamanya, data kosong.
            let resp_id = if inform.cwmp_id.is_empty() { state.next_rpc_id() } else { inform.cwmp_id.clone() };
            let mut resp = Response::xml(cwmp::inform_response(&resp_id));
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
                None => {
                    println!("POST kosong CWMP dari {} tanpa korelasi serial (cookie/IP)", req.remote_ip);
                    let _ = std::io::stdout().flush();
                    return Response::no_content();
                }
            };
            // Tugas lama pending / detail kosong: pastikan kelompok summon ada.
            let _ = state.db.ensure_auto_summon_optical(&serial, state.cfg.summon_optical);
            dispatch_next_task(state, &serial)
        }
        cwmp::CwmpMessage::GetParameterNamesResponse(names) => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, _)) = state.db.sent_task(&serial) {
                    state.db.finish_task(id, "done",
                        &format!("discovery: {} nama parameter", names.len()));
                }
                let (get_paths, deeper) = state.db.record_param_names(&serial, &names);
                println!("Discovery {}: {} nama, {} jalur optik, {} objek lebih dalam",
                         serial, names.len(), get_paths.len(), deeper.len());
                let _ = std::io::stdout().flush();
                // Hasil discovery WAJIB di-Get: daun SSID indeks asli
                // modem (HG 4/8 voucher) hanya diketahui dari sini.
                // Dulu get_paths/deeper dibuang -> SSID HG hilang.
                if !get_paths.is_empty() {
                    let _ = state.db.create_task_priority(&serial, "get",
                        &json!({"paths": get_paths}), "acs-auto", 71);
                }
                for d in deeper.iter().take(8) {
                    state.db.queue_discover(&serial, d);
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::GetParameterValuesResponse(params) => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((pc, mf, _)) = state.db.device_profile_name(&serial) {
                    let profile = vendor::profile_for(&pc, &mf);
                    let _ = state.db.apply_params(&serial, &params, profile);
                }
                // Periodic inform mati/terlalu lama = tugas portal
                // menunggu ±5 menit bila summon gagal. Betulkan seperti
                // TR069-RUST: aktif, interval 60 detik.
                let mut periodic_bad = false;
                for (name, value) in &params {
                    if name.ends_with("ManagementServer.PeriodicInformEnable")
                        && matches!(value.trim(), "0" | "false" | "False") { periodic_bad = true; }
                    if name.ends_with("ManagementServer.PeriodicInformInterval")
                        && value.trim().parse::<i64>().map(|v| v > 60).unwrap_or(false) {
                        periodic_bad = true;
                    }
                }
                if periodic_bad {
                    let _ = state.db.create_task_priority(&serial, "set", &json!({"pairs":[
                        {"name":"InternetGatewayDevice.ManagementServer.PeriodicInformEnable","value":"true","type":"xsd:boolean"},
                        {"name":"InternetGatewayDevice.ManagementServer.PeriodicInformInterval","value":"60","type":"xsd:unsignedInt"}
                    ]}), "acs-auto", 8);
                    println!("Periodic inform {} dibetulkan ke aktif/60 detik", serial);
                    let _ = std::io::stdout().flush();
                }
                if let Some((id, _kind, payload, _by)) = state.db.sent_task_full(&serial) {
                    let remaining = payload_paths(&payload, "remaining");
                    if continue_summon(state, id, &payload, remaining) {
                        println!("Tugas #{} {} modul selesai ({} parameter), lanjut modul berikutnya", id, serial, params.len());
                    } else {
                        state.db.finish_task(id, "done", &format!("{} parameter diterima", params.len()));
                        println!("Tugas #{} {} selesai: {} parameter diterima", id, serial, params.len());
                    }
                    let _ = std::io::stdout().flush();
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::SetParameterValuesResponse { status } => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, kind, payload, _by)) = state.db.sent_task_full(&serial) {
                    state.db.finish_task(id, "done", &format!("status modem {}", status));
                    if payload["cr_sync"].as_bool() == Some(true) {
                        state.db.mark_cr_synced(&serial);
                        println!("Kredensial CR {} terpasang, summon berikutnya instan", serial);
                        let _ = std::io::stdout().flush();
                    } else if matches!(kind.as_str(), "set" | "set_ssid" | "set_wifi_password") {
                        // Baca ulang WLAN dalam sesi yang sama agar
                        // portal/panel langsung melihat SSID baru,
                        // bukan menunggu summon berkala berikutnya.
                        let _ = state.db.create_task_priority(&serial, "get",
                            &json!({"paths": ["InternetGatewayDevice.LANDevice.1.WLANConfiguration."]}),
                            "acs-auto", 68);
                    }
                }
                return dispatch_next_task(state, &serial);
            }
            Response::no_content()
        }
        cwmp::CwmpMessage::FactoryResetResponse => {
            if let Some(serial) = serial_from_request(state, req) {
                if let Some((id, _)) = state.db.sent_task(&serial) {
                    state.db.finish_task(id, "done", "modem menerima factory reset");
                }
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
                if let Some((id, kind, payload, created_by)) = state.db.sent_task_full(&serial) {
                    println!("Fault {} {} tugas #{} {}: {}", code, kind, id, serial, string);
                    let _ = std::io::stdout().flush();
                    state.db.audit("acs", "task_fault", &serial, &format!("{} {}", code, string));
                    // Circuit breaker: maks 40 fault per tugas, lalu
                    // berhenti + catat semua jalur tersisa ditolak
                    // (backoff: summon berikut melewatinya).
                    let fault_count = payload["fault_count"].as_i64().unwrap_or(0) + 1;
                    if fault_count > 40 {
                        let (pc2, mf2, _) = state.db.device_profile_name(&serial).unwrap_or_default();
                        let key2 = crate::db::Db::profile_key(vendor::profile_for(&pc2,&mf2).name, &pc2);
                        for p in payload_paths(&payload,"paths").iter().chain(payload_paths(&payload,"remaining").iter()) {
                            state.db.record_rejected_path(&serial, &key2, p, &code, "circuit breaker fault berulang");
                        }
                        state.db.finish_task(id, "failed", "circuit breaker: fault berulang >40, jalur dicatat ditolak");
                        return dispatch_next_task(state, &serial);
                    }
                    let mut payload = payload.clone();
                    payload["fault_count"] = json!(fault_count);
                    let payload = &payload;
                    let requested: Vec<String> = payload.get("paths")
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(|x| x.to_string())).collect())
                        .unwrap_or_default();
                    if code == "9005" && (kind == "summon" || kind == "get") && !requested.is_empty() {
                        let (pc, mf, _) = state.db.device_profile_name(&serial).unwrap_or_default();
                        let profile = vendor::profile_for(&pc, &mf);
                        let key = crate::db::Db::profile_key(profile.name, &pc);
                        let remaining = payload_paths(&payload, "remaining");
                        // Fallback subtree WLAN (cara TR069-RUST).
                        let wlan_fb: Option<&str> = match requested.first().map(|x| x.as_str()) {
                            Some("InternetGatewayDevice.LANDevice.1.WLANConfiguration.") =>
                                Some("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1."),
                            Some("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.") =>
                                Some("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"),
                            _ => None,
                        };
                        let mut next: Vec<String> = Vec::new();
                        let mut note = String::new();
                        if wlan_fb.is_none() && requested.len()==1 && requested[0].ends_with('.') {
                            // Subtree fault utuh: jangan ulang subtree
                            // sama selamanya. Discovery nama asli lalu
                            // Get daunnya (prioritas 68).
                            state.db.queue_discover(&serial, &requested[0]);
                            note = format!("subtree {} fault, discovery daun asli", requested[0]);
                        } else if let Some(fb) = wlan_fb {
                            next.push(fb.to_string());
                            // Modul lain (WAN/Hosts/DeviceInfo) tetap
                            // dicoba, tidak ikut terbuang fallback WLAN.
                            next.extend(requested[1..].iter().cloned());
                            note = format!("subtree WLAN ditolak, fallback {}", fb);
                        } else if let Some(bad) = fault_param_name(&string, &requested) {
                            state.db.record_rejected_path(&serial, &key, &bad, &code, &string);
                            let rest = fault_drops(&requested, &bad);
                            // Subtree ditolak karena daun di dalamnya:
                            // buang modul itu, modul lain tetap jalan.
                            next = if rest.len() == requested.len() { Vec::new() } else { rest };
                            note = format!("fault 9005: jalur {} dibuang", bad);
                        } else if requested.len() > 1 {
                            // Belah dua: coba separuh pertama, separuh
                            // kedua masuk antrean remaining (bukan digabung
                            // lagi jadi daftar sama = loop tak berujung).
                            let mid = requested.len() / 2;
                            let first = requested[..mid].to_vec();
                            let mut tail = requested[mid..].to_vec();
                            tail.extend(remaining.iter().cloned());
                            note = "fault 9005 tanpa nama jalur: dibelah dua".into();
                            let _ = continue_summon_queue(state, id, &payload, first, tail);
                            println!("Anti-fault 9005 {}: {}", serial, note);
                            let _ = std::io::stdout().flush();
                            return dispatch_next_task(state, &serial);
                        } else {
                            state.db.record_rejected_path(&serial, &key,
                                &requested[0], &code, &string);
                            note = format!("fault 9005: jalur {} dibuang", requested[0]);
                        }
                        next.extend(remaining);
                        if !continue_summon(state, id, &payload, next) {
                            state.db.finish_task(id, "done", &note);
                        }
                        println!("Anti-fault 9005 {}: {}", serial, note);
                        let _ = std::io::stdout().flush();
                    } else if code == "9005" && kind == "set" {
                        // setParameterValues Billing mengirim jalur alternatif;
                        // buang yang ditolak, antrekan ulang sisanya.
                        let pairs: Vec<Value> = payload.get("pairs")
                            .and_then(|v| v.as_array()).cloned().unwrap_or_default();
                        let names: Vec<String> = pairs.iter()
                            .filter_map(|x| x["name"].as_str().map(|n| n.to_string())).collect();
                        match fault_param_name(&string, &names) {
                            Some(bad) => {
                                let (pc, mf, _) = state.db.device_profile_name(&serial).unwrap_or_default();
                                let profile = vendor::profile_for(&pc, &mf);
                                let key = crate::db::Db::profile_key(profile.name, &pc);
                                state.db.record_rejected_path(&serial, &key, &bad, &code, &string);
                                let rest: Vec<Value> = pairs.into_iter()
                                    .filter(|x| x["name"].as_str() != Some(bad.as_str())).collect();
                                if !rest.is_empty() {
                                    let _ = state.db.create_task_priority(&serial, "set",
                                        &json!({"pairs": rest}), &created_by, 80);
                                }
                                // Sinkron CR yang fault dicatat gagal agar
                                // jeda 1 jam berlaku, bukan loop tiap inform.
                                let st = if payload["cr_sync"].as_bool() == Some(true) {
                                    "failed" } else { "done" };
                                state.db.finish_task(id, st,
                                    &format!("fault 9005 set: jalur {} dibuang, sisa diantrekan ulang", bad));
                            }
                            None => state.db.finish_task(id, "failed",
                                &format!("fault {} {}: {}", kind, code, string)),
                        }
                    } else {
                        state.db.finish_task(id, "failed",
                            &format!("fault {} {}: {}", kind, code, string));
                    }
                }
                return dispatch_next_task(state, &serial);
            }
            println!("Fault {} dari {} tanpa korelasi serial: {}", code, req.remote_ip, string);
            let _ = std::io::stdout().flush();
            Response::no_content()
        }
        cwmp::CwmpMessage::Unknown(_) => Response::no_content(),
    }
}

/// Connection Request instan (adopsi summon_device TR069-RUST):
/// kandidat kredensial berurutan (tersimpan, terprovision ACS, bawaan
/// ONT umum), Digest MD5/MD5-sess/SHA-256 + Basic, socket keep-alive
/// yang sama, body chunked dikonsumsi, nonce berputar diikuti.
/// Gagal = tugas tetap antre, dieksekusi inform berkala 60 detik.
fn spawn_connection_request(state: &State, serial: &str) {
    let Some((url, user, pass, wan_ip)) = state.db.connection_request(serial) else {
        println!("Connection request {}: URL belum dilaporkan modem, tugas menunggu inform", serial);
        let _ = std::io::stdout().flush();
        return;
    };
    let (prov_user, prov_pass) = state.db.cr_credentials();
    let mut candidates: Vec<(String, String)> = Vec::new();
    let masked = pass.trim().is_empty()
        || pass.trim().chars().all(|c| c == '*' || c == '•');
    if !user.trim().is_empty() && !masked {
        candidates.push((user.trim().to_string(), pass.clone()));
    }
    for cand in [(prov_user, prov_pass),
                 ("alijaya".into(), "alijaya123".into()),
                 ("admin".into(), "admin".into()),
                 ("telecomadmin".into(), "admintelecom".into()),
                 ("admin".into(), "".into()),
                 ("user".into(), "user".into()),
                 ("acs".into(), "acs".into()),
                 ("".into(), "".into())] {
        if !candidates.contains(&cand) { candidates.push(cand); }
    }
    // URL utama + cadangan host IP WAN PPPoE (modem kadang melaporkan
    // URL CR berhost LAN 192.168.x.x yang tidak terjangkau dari ACS).
    let mut urls = vec![url.clone()];
    if let Some(alt) = cr_url_with_host(&url, &wan_ip) {
        if alt != url { urls.push(alt); }
    }
    let serial = serial.to_string();
    std::thread::spawn(move || {
        let mut last = String::new();
        // Putaran 2/3 hanya untuk cooldown/lockout modem (401 tanpa
        // WWW-Authenticate) dan koneksi gagal sesaat; jeda membesar
        // agar tidak memperpanjang lockout anti-bruteforce Huawei.
        for (round, wait) in [(1u32, 0u64), (2, 10), (3, 35)] {
            if wait > 0 { std::thread::sleep(std::time::Duration::from_secs(wait)); }
            for u in &urls {
                match connection_request(u, &candidates) {
                    Ok(code) if code < 400 => {
                        println!("Connection request {} -> HTTP {} (putaran {})",
                                 serial, code, round);
                        let _ = std::io::stdout().flush();
                        return;
                    }
                    Ok(code) => last = format!("HTTP {}", code),
                    Err(e) => last = e,
                }
            }
            // Auth ditolak semua kandidat pada URL terjangkau: mengulang
            // kredensial sama tidak membantu, inform 60 detik yang jalan.
            if last.contains("menolak auth") { break; }
        }
        println!("Connection request {} gagal ({}), tugas menunggu inform berkala 60 detik",
                 serial, last);
        let _ = std::io::stdout().flush();
    });
}

/// Ganti host URL CR dengan IP WAN, port/path/query dipertahankan.
fn cr_url_with_host(url: &str, host: &str) -> Option<String> {
    let host = host.trim();
    if host.is_empty() || host == "0.0.0.0" { return None; }
    let rest = url.strip_prefix("http://")?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{}", p)),
        None => (rest, "/".to_string()),
    };
    let port = hostport.rsplit_once(':').map(|(_, p)| p).unwrap_or("80");
    Some(format!("http://{}:{}{}", host, port, path))
}

/// Baca satu respons HTTP utuh dari socket keep-alive yang sama,
/// termasuk body Content-Length maupun chunked. Body chunked yang
/// tidak dikonsumsi membuat respons berikutnya terbaca sebagai sisa
/// chunk (akar summon gagal padahal kredensial benar).
fn cr_read_response(stream: &mut TcpStream) -> Result<(u16, String), String> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut fill = |buf: &mut Vec<u8>| -> Result<bool, String> {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 { return Ok(false); }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 262144 { return Err("respons CR terlalu besar".into()); }
        Ok(true)
    };
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if !fill(&mut buf)? { return Err("koneksi CR ditutup modem".into()); }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let code: u16 = head.split_whitespace().nth(1)
        .and_then(|c| c.parse().ok()).unwrap_or(0);
    let lower = head.to_ascii_lowercase();
    if lower.contains("transfer-encoding: chunked") {
        // Konsumsi chunk sampai chunk 0 + trailer kosong.
        let mut pos = header_end;
        loop {
            let line_end = loop {
                if let Some(p) = buf[pos..].windows(2).position(|w| w == b"\r\n") {
                    break pos + p;
                }
                if !fill(&mut buf)? { return Ok((code, head)); }
            };
            let size_str = String::from_utf8_lossy(&buf[pos..line_end]).to_string();
            let size = usize::from_str_radix(
                size_str.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
            pos = line_end + 2;
            if size == 0 {
                // Trailer diakhiri baris kosong.
                loop {
                    if buf.len() >= pos + 2 && &buf[pos..pos + 2] == b"\r\n" {
                        return Ok((code, head));
                    }
                    if let Some(p) = buf[pos..].windows(4).position(|w| w == b"\r\n\r\n") {
                        let _ = p;
                        return Ok((code, head));
                    }
                    if !fill(&mut buf)? { return Ok((code, head)); }
                }
            }
            while buf.len() < pos + size + 2 {
                if !fill(&mut buf)? { return Ok((code, head)); }
            }
            pos += size + 2;
        }
    }
    let body_len = lower.lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
    while buf.len() - header_end < body_len {
        if !fill(&mut buf)? { break; }
    }
    Ok((code, head))
}

fn cr_send(stream: &mut TcpStream, hostport: &str, path: &str,
           auth: Option<&str>) -> Result<(u16, String), String> {
    let auth_line = auth.map(|a| format!("Authorization: {}\r\n", a)).unwrap_or_default();
    let req = format!("GET {} HTTP/1.1\r\nHost: {}\r\n{}Connection: keep-alive\r\n\r\n",
                      path, hostport, auth_line);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    cr_read_response(stream)
}

/// Pilih header WWW-Authenticate Digest bila modem mengirim beberapa
/// (Basic + Digest); cara lama mengambil baris pertama saja.
fn pick_www_auth(head: &str) -> String {
    let lines: Vec<&str> = head.lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("www-authenticate:"))
        .collect();
    lines.iter()
        .find(|l| l.to_ascii_lowercase().contains("digest"))
        .or_else(|| lines.last())
        .map(|l| l.to_string()).unwrap_or_default()
}

fn digest_hash(algorithm: &str, input: &str) -> String {
    let a = algorithm.to_ascii_uppercase();
    if a.contains("SHA-256") || a.contains("SHA256") {
        auth::sha256_hex(input.as_bytes())
    } else {
        auth::md5_hex(input.as_bytes())
    }
}

/// Ambil field Digest dari header, menghormati koma di dalam tanda
/// kutip (qop="auth,auth-int" tidak boleh terpotong jadi "auth).
fn digest_field(header: &str, key: &str) -> String {
    let lower = header.to_ascii_lowercase();
    let needle = format!("{}=", key);
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&needle) {
        let start = from + pos;
        // Pastikan awal kata (bukan akhir field lain).
        if start == 0 || matches!(lower.as_bytes()[start-1], b' ' | b',' | b':') {
            let rest = &header[start + needle.len()..];
            let rest = rest.trim_start();
            if let Some(q) = rest.strip_prefix('"') {
                if let Some(end) = q.find('"') { return q[..end].to_string(); }
            } else {
                return rest.split(|c| c == ',' || c == ' ' || c == '\r')
                    .next().unwrap_or("").trim().to_string();
            }
        }
        from = start + needle.len();
    }
    String::new()
}

fn connection_request(url: &str, candidates: &[(String, String)]) -> Result<u16, String> {
    let rest = url.strip_prefix("http://").ok_or("URL CR bukan http")?;
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{}", p)),
        None => (rest.to_string(), "/".to_string()),
    };
    // URL CR berasal dari modem: tolak CRLF/spasi dan alamat
    // loopback/link-local/metadata agar tidak jadi SSRF ke layanan
    // internal STB. Modem sah berada di LAN/NAT/ZeroTier privat.
    if hostport.chars().any(|c| c.is_whitespace() || c.is_control())
        || path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL CR tidak valid".into());
    }
    let addr: std::net::SocketAddr = hostport.parse()
        .or_else(|_| {
            use std::net::ToSocketAddrs as _;
            hostport.to_socket_addrs().map_err(|e| e.to_string())?
                .next().ok_or_else(|| "alamat CR tidak ter-resolve".to_string())
        })?;
    let ip = addr.ip();
    // ACS_CR_ALLOW_LOOPBACK=1 hanya untuk uji mock modem lokal.
    let allow_loopback = std::env::var("ACS_CR_ALLOW_LOOPBACK")
        .map(|v| v == "1").unwrap_or(false);
    if (ip.is_loopback() && !allow_loopback) || ip.is_unspecified() || ip.is_multicast()
        || matches!(ip, std::net::IpAddr::V4(v4) if v4.is_link_local()) {
        return Err("alamat CR ditolak (loopback/link-local)".into());
    }
    let mut stream = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(std::time::Duration::from_secs(5))).ok();
    stream.set_nodelay(true).ok();
    let (code, resp) = cr_send(&mut stream, &hostport, &path, None)?;
    if code != 401 { return Ok(code); }
    let mut www_auth = pick_www_auth(&resp);
    if www_auth.is_empty() {
        return Err("modem cooldown CR (401 tanpa WWW-Authenticate)".into());
    }
    let mut nc_counter: u32 = 1;
    for (user, pass) in candidates {
        let authz = if www_auth.to_ascii_lowercase().contains("digest") {
            let clean = |v: String| v.chars()
                .filter(|c| !c.is_control() && *c != '"').collect::<String>();
            let realm = clean(digest_field(&www_auth, "realm"));
            let nonce = clean(digest_field(&www_auth, "nonce"));
            let opaque = clean(digest_field(&www_auth, "opaque"));
            let algorithm = clean(digest_field(&www_auth, "algorithm"));
            let qop_raw = digest_field(&www_auth, "qop");
            let qop = if qop_raw.split(',').any(|q| q.trim() == "auth") { "auth" }
                      else { "" };
            let nc = format!("{:08x}", nc_counter);
            nc_counter += 1;
            let cnonce = "0a4f113b";
            let mut ha1 = digest_hash(&algorithm,
                &format!("{}:{}:{}", user, realm, pass));
            if algorithm.to_ascii_lowercase().contains("sess") {
                ha1 = digest_hash(&algorithm,
                    &format!("{}:{}:{}", ha1, nonce, cnonce));
            }
            let ha2 = digest_hash(&algorithm, &format!("GET:{}", path));
            let response = if qop.is_empty() {
                digest_hash(&algorithm, &format!("{}:{}:{}", ha1, nonce, ha2))
            } else {
                digest_hash(&algorithm,
                    &format!("{}:{}:{}:{}:{}:{}", ha1, nonce, nc, cnonce, qop, ha2))
            };
            let mut a = format!(
                "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{}\"",
                user, realm, nonce, path, response);
            if !algorithm.is_empty() { a.push_str(&format!(", algorithm={}", algorithm)); }
            if !opaque.is_empty() { a.push_str(&format!(", opaque=\"{}\"", opaque)); }
            if !qop.is_empty() {
                a.push_str(&format!(", qop={}, nc={}, cnonce=\"{}\"", qop, nc, cnonce));
            }
            a
        } else {
            format!("Basic {}", base64_encode(format!("{}:{}", user, pass).as_bytes()))
        };
        let (code2, resp2) = cr_send(&mut stream, &hostport, &path, Some(&authz))?;
        if code2 < 400 { return Ok(code2); }
        if code2 != 401 { return Ok(code2); }
        // Nonce berputar tiap 401: pakai tantangan terbaru; tanpa
        // WWW-Authenticate modem masuk lockout, berhenti mencoba.
        let next_auth = pick_www_auth(&resp2);
        if next_auth.is_empty() {
            return Err("modem cooldown CR (401 tanpa WWW-Authenticate)".into());
        }
        www_auth = next_auth;
    }
    Err("modem menolak auth CR semua kandidat (401)".into())
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        out.push(T[(b[0] >> 2) as usize] as char);
        out.push(T[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { T[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(b[2] & 63) as usize] as char } else { '=' });
    }
    out
}

fn dispatch_next_task(state: &State, serial: &str) -> Response {
    {
        let mut counts = state.session_rpc.lock().unwrap_or_else(|e| e.into_inner());
        let n = counts.entry(serial.to_string()).or_insert(0);
        if *n >= 60 {
            // Tutup sesi rapi; sisa tugas menunggu inform berikutnya.
            // Sesi CWMP tanpa akhir membuat sebagian CPE berhenti inform.
            println!("Sesi {} ditutup rapi sesudah {} RPC, sisa tugas menunggu inform berikutnya", serial, n);
            let _ = std::io::stdout().flush();
            *n = 0;
            return Response::no_content();
        }
        *n += 1;
    }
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
                Some(arr) if !arr.is_empty() => {
                    // Resume sesi putus (Huawei sesudah WAN/RX): payload
                    // sent berisi paths=modul berjalan + remaining=modul
                    // sisa. Gabung lagi, JANGAN timpa remaining dengan
                    // sisa chunk saja (akar PPPoE/SSID/device kosong).
                    let mut all: Vec<String> = arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
                    for x in payload_paths(&payload, "remaining") {
                        if !all.contains(&x) { all.push(x); }
                    }
                    all
                }
                _ => {
                    // Tugas summon lama (pending 81 di STB Imam) tanpa daftar
                    // jalur: pecah jadi kelompok anti-fault, lalu kirim
                    // kelompok pertama dalam sesi ini juga.
                    let made = state.db.create_summon_groups(
                        serial, profile, &pc, state.cfg.summon_optical, "acs-auto");
                    state.db.finish_task(id, "done",
                        &format!("summon lama dipecah jadi {} kelompok anti-fault", made));
                    println!("Summon lama #{} {} dipecah jadi {} kelompok", id, serial, made);
                    let _ = std::io::stdout().flush();
                    return dispatch_next_task(state, serial);
                }
            };
            // Saring jalur yang sudah dipelajari ditolak sejak tugas dibuat.
            let key = crate::db::Db::profile_key(profile.name, &pc);
            let rejected = state.db.rejected_paths_for(serial, &key);
            // Jangan saring indeks WLAN dari param_names: discovery
            // parsial (hanya 1/5) membuang SSID 4/8 voucher selamanya.
            let paths: Vec<String> = paths.into_iter()
                .filter(|x| !rejected.contains(x)).collect();
            if paths.is_empty() {
                state.db.finish_task(id, "done", "semua jalur kelompok ini sudah dipelajari ditolak");
                return dispatch_next_task(state, serial);
            }
            // Multi-RPC per modul (TR069-RUST): satu subtree per RPC,
            // jalur daun maks 20 per RPC. Sisa modul disimpan di
            // payload tugas yang sama (remaining).
            let chunk_len = if paths[0].ends_with('.') { 1 }
                else if paths[0].contains("WLANConfiguration.") {
                    // Daun WLAN sejenis (semua SSID, lalu Enable, lalu
                    // TotalAssociations) satu RPC: fault indeks tak ada
                    // membuang indeks itu saja, sisanya lanjut.
                    let leaf = paths[0].rsplit('.').next().unwrap_or("");
                    paths.iter().take_while(|x| x.contains("WLANConfiguration.")
                        && x.rsplit('.').next().unwrap_or("") == leaf).count().min(8)
                } else { paths.iter().take_while(|x| !x.ends_with('.')).count().min(20) };
            let (chunk, rest) = paths.split_at(chunk_len);
            let mut p2 = payload.clone();
            p2["paths"] = json!(chunk);
            p2["remaining"] = json!(rest);
            state.db.update_task_payload(id, &p2);
            println!("Eksekusi tugas #{} summon {} modul {} ({} jalur, sisa {})",
                     id, serial, chunk[0], chunk.len(), rest.len());
            let _ = std::io::stdout().flush();
            cwmp::get_parameter_values(&rpc_id, chunk)
        }
        "discover" => {
            let path = payload["path"].as_str().unwrap_or("");
            println!("Eksekusi tugas #{} discover {} {}", id, serial, path);
            let _ = std::io::stdout().flush();
            cwmp::get_parameter_names(&rpc_id, path, true)
        }
        "reboot" => { println!("Eksekusi tugas #{} REBOOT {}", id, serial);
                let _ = std::io::stdout().flush(); cwmp::reboot(&rpc_id) }
        "factory_reset" => cwmp::factory_reset(&rpc_id),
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
            let pairs: Vec<(String, String, String)> = payload["pairs"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            Some((
                                p["name"].as_str()?.to_string(),
                                p["value"].as_str()?.to_string(),
                                p["type"].as_str().unwrap_or("xsd:string").to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            cwmp::set_parameter_values_typed(&rpc_id, &pairs)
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
        // Tag modem bisa multi-tag koma (dari NBI): cocokkan per tag.
        self.areas.is_empty()
            || tag.split(',').map(|t| t.trim())
                .any(|t| self.areas.iter().any(|a| a == t))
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


// ---------------- NBI kompatibel GenieACS (untuk Billing) ----------------
// Billing Imam (config/genieacs.js, services/customerDeviceService.js)
// memanggil: GET /devices?query={...}, GET /devices/{id},
// POST /devices/{id}/tasks, POST /tasks, PUT /devices/{id} (tags),
// dengan Basic Auth opsional. Format device GenieACS: _id, _tags,
// _lastInform (ISO), _deviceId.{_SerialNumber,_Manufacturer,_ProductClass,_OUI},
// parameter bersarang { _value, _type, _timestamp }, VirtualParameters.*.

fn b64_decode(input: &str) -> Option<Vec<u8>> {
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut vals = Vec::new();
    for c in input.bytes() {
        if c == b'=' { break; }
        vals.push(table.iter().position(|&x| x == c)? as u32);
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let mut n: u32 = 0;
        for (i, v) in chunk.iter().enumerate() { n |= v << (18 - 6 * i); }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 { out.push((n >> 8) as u8); }
        if chunk.len() > 3 { out.push(n as u8); }
    }
    Some(out)
}

fn nbi_authorized(state: &State, req: &Request) -> bool {
    if state.cfg.nbi_no_auth {
        return true; // hanya LAN tepercaya; lihat README risiko
    }
    if let Some(token) = req.headers.get("x-api-token") {
        if auth::token_eq(token, &state.cfg.api_token) {
            return true;
        }
    }
    if let Some(auth) = req.headers.get("authorization") {
        if let Some(b64) = auth.strip_prefix("Basic ") {
            if let Some(raw) = b64_decode(b64.trim()) {
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some((user, pass)) = text.split_once(':') {
                    // Billing: username/password setting ACS. Terima token
                    // API sebagai password atau pasangan ACS_NBI_USER/PASS.
                    if auth::token_eq(pass, &state.cfg.api_token) {
                        return true;
                    }
                    if !state.cfg.nbi_user.is_empty()
                        && user == state.cfg.nbi_user
                        && auth::token_eq(pass, &state.cfg.nbi_pass) {
                        return true;
                    }
                    // Akun panel: HANYA admin tanpa wajib-ganti-sandi,
                    // dengan lockout yang sama seperti login panel
                    // (dulu viewer/teknisi/must_change dapat NBI penuh
                    // dan Basic bisa brute-force tanpa lockout).
                    if state.db.login_locked_for(user, &req.remote_ip) > 0 {
                        return false;
                    }
                    match state.db.verify_login(user, pass) {
                        Some(u) if u["role"].as_str() == Some("admin")
                            && u["must_change"].as_bool() != Some(true) => {
                            state.db.login_succeeded(user, &req.remote_ip);
                            return true;
                        }
                        Some(_) => return false,
                        None => {
                            state.db.login_failed(user, &req.remote_ip);
                            state.db.audit(user, "nbi_login_gagal", "", &req.remote_ip);
                            return false;
                        }
                    }
                }
            }
        }
    }
    // Sesi panel: hanya admin tanpa wajib-ganti-sandi (uji browser).
    principal(state, req)
        .map(|p| !p.via_token && p.is_admin() && !p.must_change)
        .unwrap_or(false)
}

fn iso_time(unix: i64) -> String {
    // Format ISO8601 UTC tanpa crate tanggal (algoritme civil-from-days).
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    let (h, m, sec) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z", year, month, d, h, m, sec)
}

fn inflate_param(root: &mut Value, path: &str, value: &str, ts: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = root;
    for (i, part) in parts.iter().enumerate() {
        if !cur.is_object() { *cur = json!({}); }
        if i == parts.len() - 1 {
            cur[part] = json!({"_value": value, "_type": "xsd:string", "_timestamp": ts});
        } else {
            if !cur[part].is_object() { cur[part] = json!({}); }
            cur = &mut cur[part];
        }
    }
}

/// Satu device format GenieACS dari detail + parameter mentah + virtual
/// parameter yang Billing baca (redaman/RXPower, pppoeUsername, SSID...).
fn nbi_device(state: &State, serial: &str) -> Option<Value> {
    nbi_device_proj(state, serial, &[])
}
/// Projection GenieACS: hanya jalur yang diminta yang dibangun.
/// Tanpa ini GET /devices membangun SEMUA parameter mentah semua
/// modem (device_detail N+1) -> timeout 524 di Cloudflare/Billing.
fn nbi_device_proj(state: &State, serial: &str, projection: &[String]) -> Option<Value> {
    let d = state.db.list_devices(serial).into_iter().find(|d| d["serial"]==serial)?;
    nbi_device_row(state, serial, &d, projection, true, None)
}
fn nbi_device_row(state: &State, serial: &str, d: &Value, projection: &[String], detail: bool,
                  connected_batch: Option<&Vec<Value>>) -> Option<Value> {
    let ts = iso_time(d["last_inform"].as_i64().unwrap_or(0));
    let mut dev = json!({});
    let enabled_idx: Vec<i64> = ["ssids", "ssids_other"].iter()
        .flat_map(|k| d[*k].as_array().cloned().unwrap_or_default())
        .filter_map(|x| x["wlan_index"].as_i64()).collect();
    // Parameter mentah hanya bila tanpa projection, atau projection
    // meminta jalur di luar sintesis ringkas di bawah.
    // Akar yang seluruhnya disintesis di bawah (termasuk Hosts.Host /
    // Device.Hosts.Host yang Billing minta di projection daftar):
    // jangan muat parameter mentah per modem untuk akar ini, itu
    // N+1 226 modem dan penyebab daftar Billing lambat/timeout.
    let synth_roots = ["VirtualParameters", "InternetGatewayDevice.DeviceInfo",
        "InternetGatewayDevice.WANDevice.1.WANConnectionDevice",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration",
        "InternetGatewayDevice.LANDevice.1.Hosts",
        "Device.Hosts", "Device.WiFi", "Device.DeviceInfo",
        "Device.PPP.Interface", "DeviceID"];
    // Adopsi NBI TR069-RUST src/nbi/mod.rs: daftar ringkas dari kolom
    // + VirtualParameters; parameter mentah hanya bila projection
    // eksplisit memintanya. Tanpa ini /devices?limit=226 membangun
    // semua parameter mentah 226 modem -> timeout 524.
    let need_raw = !projection.is_empty() && projection.iter().any(|p|
        !synth_roots.iter().any(|r| p.starts_with(r)) && !p.starts_with('_'));
    let raw_params = if need_raw { state.db.device_params(serial) } else { Vec::new() };
    for (name, value) in raw_params {
        if crate::db::is_secret_param(&name) { continue; }
        // SSID nonaktif tidak dikirim ke Billing (koreksi Imam).
        if let Some(idx) = crate::vendor::ssid_index(&name) {
            if !enabled_idx.contains(&idx) { continue; }
        }
        inflate_param(&mut dev, &name, &value, &ts);
    }
    let s = |k: &str| d[k].as_str().unwrap_or("").to_string();
    // Sintesis dari kolom agar Billing tetap membaca walau parameter
    // mentah jalur vendornya berbeda.
    let mut synth: Vec<(String, String)> = vec![
        ("InternetGatewayDevice.DeviceInfo.SerialNumber".into(), serial.into()),
        ("InternetGatewayDevice.DeviceInfo.Manufacturer".into(), s("manufacturer")),
        ("InternetGatewayDevice.DeviceInfo.ModelName".into(), s("product_class")),
        ("InternetGatewayDevice.DeviceInfo.SoftwareVersion".into(), s("firmware")),
        ("VirtualParameters.getSerialNumber".into(), serial.into()),
        ("VirtualParameters.pppoeUsername".into(), s("pppoe_username")),
        ("VirtualParameters.pppoeUsername2".into(), s("pppoe_username")),
        ("VirtualParameters.pppUsername".into(), s("pppoe_username")),
        ("VirtualParameters.pppoeIP".into(), s("wan_ip")),
        ("VirtualParameters.pppIP".into(), s("wan_ip")),
        ("VirtualParameters.WanIP".into(), s("wan_ip")),
        ("VirtualParameters.WlanSSID".into(), s("ssid_24")),
        ("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID".into(), s("ssid_24")),
        ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username".into(), s("pppoe_username")),
        ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress".into(), s("wan_ip")),
        ("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus".into(), s("pppoe_status")),
        ("Device.DeviceInfo.SerialNumber".into(), serial.into()),
        ("Device.DeviceInfo.Manufacturer".into(), s("manufacturer")),
        ("Device.DeviceInfo.ModelName".into(), s("product_class")),
        ("Device.DeviceInfo.SoftwareVersion".into(), s("firmware")),
        ("Device.PPP.Interface.1.Username".into(), s("pppoe_username")),
        ("Device.PPP.Interface.1.ExternalIPAddress".into(), s("wan_ip")),
        ("Device.WiFi.SSID.1.SSID".into(), s("ssid_24")),
    ];
    if let Some(rx) = d["rx_power"].as_f64() {
        synth.push(("VirtualParameters.redaman".into(), rx.to_string()));
        synth.push(("VirtualParameters.RXPower".into(), rx.to_string()));
        synth.push(("InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower".into(), rx.to_string()));
    }
    if let Some(t) = d["temperature"].as_f64() {
        synth.push(("VirtualParameters.gettemp".into(), t.to_string()));
        synth.push(("VirtualParameters.temp".into(), t.to_string()));
    }
    if let Some(u) = d["uptime_sec"].as_i64() {
        synth.push(("InternetGatewayDevice.DeviceInfo.UpTime".into(), u.to_string()));
        synth.push(("VirtualParameters.uptimeDevice".into(), u.to_string()));
        synth.push(("VirtualParameters.getdeviceuptime".into(), u.to_string()));
    }
    let clients = d["wifi_clients_total"].as_i64().unwrap_or(0);
    synth.push(("VirtualParameters.activedevices".into(), clients.to_string()));
    synth.push(("VirtualParameters.userconnected".into(), clients.to_string()));
    synth.push(("VirtualParameters.getAssociation".into(), clients.to_string()));
    for ssid in d["ssids"].as_array().cloned().unwrap_or_default() {
        if let (Some(idx), Some(name)) = (ssid["wlan_index"].as_i64(), ssid["ssid"].as_str()) {
            synth.push((format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", idx), name.into()));
            synth.push((format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations", idx),
                        ssid["clients"].as_i64().unwrap_or(0).to_string()));
        }
    }
    // Detail device terhubung untuk portal Billing: AssociatedDevice
    // per SSID + Hosts, bukan hanya jumlah activedevices. Hanya detail
    // satu modem / projection eksplisit agar /devices?limit=226 ringan.
    let want_connected = detail || projection.iter().any(|p|
        p.contains("AssociatedDevice") || p.contains("Hosts")
        || p.contains("WLANConfiguration"));
    // Daun device terhubung dipaksa tampil walau kosong (format
    // GenieACS: daun ada dengan _value kosong), terpisah dari synth
    // yang menyaring nilai kosong.
    let mut connected_synth: Vec<(String, String)> = Vec::new();
    if want_connected {
        let owned;
        let rows: &Vec<Value> = match connected_batch {
            Some(v) => v,
            None => { owned = state.db.connected_devices_for(serial); &owned }
        };
        let now = crate::db::now_unix();
        let mut per_ssid: std::collections::HashMap<i64, i64> = Default::default();
        for (n, c) in rows.iter().enumerate() {
            let idx = c["ssid_index"].as_i64().filter(|i| (1..=16).contains(i)).unwrap_or(1);
            let j = { let e = per_ssid.entry(idx).or_insert(0); *e += 1; *e };
            let mac = c["mac"].as_str().unwrap_or("");
            let ip = c["ip"].as_str().unwrap_or("");
            let hostname = c["hostname"].as_str().unwrap_or("");
            let iface = c["interface"].as_str().filter(|x| !x.is_empty())
                .unwrap_or("802.11");
            // Billing portal hanya menampilkan host Active='true'
            // (bukan '1'): nilai '1' membuat 3 user terbaca jumlahnya
            // tetapi daftar kosong "tidak ada perangkat aktif".
            let active = if c["updated_at"].as_i64().unwrap_or(0) >= now - 86400 {
                "true" } else { "false" };
            let base = format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.AssociatedDevice.{}", idx, j);
            for (leaf, val) in [("MACAddress", mac), ("AssociatedDeviceMACAddress", mac),
                                ("IPAddress", ip), ("AssociatedDeviceIPAddress", ip),
                                ("HostName", hostname),
                                ("AssociatedDeviceHostname", hostname),
                                ("SignalStrength", c["signal"].as_str().unwrap_or(""))] {
                connected_synth.push((format!("{}.{}", base, leaf), val.into()));
            }
            // TR-181 mirror untuk Billing/aplikasi yang membaca
            // Device.WiFi.AccessPoint.*.AssociatedDevice.*.
            let ap = format!("Device.WiFi.AccessPoint.{}.AssociatedDevice.{}", idx, j);
            for (leaf, val) in [("MACAddress", mac), ("IPAddress", ip),
                                ("HostName", hostname), ("Active", active)] {
                connected_synth.push((format!("{}.{}", ap, leaf), val.into()));
            }
            // Jalur yang benar-benar dibaca portal Billing:
            // IGD.LANDevice.1.Hosts.Host.{n}.* (+ mirror TR-181
            // Device.Hosts.Host dengan PhysAddress).
            let host = format!("InternetGatewayDevice.LANDevice.1.Hosts.Host.{}", n + 1);
            for (leaf, val) in [("MACAddress", mac), ("IPAddress", ip),
                                ("HostName", hostname),
                                ("InterfaceType", iface), ("Active", active)] {
                connected_synth.push((format!("{}.{}", host, leaf), val.into()));
            }
            let dhost = format!("Device.Hosts.Host.{}", n + 1);
            for (leaf, val) in [("PhysAddress", mac), ("MACAddress", mac),
                                ("IPAddress", ip), ("HostName", hostname),
                                ("InterfaceType", iface), ("Active", active)] {
                connected_synth.push((format!("{}.{}", dhost, leaf), val.into()));
            }
        }
    }
    for (path, value) in synth {
        if !value.is_empty() {
            inflate_param(&mut dev, &path, &value, &ts);
        }
    }
    for (path, value) in connected_synth {
        inflate_param(&mut dev, &path, &value, &ts);
    }
    let tag = s("tag");
    let mut tags: Vec<Value> = tag.split(',')
        .map(|t| t.trim()).filter(|t| !t.is_empty())
        .map(|t| json!(t)).collect();
    if !s("billing_customer_id").is_empty() {
        tags.push(json!(s("billing_customer_id")));
    }
    if !s("name").is_empty() {
        tags.push(json!(s("name")));
    }
    dev["_id"] = json!(serial);
    dev["_tags"] = Value::Array(tags);
    dev["_lastInform"] = json!(ts);
    dev["_registered"] = json!(ts);
    dev["_deviceId"] = json!({
        "_SerialNumber": serial,
        "_Manufacturer": s("manufacturer"),
        "_ProductClass": s("product_class"),
        "_OUI": "",
    });
    dev["DeviceID"] = json!({
        "SerialNumber": serial,
        "Manufacturer": s("manufacturer"),
        "ProductClass": s("product_class"),
        "OUI": "",
    });
    if !projection.is_empty() {
        // Sisakan _id/_tags/_lastInform/_deviceId + jalur projection saja.
        let mut out = json!({"_id": dev["_id"].clone(), "_tags": dev["_tags"].clone(),
            "_lastInform": dev["_lastInform"].clone(), "_deviceId": dev["_deviceId"].clone()});
        for p in projection {
            if p.starts_with('_') { continue; }
            if let Some(v) = nbi_flat(&dev, p) {
                inflate_param(&mut out, p, &v, &ts);
            } else {
                // Projection subtree (mis. ...AssociatedDevice): salin
                // seluruh cabang, bukan hanya daun _value.
                let mut cur = &dev;
                for part in p.trim_end_matches('.').split('.') { cur = &cur[part]; }
                if cur.is_object() {
                    let mut dst = &mut out;
                    for part in p.trim_end_matches('.').split('.') {
                        if !dst[part].is_object() { dst[part] = json!({}); }
                        dst = &mut dst[part];
                    }
                    *dst = cur.clone();
                }
            }
        }
        return Some(out);
    }
    Some(dev)
}

fn nbi_flat(dev: &Value, key: &str) -> Option<String> {
    let mut cur = dev;
    for part in key.split('.') {
        cur = &cur[part];
        if cur.is_null() { return None; }
    }
    if let Some(v) = cur.get("_value") {
        return v.as_str().map(|x| x.to_string())
            .or_else(|| Some(v.to_string()));
    }
    cur.as_str().map(|x| x.to_string())
}

/// Filter query GenieACS subset yang Billing pakai: kesetaraan, _tags,
/// $or/$and, $exists, $ne.
fn nbi_matches(dev: &Value, query: &Value) -> bool {
    let obj = match query.as_object() { Some(o) => o, None => return true };
    for (key, cond) in obj {
        match key.as_str() {
            "$or" => {
                let ok = cond.as_array()
                    .map(|a| a.iter().any(|q| nbi_matches(dev, q))).unwrap_or(false);
                if !ok { return false; }
            }
            "$and" => {
                let ok = cond.as_array()
                    .map(|a| a.iter().all(|q| nbi_matches(dev, q))).unwrap_or(false);
                if !ok { return false; }
            }
            "_tags" => {
                let want = cond.as_str().unwrap_or("");
                let has = dev["_tags"].as_array()
                    .map(|a| a.iter().any(|t| t.as_str() == Some(want))).unwrap_or(false);
                if !has { return false; }
            }
            _ => {
                let val = nbi_flat(dev, key);
                if let Some(c) = cond.as_object() {
                    if let Some(exists) = c.get("$exists").and_then(|v| v.as_bool()) {
                        if exists != val.is_some() { return false; }
                    }
                    if let Some(ne) = c.get("$ne") {
                        if val.as_deref() == ne.as_str() { return false; }
                    }
                    if let Some(arr) = c.get("$in").and_then(|v| v.as_array()) {
                        if !arr.iter().any(|x| val.as_deref() == x.as_str()
                            || val.as_deref() == Some(x.to_string().trim_matches('"'))) {
                            return false;
                        }
                    }
                    if let Some(arr) = c.get("$nin").and_then(|v| v.as_array()) {
                        if arr.iter().any(|x| val.as_deref() == x.as_str()) {
                            return false;
                        }
                    }
                    for (op, f) in [("$gt", 1), ("$gte", 2), ("$lt", 3), ("$lte", 4)] {
                        if let Some(want) = c.get(op).and_then(|v| v.as_f64()
                            .or_else(|| v.as_str().and_then(|x| x.parse().ok()))) {
                            let got = val.as_deref()
                                .and_then(|x| x.parse::<f64>().ok());
                            let ok = match (got, f) {
                                (Some(g), 1) => g > want,
                                (Some(g), 2) => g >= want,
                                (Some(g), 3) => g < want,
                                (Some(g), 4) => g <= want,
                                _ => false,
                            };
                            if !ok { return false; }
                        }
                    }
                } else if val.as_deref() != cond.as_str()
                    && val.as_deref() != Some(cond.to_string().trim_matches('"')) {
                    return false;
                }
            }
        }
    }
    true
}

fn nbi_create_task(state: &State, serial: &str, body: &Value) -> Response {
    if !state.db.device_exists(serial) {
        return Response::json(404, &json!({"error": "device tidak ditemukan"}));
    }
    let name = body["name"].as_str().unwrap_or("");
    let (pc, mf, _) = state.db.device_profile_name(serial).unwrap_or_default();
    let profile = vendor::profile_for(&pc, &mf);
    let made: i64 = match name {
        "reboot" => state.db.create_task(serial, "reboot", &json!({}), "billing-nbi")
            .unwrap_or(0),
        "factoryReset" => state.db.create_task(serial, "factory_reset", &json!({}), "billing-nbi")
            .unwrap_or(0),
        "refreshObject" | "getParameterValues" => {
            // Summon per kelompok anti-fault (objectName/parameterNames
            // Billing diterjemahkan jadi refresh penuh yang aman).
            let n = state.db.create_summon_groups(
                serial, profile, &pc, state.cfg.summon_optical, "billing-nbi");
            if n == 0 {
                // Antrean summon sudah terbuka: anggap terantre.
                1
            } else { n }
        }
        "setParameterValues" => {
            let pairs: Vec<Value> = body["parameterValues"].as_array()
                .cloned().unwrap_or_default().into_iter()
                .filter_map(|pv| {
                    let arr = pv.as_array()?;
                    let raw_name = arr.first()?.as_str()?;
                    // Portal Billing bisa mengirim VirtualParameters.*
                    // (cara GenieACS lama): petakan ke jalur WLAN asli.
                    let mapped = match raw_name {
                        "VirtualParameters.WlanSSID" | "VirtualParameters.WLANSSID"
                        | "VirtualParameters.ssid" | "Device.WiFi.SSID.1.SSID" => profile.ssid_24,
                        "VirtualParameters.WlanSSID5" | "VirtualParameters.ssid5"
                        | "Device.WiFi.SSID.2.SSID" => profile.ssid_5,
                        "VirtualParameters.WlanPassword" | "VirtualParameters.WLANPassword"
                        | "VirtualParameters.wifiPassword" | "VirtualParameters.password"
                        | "Device.WiFi.AccessPoint.1.Security.KeyPassphrase" => profile.wifi_password_24,
                        other => other,
                    };
                    Some(json!({"name": mapped,
                                "value": arr.get(1).map(|v| match v {
                                    Value::String(x) => x.clone(),
                                    other => other.to_string(),
                                }).unwrap_or_default(),
                                "type": arr.get(2).and_then(|v| v.as_str())
                                    .unwrap_or("xsd:string")}))
                }).collect();
            if pairs.is_empty() || pairs.len() > 20 {
                return Response::json(400, &json!({"error": "parameterValues kosong/terlalu banyak (maks 20)"}));
            }
            // Allowlist: NBI tidak boleh mengubah kredensial ACS/CR,
            // URL management, atau menonaktifkan TR-069 modem.
            let allowed = |n: &str| {
                (n.contains(".WLANConfiguration.") || n.starts_with("Device.WiFi."))
                    && (n.ends_with(".SSID") || n.ends_with(".KeyPassphrase")
                        || n.ends_with(".Enable") || n.ends_with(".WPAKey")
                        || n.ends_with(".PreSharedKey"))
                || n.ends_with(".WANPPPConnection.1.Username")
                || n.ends_with(".WANPPPConnection.1.Password")
                || n.ends_with("ManagementServer.PeriodicInformEnable")
                || n.ends_with("ManagementServer.PeriodicInformInterval")
            };
            if let Some(bad) = pairs.iter().find(|pv| {
                let n = pv["name"].as_str().unwrap_or("");
                !allowed(n)
                    || pv["value"].as_str().map(|v| v.len() > 256).unwrap_or(true)
                    || !matches!(pv["type"].as_str().unwrap_or(""),
                        "xsd:string" | "xsd:boolean" | "xsd:int"
                        | "xsd:unsignedInt" | "xsd:dateTime")
            }) {
                return Response::json(400, &json!({
                    "error": format!("parameter tidak diizinkan: {}",
                        bad["name"].as_str().unwrap_or(""))}));
            }
            state.db.create_task(serial, "set", &json!({"pairs": pairs}), "billing-nbi")
                .unwrap_or(0)
        }
        _ => return Response::json(400, &json!({
            "error": format!("nama tugas NBI tidak didukung: {}", name)})),
    };
    if made == 0 {
        return Response::json(500, &json!({"error": "tugas gagal disimpan"}));
    }
    state.db.audit("billing-nbi", &format!("nbi_task_{}", name), serial,
                   "tugas masuk antrean, dieksekusi pada sesi inform modem berikutnya");
    // Adopsi TR069-RUST nbi_create_task: ?connection_request memicu
    // summon instan. Portal ganti SSID/password harus langsung jalan,
    // jadi selalu picu CR (fallback inform berkala bila gagal).
    spawn_connection_request(state, serial);
    println!("Tugas NBI {} untuk {} masuk antrean ({})", name, serial, made);
    let _ = std::io::stdout().flush();
    Response::json(202, &json!({"_id": made.to_string(), "name": name, "device": serial}))
}

fn handle_nbi(state: &State, req: &Request) -> Option<Response> {
    let is_nbi = req.path == "/devices" || req.path.starts_with("/devices/")
        || matches!(req.path.as_str(), "/tasks" | "/presets" | "/provisions"
            | "/virtual_parameters" | "/files" | "/faults" | "/tags")
        || req.path.starts_with("/presets/") || req.path.starts_with("/provisions/")
        || req.path.starts_with("/virtual_parameters/") || req.path.starts_with("/files/")
        || req.path.starts_with("/faults/") || req.path.starts_with("/tags/");
    if !is_nbi {
        return None;
    }
    if !nbi_authorized(state, req) {
        let mut resp = Response::json(401, &json!({"error": "NBI: autentikasi gagal"}));
        resp.extra_headers.push(("WWW-Authenticate".into(), "Basic realm=\"ACS Gobes Net NBI\"".into()));
        return Some(resp);
    }
    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    // POST /tasks (bulk, dipakai getVirtualParameters Billing)
    if req.method == "POST" && req.path == "/tasks" {
        let body: Value = match serde_json::from_str(&req.body) {
            Ok(v) => v,
            Err(_) => return Some(Response::json(400, &json!({"error": "JSON tidak valid"}))),
        };
        let mut out = Vec::new();
        if body.as_array().map(|a| a.len() > 100).unwrap_or(true) {
            return Some(Response::json(400, &json!({"error": "bulk tasks harus array maks 100"})));
        }
        if let Some(arr) = body.as_array() {
            for task in arr {
                let serial = task["device"].as_str().unwrap_or("");
                let resp = nbi_create_task(state, serial, task);
                out.push(json!({"device": serial, "status": resp.status}));
            }
        }
        return Some(Response::json(202, &Value::Array(out)));
    }
    // Koleksi GenieACS lain yang Billing/aplikasi eksternal baca:
    // jawab JSON valid (kosong jujur), bukan 404/timeout.
    if req.method == "GET" && matches!(segments.as_slice(),
        ["presets"] | ["provisions"] | ["virtual_parameters"] | ["files"] | ["tags"]) {
        return Some(Response::json(200, &json!([])));
    }
    if req.method == "GET" && segments == ["faults"] {
        let limit: usize = query_param(&req.query, "limit").parse().unwrap_or(100);
        let skip: usize = query_param(&req.query, "skip").parse().unwrap_or(0);
        let faults: Vec<Value> = state.db.tasks_global(5000).into_iter()
            .filter(|t| t["status"] == "failed")
            .skip(skip).take(limit.clamp(1,500))
            .map(|t| json!({"_id": t["id"].to_string(), "device": t["serial"],
                "channel": "default", "code": "task_failed",
                "message": t["result"], "timestamp": t["finished_at"]}))
            .collect();
        return Some(Response::json(200, &Value::Array(faults)));
    }
    if req.method == "GET" && segments == ["tasks"] {
        let limit: i64 = query_param(&req.query, "limit").parse().unwrap_or(100);
        let skip: usize = query_param(&req.query, "skip").parse().unwrap_or(0);
        let fetch = (limit.clamp(1,500) as usize + skip).min(5000) as i64;
        let tasks: Vec<Value> = state.db.tasks_global(fetch).into_iter()
            .skip(skip).take(limit.clamp(1,500) as usize)
            .map(|t| json!({"_id": t["id"].to_string(), "name": t["kind"],
                "device": t["serial"], "timestamp": t["created_at"]}))
            .collect();
        return Some(Response::json(200, &Value::Array(tasks)));
    }
    if req.method == "GET" && segments == ["devices"] {
        let query_raw = query_param(&req.query, "query");
        let query: Value = if query_raw.is_empty() { json!({}) }
            else { match serde_json::from_str(&query_raw) {
                Ok(v @ Value::Object(_)) => v,
                _ => return Some(Response::json(400, &json!({"error": "query JSON tidak valid"}))),
            } };
        fn bad_operator(q: &Value) -> bool {
            match q {
                Value::Object(o) => o.iter().any(|(k, v)| {
                    (k.starts_with('$')
                        && !matches!(k.as_str(), "$or" | "$and" | "$exists" | "$ne"
                            | "$in" | "$nin" | "$gt" | "$gte" | "$lt" | "$lte"))
                    || bad_operator(v)
                }),
                Value::Array(a) => a.iter().any(bad_operator),
                _ => false,
            }
        }
        if bad_operator(&query) {
            return Some(Response::json(400, &json!({"error": "operator query tidak didukung"})));
        }
        let projection: Vec<String> = query_param(&req.query, "projection")
            .split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        // Pagination GenieACS: limit+skip diterapkan SEBELUM membangun
        // device bila query kosong/_id, agar tidak timeout 524.
        let limit: usize = query_param(&req.query, "limit").parse().unwrap_or(1000);
        let limit = limit.clamp(1, 5000);
        let skip: usize = query_param(&req.query, "skip").parse().unwrap_or(0);
        let mut serials = state.db.all_serials();
        if let Some(id) = query.get("_id").and_then(|v| v.as_str()) {
            serials.retain(|x| x == id);
        }
        let serials_total = serials.len();
        let simple = query.as_object().map(|o| o.keys().all(|k| k == "_id")).unwrap_or(true);
        // Batch: satu list_devices (query batch) untuk semua modem,
        // bukan device_detail per modem (akar timeout 524 limit=226).
        let wanted: std::collections::HashSet<String> = serials.iter().cloned().collect();
        let rows: Vec<Value> = state.db.list_devices("").into_iter()
            .filter(|d| wanted.contains(d["serial"].as_str().unwrap_or(""))).collect();
        // Batch device terhubung satu query untuk semua modem
        // (projection Billing selalu meminta Hosts.Host).
        let connected_all = state.db.connected_devices_all();
        let empty_conn: Vec<Value> = Vec::new();
        let conn_of = |d: &Value| connected_all
            .get(d["serial"].as_str().unwrap_or("")).unwrap_or(&empty_conn);
        let devices: Vec<Value> = if simple {
            rows.iter().skip(skip).take(limit)
                .filter_map(|d| nbi_device_row(state, d["serial"].as_str().unwrap_or(""), d, &projection, serials_total == 1, Some(conn_of(d))))
                .collect()
        } else {
            rows.iter()
                .filter_map(|d| nbi_device_row(state, d["serial"].as_str().unwrap_or(""), d, &projection, serials_total == 1, Some(conn_of(d))))
                .filter(|d| nbi_matches(d, &query))
                .skip(skip).take(limit).collect()
        };
        let mut resp = Response::json(200, &Value::Array(devices));
        resp.extra_headers.push(("Total".into(), serials_total.to_string()));
        resp.extra_headers.push(("X-Total-Count".into(), serials_total.to_string()));
        return Some(resp);
    }
    if segments.len() >= 2 && segments[0] == "devices" {
        let serial = url_decode(segments[1]);
        if req.method == "GET" && segments.len() == 2 {
            let projection: Vec<String> = query_param(&req.query, "projection")
                .split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            return Some(match nbi_device_proj(state, &serial, &projection) {
                Some(d) => Response::json(200, &d),
                None => Response::json(404, &json!({"error": "device tidak ditemukan"})),
            });
        }
        if req.method == "POST" && segments.len() == 3 && segments[2] == "tasks" {
            let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
            return Some(nbi_create_task(state, &serial, &body));
        }
        if req.method == "PUT" && segments.len() == 2 {
            if !state.db.device_exists(&serial) {
                return Some(Response::json(404, &json!({"error": "device tidak ditemukan"})));
            }
            let body: Value = match serde_json::from_str(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(Response::json(400, &json!({"error": "JSON tidak valid"}))),
            };
            match body["_tags"].as_array() {
                Some(tags) if tags.iter().all(|t| t.as_str()
                    .map(|x| x.len() <= 64 && !x.contains(',')).unwrap_or(false)) => {
                    let joined = tags.iter().filter_map(|t| t.as_str())
                        .collect::<Vec<_>>().join(",");
                    state.db.update_device_meta(&serial, None, Some(&joined), None);
                    state.db.audit("billing-nbi", "nbi_tags", &serial, &joined);
                    return Some(Response::json(200, &json!({"ok": true})));
                }
                _ => return Some(Response::json(400, &json!({"error": "_tags harus array string"}))),
            }
        }
        if req.method == "DELETE" && segments.len() == 2 {
            let ok = state.db.delete_device(&serial);
            state.db.audit("billing-nbi", "nbi_delete_device", &serial, "");
            return Some(Response::json(if ok { 200 } else { 404 },
                                        &json!({"ok": ok})));
        }
    }
    Some(Response::json(404, &json!({"error": "endpoint NBI tidak ditemukan"})))
}


/// Info sistem STB dari /proc (data asli, bukan karangan).
fn system_info() -> Value {
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |key: &str| mem.lines().find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let uptime = std::fs::read_to_string("/proc/uptime").unwrap_or_default()
        .split_whitespace().next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let rss_kb = std::fs::read_to_string("/proc/self/status").unwrap_or_default()
        .lines().find(|l| l.starts_with("VmRSS"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    json!({"mem_total_mb": kb("MemTotal:")/1024,
           "mem_available_mb": kb("MemAvailable:")/1024,
           "uptime_sec": uptime as i64,
           "load": load.split_whitespace().take(3).collect::<Vec<_>>().join(" "),
           "acs_rss_mb": (rss_kb as f64/1024.0*10.0).round()/10.0})
}

/// OLT HSGQ via SNMPv2c GET sysDescr+sysUpTime, hanya bila
/// ACS_OLT_HOST + ACS_OLT_COMMUNITY diatur. Tanpa konfigurasi atau
/// tanpa jawaban: status jujur, tidak ada angka karangan.
fn olt_info_state(state:&State) -> Value {
    // Device OLT dari wizard panel menang: status SmartOLT mengikuti
    // polling tersimpan, tidak menunggu env STB.
    let devs = state.db.list_olt_devices();
    if let Some(o) = devs.iter().find(|o| o["enabled"] == true) {
        let polled = o["last_poll"].as_i64().unwrap_or(0) > 0;
        let err = o["last_error"].as_str().unwrap_or("");
        return json!({"configured": true,
            "reachable": polled && err.is_empty(),
            "host": o["host"], "sys_name": o["name"],
            "pon_count": o["pon_count"], "onu_total": o["onu_total"],
            "onu_online": o["onu_online"], "last_poll": o["last_poll"],
            "sys_descr": o["sys_descr"], "sys_name_olt": o["sys_name"],
            "sys_uptime_sec": o["sys_uptime_sec"], "firmware": o["firmware"],
            "last_latency_ms": o["last_latency_ms"], "alarms": o["alarms"],
            "note": if !err.is_empty() { format!("Polling SNMP gagal: {} (cek community/NAT)", err) }
                else if !polled { "Menunggu polling SNMP pertama (maks 5 menit) atau klik Sinkron sekarang.".into() }
                else { String::new() }});
    }
    olt_info()
}
fn olt_info() -> Value {
    use std::sync::Mutex as M;
    use std::time::{Duration, Instant};
    static CACHE: M<Option<(Instant, Value)>> = M::new(None);
    if let Ok(mut c) = CACHE.lock() {
        if let Some((at, v)) = &*c {
            if at.elapsed() < Duration::from_secs(60) { return v.clone(); }
        }
        let v = olt_probe();
        *c = Some((Instant::now(), v.clone()));
        return v;
    }
    olt_probe()
}

fn olt_probe() -> Value {
    // Nama kanonis ACS_OLT_HOST + ACS_OLT_COMMUNITY; alias lama
    // ACS_OLT_USER (host) / ACS_OLT_PASS (community) tetap diterima
    // agar pesan lama tidak menyesatkan, tapi tidak dianjurkan lagi.
    let host = std::env::var("ACS_OLT_HOST").ok().filter(|v| !v.is_empty())
        .or_else(|| std::env::var("ACS_OLT_USER").ok()).unwrap_or_default();
    let community = std::env::var("ACS_OLT_COMMUNITY").ok().filter(|v| !v.is_empty())
        .or_else(|| std::env::var("ACS_OLT_PASS").ok()).unwrap_or_default();
    if host.is_empty() || community.is_empty() {
        return json!({"configured": false,
            "note": "OLT HSGQ belum terhubung: atur ACS_OLT_HOST dan ACS_OLT_COMMUNITY (SNMP) di env ACS."});
    }
    let port: u16 = std::env::var("ACS_OLT_PORT").ok()
        .and_then(|v| v.parse().ok()).unwrap_or(161);
    match snmp_get(&host, port, &community,
                   &["1.3.6.1.2.1.1.1.0", "1.3.6.1.2.1.1.3.0", "1.3.6.1.2.1.1.5.0"]) {
        Some(vals) => json!({"configured": true, "reachable": true, "host": host,
            "sys_descr": vals.get(0).cloned().unwrap_or_default(),
            "sys_uptime_ticks": vals.get(1).cloned().unwrap_or_default(),
            "sys_name": vals.get(2).cloned().unwrap_or_default()}),
        None => json!({"configured": true, "reachable": false, "host": host,
            "note": "OLT tidak menjawab SNMP (cek IP/community/port)."}),
    }
}

/// SNMPv2c GET minimal (BER), cukup untuk sysDescr/sysUpTime/sysName.
fn snmp_get(host: &str, port: u16, community: &str, oids: &[&str]) -> Option<Vec<String>> {
    use std::net::UdpSocket;
    use std::time::Duration;
    fn len(out: &mut Vec<u8>, n: usize) {
        if n < 128 { out.push(n as u8); }
        else { out.push(0x81); out.push(n as u8); }
    }
    fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut o = vec![tag]; len(&mut o, body.len()); o.extend_from_slice(body); o
    }
    fn oid_bytes(oid: &str) -> Vec<u8> {
        let parts: Vec<u32> = oid.split('.').filter_map(|x| x.parse().ok()).collect();
        let mut o = vec![(parts[0] * 40 + parts[1]) as u8];
        for &v in &parts[2..] {
            if v == 0 { o.push(0); continue; }
            let mut stack = vec![];
            let mut x = v;
            while x > 0 { stack.push((x & 0x7f) as u8); x >>= 7; }
            for (i, b) in stack.iter().rev().enumerate() {
                o.push(if i + 1 < stack.len() { b | 0x80 } else { *b });
            }
        }
        o
    }
    let mut varbinds = Vec::new();
    for oid in oids {
        let mut vb = tlv(0x06, &oid_bytes(oid));
        vb.extend(tlv(0x05, &[]));
        varbinds.extend(tlv(0x30, &vb));
    }
    let mut pdu_body = tlv(0x02, &[0x2a]);
    pdu_body.extend(tlv(0x02, &[0]));
    pdu_body.extend(tlv(0x02, &[0]));
    pdu_body.extend(tlv(0x30, &varbinds));
    let mut msg_body = tlv(0x02, &[1]); // version v2c
    msg_body.extend(tlv(0x04, community.as_bytes()));
    msg_body.extend(tlv(0xa0, &pdu_body));
    let msg = tlv(0x30, &msg_body);
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(900))).ok()?;
    sock.send_to(&msg, (host, port)).ok()?;
    let mut buf = [0u8; 4096];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    // Kumpulkan semua OCTET STRING / TimeTicks sesudah OID varbind.
    let data = &buf[..n];
    let mut vals = Vec::new();
    let mut i = 0;
    while i + 2 < data.len() {
        let tag = data[i];
        let mut l = data[i + 1] as usize;
        let mut hdr = 2;
        if l & 0x80 != 0 {
            let nb = (l & 0x7f) as usize;
            if i + 2 + nb > data.len() { break; }
            l = data[i + 2..i + 2 + nb].iter().fold(0usize, |a, b| a * 256 + *b as usize);
            hdr = 2 + nb;
        }
        if i + hdr + l > data.len() { break; }
        let body = &data[i + hdr..i + hdr + l];
        if tag == 0x04 && body != community.as_bytes() {
            vals.push(String::from_utf8_lossy(body).to_string());
            i += hdr + l;
        } else if tag == 0x43 {
            let ticks = body.iter().fold(0u64, |a, b| a * 256 + *b as u64);
            vals.push(ticks.to_string());
            i += hdr + l;
        } else if matches!(tag, 0x30 | 0xa2) {
            i += hdr;
        } else {
            i += hdr + l;
        }
    }
    if vals.is_empty() { None } else { Some(vals) }
}


// ---- Poller SNMP OLT HSGQ (cara KusumaVisionNMS, profil terbukti
// Billing HSGQ_E04ID_50224): walk tabel ONU OLT tiap 5 menit,
// RX/TX/status/port/jarak digabung ke modem by MAC. TR-069 tetap
// untuk PPPoE/SSID/device/remote. Tanpa ACS_OLT_COMMUNITY: diam.
fn olt_env() -> (String, u16, String) {
    let host = std::env::var("ACS_OLT_HOST").ok().filter(|v| !v.is_empty())
        .unwrap_or_else(|| "10.243.48.8".into());
    let port: u16 = std::env::var("ACS_OLT_PORT").ok()
        .and_then(|v| v.parse().ok()).unwrap_or(161);
    let community = std::env::var("ACS_OLT_COMMUNITY").unwrap_or_default();
    (host, port, community)
}
fn olt_poll_loop(state: Arc<State>) {
    loop {
        let devices = state.db.olt_snmp_devices();
        if devices.is_empty() {
            let (host, port, community) = olt_env();
            if !community.is_empty() {
                match olt_poll_once(&state, 0, &host, port, &community) {
                    Ok((total, matched)) => println!(
                        "OLT SNMP {}: {} ONU terbaca, {} cocok modem ACS", host, total, matched),
                    Err(e) => println!("OLT SNMP {} gagal: {} (cek community/NAT MikroTik src STB .52)", host, e),
                }
                let _ = std::io::stdout().flush();
            }
        }
        for (id, host, port, community) in devices {
            match olt_poll_once(&state, id, &host, port, &community) {
                Ok((total, matched)) => println!(
                    "OLT SNMP {}: {} ONU terbaca, {} cocok modem ACS", host, total, matched),
                Err(e) => {
                    state.db.save_olt_poll(id, &[], &e);
                    println!("OLT SNMP {} gagal: {} (cek community/NAT MikroTik src STB .52)", host, e);
                }
            }
            let _ = std::io::stdout().flush();
        }
        std::thread::sleep(std::time::Duration::from_secs(300));
    }
}
fn olt_poll_once(state: &State, olt_id: i64, host: &str, port: u16, community: &str)
    -> Result<(usize, usize), String> {
    // Host wizard bisa IP NAT lama (10.243.48.8) padahal OLT asli
    // 192.168.200.2: coba host tersimpan, lalu alamat OLT asli, lalu
    // NAT MikroTik. Yang menjawab disimpan agar poll berikut langsung.
    let mut hosts: Vec<String> = vec![host.to_string()];
    for h in ["192.168.200.2", "10.243.48.8"] {
        if !hosts.iter().any(|x| x == h) { hosts.push(h.into()); }
    }
    let mut last_err = String::new();
    for h in &hosts {
        match olt_poll_host(state, olt_id, h, port, community) {
            Ok(r) => {
                if h != host && olt_id > 0 {
                    state.db.set_olt_host(olt_id, h);
                    println!("OLT SNMP menjawab di {}, host tersimpan diperbarui", h);
                }
                return Ok(r);
            }
            Err(e) => last_err = format!("{}: {}", h, e),
        }
    }
    Err(last_err)
}
fn olt_poll_host(state: &State, olt_id: i64, host: &str, port: u16, community: &str)
    -> Result<(usize, usize), String> {
    // OID profil HSGQ_E04ID_50224 terbukti Billing live 230 ONU.
    let base = "1.3.6.1.4.1.50224.3.3";
    let status = snmp_walk(host, port, community, &format!("{}.2.1.3", base))?;
    let names = snmp_walk(host, port, community, &format!("{}.2.1.2", base)).unwrap_or_default();
    let macs = snmp_walk(host, port, community, &format!("{}.2.1.7", base))?;
    let dist = snmp_walk(host, port, community, &format!("{}.2.1.15", base)).unwrap_or_default();
    let rx = snmp_walk(host, port, community, &format!("{}.3.1.4", base)).unwrap_or_default();
    let tx = snmp_walk(host, port, community, &format!("{}.3.1.5", base)).unwrap_or_default();
    let get = |m: &std::collections::HashMap<String,String>, k: &str| m.get(k).cloned();
    let mut matched = 0usize;
    let mut onus: Vec<Value> = Vec::new();
    for (idx, mac) in &macs {
        // Kunci .0.0 dan dekode port basis 16777472 jarak 256 (Billing).
        let first: i64 = idx.split('.').next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let port_no = if first >= 16777472 { (first - 16777472) / 256 + 1 } else { 0 };
        let st: i64 = get(&status, idx).and_then(|v| v.parse().ok()).unwrap_or(0);
        let power = |m: &std::collections::HashMap<String,String>| -> Option<f64> {
            get(m, idx).and_then(|v| v.parse::<f64>().ok())
                .map(|v| v / 100.0).filter(|v| (-45.0..=10.0).contains(v))
        };
        let serial = state.db.apply_olt_onu(mac, &get(&names, idx).unwrap_or_default(), st,
            port_no, power(&rx), power(&tx),
            get(&dist, idx).and_then(|v| v.parse().ok()));
        if serial.is_some() { matched += 1; }
        onus.push(json!({"idx": idx, "mac": mac,
            "name": get(&names, idx).unwrap_or_default(), "port": port_no,
            "status": if st == 1 { "online" } else { "offline" },
            "rx_power": power(&rx), "tx_power": power(&tx),
            "distance_m": get(&dist, idx).and_then(|v| v.parse::<i64>().ok()),
            "serial": serial.unwrap_or_default()}));
    }
    // Sistem OLT (sysDescr/firmware/uptime) + interface PON/uplink/
    // SFP/trafik via MIB-II standar, best-effort: gagal di sini
    // tidak membatalkan data ONU yang sudah terbaca.
    let t0 = std::time::Instant::now();
    if let Some(vals) = snmp_get(host, port, community,
        &["1.3.6.1.2.1.1.1.0", "1.3.6.1.2.1.1.3.0", "1.3.6.1.2.1.1.5.0"]) {
        let ticks: i64 = vals.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
        state.db.save_olt_system(olt_id, vals.first().map(|x| x.as_str()).unwrap_or(""),
            vals.get(2).map(|x| x.as_str()).unwrap_or(""), ticks / 100,
            t0.elapsed().as_millis() as i64);
    }
    let ifbase = "1.3.6.1.2.1.2.2.1";
    if let Ok(descr) = snmp_walk(host, port, community, &format!("{}.2", ifbase)) {
        let oper = snmp_walk(host, port, community, &format!("{}.8", ifbase)).unwrap_or_default();
        let speed = snmp_walk(host, port, community, &format!("{}.5", ifbase)).unwrap_or_default();
        let in_oct = snmp_walk(host, port, community, &format!("{}.10", ifbase)).unwrap_or_default();
        let out_oct = snmp_walk(host, port, community, &format!("{}.16", ifbase)).unwrap_or_default();
        let in_err = snmp_walk(host, port, community, &format!("{}.14", ifbase)).unwrap_or_default();
        let out_err = snmp_walk(host, port, community, &format!("{}.20", ifbase)).unwrap_or_default();
        // Suhu SFP/sensor ENTITY-SENSOR-MIB (best-effort, jujur kosong
        // bila OLT tidak mengeksposnya).
        let sensors = snmp_walk(host, port, community,
            "1.3.6.1.2.1.99.1.1.1.4").unwrap_or_default();
        let num = |m: &std::collections::HashMap<String,String>, k: &str|
            m.get(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let ports: Vec<Value> = descr.iter().map(|(idx, name)| {
            let low = name.to_ascii_lowercase();
            let kind = if low.contains("pon") { "pon" }
                else if low.contains("ge") || low.contains("eth") || low.contains("uplink") { "uplink" }
                else { "other" };
            json!({"if_index": idx, "name": name, "kind": kind,
                "oper_status": num(&oper, idx),
                "speed_mbps": num(&speed, idx) / 1_000_000,
                "in_octets": num(&in_oct, idx), "out_octets": num(&out_oct, idx),
                "in_errors": num(&in_err, idx), "out_errors": num(&out_err, idx),
                "sfp_temp_c": sensors.get(idx).and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| (-40.0..=120.0).contains(v)),
                "sfp_rx": Value::Null, "sfp_tx": Value::Null})
        }).collect();
        state.db.save_olt_ports(olt_id, &ports);
    }
    // Sinkron tersimpan: PON otomatis mengikuti port terbaca (4/8).
    state.db.save_olt_poll(olt_id, &onus, "");
    Ok((macs.len(), matched))
}
/// SNMPv2c GETNEXT walk satu subtree -> peta suffix-index -> nilai teks.
fn snmp_walk(host: &str, port: u16, community: &str, base: &str)
    -> Result<std::collections::HashMap<String, String>, String> {
    use std::net::UdpSocket;
    use std::time::Duration;
    fn len(out: &mut Vec<u8>, n: usize) {
        if n < 128 { out.push(n as u8); }
        else if n < 256 { out.push(0x81); out.push(n as u8); }
        else { out.push(0x82); out.push((n >> 8) as u8); out.push(n as u8); }
    }
    fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut o = vec![tag]; len(&mut o, body.len()); o.extend_from_slice(body); o
    }
    fn oid_enc(oid: &str) -> Vec<u8> {
        let parts: Vec<u32> = oid.split('.').filter_map(|x| x.parse().ok()).collect();
        let mut o = vec![(parts[0] * 40 + parts[1]) as u8];
        for &v in &parts[2..] {
            if v == 0 { o.push(0); continue; }
            let mut stack = vec![]; let mut x = v;
            while x > 0 { stack.push((x & 0x7f) as u8); x >>= 7; }
            for (i, b) in stack.iter().rev().enumerate() {
                o.push(if i + 1 < stack.len() { b | 0x80 } else { *b });
            }
        }
        o
    }
    fn oid_dec(body: &[u8]) -> String {
        if body.is_empty() { return String::new(); }
        let mut parts = vec![(body[0] / 40) as u32, (body[0] % 40) as u32];
        let mut cur: u32 = 0;
        for &b in &body[1..] {
            cur = (cur << 7) | (b & 0x7f) as u32;
            if b & 0x80 == 0 { parts.push(cur); cur = 0; }
        }
        parts.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(".")
    }
    fn read_tlv(data: &[u8], mut i: usize) -> Option<(u8, usize, usize)> {
        if i + 2 > data.len() { return None; }
        let tag = data[i]; let mut l = data[i + 1] as usize; let mut hdr = 2;
        if l & 0x80 != 0 {
            let nb = (l & 0x7f) as usize;
            if nb == 0 || nb > 3 || i + 2 + nb > data.len() { return None; }
            l = data[i+2..i+2+nb].iter().fold(0usize, |a, b| a * 256 + *b as usize);
            hdr = 2 + nb;
        }
        if i + hdr + l > data.len() { return None; }
        let _ = &mut i;
        Some((tag, i + hdr, l))
    }
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let mut out = std::collections::HashMap::new();
    let mut cur = base.to_string();
    for _ in 0..2000 {
        let mut vb = tlv(0x06, &oid_enc(&cur));
        vb.extend(tlv(0x05, &[]));
        // GETBULK 50/repetisi: walk 230 ONU x 6 kolom cara lama
        // 1.380 roundtrip GETNEXT, satu timeout membunuh poll.
        let mut pdu = tlv(0x02, &[0x2b]);
        pdu.extend(tlv(0x02, &[0])); pdu.extend(tlv(0x02, &[50]));
        pdu.extend(tlv(0x30, &tlv(0x30, &vb)));
        let mut msg = tlv(0x02, &[1]);
        msg.extend(tlv(0x04, community.as_bytes()));
        msg.extend(tlv(0xa5, &pdu)); // GETBULK
        let msg = tlv(0x30, &msg);
        let mut buf = [0u8; 65535];
        let mut got = None;
        for _ in 0..3 {
            sock.send_to(&msg, (host, port)).map_err(|e| e.to_string())?;
            if let Ok((n, _)) = sock.recv_from(&mut buf) { got = Some(n); break; }
        }
        let n = got.ok_or_else(|| "timeout SNMP".to_string())?;
        let data = &buf[..n];
        // Cari varbind: OID lalu nilai sesudahnya.
        let mut i = 0usize; let mut found: Vec<(String, String)> = Vec::new();
        while let Some((tag, start, l)) = read_tlv(data, i) {
            if tag == 0x06 {
                let oid = oid_dec(&data[start..start + l]);
                if let Some((vtag, vstart, vl)) = read_tlv(data, start + l) {
                    if oid.starts_with(&format!("{}.", base)) && vtag != 0x80 && vtag != 0x81 {
                        let body = &data[vstart..vstart + vl];
                        let val = if vtag == 0x04 {
                            // MAC bisa biner 6 byte.
                            if vl == 6 && body.iter().any(|b| *b < 9) {
                                body.iter().map(|b| format!("{:02X}", b))
                                    .collect::<Vec<_>>().join(":")
                            } else { String::from_utf8_lossy(body).trim().to_string() }
                        } else {
                            let neg = vl > 0 && body[0] & 0x80 != 0;
                            let mut v: i64 = if neg { -1 } else { 0 };
                            for &b in body { v = (v << 8) | b as i64; }
                            v.to_string()
                        };
                        found.push((oid, val));
                    }
                }
            }
            i = if matches!(tag, 0x30 | 0xa2) { start } else { start + l };
            if i >= data.len() { break; }
        }
        if found.is_empty() { break; }
        let last_oid = found.last().unwrap().0.clone();
        for (oid, val) in found {
            out.insert(oid[base.len() + 1..].to_string(), val);
        }
        if last_oid == cur { break; }
        cur = last_oid;
    }
    if out.is_empty() { Err(format!("walk {} kosong", base)) } else { Ok(out) }
}

/// Ringkasan area dari snapshot daftar yang sama dengan dashboard,
/// agar online area tidak beda dari angka dashboard.
fn area_summary_of(all: &[Value], crit: f64) -> Vec<Value> {
    let mut map: std::collections::BTreeMap<String,(i64,i64,i64)> = Default::default();
    for d in all {
        let tag = d["tag"].as_str().unwrap_or("");
        let area = if !tag.trim().is_empty() { tag.to_string() } else {
            let u = d["pppoe_username"].as_str().unwrap_or("").trim().trim_start_matches('@');
            match u.split('-').next() {
                Some(a) if a.len()>=2 && a.len()<=8
                    && a.chars().all(|c| c.is_ascii_alphanumeric()) && u.contains('-')
                    => format!("PPPoE {}", a.to_ascii_uppercase()),
                _ => "(belum ditag)".to_string(),
            }
        };
        let e = map.entry(area).or_default();
        e.0 += 1;
        if d["online"] == true { e.1 += 1; }
        if d["rx_power"].as_f64().map(|v| v <= crit).unwrap_or(false) { e.2 += 1; }
    }
    map.into_iter().map(|(tag,(total,online,rx_critical))| json!({
        "tag": tag, "total": total, "online": online,
        "offline": total-online, "rx_critical": rx_critical})).collect()
}

fn handle_api(state: &State, req: &Request) -> Response {
    // CSRF: mutasi dengan cookie sesi wajib Origin se-host bila
    // browser mengirim Origin (panel sendiri selalu se-host).
    if matches!(req.method.as_str(), "POST" | "PATCH" | "PUT" | "DELETE")
        && !session_cookie(req).is_empty() {
        if let Some(origin) = req.headers.get("origin") {
            let host = req.headers.get("host").map(|h| h.as_str()).unwrap_or("");
            let origin_host = origin.split("://").nth(1).unwrap_or("")
                .split('/').next().unwrap_or("");
            if !host.is_empty() && origin_host != host {
                return forbidden("Origin tidak cocok (CSRF)");
            }
        }
    }
    if req.method == "GET" && (req.path == "/" || req.path == "/panel") {
        let mut resp = Response::text(200, &panel::panel_html());
        resp.content_type = "text/html; charset=utf-8".into();
        return resp;
    }
    if req.path == "/api/health" {
        // ok selalu true selama proses hidup + port dengar (updater
        // tidak boleh rollback palsu saat migrasi latar memegang DB
        // sesaat); status DB dilaporkan terpisah tanpa memblokir.
        let db_status = match state.db.conn.try_lock() {
            Ok(c) => {
                let n: i64 = c.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
                    .unwrap_or(-1);
                if n >= 0 { "ok" } else { "error" }
            }
            Err(_) => "sibuk",
        };
        return Response::json(200, &json!({"ok": true, "service": "gobesnet-acs",
            "db": db_status}));
    }
    if let Some(resp) = handle_nbi(state, req) {
        return resp;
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
                    "acs_session={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
                    token, 7 * 24 * 3600,
                    if req.headers.get("x-forwarded-proto").map(|v| v.as_str()) == Some("https") { "; Secure" } else { "" })));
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
        if !me.via_token { state.db.touch_last_login(&me.username); }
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
                    "acs_session={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
                    token, 7 * 24 * 3600,
                    if req.headers.get("x-forwarded-proto").map(|v| v.as_str()) == Some("https") { "; Secure" } else { "" })));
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
                if target == me.username {
                    if let Some(role)=body["role"].as_str(){
                        if role != me.role {
                            return Response::json(400, &json!({"error": "tidak bisa mengubah peran akun sendiri"}));
                        }
                    }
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
                if target == me.username {
                    return Response::json(400, &json!({"error": "tidak bisa reset password akun sendiri dari menu Pengguna"}));
                }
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

    if req.path == "/api/update" && req.method == "POST" {
        if !me.is_admin() { return forbidden("update khusus admin"); }
        // JANGAN sudo dari service ini: unit memakai NoNewPrivileges=true
        // sehingga sudo setuid selalu gagal diam-diam (akar bug 03.30/03.32).
        // Panel cukup menulis file pemicu di folder data (boleh ditulis
        // service); unit systemd .path di STB yang memulai update.sh
        // sebagai root. Status/log ditulis update.sh dan dipolling panel.
        let data_dir = std::path::Path::new(&state.cfg.db_path)
            .parent().map(|d| d.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let trigger = data_dir.join("update-request");
        if trigger.exists() {
            return Response::json(409, &json!({"error":
                "update sudah antre/berjalan; tunggu statusnya selesai"}));
        }
        let tmp = data_dir.join("update-request.tmp");
        let write = std::fs::write(&tmp, format!("diminta {} oleh {}\n", db::now_unix(), actor))
            .and_then(|_| std::fs::rename(&tmp, &trigger));
        return match write {
            Ok(()) => {
                state.db.audit(&actor, "update_satu_klik", "", "");
                Response::json(202, &json!({"ok": true, "state": "antre",
                    "message": "Update antre. Status dan log tampil di panel ini."}))
            }
            Err(e) => Response::json(500, &json!({"error":
                format!("tidak bisa menulis pemicu update: {e}")})),
        };
    }
    if req.path == "/api/update/status" && req.method == "GET" {
        if !me.is_admin() { return forbidden("update khusus admin"); }
        let data_dir = std::path::Path::new(&state.cfg.db_path)
            .parent().map(|d| d.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let prefix = data_dir.parent().map(|d| d.to_path_buf()).unwrap_or(data_dir.clone());
        let status = std::fs::read_to_string(prefix.join("update-status.txt"))
            .unwrap_or_default();
        let mut state_name = "belum_pernah".to_string();
        let mut message = String::new();
        let mut updated = String::new();
        for line in status.lines() {
            if let Some(v) = line.strip_prefix("state=") { state_name = v.trim().into(); }
            if let Some(v) = line.strip_prefix("message=") { message = v.trim().into(); }
            if let Some(v) = line.strip_prefix("updated=") { updated = v.trim().into(); }
        }
        if data_dir.join("update-request").exists() && state_name != "berjalan" {
            state_name = "antre".into();
            if message.is_empty() { message = "menunggu unit update systemd".into(); }
        }
        // Baca ekor log saja (maks 64KB), bukan seluruh file yang
        // bisa membengkak bertahun-tahun.
        let log = {
            use std::io::{Read, Seek, SeekFrom};
            let mut buf = String::new();
            if let Ok(mut f) = std::fs::File::open(prefix.join("update.log")) {
                if let Ok(meta) = f.metadata() {
                    let start = meta.len().saturating_sub(65536);
                    let _ = f.seek(SeekFrom::Start(start));
                }
                let _ = f.read_to_string(&mut buf);
            }
            redact_secrets(&buf)
        };
        let tail: Vec<&str> = log.lines().rev().take(40).collect();
        return Response::json(200, &json!({"state": state_name,
            "message": message, "updated": updated,
            "log": tail.into_iter().rev().collect::<Vec<_>>().join("\n")}));
    }
    if req.path == "/api/settings" {
        if !me.is_admin() {
            return forbidden("pengaturan khusus admin");
        }
        if req.method == "GET" {
            let (att, crit) = state.db.rx_thresholds();
            let (a,t,h)=state.db.retention_settings();
            return Response::json(200, &json!({
                "rx_attention_db": att, "rx_critical_db": crit,
                "audit_retention_days":a,"task_retention_days":t,"device_stale_hours":h}));
        }
        if req.method == "PATCH" {
            // Parsial sejati: field absen mempertahankan nilai lama
            // (dulu PATCH retensi saja mereset ambang RX ke default),
            // field hadir tapi invalid = 400, validasi semua dulu.
            let body: Value = match serde_json::from_str(&req.body) {
                Ok(v) => v,
                Err(_) => return Response::json(400, &json!({"error": "JSON tidak valid"})),
            };
            let (cur_att, cur_crit) = state.db.rx_thresholds();
            let num = |k: &str, cur: f64| -> Result<f64, ()> {
                match body.get(k) {
                    None => Ok(cur),
                    Some(v) => v.as_f64().ok_or(()),
                }
            };
            let (att, crit) = match (num("rx_attention_db", cur_att),
                                     num("rx_critical_db", cur_crit)) {
                (Ok(a), Ok(c)) => (a, c),
                _ => return Response::json(400, &json!({"error": "ambang RX harus angka"})),
            };
            if !(-40.0..=-10.0).contains(&att) || !(-40.0..=-10.0).contains(&crit)
                || crit > att {
                return Response::json(400, &json!({
                    "error": "ambang RX harus -40..-10 dan kritis <= perhatian"}));
            }
            let (da,dt,dh)=state.db.retention_settings();
            let int = |k: &str, cur: i64| -> Result<i64, ()> {
                match body.get(k) {
                    None => Ok(cur),
                    Some(v) => v.as_i64().ok_or(()),
                }
            };
            let (a, t, h) = match (int("audit_retention_days", da),
                                   int("task_retention_days", dt),
                                   int("device_stale_hours", dh)) {
                (Ok(a), Ok(t), Ok(h)) => (a, t, h),
                _ => return Response::json(400, &json!({"error": "retensi harus angka bulat"})),
            };
            if !(7..=365).contains(&a) || !(3..=365).contains(&t) || !(1..=720).contains(&h) {
                return Response::json(400, &json!({"error": "retensi di luar rentang"}));
            }
            if state.db.set_rx_thresholds(att, crit) && state.db.set_retention_settings(a,t,h) {
                state.db.audit(&actor, "rx_thresholds", "",
                               &format!("perhatian {} kritis {}", att, crit));
                return Response::json(200, &json!({"ok": true,
                    "rx_attention_db": att, "rx_critical_db": crit,"audit_retention_days":a,"task_retention_days":t,"device_stale_hours":h}));
            }
            return Response::json(400, &json!({
                "error": "ambang RX harus -40..-10 dan kritis <= perhatian"}));
        }
    }
    if req.path == "/api/settings/prune" && req.method == "POST" {
        if !me.is_admin() { return forbidden("pruning khusus admin"); }
        let r=state.db.prune(); state.db.audit(&actor,"db_prune","","manual"); return Response::json(200,&r);
    }
    if req.path == "/api/olt-devices/sync" && req.method=="POST" {
        if !me.is_admin() { return forbidden("sinkron OLT khusus admin"); }
        let id:i64=query_param(&req.query,"id").parse().unwrap_or(0);
        let target = if id>0 { state.db.olt_snmp_by_id(id).map(|(h,p,c)|(id,h,p,c)) }
            else { state.db.olt_snmp_devices().into_iter().next() };
        return match target {
            Some((oid,host,port,community)) => match olt_poll_once(&state,oid,&host,port,&community) {
                Ok((total,matched)) => { state.db.audit(&actor,"olt_sync","",&format!("{} ONU, {} cocok",total,matched));
                    Response::json(200,&json!({"ok":true,"total":total,"matched":matched,"olt_devices":state.db.list_olt_devices()})) }
                Err(e) => { state.db.save_olt_poll(oid,&[],&e);
                    Response::json(502,&json!({"ok":false,"error":format!("SNMP gagal: {} (cek host/community/NAT MikroTik)",e)})) }
            },
            None => Response::json(400,&json!({"ok":false,"error":"belum ada device OLT dengan community; tambah lewat + Tambah Device OLT"})),
        };
    }
    if req.path == "/api/olt-devices/test" && req.method=="POST" {
        // Test SNMP satu klik: coba host tersimpan + fallback, ukur
        // latensi, tampilkan sysDescr/uptime/nama atau error per host.
        if !me.is_admin() { return forbidden("test SNMP khusus admin"); }
        let id:i64=query_param(&req.query,"id").parse().unwrap_or(0);
        let target = if id>0 { state.db.olt_snmp_by_id(id).map(|(h,p,c)|(id,h,p,c)) }
            else { state.db.olt_snmp_devices().into_iter().next() };
        return match target {
            Some((oid,host,port,community)) => {
                let mut hosts=vec![host.clone()];
                for h in ["192.168.200.2","10.243.48.8"] { if !hosts.iter().any(|x|x==h){hosts.push(h.into());} }
                let mut attempts=Vec::new(); let mut found=None;
                for h in &hosts {
                    let t0=std::time::Instant::now();
                    match snmp_get(h,port,&community,&["1.3.6.1.2.1.1.1.0","1.3.6.1.2.1.1.3.0","1.3.6.1.2.1.1.5.0"]) {
                        Some(vals)=>{
                            let ms=t0.elapsed().as_millis() as i64;
                            let ticks:i64=vals.get(1).and_then(|v|v.parse().ok()).unwrap_or(0);
                            attempts.push(json!({"host":h,"ok":true,"latency_ms":ms}));
                            state.db.save_olt_system(oid,vals.first().map(|x|x.as_str()).unwrap_or(""),
                                vals.get(2).map(|x|x.as_str()).unwrap_or(""),ticks/100,ms);
                            if h!=&host { state.db.set_olt_host(oid,h); }
                            found=Some(json!({"host":h,"latency_ms":ms,
                                "sys_descr":vals.first().cloned().unwrap_or_default(),
                                "sys_uptime_sec":ticks/100,
                                "sys_name":vals.get(2).cloned().unwrap_or_default()}));
                            break;
                        }
                        None=>attempts.push(json!({"host":h,"ok":false,
                            "error":"timeout/tidak menjawab SNMP (cek community/NAT UDP 161/ACL)"})),
                    }
                }
                state.db.audit(&actor,"olt_snmp_test","",&format!("id {} {}",oid,if found.is_some(){"ok"}else{"gagal"}));
                match found {
                    Some(f)=>Response::json(200,&json!({"ok":true,"result":f,"attempts":attempts})),
                    None=>Response::json(502,&json!({"ok":false,"attempts":attempts,
                        "error":"Semua host timeout SNMP. Cek: SNMP aktif di OLT, community benar, MikroTik meneruskan UDP 161 dari STB ACS .52, ACL OLT."})),
                }
            }
            None=>Response::json(400,&json!({"ok":false,"error":"belum ada device OLT dengan community"})),
        };
    }
    if req.method=="GET" && req.path=="/api/olt-devices/backup" {
        // Backup konfigurasi SmartOLT (tanpa community) + snapshot
        // PON/ONU/interface/histori, untuk restore/audit manual.
        if !me.is_admin() { return forbidden("backup OLT khusus admin"); }
        let id:i64=query_param(&req.query,"id").parse().unwrap_or(0);
        let devs=state.db.list_olt_devices();
        let sel:Vec<Value>=devs.into_iter().filter(|o|id<=0||o["id"].as_i64()==Some(id)).collect();
        if sel.is_empty() { return Response::json(404,&json!({"error":"device OLT tidak ditemukan"})); }
        state.db.audit(&actor,"olt_backup","",&id.to_string());
        let body=json!({"app":"ACS Gobes Net SmartOLT","exported_at":crate::db::now_unix(),
            "note":"Community SNMP sengaja tidak ikut backup; isi ulang manual saat restore.",
            "olt_devices":sel});
        return Response::download("application/json","smartolt-backup.json",
            serde_json::to_vec_pretty(&body).unwrap_or_default());
    }
    if req.method=="GET" && req.path=="/api/olt-devices/export.csv" {
        if !me.is_admin() { return forbidden("export OLT khusus admin"); }
        let id:i64=query_param(&req.query,"id").parse().unwrap_or(0);
        let mut csv=String::from("olt,pon,onu,serial,mac,pelanggan,pppoe,status,rx_dbm,tx_dbm,jarak_olt_m,odp,jarak_odp_m,terdaftar\n");
        let esc=|v:&str| format!("\"{}\"",v.replace('"',"\"\""));
        for o in state.db.list_olt_devices() {
            if id>0 && o["id"].as_i64()!=Some(id) { continue; }
            for u in o["onus"].as_array().cloned().unwrap_or_default() {
                csv.push_str(&format!("{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                    esc(o["name"].as_str().unwrap_or("")),u["port"],
                    esc(u["name"].as_str().unwrap_or("")),esc(u["serial"].as_str().unwrap_or("")),
                    esc(u["mac"].as_str().unwrap_or("")),esc(u["customer"].as_str().unwrap_or("")),
                    esc(u["pppoe_username"].as_str().unwrap_or("")),esc(u["status"].as_str().unwrap_or("")),
                    u["rx_power"].as_f64().map(|v|v.to_string()).unwrap_or_default(),
                    u["tx_power"].as_f64().map(|v|v.to_string()).unwrap_or_default(),
                    u["distance_olt_m"].as_i64().map(|v|v.to_string()).unwrap_or_default(),
                    esc(u["odp"].as_str().unwrap_or("")),
                    u["distance_odp_m"].as_i64().map(|v|v.to_string()).unwrap_or_default(),
                    if u["registered"]==true{"ya"}else{"belum"}));
            }
        }
        state.db.audit(&actor,"olt_export_csv","",&id.to_string());
        return Response::download("text/csv; charset=utf-8","smartolt-onu.csv",csv.into_bytes());
    }
    if req.path == "/api/olt-devices" {
        if req.method=="GET" { return Response::json(200,&json!(state.db.list_olt_devices())); }
        if !me.is_admin() { return forbidden("kelola OLT khusus admin"); }
        if req.method=="POST" {
            let body:Value=serde_json::from_str(&req.body).unwrap_or_else(|_|json!({}));
            let ok=state.db.upsert_olt_device(body["id"].as_i64().unwrap_or(0),body["name"].as_str().unwrap_or(""),body["model"].as_str().unwrap_or(""),body["host"].as_str().unwrap_or(""),body["port"].as_i64().unwrap_or(161),body["community"].as_str().unwrap_or(""),body["location"].as_str().unwrap_or(""),body["enabled"].as_bool().unwrap_or(true),body["pon_capacity"].as_i64().unwrap_or(64));
            if ok {state.db.audit(&actor,"olt_device_upsert","",body["name"].as_str().unwrap_or(""));}
            return Response::json(if ok{200}else{400},&json!({"ok":ok,"error":if ok{Value::Null}else{json!("nama/host/port OLT tidak valid")}}));
        }
        if req.method=="DELETE" {
            let id:i64=query_param(&req.query,"id").parse().unwrap_or(0);
            let ok=state.db.delete_olt_device(id);
            if ok {state.db.audit(&actor,"olt_device_delete","",&id.to_string());}
            return Response::json(if ok{200}else{404},
                &json!({"ok":ok,"error":if ok{Value::Null}else{json!("device OLT tidak ditemukan")}}));
        }
    }
    if req.path == "/api/odp" {
        if req.method == "GET" {
            return Response::json(200, &json!(state.db.list_odp()));
        }
        if req.method == "POST" {
            if !me.is_admin() { return forbidden("kelola ODP khusus admin"); }
            let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
            let ok = state.db.upsert_odp(
                body["name"].as_str().unwrap_or(""),
                body["latitude"].as_f64(), body["longitude"].as_f64(),
                body["tag"].as_str().unwrap_or(""),
                body["ports"].as_i64().unwrap_or(0));
            if ok { state.db.audit(&actor, "odp_upsert", "", body["name"].as_str().unwrap_or("")); }
            return Response::json(if ok {200} else {400},
                &json!({"ok": ok, "error": if ok {Value::Null} else {json!("nama/koordinat/jumlah port ODP tidak valid (port 0-256)")}}));
        }
        if req.method == "DELETE" {
            if !me.is_admin() { return forbidden("kelola ODP khusus admin"); }
            let name = query_param(&req.query, "name");
            let ok = state.db.delete_odp(&name);
            if ok { state.db.audit(&actor, "odp_delete", "", &name); }
            return Response::json(if ok{200}else{404},
                &json!({"ok": ok, "error": if ok{Value::Null}else{json!("ODP tidak ditemukan")}}));
        }
    }
    if req.method == "POST" && req.path == "/api/unconfigured/delete" {
        // Hapus data Unconfigured dari ACS saja (tandai satu-satu /
        // hapus semua sesuai sebab): admin saja, server menghitung
        // ulang siapa yang benar-benar Unconfigured sehingga modem
        // lengkap/terpairing tidak ikut terhapus walau serialnya
        // dikirim. Modem fisik tidak disentuh/tidak direset; modem
        // yang masih mengarah ke ACS ini inform lagi dan muncul
        // kembali sebagai data baru.
        if !me.is_admin() { return forbidden("hapus data Unconfigured khusus admin"); }
        let body: Value = serde_json::from_str(&req.body).unwrap_or_else(|_| json!({}));
        let reason = body["reason"].as_str().unwrap_or("semua");
        let unconf: Vec<String> = state.db.list_devices("").into_iter()
            .filter(|d| {
                let inc = d["incomplete"].as_bool() == Some(true);
                let bill = d["billing_customer_id"].as_str()
                    .map(|x| x.trim().is_empty()).unwrap_or(true);
                // Pengaman armada: modem online data LENGKAP tidak
                // pernah terhapus lewat Unconfigured walau belum
                // pairing Billing (sebab "semua"/"billing" dulu
                // menghapus 227 modem sekaligus, RX tinggal 4).
                let online = d["online"].as_bool() == Some(true);
                match reason {
                    "incomplete" => inc,
                    "billing" => bill && !online,
                    "both" => inc && bill,
                    _ => inc || (bill && !online),
                }
            })
            .filter_map(|d| d["serial"].as_str().map(|x| x.to_string()))
            .collect();
        let targets: Vec<String> = if body["all"].as_bool() == Some(true) {
            unconf.clone()
        } else {
            let want: std::collections::HashSet<String> = body["serials"].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|v| v.to_string()))
                    .collect())
                .unwrap_or_default();
            unconf.iter().filter(|x| want.contains(*x)).cloned().collect()
        };
        if targets.is_empty() {
            return Response::json(400, &json!({"ok": false,
                "error": "tidak ada data Unconfigured yang ditandai untuk dihapus"}));
        }
        let deleted = state.db.delete_devices(&targets);
        state.db.audit(&actor, "unconfigured_delete", "",
            &format!("{} data ACS dihapus (sebab {}, modem tidak disentuh)",
                     deleted, reason));
        return Response::json(200, &json!({"ok": true, "deleted": deleted,
            "remaining_unconfigured": unconf.len() - deleted}));
    }
    if req.method == "GET" && req.path == "/api/audit" {
        if !me.is_admin() { return forbidden("log audit khusus admin"); }
        let limit=query_param(&req.query,"limit").parse().unwrap_or(200); let kind=query_param(&req.query,"kind"); let q=query_param(&req.query,"q"); return Response::json(200, &json!(state.db.audit_list_filtered(limit,if kind.is_empty(){"semua"}else{&kind},&q)));
    }
    if req.method == "GET" && req.path == "/api/dashboard" {
        // Satu snapshot: angka header dan daftar dari data yang sama,
        // tidak sinkron-sesaat antar dua permintaan terpisah.
        let q = query_param(&req.query, "q");
        // Satu kali list_devices (dulu dua kali + N+1 = search timeout):
        // saring pencarian di memori dari snapshot yang sama.
        let all: Vec<Value> = state.db.list_devices("").into_iter()
            .filter(|d| me.area_allowed(d["tag"].as_str().unwrap_or(""))).collect();
        let ql = q.trim().to_ascii_lowercase();
        let devices: Vec<Value> = if ql.is_empty() { all.clone() } else {
            let norm = |t: &str| t.to_ascii_lowercase()
                .replace(['-', '_', '@', '.'], " ");
            let tokens: Vec<String> = norm(&ql).split_whitespace()
                .map(|x| x.to_string()).collect();
            all.iter().filter(|d| {
                let vo = (ql == "voucher" || ql == "voc") && d["ssids"].as_array()
                    .map(|a| a.iter().any(|x| x["ssid"].as_str().unwrap_or("")
                        .to_ascii_lowercase().contains("vo"))).unwrap_or(false);
                if vo { return true; }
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
                !tokens.is_empty() && tokens.iter().all(|t| hay.contains(t.as_str()))
            }).cloned().collect()
        };
        let online = all.iter().filter(|d| d["online"] == true).count();
        let (rx_att, rx_crit) = state.db.rx_thresholds();
        let now = crate::db::now_unix();
        let seen_24h = all.iter().filter(|d|
            now - d["last_inform"].as_i64().unwrap_or(0) <= 86400).count();
        let rx_critical = all.iter()
            .filter(|d| d["rx_power"].as_f64().map(|v| v <= rx_crit).unwrap_or(false)).count();
        let rx_attention = all.iter()
            .filter(|d| d["rx_power"].as_f64().map(|v| v <= rx_att).unwrap_or(false)).count();
        let rx_readable = all.iter().filter(|d| d["rx_power"].as_f64().is_some()).count();
        let cluster = if me.restricted() { 0 } else {
            let mut times: Vec<i64> = all.iter()
                .filter(|d| d["online"] != true
                    && d["created_at"].as_i64().unwrap_or(0) < now - 3600)
                .filter_map(|d| d["last_inform"].as_i64()).collect();
            times.sort();
            let mut best = 0usize;
            for (i,t) in times.iter().enumerate() {
                best = best.max(times[i..].iter().take_while(|x| **x - t <= 1800).count());
            }
            if best >= 5 { best as i64 } else { 0 }
        };
        let allowed_serials: std::collections::HashSet<String> = all.iter()
            .filter_map(|d| d["serial"].as_str().map(|x| x.to_string())).collect();
        let failed_tasks: Vec<Value> = state.db.tasks_global(30).into_iter()
            .filter(|t| t["status"] == "failed"
                && allowed_serials.contains(t["serial"].as_str().unwrap_or("")))
            .take(10).collect();
        let counts = state.db.db_counts();
        let retention = state.db.retention_settings();
        return Response::json(200, &json!({
            "system": system_info(),
            "olt": olt_info_state(&state), "olt_devices": state.db.list_olt_devices(),
            "failed_tasks": failed_tasks, "inform_trend": state.db.inform_trend_24h(), "inform_log_since": state.db.inform_log_since(),
            "cwmp_port": state.cfg.cwmp_port, "api_port": state.cfg.api_port,
            "refresh_interval_min": state.cfg.refresh_interval_min,
            "audit_retention_days": retention.0,
            "task_retention_days": retention.1,
            "device_stale_hours": retention.2,
            "audit_rows": counts["audit_rows"],
            "task_rows": counts["task_rows"],
            "db_size_mb": counts["db_size_mb"],
            "stats": {"total": all.len(), "online": online,
                      "offline": all.len() - online, "rx_critical": rx_critical,
                      "rx_attention": rx_attention,
                      "rx_readable": rx_readable, "rx_unknown": all.len()-rx_readable,
                "rx_attention_db": rx_att, "rx_critical_db": rx_crit,
                "seen_24h": seen_24h, "offline_cluster": cluster},
            "area_summary": area_summary_of(&all, rx_crit),
            "devices": devices, "all_devices": if ql.is_empty() { Value::Null } else { json!(all) },
        }));
    }
    if req.method == "GET" && req.path == "/api/stats" {
        if me.restricted() {
            let devices: Vec<Value> = state.db.list_devices("").into_iter()
                .filter(|d| me.area_allowed(d["tag"].as_str().unwrap_or(""))).collect();
            let online = devices.iter().filter(|d| d["online"] == true).count();
            let (rx_att, rx_crit) = state.db.rx_thresholds();
            let now = crate::db::now_unix();
            let seen_24h = devices.iter().filter(|d|
                now - d["last_inform"].as_i64().unwrap_or(0) <= 86400).count();
            let rx_critical = devices.iter()
                .filter(|d| d["rx_power"].as_f64().map(|v| v <= rx_crit).unwrap_or(false)).count();
            let rx_attention = devices.iter()
                .filter(|d| d["rx_power"].as_f64().map(|v| v <= rx_att).unwrap_or(false)).count();
            return Response::json(200, &json!({
                "total": devices.len(), "online": online,
                "offline": devices.len() - online, "rx_critical": rx_critical,
                "rx_attention": rx_attention,
                "rx_attention_db": rx_att, "rx_critical_db": rx_crit,
                "seen_24h": seen_24h, "offline_cluster": 0, "tasks_open": 0,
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
        let rows: Vec<Value> = state.db.area_summary().into_iter()
            .filter(|r| !me.restricted()
                || me.areas.iter().any(|a| Some(a.as_str()) == r["tag"].as_str()))
            .collect();
        return Response::json(200, &Value::Array(rows));
    }
    if req.method == "GET" && req.path == "/api/daily-report" {
        // User terbatas area tidak melihat modem area lain di laporan.
        if me.restricted() && !me.is_admin() {
            let mut r = state.db.daily_report();
            for k in ["offline_lama", "rx_kritis", "modem_baru_24jam"] {
                if let Some(a) = r[k].as_array() {
                    r[k] = Value::Array(a.iter()
                        .filter(|d| me.area_allowed(d["tag"].as_str().unwrap_or("")))
                        .cloned().collect());
                }
            }
            if let Some(a) = r["per_area"].as_array() {
                r["per_area"] = Value::Array(a.iter()
                    .filter(|x| me.areas.iter()
                        .any(|ar| Some(ar.as_str()) == x["tag"].as_str()))
                    .cloned().collect());
            }
            return Response::json(200, &r);
        }
        return Response::json(200, &state.db.daily_report());
    }
    if req.method == "GET" && req.path == "/api/firmware-summary" {
        if me.restricted() && !me.is_admin() {
            // Hitung hanya modem area tugasnya.
            let mut map: std::collections::BTreeMap<(String,String),i64> = Default::default();
            for d in state.db.list_devices("") {
                if me.area_allowed(d["tag"].as_str().unwrap_or("")) {
                    *map.entry((d["model"].as_str().unwrap_or("-").to_string(),
                                d["firmware"].as_str().unwrap_or("-").to_string()))
                        .or_default() += 1;
                }
            }
            let rows: Vec<Value> = map.into_iter().map(|((m,f),n)|
                json!({"product_class": m, "model": m, "firmware": f, "count": n}))
                .collect();
            return Response::json(200, &Value::Array(rows));
        }
        return Response::json(200, &Value::Array(state.db.firmware_summary()));
    }
    if req.method == "POST" && req.path == "/api/summon-incomplete" {
        if !me.can_write_devices() {
            return forbidden("peran viewer hanya bisa melihat");
        }
        if me.restricted() {
            return forbidden("summon semua hanya untuk akun tanpa batas area");
        }
        let (made, total, already) = state.db.summon_incomplete(&actor);
        state.db.audit(&actor, "summon_incomplete", "",
            &format!("{} dari {} modem belum lengkap diantrekan, {} sudah antre", made, total, already));
        return Response::json(201, &json!({"ok": true, "queued": made,
            "total_incomplete": total, "already_queued": already}));
    }
    if req.method == "GET" && req.path == "/api/tasks" {
        let limit: i64 = query_param(&req.query, "limit").parse().unwrap_or(100);
        let tasks: Vec<Value> = state.db.tasks_global_filtered(limit,&query_param(&req.query,"q"),&query_param(&req.query,"status"),&query_param(&req.query,"kind")).into_iter()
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
            // Cegah formula injection saat CSV dibuka di spreadsheet:
            // sel diawali = + - @ diberi awalan apostrof.
            let t = if matches!(v, Value::String(_))
                && t.starts_with(['=', '+', '-', '@']) {
                format!("'{}", t)
            } else { t };
            format!("\"{}\"", t.replace('"', "\"\""))
        };
        let mut csv = String::from(
            "serial,model,nama,pppoe,status,rx_db,semua_ssid,device_wifi,terakhir_inform\r\n");
        for d in state.db.list_devices("") {
            let ssids = d["ssids"].as_array().cloned().unwrap_or_default();
            let semua_ssid = ssids.iter().map(|x| format!("{}: {}",
                x["label"].as_str().unwrap_or("SSID"), x["ssid"].as_str().unwrap_or("")))
                .collect::<Vec<_>>().join(" | ");
            csv.push_str(&[
                esc(&d["serial"]), esc(&d["product_class"]), esc(&d["name"]),
                esc(&d["pppoe_username"]),
                esc(&json!(if d["online"].as_bool() == Some(true) { "online" } else { "offline" })),
                esc(&d["rx_power"]), esc(&json!(semua_ssid)),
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
            let coord = |k: &str| -> Option<Option<f64>> {
                if body.get(k).is_none() { None }
                else if body[k].is_null() { Some(None) }
                else { body[k].as_f64().map(Some) }
            };
            let (la, lo) = (coord("latitude"), coord("longitude"));
            let coord_ok = la.flatten().map(|x| (-90.0..=90.0).contains(&x)).unwrap_or(true)
                && lo.flatten().map(|x| (-180.0..=180.0).contains(&x)).unwrap_or(true)
                && (la.is_none() || lo.is_none() || la.flatten().is_some() == lo.flatten().is_some());
            let text_ok = ["name","tag","billing_customer_id","odp"].iter()
                .all(|k| body[*k].as_str().map(|s| s.len() <= 120).unwrap_or(body.get(*k).is_none() || body[*k].is_null()));
            if !coord_ok || !text_ok {
                return Response::json(400, &json!({"error": "koordinat/teks tidak valid (lat -90..90, lng -180..180, teks maks 120)"}));
            }
            let ok = state.db.update_device_meta_full(
                &serial,
                body["name"].as_str(),
                body["tag"].as_str(),
                body["billing_customer_id"].as_str(),
                coord("latitude"), coord("longitude"), body["odp"].as_str(),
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
                "set_wifi_password" => body["password"].as_str().map(|s| (8..=63).contains(&s.len())).unwrap_or(false),
                "set_pppoe" => body["username"].as_str().map(|s| !s.trim().is_empty() && s.len()<=128).unwrap_or(false),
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
            if kind == "summon" {
                state.db.cleanup_duplicate_tasks(&serial);
                let (pc, mf, _) = state.db.device_profile_name(&serial).unwrap_or_default();
                let profile = vendor::profile_for(&pc, &mf);
                let made = state.db.create_summon_groups(
                    &serial, profile, &pc, state.cfg.summon_optical, &actor);
                state.db.audit(&actor, "task_summon", &serial,
                               &format!("{} kelompok summon", made));
                spawn_connection_request(state, &serial);
                let pending = state.db.open_summon_count(&serial);
                return Response::json(201, &json!({
                    "ok": true, "task_id": made, "kind": kind, "groups": made,
                    "pending": pending}));
            }
            match state.db.create_task(&serial, kind, &body, &actor) {
                Ok(id) => {
                    state.db.audit(&actor, &format!("task_{}", kind), &serial, &format!("tugas #{}", id));
                    spawn_connection_request(state, &serial);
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

/// Sensor kredensial dari log update sebelum tampil panel: baris
/// ACS_ADMIN_PASSWORD=.../ACS_API_TOKEN=.../password=... jangan bocor.
fn redact_secrets(log: &str) -> String {
    log.lines().map(|line| {
        let mut out = line.to_string();
        for key in ["ACS_ADMIN_PASSWORD=", "ACS_API_TOKEN=", "ACS_NEW_PASSWORD=",
                    "ACS_OLT_COMMUNITY=", "password=", "Password="] {
            if let Some(pos) = out.find(key) {
                let end = out[pos + key.len()..].find(|c: char| c.is_whitespace() || c == '\'' || c == '"')
                    .map(|i| pos + key.len() + i).unwrap_or(out.len());
                out.replace_range(pos + key.len()..end, "***");
            }
        }
        out
    }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod cr_tests {
    use std::io::{Read as _, Write as _};

    #[test]
    fn cr_chunked_digest_kandidat_kedua() {
        // Mock modem: 401 chunked + Basic+Digest, kandidat pertama
        // ditolak (nonce berputar), kandidat kedua diterima. Body
        // chunked yang tidak dikonsumsi membuat uji ini gagal.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let mut seen = String::new();
            let mut replies = vec![
                "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nWWW-Authenticate: Digest realm=\"Huawei\", nonce=\"n1\", qop=\"auth\", algorithm=MD5\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
                "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"Huawei\", nonce=\"n2\", qop=\"auth\", algorithm=MD5\r\nContent-Length: 0\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
            ].into_iter();
            loop {
                let n = sock.read(&mut buf).unwrap();
                if n == 0 { break; }
                seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                while seen.contains("\r\n\r\n") {
                    let pos = seen.find("\r\n\r\n").unwrap() + 4;
                    seen.drain(..pos);
                    match replies.next() {
                        Some(r) => { sock.write_all(r.as_bytes()).unwrap(); }
                        None => return,
                    }
                }
            }
        });
        let url = format!("http://127.0.0.1:{}/cr?x=1", port);
        let cands = vec![("salah".to_string(), "salah".to_string()),
                         ("benar".to_string(), "benar".to_string())];
        std::env::set_var("ACS_CR_ALLOW_LOOPBACK", "1");
        assert_eq!(super::connection_request(&url, &cands).unwrap(), 200);
        server.join().unwrap();
        assert_eq!(super::cr_url_with_host("http://192.168.1.1:7547/cr", "10.10.0.5").unwrap(),
                   "http://10.10.0.5:7547/cr");
        assert!(super::cr_url_with_host("http://192.168.1.1/cr", "").is_none());
    }

    #[test]
    fn digest_field_qop_koma_dalam_kutip() {
        let h = "WWW-Authenticate: Digest realm=\"Huawei\", nonce=\"abc\", qop=\"auth,auth-int\", opaque=\"xyz\", algorithm=MD5-sess";
        assert_eq!(super::digest_field(h, "realm"), "Huawei");
        assert_eq!(super::digest_field(h, "qop"), "auth,auth-int");
        assert_eq!(super::digest_field(h, "opaque"), "xyz");
        assert_eq!(super::digest_field(h, "algorithm"), "MD5-sess");
    }
}
