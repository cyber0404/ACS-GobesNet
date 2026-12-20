//! Klien API RouterOS murni Rust (0.3.5), tanpa crate tambahan.
//! Protokol biner API MikroTik port 8728 bekerja di RouterOS 6 dan 7:
//! - Login baru (ROS >= 6.43 / ROS 7): /login =name= =password=
//! - Login lama: /login -> =ret=<challenge>, balas MD5(0x00+password+challenge)
//! Port 8729 (api-ssl/TLS) belum didukung; UI menyuruh memakai 8728
//! dengan pembatasan alamat sumber ACS di /ip service api.
//! Kata sandi tidak pernah masuk log/error/audit.

use crate::db::{
    now_ms, now_ts, wib_day, wib_hhmm, Db, InterfaceSnapshot, MikrotikRecord, PollSnapshot,
    UserSnapshot,
};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type Row = HashMap<String, String>;

fn encode_length(len: usize, out: &mut Vec<u8>) {
    if len < 0x80 {
        out.push(len as u8);
    } else if len < 0x4000 {
        let v = (len as u16) | 0x8000;
        out.extend_from_slice(&v.to_be_bytes());
    } else if len < 0x200000 {
        let v = (len as u32) | 0xC00000;
        out.extend_from_slice(&v.to_be_bytes()[1..]);
    } else if len < 0x10000000 {
        let v = (len as u32) | 0xE0000000;
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        out.push(0xF0);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
}
fn encode_word(word: &str, out: &mut Vec<u8>) {
    encode_length(word.len(), out);
    out.extend_from_slice(word.as_bytes());
}
fn encode_sentence(words: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for w in words {
        encode_word(w, &mut out);
    }
    out.push(0);
    out
}

struct ApiClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl ApiClient {
    fn connect(host: &str, port: u16) -> Result<Self, String> {
        if port == 8729 {
            return Err("Port 8729 (api-ssl/TLS) belum didukung. Pakai port API 8728 dan batasi alamat sumbernya ke IP ACS di MikroTik (IP > Services > api > Available From).".into());
        }
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|_| format!("Alamat MikroTik {host} tidak bisa dikenali (cek IP/host)"))?
            .next()
            .ok_or_else(|| format!("Alamat MikroTik {host} tidak bisa dikenali"))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
            .map_err(|e| format!("Tidak bisa terhubung ke MikroTik {host}:{port} ({e}). Cek IP, port API 8728 aktif, dan izin sumber ACS."))?;
        stream.set_read_timeout(Some(Duration::from_secs(8))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(8))).ok();
        stream.set_nodelay(true).ok();
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        Ok(Self { reader: BufReader::new(stream), writer })
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), String> {
        self.reader.read_exact(buf)
            .map_err(|e| format!("Koneksi API MikroTik terputus saat membaca ({e})"))
    }
    fn read_length(&mut self) -> Result<usize, String> {
        let mut first = [0u8; 1];
        self.read_exact(&mut first)?;
        let b = first[0];
        if b & 0x80 == 0 {
            Ok(b as usize)
        } else if b & 0xC0 == 0x80 {
            let mut rest = [0u8; 1];
            self.read_exact(&mut rest)?;
            Ok((((b & 0x3F) as usize) << 8) | rest[0] as usize)
        } else if b & 0xE0 == 0xC0 {
            let mut rest = [0u8; 2];
            self.read_exact(&mut rest)?;
            Ok((((b & 0x1F) as usize) << 16) | ((rest[0] as usize) << 8) | rest[1] as usize)
        } else if b & 0xF0 == 0xE0 {
            let mut rest = [0u8; 3];
            self.read_exact(&mut rest)?;
            Ok((((b & 0x0F) as usize) << 24)
                | ((rest[0] as usize) << 16)
                | ((rest[1] as usize) << 8)
                | rest[2] as usize)
        } else {
            let mut rest = [0u8; 4];
            self.read_exact(&mut rest)?;
            Ok(u32::from_be_bytes(rest) as usize)
        }
    }
    fn read_sentence(&mut self) -> Result<Vec<String>, String> {
        let mut words = Vec::new();
        loop {
            let len = self.read_length()?;
            if len == 0 {
                return Ok(words);
            }
            if len > 4 * 1024 * 1024 {
                return Err("Balasan API MikroTik terlalu besar/tidak wajar".into());
            }
            let mut buf = vec![0u8; len];
            self.read_exact(&mut buf)?;
            words.push(String::from_utf8_lossy(&buf).into_owned());
        }
    }
    fn send(&mut self, words: &[String]) -> Result<(), String> {
        self.writer.write_all(&encode_sentence(words))
            .map_err(|e| format!("Gagal mengirim perintah ke MikroTik ({e})"))
    }

    /// Jalankan satu perintah, kembalikan baris !re. !trap = error jujur.
    fn command(&mut self, words: &[&str]) -> Result<Vec<Row>, String> {
        let owned: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        self.send(&owned)?;
        let mut rows = Vec::new();
        loop {
            let sentence = self.read_sentence()?;
            if sentence.is_empty() {
                continue;
            }
            match sentence[0].as_str() {
                "!re" => rows.push(parse_row(&sentence[1..])),
                "!done" => {
                    let extra = parse_row(&sentence[1..]);
                    if !extra.is_empty() {
                        rows.push(extra);
                    }
                    return Ok(rows);
                }
                "!trap" | "!fatal" => {
                    let row = parse_row(&sentence[1..]);
                    let msg = row.get("message").cloned().unwrap_or_else(|| "perintah ditolak router".into());
                    return Err(format!("MikroTik menolak perintah: {msg}"));
                }
                _ => {}
            }
        }
    }

    fn login(&mut self, username: &str, password: &str) -> Result<(), String> {
        // Cara baru dulu (ROS 6.43+ dan ROS 7).
        match self.command(&["/login", &format!("=name={username}"), &format!("=password={password}")]) {
            Ok(rows) => {
                // Router lama membalas !done =ret=<challenge> tanpa login.
                if let Some(ret) = rows.iter().find_map(|r| r.get("ret").cloned()) {
                    return self.login_legacy(username, password, &ret);
                }
                Ok(())
            }
            Err(e) => {
                // Sebagian ROS lama menolak login cara baru; coba cara lama.
                if e.contains("menolak") {
                    match self.command(&["/login"]) {
                        Ok(rows) => {
                            if let Some(ret) = rows.iter().find_map(|r| r.get("ret").cloned()) {
                                return self.login_legacy(username, password, &ret);
                            }
                            Err("Login MikroTik gagal: username/password salah atau user tidak punya izin api".into())
                        }
                        Err(_) => Err("Login MikroTik gagal: username/password salah atau user tidak punya izin api".into()),
                    }
                } else {
                    Err(e)
                }
            }
        }
    }
    fn login_legacy(&mut self, username: &str, password: &str, challenge_hex: &str) -> Result<(), String> {
        let challenge = hex_decode(challenge_hex)
            .ok_or_else(|| "Challenge login MikroTik tidak terbaca".to_string())?;
        let mut input = vec![0u8];
        input.extend_from_slice(password.as_bytes());
        input.extend_from_slice(&challenge);
        let digest = md5::compute(&input).0;
        let response = format!("00{}", hex_encode(&digest));
        self.command(&["/login", &format!("=name={username}"), &format!("=response={response}")])
            .map(|_| ())
            .map_err(|_| "Login MikroTik gagal: username/password salah atau user tidak punya izin api".to_string())
    }
}

