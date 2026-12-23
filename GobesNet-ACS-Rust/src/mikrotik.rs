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
use std::collections::{HashMap, HashSet};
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


/// Terjemahan error MikroTik ke bahasa sederhana Indonesia untuk
/// permukaan UI/API. Kode mentah sistem (mis. "os error 110",
/// "Resource temporarily unavailable") dan pesan Inggris dari
/// router/sistem tidak pernah diteruskan apa adanya; penyebabnya
/// dijelaskan dengan kata biasa + langkah cek yang masuk akal.
/// Pesan Indonesia yang sudah jelas diteruskan (dibersihkan dari
/// sisa kode mentah bila ada).
pub(crate) fn friendly_mikrotik_error(raw: &str) -> String {
    let text = raw.trim();
    if text.is_empty() {
        return "MikroTik belum bisa dibaca, penyebabnya belum diketahui. Coba Cek sekarang lagi.".into();
    }
    let low = text.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| low.contains(n));
    // Login ditolak router (pesan RouterOS bahasa Inggris).
    if has(&["invalid user name or password", "cannot log in", "login failure",
             "authentication failed", "not allowed (9)", "permission denied"]) {
        return "Login MikroTik ditolak: username/kata sandi salah, atau user tidak punya izin API. Cek user di MikroTik (System > Users) dan kata sandi yang tersimpan di ACS.".into();
    }
    if has(&["timed out", "timeout", "os error 110", "os error 10060"]) {
        return "MikroTik tidak menjawab (waktu tunggu habis). Cek router hidup, alamat IP benar, port API aktif, dan jalur dari ACS ke router tidak terputus.".into();
    }
    if has(&["connection refused", "os error 111", "os error 10061"]) {
        return "MikroTik menolak koneksi: port API kemungkinan mati atau alamat/port salah. Aktifkan IP > Services > api di MikroTik dan cek port yang tersimpan di ACS.".into();
    }
    if has(&["resource temporarily unavailable", "would block", "wouldblock",
             "os error 11", "os error 10035"]) {
        return "Jalur ke MikroTik sedang sibuk/tidak siap sesaat. Tunggu sebentar lalu coba Cek sekarang lagi; bila berulang, cek beban router dan jalur jaringan ACS.".into();
    }
    if has(&["no route to host", "network is unreachable", "host is unreachable",
             "os error 113", "os error 101"]) {
        return "Alamat MikroTik tidak terjangkau dari ACS. Cek IP router, kabel/jalur jaringan, dan aturan firewall yang mungkin memblokir ACS.".into();
    }
    if has(&["connection reset", "broken pipe", "connection aborted",
             "os error 104", "os error 32", "os error 10054", "unexpected end of file",
             "failed to fill whole buffer"]) {
        return "Koneksi ke MikroTik terputus di tengah jalan. Coba Cek sekarang lagi; bila berulang, cek kestabilan jalur dan beban router.".into();
    }
    if has(&["no such item", "no such object", "does not exist"]) {
        return "Data yang diminta tidak ditemukan di MikroTik (mungkin sudah dihapus/berubah di router). Muat ulang halaman lalu coba lagi.".into();
    }
    if has(&["already have such", "already exists", "duplicate"]) {
        return "Data yang sama sudah ada di MikroTik, jadi tidak dibuat ulang.".into();
    }
    if has(&["not enough permissions", "insufficient permissions", "not permitted"]) {
        return "User MikroTik tidak punya izin untuk perintah ini. Beri izin api/read yang cukup di System > Users MikroTik.".into();
    }
    if has(&["syntax error", "bad command", "unknown parameter", "invalid value"]) {
        return "MikroTik menolak perintah karena isian tidak dikenali router ini (beda versi/fitur RouterOS). Periksa isian lalu coba lagi.".into();
    }
    // Sisa kode mentah di pesan yang sebenarnya sudah Indonesia:
    // buang potongan "(... os error N)" / "(...)" Inggris di ujung.
    let raw_marker = has(&["os error", "error 1", "errno"]);
    if !raw_marker && !looks_english_technical(&low) {
        return text.to_string();
    }
    // Pesan Indonesia + kode mentah: pertahankan kalimat Indonesianya.
    if let Some(idx) = text.find('(') {
        let head = text[..idx].trim().trim_end_matches([':', ',']);
        if head.chars().count() >= 12 && !looks_english_technical(&head.to_lowercase()) {
            return format!("{head}. Coba lagi; bila berulang, cek koneksi dan setelan API MikroTik.");
        }
    }
    "MikroTik belum bisa dibaca saat ini. Coba Cek sekarang lagi; bila berulang, cek alamat/port API, user/kata sandi, dan jalur jaringan dari ACS ke router.".into()
}

fn looks_english_technical(low: &str) -> bool {
    // Kata penanda pesan teknis Inggris yang tidak boleh tampil mentah.
    ["connection", "failed", "error", "unable", "invalid", "denied",
     "unavailable", "refused", "reset", "broken", "no such", "cannot",
     "permission", "timeout", "timed out", "unreachable", "database is locked",
     "no such table", "unique constraint", "foreign key", "disk i/o",
     "readonly database", "attempt to write", "interrupted", "task panicked",
     "join error", "channel closed"]
        .iter().any(|n| low.contains(n))
}