fn parse_row(words: &[String]) -> Row {
    let mut row = Row::new();
    for w in words {
        if let Some(rest) = w.strip_prefix('=') {
            if let Some((k, v)) = rest.split_once('=') {
                row.insert(k.to_string(), v.to_string());
            }
        }
    }
    row
}
fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 { return None; }
    (0..s.len()).step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn num_i64(row: &Row, key: &str) -> Option<i64> {
    row.get(key).and_then(|v| v.trim().parse::<i64>().ok())
}
fn num_f64(row: &Row, key: &str) -> Option<f64> {
    row.get(key).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}
fn truthy(row: &Row, key: &str) -> bool {
    matches!(row.get(key).map(|v| v.trim().to_lowercase()).as_deref(),
             Some("true") | Some("yes") | Some("1"))
}
fn isolir_like(v: &str) -> bool {
    let low = v.to_lowercase();
    if ["non-isolir","non isolir","ex-isolir","isolir-selesai","unsuspend","batal"].iter().any(|x| low.contains(x)) { return false; }
    low.contains("isolir") || low.contains("isolasi") || low.contains("isolat") || low.contains("suspend")
}
fn norm_user(name:&str)->String{ crate::db::normalize_top_username(name) }

/// Ambil snapshot satu router. Perintah wajib: identity/resource/interface.
/// Sisanya opsional: gagal = belum diketahui (None), bukan error total.
pub fn fetch_snapshot(m: &MikrotikRecord, do_ping: bool) -> Result<PollSnapshot, String> {
    let mut client = ApiClient::connect(&m.host, m.port.clamp(1, 65535) as u16)?;
    client.login(&m.username, &m.password)?;
    let identity = client.command(&["/system/identity/print"])?;
    let resource = client.command(&["/system/resource/print"])?;
    let interfaces_raw = client.command(&[
        "/interface/print",
        "=.proplist=name,type,running,disabled,rx-byte,tx-byte,comment",
    ])?;
    // Timestamp counter = saat counter selesai dibaca (ms). Perintah
    // opsional dan ping sesudah ini tidak boleh memperpanjang dt.
    let counter_read_at_ms = now_ms();
    let res = resource.first().cloned().unwrap_or_default();
    let total_mem = num_i64(&res, "total-memory");
    let free_mem = num_i64(&res, "free-memory");
    let mut snap = PollSnapshot {
        identity: identity.first().and_then(|r| r.get("name").cloned()).unwrap_or_default(),
        board: res.get("board-name").cloned().unwrap_or_default(),
        version: res.get("version").cloned().unwrap_or_default(),
        uptime: res.get("uptime").cloned().unwrap_or_default(),
        cpu_load: num_f64(&res, "cpu-load"),
        ram_total: total_mem,
        ram_used: total_mem.zip(free_mem).map(|(t, f)| (t - f).max(0)),
        interfaces: interfaces_raw.iter().map(|r| InterfaceSnapshot {
            name: r.get("name").cloned().unwrap_or_default(),
            kind: r.get("type").cloned().unwrap_or_default(),
            running: truthy(r, "running"),
            disabled: truthy(r, "disabled"),
            rx_bytes: num_i64(r, "rx-byte").unwrap_or(0),
            tx_bytes: num_i64(r, "tx-byte").unwrap_or(0),
            comment: r.get("comment").cloned().unwrap_or_default(),
            rx_bps: 0.0, tx_bps: 0.0,
        }).filter(|i| !i.name.is_empty()).collect(),
        counter_read_at_ms,
        ..Default::default()
    };
    // Suhu: ROS7 /system/health/print baris name/value; ROS6 field langsung.
    if let Ok(rows) = client.command(&["/system/health/print"]) {
        for r in &rows {
            if let Some(v) = num_f64(r, "temperature") { snap.temperature = Some(v); }
            let name = r.get("name").map(|s| s.to_lowercase()).unwrap_or_default();
            if name.contains("temperature") || name == "temp" {
                if let Some(v) = num_f64(r, "value") { snap.temperature = Some(v); }
            }
        }
    }
    // Gateway default untuk ping.
    if let Ok(rows) = client.command(&[
        "/ip/route/print", "=.proplist=dst-address,gateway,active",
        "?dst-address=0.0.0.0/0",
    ]) {
        if let Some(r) = rows.iter().find(|r| truthy(r, "active")).or_else(|| rows.first()) {
            snap.gateway = r.get("gateway").cloned().unwrap_or_default()
                .split('%').next().unwrap_or("").trim().to_string();
        }
    }
    // PPPoE aktif + total secret + isolir (profil/list bernama isolir).
    // .proplist membatasi field: password secret tidak pernah ikut terbaca.
    let mut ppp_secret_readable=false; let mut address_list_readable=false; let mut hotspot_user_readable=false;
    let mut active_ppp: std::collections::HashMap<String,String> = Default::default();
    let mut active_hotspot: std::collections::HashSet<String> = Default::default();
    if let Ok(rows) = client.command(&[
        "/ppp/active/print",
        "=.proplist=name,service,caller-id,address,uptime,bytes-in,bytes-out",
    ]) {
        snap.ppp_active = Some(rows.len() as i64);
        snap.ppp_checked_at_ms = now_ms();
        for r in &rows { active_ppp.insert(r.get("address").cloned().unwrap_or_default(), r.get("name").cloned().unwrap_or_default()); }
        for r in &rows {
            snap.top_users.push(UserSnapshot {
                kind: "pppoe".into(),
                username: r.get("name").cloned().unwrap_or_default(),
                address: r.get("address").cloned().unwrap_or_default(),
                mac: r.get("caller-id").cloned().unwrap_or_default(),
                uptime: r.get("uptime").cloned().unwrap_or_default(),
                profile: String::new(),
                rx_bytes: num_i64(r, "bytes-out"),
                tx_bytes: num_i64(r, "bytes-in"),
            });
        }
    }
    if let Ok(rows) = client.command(&[
        "/ppp/secret/print", "=.proplist=name,profile,disabled,service",
    ]) {
        let pppoe: Vec<&Row> = rows.iter()
            .filter(|r| matches!(r.get("service").map(|s| s.as_str()), Some("pppoe") | Some("any") | None))
            .collect();
        snap.ppp_total = Some(pppoe.len() as i64);
        ppp_secret_readable = true;
        snap.ppp_isolir_users = pppoe.iter()
            .filter(|r| !truthy(r,"disabled") && isolir_like(r.get("profile").map(|s| s.as_str()).unwrap_or("")))
            .filter_map(|r| r.get("name").cloned()).collect();
    }
    // Voucher/hotspot aktif + total user + isolir.
    if let Ok(rows) = client.command(&[
        "/ip/hotspot/active/print",
        "=.proplist=user,address,mac-address,uptime,bytes-in,bytes-out",
    ]) {
        snap.hotspot_active = Some(rows.len() as i64);
        snap.hotspot_checked_at_ms = now_ms();
        for r in &rows { active_hotspot.insert(norm_user(r.get("user").map(|s|s.as_str()).unwrap_or(""))); }
        for r in &rows {
            snap.top_users.push(UserSnapshot {
                kind: "voucher".into(),
                username: r.get("user").cloned().unwrap_or_default(),
                address: r.get("address").cloned().unwrap_or_default(),
                mac: r.get("mac-address").cloned().unwrap_or_default(),
                uptime: r.get("uptime").cloned().unwrap_or_default(),
                profile: String::new(),
                rx_bytes: num_i64(r, "bytes-out"),
                tx_bytes: num_i64(r, "bytes-in"),
            });
        }
    }
    if let Ok(rows) = client.command(&[
        "/ip/hotspot/user/print", "=.proplist=name,profile,disabled",
    ]) {
        // Baris "default-trial"/profil bawaan tetap pengguna voucher nyata
        // bila ada; hitung apa adanya dari router.
        snap.hotspot_total = Some(rows.len() as i64);
        hotspot_user_readable = true;
        snap.hotspot_isolir_users = rows.iter()
            .filter(|r| !truthy(r,"disabled") && isolir_like(r.get("profile").map(|s| s.as_str()).unwrap_or("")))
            .filter_map(|r| r.get("name").cloned()).collect();
    }
    // Address-list isolir menambah hitungan PPPoE bila ada.
    if let Ok(rows) = client.command(&[
        "/ip/firewall/address-list/print", "=.proplist=list,address,disabled,comment",
    ]) {
        address_list_readable = true;
        for r in rows.iter().filter(|r| isolir_like(r.get("list").map(|s| s.as_str()).unwrap_or("")) && !truthy(r,"disabled")) {
            let addr = r.get("address").cloned().unwrap_or_default();
            let ip = addr.split('/').next().unwrap_or("").to_string();
            let name = active_ppp.get(&ip).cloned()
                .or_else(|| r.get("comment").cloned().filter(|c| !c.trim().is_empty()))
                .unwrap_or(ip);
            if !name.is_empty() && !snap.ppp_isolir_users.iter().any(|u| norm_user(u)==norm_user(&name)) {
                snap.ppp_isolir_users.push(name);
            }
        }
    }
    snap.ppp_isolir_users.sort(); snap.ppp_isolir_users.dedup_by(|a,b| norm_user(a)==norm_user(b));
    snap.hotspot_isolir_users.sort(); snap.hotspot_isolir_users.dedup_by(|a,b| norm_user(a)==norm_user(b));
    if ppp_secret_readable && address_list_readable {
        snap.ppp_isolir = Some(snap.ppp_isolir_users.len() as i64);
        let active_names: std::collections::HashSet<String> = active_ppp.values().map(|n| norm_user(n)).collect();
        snap.ppp_isolir_active = Some(snap.ppp_isolir_users.iter().filter(|u| active_names.contains(&norm_user(u))).count() as i64);
    } else { snap.ppp_isolir=None; snap.ppp_isolir_active=None; }
    if hotspot_user_readable {
        snap.hotspot_isolir = Some(snap.hotspot_isolir_users.len() as i64);
        snap.hotspot_isolir_active = Some(snap.hotspot_isolir_users.iter().filter(|u| active_hotspot.contains(&norm_user(u))).count() as i64);
    } else { snap.hotspot_isolir=None; snap.hotspot_isolir_active=None; }
    // Queue sederhana untuk top pengguna bila bytes terbaca.
    if let Ok(rows) = client.command(&[
        "/queue/simple/print", "=.proplist=name,target,bytes,parent,disabled",
    ]) {
        // Queue induk menjumlah anak-anaknya: bila anak terbaca,
        // induk dibuang agar trafik yang sama tidak terhitung dua
        // kali. Queue nonaktif tidak membawa trafik sekarang.
        let parents: std::collections::HashSet<String> = rows.iter()
            .filter_map(|r| r.get("parent").cloned())
            .map(|v| v.trim().to_lowercase())
            .filter(|v| !v.is_empty() && v != "none")
            .collect();
        for r in rows.iter().filter(|r| !truthy(r, "disabled")
            && !parents.contains(&r.get("name").cloned().unwrap_or_default().trim().to_lowercase())) {
            if let Some(bytes) = r.get("bytes") {
                let mut parts = bytes.split('/');
                let up = parts.next().and_then(|v| v.trim().parse::<i64>().ok());
                let down = parts.next().and_then(|v| v.trim().parse::<i64>().ok());
                if up.is_some() || down.is_some() {
                    snap.top_users.push(UserSnapshot {
                        kind: "queue".into(),
                        username: r.get("name").cloned().unwrap_or_default(),
                        address: r.get("target").cloned().unwrap_or_default(),
                        rx_bytes: down, tx_bytes: up,
                        ..Default::default()
                    });
                }
            }
        }
    }
    // Queue sering menduplikasi sesi PPPoE/voucher yang sama.
    // Sesi ganda username yang sama DIJUMLAH (bukan dipilih yang
    // terbesar bergantian, itu menggelembungkan delta harian);
    // queue hanya dipakai bila tidak ada sesi username itu.
    snap.top_users.retain(|u| !(u.kind=="queue" && (u.username.trim().starts_with("@@") || norm_user(&u.username).is_empty())));
    for u in &mut snap.top_users { let n=norm_user(&u.username); if !n.is_empty() { u.username=n; } }
    {
        let mut agg: std::collections::HashMap<String, UserSnapshot> = Default::default();
        for u in snap.top_users.drain(..) {
            let key = norm_user(&u.username);
            match agg.get_mut(&key) {
                None => { agg.insert(key, u); }
                Some(old) if old.kind=="queue" && u.kind!="queue" => { *old = u; }
                Some(old) if old.kind!="queue" && u.kind!="queue" => {
                    // Jumlahkan counter semua sesi username ini.
                    old.rx_bytes = match (old.rx_bytes, u.rx_bytes) {
                        (Some(a), Some(b)) => Some(a.saturating_add(b)),
                        (a, b) => a.or(b),
                    };
                    old.tx_bytes = match (old.tx_bytes, u.tx_bytes) {
                        (Some(a), Some(b)) => Some(a.saturating_add(b)),
                        (a, b) => a.or(b),
                    };
                    if old.kind != u.kind { old.kind = "campuran".into(); }
                    // Uptime sesi tertua mewakili username ini; sesi
                    // baru sesaat tidak menandai seluruhnya restart.
                    let old_up = crate::db::parse_router_uptime_secs_pub(&old.uptime);
                    let new_up = crate::db::parse_router_uptime_secs_pub(&u.uptime);
                    if new_up.unwrap_or(0) > old_up.unwrap_or(0) { old.uptime = u.uptime; }
                    if !u.address.is_empty() && !old.address.split(", ").any(|a| a==u.address) {
                        if !old.address.is_empty() { old.address.push_str(", "); }
                        old.address.push_str(&u.address);
                    }
                }
                Some(old) if old.kind=="queue" && u.kind=="queue" => {
                    let total = u.rx_bytes.unwrap_or(0)+u.tx_bytes.unwrap_or(0);
                    let old_total = old.rx_bytes.unwrap_or(0)+old.tx_bytes.unwrap_or(0);
                    if total > old_total { *old = u; }
                }
                Some(_) => {} // queue duplikat sesi: buang
            }
        }
        snap.top_users = agg.into_values().collect();
    }
    snap.top_users.sort_by(|a,b| (b.rx_bytes.unwrap_or(0)+b.tx_bytes.unwrap_or(0))
        .cmp(&(a.rx_bytes.unwrap_or(0)+a.tx_bytes.unwrap_or(0)))
        .then_with(|| a.username.cmp(&b.username)));
    // Jangan potong 50: pencatatan harian butuh baseline semua
    // pengguna, yang di luar 50 akan kehilangan delta. Batas besar
    // hanya pengaman memori; tampilan memotong 10 teratas sendiri.
    snap.top_users.truncate(5000);
    // Ping latency+loss ke target manual atau gateway.
    if do_ping {
        let target = if !m.ping_target.trim().is_empty() {
            m.ping_target.trim().to_string()
        } else {
            snap.gateway.clone()
        };
        if !target.is_empty() {
            snap.ping_attempted = true;
            // Hanya hasil konklusif yang menandai ping_done dan boleh
            // menggantikan hasil lama. Error API/timeout/baris tak
            // lengkap bukan bukti packet loss 100%.
            if let Ok(rows) = client.command(&["/ping", &format!("=address={target}"), "=count=5"]) {
                if let Some((ping_ms, ping_loss)) = parse_ping_result(&rows, 5) {
                    snap.ping_done = true;
                    snap.ping_target_used = target;
                    snap.ping_ms = ping_ms;
                    snap.ping_loss = Some(ping_loss);
                }
            }
        }
    }
    Ok(snap)
}