/// Penyebab dari error I/O sistem, diterjemahkan tanpa kode mentah.
fn friendly_io_cause(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match e.kind() {
        TimedOut => "router tidak menjawab (waktu tunggu habis)",
        ConnectionRefused => "port API menolak koneksi (kemungkinan service api mati atau port salah)",
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof =>
            "koneksi terputus di tengah jalan",
        WouldBlock => "jalur sedang sibuk sesaat, coba lagi sebentar lagi",
        PermissionDenied => "koneksi ditolak izin/firewall",
        AddrNotAvailable | NotConnected => "alamat router tidak terjangkau dari ACS",
        _ => match e.raw_os_error() {
            Some(110) | Some(10060) => "router tidak menjawab (waktu tunggu habis)",
            Some(111) | Some(10061) => "port API menolak koneksi (kemungkinan service api mati atau port salah)",
            Some(11) | Some(10035) => "jalur sedang sibuk sesaat, coba lagi sebentar lagi",
            Some(101) | Some(113) => "alamat router tidak terjangkau dari ACS",
            _ => "koneksi ke router gagal",
        },
    }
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
            .map_err(|e| format!("Tidak bisa terhubung ke MikroTik {host}:{port}: {}. Cek IP, port API 8728 aktif, dan izin sumber ACS.", friendly_io_cause(&e)))?;
        stream.set_read_timeout(Some(Duration::from_secs(8))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(8))).ok();
        stream.set_nodelay(true).ok();
        let writer = stream.try_clone().map_err(|e| format!("Koneksi MikroTik gagal disiapkan: {}", friendly_io_cause(&e)))?;
        Ok(Self { reader: BufReader::new(stream), writer })
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), String> {
        self.reader.read_exact(buf)
            .map_err(|e| format!("Koneksi API MikroTik terputus saat membaca: {}", friendly_io_cause(&e)))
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
            .map_err(|e| format!("Gagal mengirim perintah ke MikroTik: {}", friendly_io_cause(&e)))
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
                    return Err(friendly_mikrotik_error(&format!("MikroTik menolak perintah: {msg}")));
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
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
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
/// Counter byte hanya sah bila terbaca dan >=0. Hilang/negatif =
/// belum diketahui (None), tidak pernah diganti 0 palsu.
fn counter_i64(row: &Row, key: &str) -> Option<i64> {
    num_i64(row, key).filter(|v| *v >= 0)
}
fn num_f64(row: &Row, key: &str) -> Option<f64> {
    row.get(key).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}
fn truthy(row: &Row, key: &str) -> bool {
    matches!(row.get(key).map(|v| v.trim().to_lowercase()).as_deref(),
             Some("true") | Some("yes") | Some("1"))
}
/// Nama profil/list isolir dinilai per token, bukan substring:
/// "flex-isolir"/"anon-isolir" tetap isolir, sedangkan negasi
/// sebagai token ("tidak-isolir", "non isolir", "ex-isolir",
/// "isolir-selesai", "unsuspended") bukan. Negasi sesudah kata
/// isolir hanya kata penutup (selesai/batal/off/...), jadi
/// "isolir-tidak-bayar" tetap isolir.
pub(crate) fn isolir_like(v: &str) -> bool {
    let low = v.to_lowercase();
    let tokens: Vec<&str> = low.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty()).collect();
    let core = |t: &str| {
        let t = t.strip_prefix("di").or_else(|| t.strip_prefix("ter")).unwrap_or(t);
        t.starts_with("isolir") || t.starts_with("isolasi")
            || t.starts_with("isolat") || t.starts_with("suspend")
    };
    const NEG_BEFORE: &[&str] = &[
        "non", "no", "not", "tidak", "tak", "bukan", "tanpa", "anti",
        "bebas", "ex", "batal", "selesai", "cabut", "never",
    ];
    const NEG_AFTER: &[&str] = &[
        "selesai", "batal", "off", "nonaktif", "disabled", "disable",
        "berakhir", "cabut", "dicabut", "lepas", "dilepas",
    ];
    // Negasi menempel satu token ("nonisolir", "unsuspended")
    // otomatis bukan core karena tokennya tidak diawali kata isolir.
    tokens.iter().enumerate().any(|(i, t)| {
        if !core(t) { return false; }
        let neg_before = i > 0 && NEG_BEFORE.contains(&tokens[i - 1]);
        let neg_after = tokens.get(i + 1).is_some_and(|n| NEG_AFTER.contains(n));
        !neg_before && !neg_after
    })
}
/// Username ternormalisasi untuk pencocokan/dedup: huruf kecil,
/// awalan pppoe-/hotspot-/queue- dibuang (normalize_top_username),
/// dan realm "@domain" dibuang agar "budi@gobes" == "budi".
fn norm_user(name: &str) -> String {
    let n = crate::db::normalize_top_username(name);
    n.split('@').next().unwrap_or("").trim().to_string()
}
/// Dedup daftar pengguna isolir memakai HashSet kunci ternormalisasi
/// (sort+dedup_by lama hanya membandingkan tetangga dan tidak kenal
/// @domain). Bentuk nama pertama dipertahankan untuk tampilan.
fn dedup_users(users: &mut Vec<String>) {
    let mut seen: HashSet<String> = HashSet::new();
    users.retain(|u| {
        let key = norm_user(u);
        !key.is_empty() && seen.insert(key)
    });
    users.sort_by(|a, b| norm_user(a).cmp(&norm_user(b)).then_with(|| a.cmp(b)));
}
/// IP host tunggal ternormalisasi dari alamat address-list/queue/
/// remote-address. Subnet (/24), range, nama pool/DNS, dan teks
/// bebas bukan host: None. Tanpa prefix = host; /32 (IPv4) dan
/// /128 (IPv6) juga host.
fn host_ip(addr: &str) -> Option<String> {
    let addr = addr.trim();
    let (ip, prefix) = match addr.split_once('/') {
        Some((ip, p)) => (ip.trim(), Some(p.trim().parse::<u32>().ok()?)),
        None => (addr, None),
    };
    let parsed: std::net::IpAddr = ip.parse().ok()?;
    let host_prefix = if parsed.is_ipv4() { 32 } else { 128 };
    match prefix {
        None => Some(parsed.to_string()),
        Some(p) if p == host_prefix => Some(parsed.to_string()),
        Some(_) => None,
    }
}
/// Isi counter sesi yang belum terbaca dari sumber lain (interface
/// dinamis/queue). Counter sesi yang sudah ada tidak ditambah/
/// diganti: sumber lain menghitung trafik yang sama, menjumlahnya
/// akan menggelembungkan. Nol persis dianggap belum terbaca bila
/// sumber lain punya angka (field bytes kosong di sebagian ROS).
fn fill_missing_counter(u: &mut UserSnapshot, rx: Option<i64>, tx: Option<i64>) {
    let fill = |cur: &mut Option<i64>, src: Option<i64>| {
        if let Some(s) = src {
            if cur.is_none() || (*cur == Some(0) && s > 0) { *cur = Some(s); }
        }
    };
    fill(&mut u.rx_bytes, rx);
    fill(&mut u.tx_bytes, tx);
}
fn counter_missing(u: &UserSnapshot, rx: Option<i64>, tx: Option<i64>) -> bool {
    (rx.is_some() && (u.rx_bytes.is_none() || u.rx_bytes == Some(0)))
        || (tx.is_some() && (u.tx_bytes.is_none() || u.tx_bytes == Some(0)))
}
/// Gabungkan counter ke satu sesi kandidat yang counternya belum
/// terbaca (sesi ganda username sama: interface/queue berikutnya
/// mengisi sesi berikutnya). Semua kandidat sudah terisi = sumber
/// duplikat trafik yang sama, abaikan.
fn merge_counter(users: &mut [UserSnapshot], candidates: &[usize],
                 rx: Option<i64>, tx: Option<i64>) {
    if let Some(&idx) = candidates.iter()
        .find(|&&i| counter_missing(&users[i], rx, tx)) {
        fill_missing_counter(&mut users[idx], rx, tx);
    }
}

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
    // Perintah wajib yang membalas tanpa baris bukan bukti router
    // online dengan telemetri kosong/nol: perlakukan sebagai poll
    // gagal agar data terakhir ditahan/dilabeli basi, bukan ditimpa.
    if identity.is_empty() || resource.is_empty() || interfaces_raw.is_empty() {
        return Err("Balasan API MikroTik tidak lengkap (identity/resource/interface kosong)".into());
    }
    let res = resource.first().cloned().unwrap_or_default();
    let total_mem = num_i64(&res, "total-memory").filter(|v| *v > 0);
    let free_mem = num_i64(&res, "free-memory")
        .filter(|v| *v >= 0 && total_mem.is_some_and(|t| *v <= t));
    let mut snap = PollSnapshot {
        identity: identity.first().and_then(|r| r.get("name").cloned()).unwrap_or_default(),
        board: res.get("board-name").cloned().unwrap_or_default(),
        version: res.get("version").cloned().unwrap_or_default(),
        uptime: res.get("uptime").cloned().unwrap_or_default(),
        cpu_load: num_f64(&res, "cpu-load").filter(|v| (0.0..=100.0).contains(v)),
        ram_total: total_mem,
        ram_used: total_mem.zip(free_mem).map(|(t, f)| (t - f).max(0)),
        interfaces: interfaces_raw.iter().map(|r| InterfaceSnapshot {
            name: r.get("name").cloned().unwrap_or_default(),
            kind: r.get("type").cloned().unwrap_or_default(),
            running: truthy(r, "running"),
            disabled: truthy(r, "disabled"),
            rx_bytes: counter_i64(r, "rx-byte"),
            tx_bytes: counter_i64(r, "tx-byte"),
            comment: r.get("comment").cloned().unwrap_or_default(),
            rx_bps: 0.0, tx_bps: 0.0,
        }).filter(|i| !i.name.is_empty()).collect(),
        counter_read_at_ms,
        ..Default::default()
    };
    // Suhu: ROS7 /system/health/print baris name/value; ROS6 field langsung.
    if let Ok(rows) = client.command(&["/system/health/print"]) {
        for r in &rows {
            let sane_temp = |v: f64| (v != 0.0 && (-20.0..=120.0).contains(&v)).then_some(v);
            if let Some(v) = num_f64(r, "temperature").and_then(sane_temp) {
                snap.temperature = Some(v);
            }
            let name = r.get("name").map(|s| s.to_lowercase()).unwrap_or_default();
            if name.contains("temperature") || name == "temp" {
                if let Some(v) = num_f64(r, "value").and_then(sane_temp) {
                    snap.temperature = Some(v);
                }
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
    let mut ppp_secret_readable = false;
    let mut address_list_readable = false;
    let mut hotspot_user_readable = false;
    // Sesi terbaca atau tidak menentukan isolir_active: gagal baca
    // sesi = belum diketahui (None), bukan 0 yang aktif.
    let mut ppp_active_readable = false;
    let mut hotspot_active_readable = false;
    // IP host -> nama sesi/secret; None = IP dipakai >1 nama
    // (ambigu, tidak boleh ditebak jadi salah satu pengguna).
    let mut active_ppp_by_ip: HashMap<String, Option<String>> = Default::default();
    let mut secret_by_remote: HashMap<String, Option<String>> = Default::default();
    let mut active_ppp_names: HashSet<String> = Default::default();
    let mut active_hotspot: HashSet<String> = Default::default();
    let map_ip_name = |map: &mut HashMap<String, Option<String>>, ip: String, name: &str| {
        if name.trim().is_empty() { return; }
        match map.get_mut(&ip) {
            None => { map.insert(ip, Some(name.to_string())); }
            Some(slot) => {
                if slot.as_deref().is_some_and(|old| norm_user(old) != norm_user(name)) {
                    *slot = None;
                }
            }
        }
    };
    if let Ok(rows) = client.command(&[
        "/ppp/active/print",
        "=.proplist=name,service,caller-id,address,uptime,bytes-in,bytes-out",
    ]) {
        ppp_active_readable = true;
        let rows: Vec<Row> = rows.into_iter().filter(|r| matches!(r.get("service").map(|v| v.trim().to_lowercase()).as_deref(), Some("pppoe") | Some("any") | None | Some(""))).collect();
        snap.ppp_active = Some(rows.len() as i64);
        snap.ppp_checked_at_ms = now_ms();
        for r in &rows {
            let name = r.get("name").map(|s| s.as_str()).unwrap_or("");
            active_ppp_names.insert(norm_user(name));
            if let Some(ip) = r.get("address").and_then(|a| host_ip(a)) {
                map_ip_name(&mut active_ppp_by_ip, ip, name);
            }
        }
        for r in &rows {
            snap.top_users.push(UserSnapshot {
                kind: "pppoe".into(),
                username: r.get("name").cloned().unwrap_or_default(),
                address: r.get("address").cloned().unwrap_or_default(),
                mac: r.get("caller-id").cloned().unwrap_or_default(),
                uptime: r.get("uptime").cloned().unwrap_or_default(),
                profile: String::new(),
                rx_bytes: counter_i64(r, "bytes-out"),
                tx_bytes: counter_i64(r, "bytes-in"),
            });
        }
    }
    if let Ok(rows) = client.command(&[
        "/ppp/secret/print", "=.proplist=name,profile,disabled,service,remote-address",
    ]) {
        let pppoe: Vec<&Row> = rows.iter()
            .filter(|r| matches!(r.get("service").map(|s| s.as_str()), Some("pppoe") | Some("any") | None))
            .collect();
        snap.ppp_total = Some(pppoe.len() as i64);
        snap.ppp_secret_checked_at_ms = now_ms();
        ppp_secret_readable = true;
        // remote-address IP tetap memetakan address-list host ke
        // pemiliknya walau sesi sedang offline. Nama pool bukan IP
        // (host_ip menolaknya) dan tidak ikut dipetakan.
        for r in &pppoe {
            if let (Some(ip), Some(name)) = (
                r.get("remote-address").and_then(|a| host_ip(a)),
                r.get("name"),
            ) {
                map_ip_name(&mut secret_by_remote, ip, name);
            }
        }
        snap.ppp_isolir_users = pppoe.iter()
            .filter(|r| !truthy(r,"disabled") && isolir_like(r.get("profile").map(|s| s.as_str()).unwrap_or("")))
            .filter_map(|r| r.get("name").cloned()).collect();
    }
    // Voucher/hotspot aktif + total user + isolir.
    if let Ok(rows) = client.command(&[
        "/ip/hotspot/active/print",
        "=.proplist=user,address,mac-address,uptime,bytes-in,bytes-out",
    ]) {
        hotspot_active_readable = true;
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
                rx_bytes: counter_i64(r, "bytes-out"),
                tx_bytes: counter_i64(r, "bytes-in"),
            });
        }
    }
    if let Ok(rows) = client.command(&[
        "/ip/hotspot/user/print", "=.proplist=name,profile,disabled",
    ]) {
        // Baris "default-trial"/profil bawaan tetap pengguna voucher nyata
        // bila ada; hitung apa adanya dari router.
        snap.hotspot_total = Some(rows.len() as i64);
        snap.hotspot_user_checked_at_ms = now_ms();
        hotspot_user_readable = true;
        snap.hotspot_isolir_users = rows.iter()
            .filter(|r| !truthy(r,"disabled") && isolir_like(r.get("profile").map(|s| s.as_str()).unwrap_or("")))
            .filter_map(|r| r.get("name").cloned()).collect();
    }
    // Address-list isolir menambah hitungan PPPoE bila ada. Hanya
    // entri host tunggal yang bisa dimiliki satu pengguna, dan
    // pemiliknya harus terbukti dari sesi aktif atau remote-address
    // secret: comment bebas dan IP itu sendiri bukan nama, subnet/
    // range tidak dihitung sebagai satu pengguna.
    if let Ok(rows) = client.command(&[
        "/ip/firewall/address-list/print", "=.proplist=list,address,disabled",
    ]) {
        address_list_readable = true;
        for r in rows.iter().filter(|r| isolir_like(r.get("list").map(|s| s.as_str()).unwrap_or("")) && !truthy(r,"disabled")) {
            let Some(ip) = r.get("address").and_then(|a| host_ip(a)) else { continue };
            let name = active_ppp_by_ip.get(&ip).cloned().flatten()
                .or_else(|| secret_by_remote.get(&ip).cloned().flatten());
            if let Some(name) = name {
                snap.ppp_isolir_users.push(name);
            }
        }
    }
    dedup_users(&mut snap.ppp_isolir_users);
    dedup_users(&mut snap.hotspot_isolir_users);
    if ppp_secret_readable && address_list_readable {
        snap.ppp_isolir = Some(snap.ppp_isolir_users.len() as i64);
        // Total isolir terbaca dari secret+list, tetapi status per
        // nama hanya diketahui bila sesi PPPoE terbaca. Sesi gagal
        // dibaca = daftar aktif/offline kosong + active None
        // (belum diketahui), bukan semua offline.
        if ppp_active_readable {
            for user in &snap.ppp_isolir_users {
                if active_ppp_names.contains(&norm_user(user)) {
                    snap.ppp_isolir_active_users.push(user.clone());
                } else {
                    snap.ppp_isolir_offline_users.push(user.clone());
                }
            }
            snap.ppp_isolir_active =
                Some(snap.ppp_isolir_active_users.len() as i64);
        }
    } else { snap.ppp_isolir = None; snap.ppp_isolir_active = None; }
    if hotspot_user_readable {
        snap.hotspot_isolir = Some(snap.hotspot_isolir_users.len() as i64);
        if hotspot_active_readable {
            for user in &snap.hotspot_isolir_users {
                if active_hotspot.contains(&norm_user(user)) {
                    snap.hotspot_isolir_active_users.push(user.clone());
                } else {
                    snap.hotspot_isolir_offline_users.push(user.clone());
                }
            }
            snap.hotspot_isolir_active =
                Some(snap.hotspot_isolir_active_users.len() as i64);
        }
    } else { snap.hotspot_isolir = None; snap.hotspot_isolir_active = None; }
    // Counter PPPoE: /ppp/active di sebagian RouterOS tidak membawa
    // bytes-in/out. Sumber nyatanya interface dinamis
    // <pppoe-user[@domain]>: rx-byte interface = upload pengguna
    // (tx sesi), tx-byte = download pengguna (rx sesi). Gabungkan
    // ke sesi aktif yang cocok namanya; interface tanpa sesi aktif
    // tidak menciptakan pengguna top.
    for iface in snap.interfaces.clone() {
        let Some(user) = iface.name.trim()
            .strip_prefix("<pppoe-").and_then(|n| n.strip_suffix('>'))
        else { continue };
        if iface.disabled { continue; }
        let key = norm_user(user);
        if key.is_empty() { continue; }
        let candidates: Vec<usize> = snap.top_users.iter().enumerate()
            .filter(|(_, u)| u.kind == "pppoe" && norm_user(&u.username) == key)
            .map(|(i, _)| i).collect();
        merge_counter(&mut snap.top_users, &candidates,
                      iface.tx_bytes, iface.rx_bytes);
    }
    // Queue sederhana hanya sumber counter sesi aktif, bukan
    // pengguna top tersendiri: queue yang tidak cocok sesi aktif
    // mana pun dibuang (target statis/offline bukan sesi sekarang).
    // Kecocokan lewat target IP host, nama queue, atau varian
    // @domain keduanya; target interface <pppoe-user> juga nama.
    if let Ok(rows) = client.command(&[
        "/queue/simple/print", "=.proplist=name,target,bytes,parent,disabled",
    ]) {
        // Queue induk menjumlah anak-anaknya: bila anak terbaca,
        // induk dibuang agar trafik yang sama tidak terhitung dua
        // kali. Queue nonaktif tidak membawa trafik sekarang.
        let parents: HashSet<String> = rows.iter()
            .filter_map(|r| r.get("parent").cloned())
            .map(|v| v.trim().to_lowercase())
            .filter(|v| !v.is_empty() && v != "none")
            .collect();
        for r in rows.iter().filter(|r| !truthy(r, "disabled")
            && !parents.contains(&r.get("name").cloned().unwrap_or_default().trim().to_lowercase())) {
            let qname = r.get("name").cloned().unwrap_or_default();
            if qname.trim().starts_with("@@") { continue; }
            let Some(bytes) = r.get("bytes") else { continue };
            let mut parts = bytes.split('/');
            let up = parts.next().and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v >= 0);
            let down = parts.next().and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v >= 0);
            if up.is_none() && down.is_none() { continue; }
            let target = r.get("target").cloned().unwrap_or_default();
            let target_ips: HashSet<String> = target.split(',')
                .filter_map(|t| host_ip(t)).collect();
            let target_names: HashSet<String> = target.split(',')
                .map(|t| norm_user(t.trim()))
                .filter(|t| !t.is_empty()).collect();
            let qkey = norm_user(&qname);
            let by_ip: Vec<usize> = snap.top_users.iter().enumerate()
                .filter(|(_, u)| host_ip(&u.address)
                    .is_some_and(|ip| target_ips.contains(&ip)))
                .map(|(i, _)| i).collect();
            let by_name: Vec<usize> = snap.top_users.iter().enumerate()
                .filter(|(_, u)| {
                    let key = norm_user(&u.username);
                    !key.is_empty() && (key == qkey || target_names.contains(&key))
                })
                .map(|(i, _)| i).collect();
            // Target IP adalah tempat trafik queue benar-benar
            // dihitung, jadi didahulukan dari label nama queue.
            // Nama queue saja tidak cukup bila targetnya subnet/range
            // IP: itu agregat banyak pengguna, mengatribusikannya ke
            // satu username dari labelnya adalah top palsu. Nama hanya
            // dipakai bila target berupa nama/interface (mis.
            // <pppoe-budi>) atau kosong.
            // Host tunggal tetap boleh cocok nama (IP statis queue
            // bisa beda dari alamat sesi); subnet/range tidak.
            let target_is_ip_like = target.split(',').any(|t| {
                let t = t.trim();
                match t.split_once('/') {
                    Some((ip, prefix)) => ip.trim().parse::<std::net::IpAddr>()
                        .map(|addr| {
                            let host = if addr.is_ipv4() { 32 } else { 128 };
                            prefix.trim().parse::<u32>()
                                .map(|n| n < host).unwrap_or(true)
                        }).unwrap_or(false),
                    None => t.contains('-') && t.split('-')
                        .all(|part| part.trim().parse::<std::net::IpAddr>().is_ok()),
                }
            });
            let candidates = if !by_ip.is_empty() {
                by_ip
            } else if target_is_ip_like {
                Vec::new()
            } else {
                by_name
            };
            if candidates.is_empty() { continue; }
            // Queue bersama >1 username tidak bisa diatribusikan ke
            // satu pengguna tanpa mengarang: buang.
            let owners: HashSet<String> = candidates.iter()
                .map(|&i| norm_user(&snap.top_users[i].username)).collect();
            if owners.len() != 1 { continue; }
            merge_counter(&mut snap.top_users, &candidates, down, up);
        }
    }
    // Sesi ganda username yang sama (termasuk varian @domain)
    // DIJUMLAH counternya, bukan dipilih yang terbesar bergantian
    // (itu menggelembungkan delta harian).
    for u in &mut snap.top_users { let n = norm_user(&u.username); if !n.is_empty() { u.username = n; } }
    {
        let mut agg: HashMap<String, UserSnapshot> = Default::default();
        for u in snap.top_users.drain(..) {
            let key = norm_user(&u.username);
            match agg.get_mut(&key) {
                None => { agg.insert(key, u); }
                Some(old) => {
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
                    if !u.address.is_empty() && !old.address.split(", ").any(|a| a == u.address) {
                        if !old.address.is_empty() { old.address.push_str(", "); }
                        old.address.push_str(&u.address);
                    }
                }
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
    let m = db.get_mikrotik(id).map_err(|e| friendly_mikrotik_error(&e.to_string()))?
        .ok_or_else(|| "MikroTik tidak ditemukan".to_string())?;
    // Jeda ping dihitung dari percobaan terakhir, bukan hanya hasil
    // konklusif: ping yang error/tidak konklusif tidak dicoba ulang
    // tiap poll 5 detik, tetapi juga tidak mengklaim hasil baru.
    let last_ping_try = m.last_ping_at.max(m.last_ping_attempt_at);
    let do_ping = now_ts() - last_ping_try >= 30;
    match fetch_snapshot(&m, do_ping) {
        Ok(snap) => {
            db.record_mikrotik_poll(id, &snap).map_err(|e| friendly_mikrotik_error(&e.to_string()))?;
            Ok(snap)
        }
        Err(e) => {
            // Yang disimpan/ditampilkan selalu bahasa sederhana,
            // tidak pernah kode mentah sistem/router.
            let e = friendly_mikrotik_error(&e);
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
    let m = db.get_mikrotik(id).map_err(|e| friendly_mikrotik_error(&e.to_string()))?
        .ok_or_else(|| "MikroTik tidak ditemukan".to_string())?;
    let stamp = format!("{}-{}", wib_day(now_ts()), wib_hhmm(now_ts()).replace(':', ""));
    let remote_name = format!("gobesnet-acs-{}", m.id);
    {
        let mut client = ApiClient::connect(&m.host, m.port.clamp(1, 65535) as u16)?;
        client.login(&m.username, &m.password)?;
        client.command(&["/export", &format!("=file={remote_name}")])
            .map_err(|e| format!("Export config di router gagal. {}", friendly_mikrotik_error(&e)))?;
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
    std::fs::create_dir_all(&dir).map_err(|e| format!("Folder backup tidak bisa dibuat di server ACS: {}", friendly_io_cause(&e)))?;
    let safe_name: String = m.name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let filename = format!("mikrotik-{}-{}.rsc", safe_name.trim_matches('-'), stamp);
    let path = dir.join(&filename);
    std::fs::write(&path, &content).map_err(|e| format!("Berkas backup tidak bisa disimpan di server ACS: {}", friendly_io_cause(&e)))?;
    db.add_mikrotik_backup(id, &filename, &path.to_string_lossy(), content.len() as i64, kind)
        .map_err(|e| friendly_mikrotik_error(&e.to_string()))?;
    Ok(filename)
}

fn ftp_retr(host: &str, username: &str, password: &str, filename: &str) -> Result<Vec<u8>, String> {
    let addr = (host, 21u16).to_socket_addrs()
        .map_err(|_| "Alamat FTP MikroTik tidak bisa dikenali".to_string())?
        .next().ok_or_else(|| "Alamat FTP MikroTik tidak bisa dikenali".to_string())?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("Tidak bisa terhubung FTP ke MikroTik: {}.", friendly_io_cause(&e)))?;
    stream.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| format!("Koneksi FTP MikroTik gagal disiapkan: {}", friendly_io_cause(&e)))?);
    let mut writer = stream;
    let read_reply = |reader: &mut BufReader<TcpStream>| -> Result<(u16, String), String> {
        let mut text = String::new();
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line)
                .map_err(|e| format!("FTP MikroTik terputus: {}", friendly_io_cause(&e)))?;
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
            .map_err(|e| format!("FTP MikroTik gagal kirim perintah: {}", friendly_io_cause(&e)))?;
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
        .map_err(|e| format!("Koneksi data FTP MikroTik gagal: {}", friendly_io_cause(&e)))?;
    data_stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
    let (code, _) = cmd(&mut writer, &mut reader, &format!("RETR {filename}"))?;
    if code != 150 && code != 125 {
        return Err(format!("Berkas {filename} tidak bisa diambil dari router (FTP menolak, kode {code}). Cek izin ftp user MikroTik."));
    }
    let mut content = Vec::new();
    let mut data_reader = BufReader::new(data_stream);
    data_reader.read_to_end(&mut content)
        .map_err(|e| format!("Unduh berkas backup dari router gagal: {}", friendly_io_cause(&e)))?;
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

    fn fake_record(port: u16) -> MikrotikRecord {
        MikrotikRecord {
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
        hotspot_checked_at: 0, ppp_secret_checked_at: 0, hotspot_user_checked_at: 0, traffic_checked_at: 0,
        fail_since_at: 0, fail_count: 0,
        rx_bps: 0.0, tx_bps: 0.0, data_since: String::new(),
            created_at: String::new(), updated_at: String::new(),
        }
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
                        // Interface dinamis sesi pelanggan1@gobes:
                        // rx-byte=upload 1111, tx-byte=download 9999.
                        vec!["!re".into(), "=name=<pppoe-pelanggan1@gobes>".into(),
                             "=type=pppoe-in".into(), "=running=true".into(),
                             "=disabled=false".into(),
                             "=rx-byte=1111".into(), "=tx-byte=9999".into()],
                        // Interface dinamis tanpa sesi aktif: tidak
                        // boleh menciptakan pengguna top.
                        vec!["!re".into(), "=name=<pppoe-hantu>".into(),
                             "=type=pppoe-in".into(), "=running=true".into(),
                             "=disabled=false".into(),
                             "=rx-byte=777".into(), "=tx-byte=888".into()],
                        // Counter tidak terbaca: None, bukan 0 palsu.
                        vec!["!re".into(), "=name=ether2".into(), "=type=ether".into(),
                             "=running=true".into(), "=disabled=false".into()],
                        vec!["!done".into()],
                    ],
                    "/ppp/active/print" => vec![
                        // Tanpa bytes-in/out (sebagian ROS): counter
                        // datang dari interface dinamis di atas.
                        vec!["!re".into(), "=name=pelanggan1@gobes".into(),
                             "=address=10.0.0.2".into(), "=uptime=2d".into()],
                        // Sesi ganda varian tanpa domain: dijumlah.
                        vec!["!re".into(), "=name=pelanggan1".into(), "=address=10.0.0.3".into(),
                             "=uptime=1h".into(), "=bytes-in=500".into(), "=bytes-out=1000".into()],
                        // Budi/cici tanpa bytes: counter dari queue.
                        vec!["!re".into(), "=name=budi".into(),
                             "=address=10.0.0.9".into(), "=uptime=3h".into()],
                        vec!["!re".into(), "=name=cici@gobes".into(),
                             "=address=10.0.0.10".into(), "=uptime=4h".into()],
                        // Dodi sudah punya bytes sesi sendiri.
                        vec!["!re".into(), "=name=dodi".into(), "=address=10.0.0.11".into(),
                             "=uptime=5h".into(), "=bytes-in=10".into(), "=bytes-out=20".into()],
                        // Fani tanpa bytes: queue subnet bernama fani
                        // adalah agregat, bukan counter sesinya.
                        vec!["!re".into(), "=name=fani".into(), "=address=10.0.0.12".into(),
                             "=uptime=5h".into()],
                        vec!["!done".into()],
                    ],
                    "/ppp/secret/print" => vec![
                        vec!["!re".into(), "=name=pelanggan1".into(), "=profile=isolir-10M".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.2".into()],
                        vec!["!re".into(), "=name=budi@gobes".into(), "=profile=non-isolir".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.9".into()],
                        // Negasi token + remote-address tetap: eka
                        // bukan isolir profil, tetapi address-list
                        // host .20 memetakannya lewat secret ini.
                        vec!["!re".into(), "=name=eka".into(), "=profile=tidak-isolir".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.20".into()],
                        vec!["!re".into(), "=name=fajar".into(), "=profile=isolir-selesai".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.21".into()],
                        // Dedup @domain: gita hanya dihitung sekali.
                        vec!["!re".into(), "=name=gita".into(), "=profile=isolir".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=pool-pppoe".into()],
                        vec!["!re".into(), "=name=GITA@gobes".into(), "=profile=isolir".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.23".into()],
                        vec!["!done".into()],
                    ],
                    "/ip/hotspot/active/print" => vec![
                        vec!["!re".into(), "=user=voucher1".into(), "=address=10.1.0.2".into(),
                             "=uptime=1h".into(), "=bytes-in=30".into(), "=bytes-out=70".into()],
                        vec!["!done".into()],
                    ],
                    "/ip/hotspot/user/print" => vec![
                        vec!["!re".into(), "=name=voucher1".into(), "=profile=suspend".into(),
                             "=disabled=false".into()],
                        vec!["!re".into(), "=name=VOUCHER1@gobes".into(), "=profile=suspend".into(),
                             "=disabled=false".into()],
                        vec!["!re".into(), "=name=voucher2".into(), "=profile=unsuspended".into(),
                             "=disabled=false".into()],
                        vec!["!done".into()],
                    ],
                    "/ip/firewall/address-list/print" => vec![
                        // Host .20 -> eka lewat remote-address secret;
                        // comment bebas bukan nama.
                        vec!["!re".into(), "=list=isolir".into(), "=address=10.0.0.20/32".into(),
                             "=disabled=false".into(), "=comment=Nama Komentar Bebas".into()],
                        // Subnet bukan satu pengguna: buang.
                        vec!["!re".into(), "=list=isolir".into(), "=address=10.0.0.0/24".into(),
                             "=disabled=false".into(), "=comment=pelanggan1".into()],
                        // Host tak dikenal: IP/comment bukan nama, buang.
                        vec!["!re".into(), "=list=isolir".into(), "=address=10.0.0.99".into(),
                             "=disabled=false".into(), "=comment=hantu-komentar".into()],
                        // List bernegasi bukan list isolir.
                        vec!["!re".into(), "=list=non-isolir".into(), "=address=10.0.0.9".into(),
                             "=disabled=false".into(), "=comment=budi".into()],
                        // Host sesi aktif pelanggan1@gobes: dedup
                        // dengan secret pelanggan1.
                        vec!["!re".into(), "=list=isolir".into(), "=address=10.0.0.2".into(),
                             "=disabled=false".into(), "=comment=bebas".into()],
                        vec!["!done".into()],
                    ],
                    "/queue/simple/print" => vec![
                        // Induk menjumlah anak: buang induknya.
                        vec!["!re".into(), "=name=induk".into(), "=target=10.0.0.0/24".into(),
                             "=bytes=999/999".into(), "=parent=none".into(), "=disabled=false".into()],
                        // Cocok target IP host budi walau nama queue
                        // lain: bytes up/down 200/300 mengisi sesi budi.
                        vec!["!re".into(), "=name=antrean-budi".into(), "=target=10.0.0.9/32".into(),
                             "=bytes=200/300".into(), "=parent=induk".into(), "=disabled=false".into()],
                        // Cocok nama varian @domain cici walau target
                        // IP bukan IP sesinya: mengisi sesi cici.
                        vec!["!re".into(), "=name=cici@lain".into(), "=target=192.168.99.10".into(),
                             "=bytes=40/50".into(), "=parent=none".into(), "=disabled=false".into()],
                        // Cocok dodi tetapi sesi sudah punya counter:
                        // queue trafik yang sama, jangan dobel/ganti.
                        vec!["!re".into(), "=name=dodi".into(), "=target=10.0.0.11".into(),
                             "=bytes=9999/9999".into(), "=parent=none".into(), "=disabled=false".into()],
                        // Tak cocok sesi aktif mana pun: dibuang dari
                        // top_users, bukan jadi pengguna queue.
                        vec!["!re".into(), "=name=hantu".into(), "=target=10.0.0.50".into(),
                             "=bytes=555/666".into(), "=parent=none".into(), "=disabled=false".into()],
                        vec!["!re".into(), "=name=mati".into(), "=target=10.0.0.9".into(),
                             "=bytes=555/555".into(), "=parent=none".into(), "=disabled=true".into()],
                        vec!["!re".into(), "=name=fani".into(), "=target=10.0.0.0/24".into(),
                             "=bytes=777/888".into(), "=parent=none".into(), "=disabled=false".into()],
                        vec!["!done".into()],
                    ],
                    _ => vec![vec!["!done".into()]],
                };
                for sentence in reply {
                    writer.write_all(&encode_sentence(&sentence)).unwrap();
                }
            }
        });
        let m = fake_record(port);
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
        assert_eq!(snap.interfaces.len(), 4);
        assert_eq!(snap.interfaces[0].rx_bytes, Some(123456));
        assert_eq!(snap.interfaces[3].rx_bytes, None,
            "counter interface hilang bukan 0");
        assert_eq!(snap.ppp_active, Some(6));
        let top = |name: &str| snap.top_users.iter().find(|u| u.username == name);
        // Sesi ganda @domain dijumlah; sesi pertama counternya dari
        // interface dinamis (download 9999 + 1000, upload 1111 + 500).
        assert_eq!(top("pelanggan1").map(|u| (u.rx_bytes, u.tx_bytes)),
                   Some((Some(10999), Some(1611))), "{:?}", snap.top_users);
        // Queue cocok target IP / nama @domain mengisi sesi aktif.
        assert_eq!(top("budi").map(|u| (u.kind.as_str(), u.rx_bytes, u.tx_bytes)),
                   Some(("pppoe", Some(300), Some(200))));
        assert_eq!(top("cici").map(|u| (u.rx_bytes, u.tx_bytes)),
                   Some((Some(50), Some(40))));
        assert_eq!(top("fani").map(|u| (u.rx_bytes, u.tx_bytes)),
                   Some((None, None)), "queue subnet agregat bukan top fani");
        // Queue duplikat sesi bercounter tidak menggelembungkan.
        assert_eq!(top("dodi").map(|u| (u.rx_bytes, u.tx_bytes)),
                   Some((Some(20), Some(10))));
        assert!(!snap.top_users.iter().any(|u| u.kind == "queue"
            || ["induk", "mati", "hantu"].contains(&u.username.as_str())),
            "queue tak cocok/induk/nonaktif dibuang: {:?}", snap.top_users);
        // Isolir PPPoE: pelanggan1 + gita (dedup @domain) dari
        // profil, eka dari address-list host via remote-address.
        // Comment/IP/subnet/list bernegasi tidak menambah nama.
        assert_eq!(snap.ppp_isolir_users, vec!["eka", "gita", "pelanggan1"]);
        assert_eq!(snap.ppp_isolir, Some(3));
        assert_eq!(snap.ppp_isolir_active, Some(1), "hanya pelanggan1 aktif");
        assert_eq!(snap.ppp_isolir_active_users, vec!["pelanggan1"]);
        assert_eq!(snap.ppp_isolir_offline_users, vec!["eka", "gita"]);
        assert!(snap.ppp_secret_checked_at_ms > 0);
        assert_eq!(snap.hotspot_isolir_users, vec!["voucher1"]);
        assert_eq!(snap.hotspot_isolir, Some(1));
        assert_eq!(snap.hotspot_isolir_active, Some(1));
        assert_eq!(snap.hotspot_isolir_active_users, vec!["voucher1"]);
        assert!(snap.hotspot_isolir_offline_users.is_empty());
        assert!(snap.hotspot_user_checked_at_ms > 0);
    }

    #[test]
    fn isolir_like_negasi_token() {
        for v in ["isolir", "isolir-10M", "profil-isolasi", "suspend",
                  "isolir-tidak-bayar", "suspend-nonpayment",
                  "flex-isolir", "anon-isolir", "diisolir"] {
            assert!(isolir_like(v), "{v} harus isolir");
        }
        for v in ["non-isolir", "non isolir", "tidak-isolir", "tidak diisolir",
                  "bukan-isolir", "tanpa-isolir", "anti-isolir", "ex-isolir",
                  "isolir-selesai", "isolir-batal", "isolir-off",
                  "nonisolir", "unsuspend", "unsuspended", "reguler-10M"] {
            assert!(!isolir_like(v), "{v} bukan isolir");
        }
    }

    /// Sesi PPPoE/hotspot gagal dibaca (!trap): total isolir dari
    /// secret/user tetap diketahui, tetapi isolir_active harus None
    /// (belum diketahui), bukan Some(0). Queue tanpa sesi aktif yang
    /// terbaca juga dibuang dari top_users.
    #[test]
    fn isolir_active_none_bila_sesi_tak_terbaca() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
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
                        vec!["!re".into(), "=board-name=RB4011".into()],
                        vec!["!done".into()],
                    ],
                    "/interface/print" => vec![
                        vec!["!re".into(), "=name=ether1".into(), "=type=ether".into(),
                             "=running=true".into(), "=disabled=false".into(),
                             "=rx-byte=1".into(), "=tx-byte=2".into()],
                        vec!["!done".into()],
                    ],
                    "/ppp/active/print" | "/ip/hotspot/active/print" => vec![
                        vec!["!trap".into(), "=message=no such command".into()],
                    ],
                    "/ppp/secret/print" => vec![
                        vec!["!re".into(), "=name=pelanggan1".into(), "=profile=isolir".into(),
                             "=disabled=false".into(), "=service=pppoe".into(),
                             "=remote-address=10.0.0.2".into()],
                        vec!["!done".into()],
                    ],
                    "/ip/hotspot/user/print" => vec![
                        vec!["!re".into(), "=name=voucher1".into(), "=profile=suspend".into(),
                             "=disabled=false".into()],
                        vec!["!done".into()],
                    ],
                    "/queue/simple/print" => vec![
                        vec!["!re".into(), "=name=pelanggan1".into(), "=target=10.0.0.2".into(),
                             "=bytes=100/200".into(), "=parent=none".into(),
                             "=disabled=false".into()],
                        vec!["!done".into()],
                    ],
                    _ => vec![vec!["!done".into()]],
                };
                for sentence in reply {
                    writer.write_all(&encode_sentence(&sentence)).unwrap();
                }
            }
        });
        let snap = fetch_snapshot(&fake_record(port), false).unwrap();
        assert_eq!(snap.ppp_isolir, Some(1));
        assert_eq!(snap.ppp_isolir_active, None, "sesi PPPoE tak terbaca");
        assert!(snap.ppp_isolir_active_users.is_empty());
        assert!(snap.ppp_isolir_offline_users.is_empty(),
            "sesi tak terbaca bukan berarti semua offline");
        assert_eq!(snap.hotspot_isolir, Some(1));
        assert_eq!(snap.hotspot_isolir_active, None, "sesi hotspot tak terbaca");
        assert!(snap.top_users.is_empty(),
            "queue tanpa sesi aktif terbaca dibuang: {:?}", snap.top_users);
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

    #[test]
    fn error_mikrotik_diterjemahkan_tanpa_kode_mentah() {
        for (raw, must) in [
            ("Tidak bisa terhubung ke MikroTik 10.0.0.1:8728 (Connection timed out (os error 110)). Cek IP", "tidak menjawab"),
            ("Resource temporarily unavailable (os error 11)", "sibuk"),
            ("Connection refused (os error 111)", "menolak koneksi"),
            ("MikroTik menolak perintah: invalid user name or password (6)", "Login MikroTik ditolak"),
            ("MikroTik menolak perintah: no such item (4)", "tidak ditemukan"),
            ("failed to fill whole buffer", "terputus"),
            ("database is locked", "belum bisa dibaca"),
        ] {
            let out = friendly_mikrotik_error(raw);
            assert!(out.contains(must), "{raw} -> {out}");
            for bad in ["os error", "Resource temporarily", "Connection timed out",
                        "invalid user name", "no such item", "database is locked"] {
                assert!(!out.contains(bad), "{raw} -> {out} masih memuat {bad}");
            }
        }
        // Pesan Indonesia yang sudah jelas tidak diubah maknanya.
        assert_eq!(friendly_mikrotik_error("MikroTik tidak ditemukan"), "MikroTik tidak ditemukan");
        assert!(friendly_mikrotik_error("").contains("belum diketahui"));
        // Error I/O asli diterjemahkan dari jenisnya, tanpa kode.
        let io = std::io::Error::from_raw_os_error(110);
        assert!(friendly_io_cause(&io).contains("tidak menjawab"));
        assert!(!friendly_io_cause(&io).contains("110"));
    }
}