/// Hasil ping konklusif hanya bila baris ringkasan terakhir memuat
/// sent persis sejumlah count yang diminta dan received yang masuk
/// akal. packet-loss router, bila ada, harus cocok dengan hitungan
/// sent/received. Latency wajib terbaca bila ada balasan; semua
/// paket hilang adalah hasil konklusif dengan latency kosong.
fn parse_ping_result(rows: &[Row], expected_sent: i64) -> Option<(Option<f64>, f64)> {
    let last = rows.iter().rev().find(|r| r.contains_key("sent"))?;
    let sent = num_i64(last, "sent")?;
    let received = num_i64(last, "received")?;
    if sent != expected_sent || received < 0 || received > sent {
        return None;
    }
    let loss = (sent - received) as f64 / sent as f64 * 100.0;
    if let Some(raw_loss) = last.get("packet-loss") {
        let reported: f64 = raw_loss.trim().trim_end_matches('%').parse().ok()?;
        if !reported.is_finite() || (reported - loss).abs() > 0.01 {
            return None;
        }
    }
    if received == 0 {
        return Some((None, 100.0));
    }
    let ping_ms = last.get("avg-rtt").and_then(|v| parse_rtt_ms(v))?;
    if !ping_ms.is_finite() || ping_ms < 0.0 {
        return None;
    }
    Some((Some(ping_ms), loss))
}

fn parse_rtt_ms(v: &str) -> Option<f64> {
    // Bentuk RouterOS: "1ms", "850us", "1s200ms" disederhanakan.
    let v = v.trim();
    if let Some(us) = v.strip_suffix("us") {
        return us.trim().parse::<f64>().ok().map(|n| n / 1000.0);
    }
    if let Some(ms) = v.strip_suffix("ms") {
        // "1s200" sesudah strip ms bila ada detik di depan.
        if let Some((sec, rest)) = ms.split_once('s') {
            let s: f64 = sec.trim().parse().ok()?;
            let m: f64 = rest.trim().parse().unwrap_or(0.0);
            return Some(s * 1000.0 + m);
        }
        return ms.trim().parse::<f64>().ok();
    }
    v.parse::<f64>().ok()
}

/// Kunci per MikroTik: poll manual dan poll berkala untuk router
/// yang sama tidak boleh jalan bersamaan (counter/baseline/sampel
/// bisa saling menimpa), sedangkan router berbeda tetap paralel.
fn poll_lock(id: i64) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<i64, Arc<Mutex<()>>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut locks = locks.lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(id).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
}

pub fn poll_one(db: &Db, id: i64) -> Result<PollSnapshot, String> {
    let lock = poll_lock(id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let m = db.get_mikrotik(id).map_err(|e| e.to_string())?
        .ok_or_else(|| "MikroTik tidak ditemukan".to_string())?;
    // Jeda ping dihitung dari percobaan terakhir, bukan hanya hasil
    // konklusif: ping yang error/tidak konklusif tidak dicoba ulang
    // tiap poll 5 detik, tetapi juga tidak mengklaim hasil baru.
    let last_ping_try = m.last_ping_at.max(m.last_ping_attempt_at);
    let do_ping = now_ts() - last_ping_try >= 30;
    match fetch_snapshot(&m, do_ping) {
        Ok(snap) => {
            db.record_mikrotik_poll(id, &snap).map_err(|e| e.to_string())?;
            Ok(snap)
        }
        Err(e) => {
            let _ = db.record_mikrotik_failure(id, &e);
            Err(e)
        }
    }
}

static POLLING: AtomicBool = AtomicBool::new(false);

/// Poll semua MikroTik aktif paralel (tiap router thread sendiri agar
/// satu router timeout tidak menahan yang lain), lalu backup terjadwal.
pub fn poll_all(db: &Db) {
    if POLLING.swap(true, Ordering::SeqCst) {
        return;
    }
    let routers: Vec<MikrotikRecord> = db.list_mikrotiks().unwrap_or_default()
        .into_iter().filter(|m| m.enabled).collect();
    std::thread::scope(|scope| {
        for m in &routers {
            let db = db.clone();
            let id = m.id;
            scope.spawn(move || {
                let _ = poll_one(&db, id);
            });
        }
    });
    // Backup config terjadwal: sekali sehari sesudah jam yang diatur (WIB).
    let now_hhmm = wib_hhmm(now_ts());
    for m in &routers {
        if m.backup_enabled && now_hhmm >= m.backup_time && !db.mikrotik_backup_done_today(m.id) {
            match backup_config(db, m.id, "jadwal") {
                Ok(name) => tracing::info!("Backup config MikroTik {} tersimpan: {name}", m.name),
                Err(e) => tracing::warn!("Backup config MikroTik {} gagal: {e}", m.name),
            }
        }
    }
    POLLING.store(false, Ordering::SeqCst);
}

/// Backup config .rsc: /export di router lalu unduh lewat FTP pasif,
/// simpan di folder mikrotik-backups di samping DB. Admin saja yang
/// bisa mengunduhnya dari panel (diatur lapisan API).
pub fn backup_config(db: &Db, id: i64, kind: &str) -> Result<String, String> {
    let m = db.get_mikrotik(id).map_err(|e| e.to_string())?
        .ok_or_else(|| "MikroTik tidak ditemukan".to_string())?;
    let stamp = format!("{}-{}", wib_day(now_ts()), wib_hhmm(now_ts()).replace(':', ""));
    let remote_name = format!("gobesnet-acs-{}", m.id);
    {
        let mut client = ApiClient::connect(&m.host, m.port.clamp(1, 65535) as u16)?;
        client.login(&m.username, &m.password)?;
        client.command(&["/export", &format!("=file={remote_name}")])
            .map_err(|e| format!("Export config di router gagal: {e}"))?;
    }
    let content = ftp_retr(&m.host, &m.username, &m.password, &format!("{remote_name}.rsc"))
        .map_err(|e| format!("{e} Backup config butuh service FTP aktif di MikroTik untuk mengambil berkas .rsc dari router."))?;
    // Bersihkan berkas export di router (abaikan bila gagal).
    if let Ok(mut client) = ApiClient::connect(&m.host, m.port.clamp(1, 65535) as u16) {
        if client.login(&m.username, &m.password).is_ok() {
            if let Ok(rows) = client.command(&[
                "/file/print", "=.proplist=.id,name",
                &format!("?name={remote_name}.rsc"),
            ]) {
                for r in &rows {
                    if let Some(fid) = r.get(".id") {
                        let _ = client.command(&["/file/remove", &format!("=.id={fid}")]);
                    }
                }
            }
        }
    }
    let dir = db.db_dir().join("mikrotik-backups");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Folder backup tidak bisa dibuat: {e}"))?;
    let safe_name: String = m.name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let filename = format!("mikrotik-{}-{}.rsc", safe_name.trim_matches('-'), stamp);
    let path = dir.join(&filename);
    std::fs::write(&path, &content).map_err(|e| format!("Berkas backup tidak bisa disimpan: {e}"))?;
    db.add_mikrotik_backup(id, &filename, &path.to_string_lossy(), content.len() as i64, kind)
        .map_err(|e| e.to_string())?;
    Ok(filename)
}

fn ftp_retr(host: &str, username: &str, password: &str, filename: &str) -> Result<Vec<u8>, String> {
    let addr = (host, 21u16).to_socket_addrs()
        .map_err(|_| "Alamat FTP MikroTik tidak bisa dikenali".to_string())?
        .next().ok_or_else(|| "Alamat FTP MikroTik tidak bisa dikenali".to_string())?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("Tidak bisa terhubung FTP ke MikroTik ({e})."))?;
    stream.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut writer = stream;
    let read_reply = |reader: &mut BufReader<TcpStream>| -> Result<(u16, String), String> {
        let mut text = String::new();
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line)
                .map_err(|e| format!("FTP MikroTik terputus ({e})"))?;
            if n == 0 { return Err("FTP MikroTik menutup koneksi".into()); }
            text.push_str(&line);
            // Baris akhir: 3 angka + spasi.
            let bytes = line.as_bytes();
            if bytes.len() >= 4 && bytes[..3].iter().all(|b| b.is_ascii_digit()) && bytes[3] == b' ' {
                let code: u16 = line[..3].parse().unwrap_or(0);
                return Ok((code, text));
            }
        }
    };
    let cmd = |writer: &mut TcpStream, reader: &mut BufReader<TcpStream>, text: &str|
        -> Result<(u16, String), String> {
        writer.write_all(format!("{text}\r\n").as_bytes())
            .map_err(|e| format!("FTP MikroTik gagal kirim perintah ({e})"))?;
        read_reply(reader)
    };
    read_reply(&mut reader)?;
    let (code, _) = cmd(&mut writer, &mut reader, &format!("USER {username}"))?;
    if code == 331 {
        let (code, _) = cmd(&mut writer, &mut reader, &format!("PASS {password}"))?;
        if code != 230 {
            return Err("Login FTP MikroTik ditolak (username/password atau izin ftp)".into());
        }
    } else if code != 230 {
        return Err("Login FTP MikroTik ditolak (username/password atau izin ftp)".into());
    }
    cmd(&mut writer, &mut reader, "TYPE I")?;
    let (code, pasv) = cmd(&mut writer, &mut reader, "PASV")?;
    if code != 227 {
        return Err("FTP MikroTik tidak mendukung mode pasif".into());
    }
    let nums: Vec<u16> = pasv.split(|c: char| !c.is_ascii_digit() && c != ',')
        .find(|s| s.matches(',').count() == 5)
        .map(|s| s.split(',').filter_map(|p| p.parse::<u16>().ok()).collect())
        .unwrap_or_default();
    if nums.len() != 6 {
        return Err("Balasan PASV FTP MikroTik tidak terbaca".into());
    }
    let data_addr = format!("{}.{}.{}.{}:{}", nums[0], nums[1], nums[2], nums[3],
                            nums[4] * 256 + nums[5]);
    let data_stream = TcpStream::connect_timeout(
        &data_addr.parse().map_err(|_| "Alamat data FTP tidak valid".to_string())?,
        Duration::from_secs(5))
        .map_err(|e| format!("Koneksi data FTP MikroTik gagal ({e})"))?;
    data_stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
    let (code, _) = cmd(&mut writer, &mut reader, &format!("RETR {filename}"))?;
    if code != 150 && code != 125 {
        return Err(format!("Berkas {filename} tidak bisa diambil dari router (FTP {code})"));
    }
    let mut content = Vec::new();
    let mut data_reader = BufReader::new(data_stream);
    data_reader.read_to_end(&mut content)
        .map_err(|e| format!("Unduh berkas backup dari router gagal ({e})"))?;
    let _ = read_reply(&mut reader);
    let _ = cmd(&mut writer, &mut reader, "QUIT");
    if content.is_empty() {
        return Err("Berkas backup dari router kosong".into());
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_api_routeros() {
        assert_eq!(encode_sentence(&["/login".into()]),
                   vec![6, b'/', b'l', b'o', b'g', b'i', b'n', 0]);
        let mut out = Vec::new();
        encode_length(0x80, &mut out);
        assert_eq!(out, vec![0x80, 0x80]);
        let mut out = Vec::new();
        encode_length(0x4000, &mut out);
        assert_eq!(out, vec![0xC0, 0x40, 0x00]);
        assert_eq!(hex_decode("00ff10").unwrap(), vec![0, 255, 16]);
        assert_eq!(parse_rtt_ms("850us"), Some(0.85));
        assert_eq!(parse_rtt_ms("12ms"), Some(12.0));
    }

    /// RouterOS API palsu lokal: login cara baru + perintah dasar,
    /// membuktikan klien membaca snapshot tanpa router asli.
    #[test]
    fn klien_api_membaca_snapshot_router_palsu() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            // Baca kalimat memakai logika panjang yang sama.
            let read_sentence = |reader: &mut BufReader<TcpStream>| -> Vec<String> {
                let mut words = Vec::new();
                loop {
                    let mut first = [0u8; 1];
                    if reader.read_exact(&mut first).is_err() { return words; }
                    let len = first[0] as usize;
                    if len == 0 { return words; }
                    let mut buf = vec![0u8; len];
                    reader.read_exact(&mut buf).unwrap();
                    words.push(String::from_utf8_lossy(&buf).into_owned());
                }
            };
            loop {
                let sentence = read_sentence(&mut reader);
                if sentence.is_empty() { return; }
                let reply: Vec<Vec<String>> = match sentence[0].as_str() {
                    "/login" => vec![vec!["!done".into()]],
                    "/system/identity/print" => vec![
                        vec!["!re".into(), "=name=GobesPPPoE".into()],
                        vec!["!done".into()],
                    ],
                    "/system/resource/print" => vec![
                        vec!["!re".into(), "=board-name=RB4011".into(), "=version=7.15".into(),
                             "=uptime=1w2d".into(), "=cpu-load=23".into(),
                             "=total-memory=1000000000".into(), "=free-memory=600000000".into()],
                        vec!["!done".into()],
                    ],
                    "/interface/print" => vec![
                        vec!["!re".into(), "=name=ether1".into(), "=type=ether".into(),
                             "=running=true".into(), "=disabled=false".into(),
                             "=rx-byte=123456".into(), "=tx-byte=654321".into()],
                        vec!["!done".into()],
                    ],
                    "/ppp/active/print" => vec![
                        vec!["!re".into(), "=name=pelanggan1".into(), "=address=10.0.0.2".into(),
                             "=uptime=2d".into(), "=bytes-in=1000".into(), "=bytes-out=9000".into()],
                        // Sesi ganda username sama: harus dijumlah.
                        vec!["!re".into(), "=name=pelanggan1".into(), "=address=10.0.0.3".into(),
                             "=uptime=1h".into(), "=bytes-in=500".into(), "=bytes-out=1000".into()],
                        vec!["!done".into()],
                    ],
                    "/queue/simple/print" => vec![
                        // Induk menjumlah anak + queue nonaktif: buang.
                        vec!["!re".into(), "=name=induk".into(), "=target=10.0.0.0/24".into(),
                             "=bytes=999/999".into(), "=parent=none".into(), "=disabled=false".into()],
                        vec!["!re".into(), "=name=budi".into(), "=target=10.0.0.9".into(),
                             "=bytes=100/200".into(), "=parent=induk".into(), "=disabled=false".into()],
                        vec!["!re".into(), "=name=mati".into(), "=target=10.0.0.10".into(),
                             "=bytes=555/555".into(), "=parent=none".into(), "=disabled=true".into()],
                        vec!["!done".into()],
                    ],
                    _ => vec![vec!["!done".into()]],
                };
                for sentence in reply {
                    writer.write_all(&encode_sentence(&sentence)).unwrap();
                }
            }
        });
        let m = MikrotikRecord {
            id: 1, name: "Tes".into(), host: "127.0.0.1".into(), port: port as i64,
            username: "acs".into(), password: "x".into(), enabled: true,
            selected_interfaces: vec!["ether1".into()], location: String::new(),
            latitude: None, longitude: None, capacity_mbps: 0.0,
            ping_target: String::new(), backup_enabled: false, backup_time: "03:00".into(),
            last_status: String::new(), last_seen_at: String::new(), last_poll_at: String::new(),
            last_error: String::new(), identity: String::new(), board: String::new(),
            version: String::new(), uptime: String::new(), cpu_load: None,
            ram_used: None, ram_total: None, temperature: None,
            interfaces: serde_json::json!([]), top_users: serde_json::json!([]),
            ppp_active: None, ppp_total: None, ppp_isolir: None,
            hotspot_active: None, hotspot_total: None, hotspot_isolir: None,
            gateway: String::new(), ping_ms: None, ping_loss: None,
            ping_target_used: String::new(), last_ping_at: 0, last_ping_attempt_at: 0, ppp_checked_at: 0,
            rx_bps: 0.0, tx_bps: 0.0, data_since: String::new(),
            created_at: String::new(), updated_at: String::new(),
        };
        let before_ms = now_ms();
        let snap = fetch_snapshot(&m, false).unwrap();
        let after_ms = now_ms();
        assert!((before_ms..=after_ms).contains(&snap.counter_read_at_ms),
            "timestamp counter ms saat interface dibaca: {}", snap.counter_read_at_ms);
        assert!((before_ms..=after_ms).contains(&snap.ppp_checked_at_ms),
            "timestamp PPPoE ms saat ppp active dibaca: {}", snap.ppp_checked_at_ms);
        assert!(snap.ppp_checked_at_ms >= snap.counter_read_at_ms);
        assert_eq!(snap.identity, "GobesPPPoE");
        assert_eq!(snap.board, "RB4011");
        assert_eq!(snap.cpu_load, Some(23.0));
        assert_eq!(snap.interfaces.len(), 1);
        assert_eq!(snap.interfaces[0].rx_bytes, 123456);
        assert_eq!(snap.ppp_active, Some(2));
        assert_eq!(snap.top_users[0].username, "pelanggan1");
        assert_eq!(snap.top_users[0].rx_bytes, Some(10000), "sesi ganda dijumlah");
        assert_eq!(snap.top_users[0].tx_bytes, Some(1500));
        assert!(snap.top_users.iter().any(|u| u.username=="budi" && u.kind=="queue"));
        assert!(!snap.top_users.iter().any(|u| u.username=="induk" || u.username=="mati"),
            "queue induk/nonaktif dibuang: {:?}", snap.top_users);
    }

    #[test]
    fn ping_hanya_konklusif_bila_sent_received_lengkap() {
        let row = |pairs: &[(&str, &str)]| -> Row {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        // Sebagian balasan: latency + loss terhitung dari sent/received.
        assert_eq!(
            parse_ping_result(&[row(&[
                ("sent", "5"), ("received", "4"),
                ("packet-loss", "20%"), ("avg-rtt", "12ms"),
            ])], 5),
            Some((Some(12.0), 20.0)));
        // Semua hilang juga konklusif, latency memang kosong.
        assert_eq!(
            parse_ping_result(&[row(&[
                ("sent", "5"), ("received", "0"), ("packet-loss", "100%"),
            ])], 5),
            Some((None, 100.0)));
        // Belum selesai, field hilang, angka mustahil, loss tidak
        // cocok, dan latency hilang bukan hasil konklusif.
        for rows in [
            vec![row(&[("sent", "4"), ("received", "4"), ("avg-rtt", "1ms")])],
            vec![row(&[("sent", "5"), ("avg-rtt", "1ms")])],
            vec![row(&[("received", "5"), ("packet-loss", "0%"), ("avg-rtt", "1ms")])],
            vec![row(&[("sent", "5"), ("received", "6"), ("avg-rtt", "1ms")])],
            vec![row(&[("sent", "5"), ("received", "4"),
                        ("packet-loss", "0%"), ("avg-rtt", "1ms")])],
            vec![row(&[("sent", "5"), ("received", "5"), ("packet-loss", "0%")])],
            vec![],
        ] {
            assert_eq!(parse_ping_result(&rows, 5), None, "{rows:?}");
        }
    }

    #[test]
    fn poll_one_router_sama_terserialisasi_router_beda_beda_kunci() {
        assert!(Arc::ptr_eq(&poll_lock(9_000_001), &poll_lock(9_000_001)));
        assert!(!Arc::ptr_eq(&poll_lock(9_000_001), &poll_lock(9_000_002)));

        use crate::db::{Db, MikrotikInput};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        {
            let active = active.clone();
            let max_active = max_active.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { return };
                    let active = active.clone();
                    let max_active = max_active.clone();
                    std::thread::spawn(move || {
                        let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
                        max_active.fetch_max(now_active, Ordering::SeqCst);
                        stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut writer = stream;
                        let read_sentence = |reader: &mut BufReader<TcpStream>| -> Vec<String> {
                            let mut words = Vec::new();
                            loop {
                                let mut first = [0u8; 1];
                                if reader.read_exact(&mut first).is_err() { return words; }
                                let len = first[0] as usize;
                                if len == 0 { return words; }
                                let mut buf = vec![0u8; len];
                                if reader.read_exact(&mut buf).is_err() { return words; }
                                words.push(String::from_utf8_lossy(&buf).into_owned());
                            }
                        };
                        loop {
                            let sentence = read_sentence(&mut reader);
                            if sentence.is_empty() { break; }
                            if sentence[0] == "/system/identity/print" {
                                // Beri kesempatan poll kedua menyusul
                                // bila serialisasi tidak bekerja.
                                std::thread::sleep(Duration::from_millis(250));
                            }
                            let reply: Vec<Vec<String>> = match sentence[0].as_str() {
                                "/login" => vec![vec!["!done".into()]],
                                "/system/identity/print" => vec![
                                    vec!["!re".into(), "=name=Serial".into()],
                                    vec!["!done".into()],
                                ],
                                "/system/resource/print" => vec![
                                    vec!["!re".into(), "=board-name=hEX".into(),
                                         "=version=7.15".into(), "=uptime=2d".into()],
                                    vec!["!done".into()],
                                ],
                                "/interface/print" => vec![
                                    vec!["!re".into(), "=name=ether1".into(), "=type=ether".into(),
                                         "=running=true".into(), "=disabled=false".into(),
                                         "=rx-byte=1000000".into(), "=tx-byte=500000".into()],
                                    vec!["!done".into()],
                                ],
                                _ => vec![vec!["!done".into()]],
                            };
                            for sentence in reply {
                                if writer.write_all(&encode_sentence(&sentence)).is_err() {
                                    active.fetch_sub(1, Ordering::SeqCst);
                                    return;
                                }
                            }
                        }
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
        }
        let path = std::env::temp_dir()
            .join(format!("gobesnet-mt-serial-{}.db", uuid::Uuid::new_v4()));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let router = db.create_mikrotik(&MikrotikInput {
            name: "Serial".into(), host: "127.0.0.1".into(), port: port as i64,
            username: "acs".into(), password: Some("x".into()), enabled: true,
            selected_interfaces: vec!["ether1".into()],
            backup_time: "03:00".into(), ..Default::default()
        }).unwrap();
        let first = {
            let db = db.clone();
            let id = router.id;
            std::thread::spawn(move || poll_one(&db, id))
        };
        let second = {
            let db = db.clone();
            let id = router.id;
            std::thread::spawn(move || poll_one(&db, id))
        };
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        assert_eq!(max_active.load(Ordering::SeqCst), 1,
            "dua poll_one router sama tidak boleh terhubung bersamaan");
        let summary = db.mikrotik_summary(true).unwrap();
        assert_eq!(summary["totals"]["online"], serde_json::json!(1));
        assert_eq!(summary["routers"][0]["ppp_active"], serde_json::json!(0));
        assert_eq!(summary["routers"][0]["ppp_fresh"], serde_json::json!(true));
        let _ = std::fs::remove_file(&path);
    }
}
