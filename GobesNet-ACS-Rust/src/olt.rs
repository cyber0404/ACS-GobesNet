use crate::db::{now_rfc3339, Db, OltOnuRecord, OltRecord};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

// SmartOLT HSGQ-E04ID EPON 4 PON, profil HSGQ_E04ID_50224 (MIB 50224)
// yang terbukti di Billing: status .3.3.2.1.3, nama .2, SN/MAC .7,
// jarak .15, RX .3.3.3.1.4, TX .5; RX/TX dibagi 100; dekode port
// basis 16777472 jarak 256; kunci RX/TX berakhiran .0.0.
const BASE: &str = "1.3.6.1.4.1.50224.3.3";

// Guard polling per OLT: Refresh manual, Tes koneksi, Refresh semua, dan
// polling terjadwal tidak boleh berjalan bersamaan untuk OLT yang sama.
// Tanpa ini dua walk SNMP berebut OLT/NAT dan Refresh terasa >30 detik.
fn polling_set() -> &'static Mutex<HashSet<i64>> {
    static SET: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}
pub struct PollGuard(i64);
impl Drop for PollGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = polling_set().lock() { set.remove(&self.0); }
    }
}
pub fn try_acquire_poll(olt_id: i64) -> Option<PollGuard> {
    let mut set = polling_set().lock().ok()?;
    if set.insert(olt_id) { Some(PollGuard(olt_id)) } else { None }
}
pub fn is_polling(olt_id: i64) -> bool {
    polling_set().lock().map(|s| s.contains(&olt_id)).unwrap_or(false)
}


pub fn merge_onus(
    status: &HashMap<String, String>,
    names: &HashMap<String, String>,
    macs: &HashMap<String, String>,
    dist: &HashMap<String, String>,
    rx: &HashMap<String, String>,
    tx: &HashMap<String, String>,
) -> Vec<OltOnuRecord> {
    // Kunci tabel optik berakhiran .0.0, tabel ONU tidak: normalisasi
    // dengan membuang akhiran .0.0 agar keduanya bertemu.
    let norm = |m: &HashMap<String, String>| -> HashMap<String, String> {
        m.iter()
            .map(|(k, v)| (k.strip_suffix(".0.0").unwrap_or(k).to_string(), v.clone()))
            .collect()
    };
    let (status, names, macs, dist, rx, tx) =
        (norm(status), norm(names), norm(macs), norm(dist), norm(rx), norm(tx));
    let now = now_rfc3339();
    let mut keys: Vec<&String> = macs.keys().collect();
    if keys.is_empty() {
        keys = status.keys().collect();
    }
    keys.sort();
    keys.into_iter()
        .map(|idx| {
            let first: i64 = idx.split('.').next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let pon_raw = if first >= 16777472 { (first - 16777472) / 256 + 1 } else { 0 };
            let pon_port = if (1..=4).contains(&pon_raw) { pon_raw } else { 0 };
            let st: i64 = status.get(idx).and_then(|v| v.parse().ok()).unwrap_or(0);
            let power = |m: &HashMap<String, String>| -> Option<f64> {
                m.get(idx)
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|v| v / 100.0)
                    .filter(|v| (-45.0..=10.0).contains(v))
            };
            OltOnuRecord {
                olt_id: 0,
                olt_name: String::new(),
                idx: idx.clone(),
                name: names.get(idx).cloned().unwrap_or_default(),
                mac: macs.get(idx).cloned().unwrap_or_default(),
                pon_port,
                status: if st == 1 { "online".into() } else { "offline".into() },
                rx_power: power(&rx),
                tx_power: power(&tx),
                distance_m: dist.get(idx).and_then(|v| v.parse().ok()).filter(|v| (0..=200000).contains(v)),
                last_seen: now.clone(),
            }
        })
        .collect()
}

fn tlv_len(out: &mut Vec<u8>, n: usize) {
    if n < 128 {
        out.push(n as u8);
    } else if n < 256 {
        out.push(0x81);
        out.push(n as u8);
    } else {
        out.push(0x82);
        out.push((n >> 8) as u8);
        out.push(n as u8);
    }
}
fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut o = vec![tag];
    tlv_len(&mut o, body.len());
    o.extend_from_slice(body);
    o
}
fn oid_enc(oid: &str) -> Vec<u8> {
    let parts: Vec<u32> = oid.split('.').filter_map(|x| x.parse().ok()).collect();
    if parts.len() < 2 {
        return vec![0];
    }
    let mut o = vec![(parts[0] * 40 + parts[1]) as u8];
    for &v in &parts[2..] {
        if v == 0 {
            o.push(0);
            continue;
        }
        let mut stack = vec![];
        let mut x = v;
        while x > 0 {
            stack.push((x & 0x7f) as u8);
            x >>= 7;
        }
        for (i, b) in stack.iter().rev().enumerate() {
            o.push(if i + 1 < stack.len() { b | 0x80 } else { *b });
        }
    }
    o
}
fn oid_dec(body: &[u8]) -> String {
    if body.is_empty() {
        return String::new();
    }
    let mut parts = vec![(body[0] / 40) as u32, (body[0] % 40) as u32];
    let mut cur: u32 = 0;
    for &b in &body[1..] {
        cur = cur.wrapping_shl(7) | (b & 0x7f) as u32;
        if b & 0x80 == 0 {
            parts.push(cur);
            cur = 0;
        }
    }
    parts.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(".")
}
fn read_tlv(data: &[u8], i: usize) -> Option<(u8, usize, usize)> {
    if i + 2 > data.len() {
        return None;
    }
    let tag = data[i];
    let mut l = data[i + 1] as usize;
    let mut hdr = 2;
    if l & 0x80 != 0 {
        let nb = (l & 0x7f) as usize;
        if nb == 0 || nb > 3 || i + 2 + nb > data.len() {
            return None;
        }
        l = data[i + 2..i + 2 + nb].iter().fold(0usize, |a, b| a * 256 + *b as usize);
        hdr = 2 + nb;
    }
    if i + hdr + l > data.len() {
        return None;
    }
    Some((tag, i + hdr, l))
}

fn int_enc(v: i64) -> Vec<u8> {
    let mut bytes = v.to_be_bytes().to_vec();
    while bytes.len() > 1
        && ((bytes[0] == 0 && bytes[1] & 0x80 == 0) || (bytes[0] == 0xff && bytes[1] & 0x80 != 0))
    {
        bytes.remove(0);
    }
    bytes
}

/// Paket GETBULK v2c. max_repetitions kecil (awal 20) supaya respons UDP
/// tidak terfragmentasi lewat ZeroTier/NAT MikroTik: 50 varbind x OID
/// panjang + MAC membuat datagram > MTU dan fragmen UDP dibuang NAT,
/// sedangkan snmpget satu OID (paket kecil) lolos. Itu akar timeout
/// SmartOLT padahal snmpget manual dari .52 berhasil.
fn build_getbulk(request_id: i64, community: &str, oid: &str, max_repetitions: i64) -> Vec<u8> {
    let mut vb = tlv(0x06, &oid_enc(oid));
    vb.extend(tlv(0x05, &[]));
    let mut pdu = tlv(0x02, &int_enc(request_id));
    pdu.extend(tlv(0x02, &[0])); // non-repeaters
    pdu.extend(tlv(0x02, &int_enc(max_repetitions)));
    pdu.extend(tlv(0x30, &tlv(0x30, &vb)));
    let mut msg = tlv(0x02, &[1]); // v2c
    msg.extend(tlv(0x04, community.trim().as_bytes()));
    msg.extend(tlv(0xa5, &pdu));
    tlv(0x30, &msg)
}

struct SnmpResponse {
    request_id: i64,
    error_status: i64,
    varbinds: Vec<(String, String)>,
}

/// Decode OctetString seperti parser Billing terbukti (decodeSn):
/// teks ASCII tercetak dipertahankan, selain itu hex huruf besar;
/// 12/16 hex diformat bertitik dua. Kolom SN/MAC .7: 6 byte selalu
/// MAC biner (EPON SN=MAC) walau byte-nya kebetulan tercetak, agar
/// tidak tampil karakter rusak/binary dan cocok ke modem ACS.
fn decode_octet(body: &[u8], is_sn_mac: bool) -> String {
    let body: &[u8] = {
        let mut b = body;
        while b.last() == Some(&0) { b = &b[..b.len() - 1]; }
        b
    };
    if body.is_empty() { return String::new(); }
    if is_sn_mac && body.len() == 6 {
        return body.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    }
    let printable = body.iter().all(|b| (0x20..=0x7e).contains(b));
    if printable {
        let text = String::from_utf8_lossy(body).trim().to_string();
        if is_sn_mac {
            let clean: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
            if (clean.len() == 12 || clean.len() == 16) && clean.chars().all(|c| c.is_ascii_hexdigit()) {
                return clean.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(":");
            }
            return text.to_uppercase();
        }
        return text;
    }
    let hex: String = body.iter().map(|b| format!("{b:02X}")).collect();
    if is_sn_mac && (hex.len() == 12 || hex.len() == 16) {
        return hex.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(":");
    }
    hex
}

fn parse_int(body: &[u8]) -> i64 {
    let neg = !body.is_empty() && body[0] & 0x80 != 0;
    let mut v: i64 = if neg { -1 } else { 0 };
    for &b in body {
        v = v.wrapping_shl(8) | b as i64;
    }
    v
}

/// Parse respons SNMP: ambil request-id + error-status dari PDU (a2) dan
/// varbind OID=nilai. Respons request-id lain diabaikan pemanggil.
fn parse_response(data: &[u8], base: &str) -> Option<SnmpResponse> {
    let mut request_id = None;
    let mut error_status = 0i64;
    let mut varbinds = Vec::new();
    let mut i = 0usize;
    let mut pdu_ints = 0;
    let mut in_pdu = false;
    while let Some((tag, start, l)) = read_tlv(data, i) {
        if tag == 0xa2 {
            in_pdu = true;
        } else if in_pdu && tag == 0x02 && pdu_ints < 3 {
            let v = parse_int(&data[start..start + l]);
            if pdu_ints == 0 {
                request_id = Some(v);
            } else if pdu_ints == 1 {
                error_status = v;
            }
            pdu_ints += 1;
        } else if tag == 0x06 {
            let oid = oid_dec(&data[start..start + l]);
            if let Some((vtag, vstart, vl)) = read_tlv(data, start + l) {
                if oid.starts_with(&format!("{base}.")) && !matches!(vtag, 0x80 | 0x81 | 0x82) {
                    let body = &data[vstart..vstart + vl];
                    let val = if vtag == 0x04 {
                        decode_octet(body, base.ends_with(".2.1.7"))
                    } else if vtag == 0x06 {
                        oid_dec(body)
                    } else {
                        parse_int(body).to_string()
                    };
                    varbinds.push((oid, val));
                }
            }
        }
        i = if matches!(tag, 0x30 | 0xa2) { start } else { start + l };
        if i >= data.len() {
            break;
        }
    }
    Some(SnmpResponse { request_id: request_id?, error_status, varbinds })
}

/// Walk GETBULK satu subtree. Tenggat 90 detik per walk (OLT lewat
/// ZeroTier ping ~172ms dan lambat menjawab walk besar), timeout per
/// percobaan 10 detik (sama sesi walk Billing), retry 3x sambil menurunkan max-repetitions
/// 20 -> 10 -> 5 -> 1 bila timeout/tooBig, request-id berubah tiap
/// permintaan dan respons divalidasi request-id + alamat sumber.
/// Community tidak pernah masuk log/error.
pub fn snmp_walk(
    host: &str,
    port: u16,
    community: &str,
    base: &str,
) -> Result<HashMap<String, String>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|_| "Gagal membuka socket SNMP".to_string())?;
    let target: std::net::SocketAddr = (host, port)
        .to_socket_addrs()
        .map_err(|_| format!("Host OLT {host} tidak bisa diresolusi"))?
        .next()
        .ok_or_else(|| format!("Host OLT {host} tidak bisa diresolusi"))?;
    sock.connect(target)
        .map_err(|_| format!("Tidak bisa menghubungi SNMP {host}:{port}"))?;
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut out = HashMap::new();
    let mut cur = base.to_string();
    let mut request_id: i64 = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(1)
        & 0x3fff_ffff)
        .max(1);
    let mut max_rep: i64 = 20;
    for _ in 0..4000 {
        if Instant::now() >= deadline {
            return Err(format!("Walk SNMP {base} ke {host}:{port} melewati tenggat 90 detik ({} baris terbaca); hasil parsial tidak dipakai", out.len()));
        }
        let mut response = None;
        let mut attempt_rep = max_rep;
        for _attempt in 0..4 {
            let remain = deadline.saturating_duration_since(Instant::now());
            if remain.is_zero() {
                break;
            }
            request_id = request_id.wrapping_add(1).max(1);
            let msg = build_getbulk(request_id, community, &cur, attempt_rep);
            sock.set_read_timeout(Some(remain.min(Duration::from_secs(10)))).ok();
            sock.send(&msg)
                .map_err(|_| format!("Tidak bisa mengirim SNMP ke {host}:{port} (cek host/NAT MikroTik)"))?;
            let attempt_deadline = Instant::now() + Duration::from_secs(10);
            let mut buf = [0u8; 65535];
            loop {
                match sock.recv(&mut buf) {
                    Ok(n) => {
                        if let Some(resp) = parse_response(&buf[..n], base) {
                            if resp.request_id == request_id {
                                response = Some(resp);
                                break;
                            }
                        }
                        if Instant::now() >= attempt_deadline {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            if let Some(resp) = &response {
                if resp.error_status == 1 && attempt_rep > 1 {
                    // tooBig: turunkan ukuran respons dan coba lagi.
                    attempt_rep = (attempt_rep / 2).max(1);
                    response = None;
                    continue;
                }
                max_rep = attempt_rep;
                break;
            }
            // Timeout: mungkin fragmen UDP dibuang; kecilkan respons.
            if attempt_rep > 1 {
                attempt_rep = (attempt_rep / 2).max(1);
            }
        }
        let Some(resp) = response else {
            return Err(if out.is_empty() {
                format!("Timeout SNMP ke {host}:{port} — snmpget manual perlu dibandingkan; cek community tersimpan di ACS sama dengan Billing/OLT")
            } else {
                format!("Walk SNMP {base} ke {host}:{port} terputus di tengah ({} baris terbaca); hasil parsial tidak dipakai", out.len())
            });
        };
        if resp.error_status != 0 {
            return Err(format!("OLT {host}:{port} menolak SNMP (error-status {}){}", resp.error_status,
                if out.is_empty() { String::new() } else { format!(" sesudah {} baris; hasil parsial tidak dipakai", out.len()) }));
        }
        if resp.varbinds.is_empty() {
            break;
        }
        let last_oid = resp.varbinds.last().unwrap().0.clone();
        for (oid, val) in resp.varbinds {
            out.insert(oid[base.len() + 1..].to_string(), val);
        }
        if last_oid == cur {
            break;
        }
        cur = last_oid;
    }
    if out.is_empty() {
        Err(format!("Walk SNMP {base} kosong dari {host}:{port}"))
    } else {
        Ok(out)
    }
}

/// Poll satu OLT (multi-OLT): baca konfigurasi dari baris olts, ganti
/// cache ONU milik OLT itu saja, catat last_poll/success/error di barisnya.
/// Profil generic memakai pohon MIB HSGQ 50224 yang sama (satu-satunya
/// MIB yang terbukti); label profil membedakan pencatatan saja.
/// Community tidak pernah masuk error/log.

/// Error pencatatan DB untuk permukaan UI: bahasa sederhana, tanpa
/// pesan mentah database/sistem.
fn friendly_olt_db_error(raw: &str) -> String {
    let low = raw.to_lowercase();
    if ["database is locked", "no such table", "unique constraint",
        "foreign key", "disk i/o", "readonly", "os error"]
        .iter().any(|n| low.contains(n)) {
        return "Hasil polling OLT gagal dicatat di server ACS. Coba Cek ulang; bila berulang, periksa ruang disk server.".into();
    }
    raw.trim().to_string()
}

pub fn poll_olt(db: &Db, olt_id: i64) -> Result<usize, String> {
    let olt = db.get_olt(olt_id).ok().flatten()
        .ok_or_else(|| "OLT tidak ditemukan".to_string())?;
    // Sedang dipolling jalur lain: tolak jujur tanpa menimpa last_poll/error.
    let Some(_guard) = try_acquire_poll(olt_id) else {
        return Err(format!("Polling OLT {} sedang berjalan, tunggu sampai selesai lalu coba lagi", olt.name));
    };
    // Jadwal berkala dihitung dari awal polling ini (manual maupun
    // otomatis), bukan dari selesainya walk SNMP.
    let _ = db.mark_olt_poll_started(olt_id);
    let result = poll_one(db, &olt);
    if let Err(e) = db.set_olt_poll_result(olt_id, result.is_ok(),
        result.as_ref().err().map(|e| e.as_str()).unwrap_or_default()) {
        if result.is_ok() {
            return Err(format!("Polling berhasil tetapi hasil gagal dicatat. {}", friendly_olt_db_error(&e.to_string())));
        }
    }
    result
}

fn poll_one(db: &Db, olt: &OltRecord) -> Result<usize, String> {
    poll_one_with(db, olt, &snmp_walk)
}

/// Inti poll dengan walk SNMP yang bisa disuntik (unit test memakai walk
/// tiruan; produksi selalu snmp_walk UDP asli).
fn poll_one_with(
    db: &Db,
    olt: &OltRecord,
    walk: &dyn Fn(&str, u16, &str, &str) -> Result<HashMap<String, String>, String>,
) -> Result<usize, String> {
    let host = olt.host.trim().to_string();
    let port: u16 = u16::try_from(olt.port).unwrap_or(161);
    let community = olt.community.clone();
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("Host OLT {} belum diisi/valid", olt.name));
    }
    if community.is_empty() {
        return Err(format!("Community SNMP OLT {} belum diisi", olt.name));
    }
    // Walk status/nama khusus: gabung maks 3x (parsial di OLT ini).
    let mut status = HashMap::new();
    let mut names = HashMap::new();
    let mut names_failed = false;
    for _ in 0..3 {
        match walk(&host, port, &community, &format!("{BASE}.2.1.3")) {
            Ok(m) => status.extend(m),
            // Gagal total (timeout/kirim gagal, belum ada data): mengulang
            // walk yang sama hanya menambah 10 dtk per putaran, apalagi
            // pada refresh semua OLT. Data parsial tetap digabung di atas.
            Err(e) if status.is_empty() => return Err(e),
            Err(_) => break,
        }
        if !names_failed {
            match walk(&host, port, &community, &format!("{BASE}.2.1.2")) {
                Ok(m) => names.extend(m),
                Err(e) if names.is_empty() => return Err(format!("Nama ONU OLT gagal dibaca: {e}")),
                Err(_) => names_failed = true,
            }
        }
        if status.len() >= names.len() && !status.is_empty() && names.len() == status.len() {
            break;
        }
    }
    if status.is_empty() {
        return Err("Status ONU OLT kosong".into());
    }
    // Walk MAC digabung-ulang seperti status: merge memakai kunci MAC,
    // walk MAC parsial akan menghilangkan ONU dari cache.
    let mut macs = HashMap::new();
    for _ in 0..3 {
        match walk(&host, port, &community, &format!("{BASE}.2.1.7")) {
            Ok(m) => macs.extend(m),
            Err(e) if macs.is_empty() => return Err(e),
            Err(_) => break,
        }
        if macs.len() >= status.len() { break; }
    }
    // Guard cache: hasil jauh lebih sedikit dari status = walk terpotong
    // (OID menaik PON1..PON4, parsial menyisakan PON awal saja).
    // Pertahankan cache lama, laporkan error, jangan timpa.
    if macs.len() < status.len() {
        return Err(format!(
            "Walk SNMP OLT {} tidak lengkap ({}/{} ONU terbaca); cache lama dipertahankan, coba Refresh lagi",
            olt.name, macs.len(), status.len()));
    }
    let dist = walk(&host, port, &community, &format!("{BASE}.2.1.15"))
        .map_err(|e| format!("Jarak ONU OLT gagal dibaca, cache lama dipertahankan: {e}"))?;
    let rx = walk(&host, port, &community, &format!("{BASE}.3.1.4"))
        .map_err(|e| format!("RX ONU OLT gagal dibaca, cache lama dipertahankan: {e}"))?;
    let tx = walk(&host, port, &community, &format!("{BASE}.3.1.5"))
        .map_err(|e| format!("TX ONU OLT gagal dibaca, cache lama dipertahankan: {e}"))?;
    let mut onus = merge_onus(&status, &names, &macs, &dist, &rx, &tx);
    if onus.is_empty() {
        return Err("Tidak ada ONU terbaca dari OLT".into());
    }
    if onus.len() < status.len() {
        return Err(format!(
            "Hasil OLT {} tidak lengkap ({}/{} ONU); cache lama dipertahankan, coba Refresh lagi",
            olt.name, onus.len(), status.len()));
    }
    for onu in &mut onus {
        onu.olt_id = olt.id;
        onu.olt_name = olt.name.clone();
    }
    match db.get_olt(olt.id) {
        Ok(Some(_)) => {}
        Ok(None) => return Err("OLT sudah dihapus saat polling berjalan; cache tidak ditulis".into()),
        Err(e) => return Err(friendly_olt_db_error(&e.to_string())),
    }
    // Kontrak jam: last_seen tiap ONU (diisi merge_onus) adalah jam
    // bacaan polling ini dan menjadi created_at sampel histori bila
    // sampel dicatat. Histori disampling di lapisan DB (status
    // berubah / RX-TX berubah >=0,5 dB / sampel terakhir >5 menit),
    // jadi baris histori teratas boleh lebih lama dari last_seen;
    // UI wajib melabeli ketertinggalan itu (oltHistoryLagNote),
    // bukan menyamakan jamnya dengan mengarang sampel.
    db.replace_olt_onus(olt.id, &onus).map_err(|e| friendly_olt_db_error(&e.to_string()))?;
    Ok(onus.len())
}

/// Refresh semua OLT berurutan (SNMP berat, STB kecil: jangan paralel).
/// Kegagalan satu OLT tidak menghentikan OLT berikutnya.
pub fn poll_all_olts(db: &Db) -> Result<Vec<(OltRecord, Result<usize, String>)>, String> {
    Ok(db.list_olts().map_err(|e| friendly_olt_db_error(&e.to_string()))?.into_iter()
        .map(|olt| {
            let result = poll_olt(db, olt.id);
            (olt, result)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn guard_polling_tidak_ganda() {
        let g = try_acquire_poll(987654).expect("akuisisi pertama");
        assert!(is_polling(987654));
        assert!(try_acquire_poll(987654).is_none(), "poll kedua harus ditolak");
        assert!(try_acquire_poll(987655).is_some(), "OLT lain tetap boleh");
        drop(g);
        assert!(!is_polling(987654));
        assert!(try_acquire_poll(987654).is_some());
    }

    #[test]
    fn paket_getbulk_dan_parse_respons() {
        let pkt = build_getbulk(12345, "public", "1.3.6.1.4.1.50224.3.3.2.1.3", 20);
        assert_eq!(pkt[0], 0x30);
        assert!(pkt.windows(6).any(|w| w == b"public"));
        assert!(pkt.contains(&0xa5));
        let mut vb = tlv(0x06, &oid_enc("1.3.6.1.4.1.50224.3.3.2.1.3.16777472.1"));
        vb.extend(tlv(0x02, &[1]));
        let mut pdu = tlv(0x02, &int_enc(12345));
        pdu.extend(tlv(0x02, &[0]));
        pdu.extend(tlv(0x02, &[0]));
        pdu.extend(tlv(0x30, &tlv(0x30, &vb)));
        let mut msg = tlv(0x02, &[1]);
        msg.extend(tlv(0x04, b"public"));
        msg.extend(tlv(0xa2, &pdu));
        let resp = parse_response(&tlv(0x30, &msg), "1.3.6.1.4.1.50224.3.3.2.1.3").unwrap();
        assert_eq!(resp.request_id, 12345);
        assert_eq!(resp.error_status, 0);
        assert_eq!(resp.varbinds.len(), 1);
        assert_eq!(resp.varbinds[0].1, "1");
        // tooBig terbaca error-status 1
        let mut pdu2 = tlv(0x02, &int_enc(7));
        pdu2.extend(tlv(0x02, &[1]));
        pdu2.extend(tlv(0x02, &[0]));
        pdu2.extend(tlv(0x30, &[]));
        let mut msg2 = tlv(0x02, &[1]);
        msg2.extend(tlv(0x04, b"public"));
        msg2.extend(tlv(0xa2, &pdu2));
        assert_eq!(parse_response(&tlv(0x30, &msg2), "1.3.6.1").unwrap().error_status, 1);
    }

    #[test]
    fn decode_sn_mac_biner_dan_serial() {
        // MAC 6 byte semua >= 9 dan sebagian tercetak: dulu tampil rusak.
        assert_eq!(decode_octet(&[0x88, 0xd2, 0x74, 0x2b, 0x90, 0x0d], true), "88:D2:74:2B:90:0D");
        assert_eq!(decode_octet(b"ABCDEF", true), "41:42:43:44:45:46");
        assert_eq!(decode_octet(b"HWTC12345678", true), "HWTC12345678");
        assert_eq!(decode_octet(b"88d2742b900d", true), "88:D2:74:2B:90:0D");
        assert_eq!(decode_octet(&[0x5a, 0x49, 0x43, 0x47, 0x00], true), "ZICG");
        assert_eq!(decode_octet("Pelanggan A".as_bytes(), false), "Pelanggan A");
        assert_eq!(decode_octet(&[0xff, 0x01], false), "FF01");
        assert!(!decode_octet(&[0x88, 0xd2, 0x74, 0x2b, 0x90, 0x0d], true).chars().any(|c| c.is_control()));
    }

    #[test]
    fn fixture_230_onu_hsgq() {
        let (mut status, mut names, mut macs, mut dist, mut rx, mut tx) =
            (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let counts = [64, 63, 52, 51];
        let mut n = 0;
        for (port, count) in counts.iter().enumerate() {
            for i in 0..*count {
                n += 1;
                let idx = format!("{}", 16777472 + port * 256 + i);
                status.insert(idx.clone(), "1".into());
                names.insert(idx.clone(), format!("ONU-{n}"));
                macs.insert(idx.clone(), format!("AA:BB:CC:{:02X}:{:02X}:{:02X}", port, i, n % 256));
                dist.insert(idx.clone(), format!("{}", 500 + n));
                if n % 29 != 0 {
                    rx.insert(format!("{idx}.0.0"), "-2315".into());
                    tx.insert(format!("{idx}.0.0"), "212".into());
                }
            }
        }
        let onus = merge_onus(&status, &names, &macs, &dist, &rx, &tx);
        assert_eq!(onus.len(), 230);
        assert_eq!(onus.iter().filter(|o| o.status == "online").count(), 230);
        for (port, count) in counts.iter().enumerate() {
            assert_eq!(onus.iter().filter(|o| o.pon_port == port as i64 + 1).count(), *count);
        }
        let with_rx: Vec<_> = onus.iter().filter(|o| o.rx_power.is_some()).collect();
        assert_eq!(with_rx.len(), 223);
        assert!((with_rx[0].rx_power.unwrap() + 23.15).abs() < 0.001);
        assert!((with_rx[0].tx_power.unwrap() - 2.12).abs() < 0.001);
        assert!(onus.iter().all(|o| o.distance_m.unwrap() >= 501));
    }

    #[test]
    fn rx_patokan_ukun_pakade_payung_dari_mentah_olt_sendiri() {
        // Mentah SNMP -2619 dibagi 100 = -26,19 dBm per ONU dari
        // kunci idx masing-masing, bukan salinan satu ONU ke lain.
        let (mut status, mut names, mut macs, mut dist, mut rx, mut tx) =
            (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        for (i, name) in ["MDM6-UKUN-AP", "PNG-PAKADE", "TMP5-PAYUNG"].iter().enumerate() {
            let idx = format!("{}", 16777472 + i);
            status.insert(idx.clone(), "1".into());
            names.insert(idx.clone(), name.to_string());
            macs.insert(idx.clone(), format!("AA:BB:CC:DD:EE:{i:02X}"));
            dist.insert(idx.clone(), "800".into());
            rx.insert(format!("{idx}.0.0"), "-2619".into());
            tx.insert(format!("{idx}.0.0"), "212".into());
        }
        let onus = merge_onus(&status, &names, &macs, &dist, &rx, &tx);
        assert_eq!(onus.len(), 3);
        assert!(onus.iter().all(|o| (o.rx_power.unwrap() + 26.19).abs() < 0.001));
        assert_eq!(onus.iter().map(|o| o.mac.clone()).collect::<std::collections::HashSet<_>>().len(), 3);
    }

    #[test]
    fn poll_sukses_dua_olt_isolasi_cache() {
        use crate::db::OltInput;
        let path = std::env::temp_dir().join(format!("rust-acs-poll-{}-{}.db",
            std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mk = |name: &str, host: &str| db.create_olt(&OltInput {
            name: name.into(), host: host.into(), port: 161,
            community: Some("rahasia".into()), profile: "HSGQ_E04ID_50224".into(),
            polling_enabled: true, poll_secs: 300, rx_weak_threshold: -24.0,
        }).unwrap();
        let olt_x = mk("OLT X", "10.0.0.1");
        let olt_y = mk("OLT Y", "10.0.0.2");
        // Walk tiruan: idx sama di kedua OLT, nama/jumlah beda per host.
        let walk = |host: &str, _port: u16, community: &str, base: &str|
            -> Result<HashMap<String, String>, String> {
            assert_eq!(community, "rahasia");
            let (prefix, count) = if host == "10.0.0.1" { ("ONU-X", 3) } else { ("ONU-Y", 2) };
            let mut m = HashMap::new();
            for i in 0..count {
                let idx = format!("{}", 16777472 + i);
                if base.ends_with(".2.1.3") { m.insert(idx, "1".into()); }
                else if base.ends_with(".2.1.2") { m.insert(idx, format!("{prefix}-{}", i + 1)); }
                else if base.ends_with(".2.1.7") { m.insert(idx, format!("AA:BB:CC:DD:EE:{i:02X}")); }
                else if base.ends_with(".2.1.15") { m.insert(idx, format!("{}", 600 + i)); }
                else if base.ends_with(".3.1.4") { m.insert(format!("{idx}.0.0"), "-2315".into()); }
                else if base.ends_with(".3.1.5") { m.insert(format!("{idx}.0.0"), "212".into()); }
            }
            Ok(m)
        };
        assert_eq!(poll_one_with(&db, &olt_x, &walk).unwrap(), 3);
        assert_eq!(poll_one_with(&db, &olt_y, &walk).unwrap(), 2);
        let all = db.list_olt_onus(None).unwrap();
        assert_eq!(all.len(), 5, "idx sama di dua OLT harus coexist");
        assert_eq!(db.list_olt_onus(Some(olt_x.id)).unwrap().len(), 3);
        assert_eq!(db.list_olt_onus(Some(olt_y.id)).unwrap()[0].olt_name, "OLT Y");
        // Poll ulang OLT X tidak menyentuh cache OLT Y.
        assert_eq!(poll_one_with(&db, &olt_x, &walk).unwrap(), 3);
        assert_eq!(db.list_olt_onus(Some(olt_y.id)).unwrap().len(), 2);
        // Community kosong -> error jujur menyebut nama OLT, tanpa nilai rahasia.
        let olt_z = db.create_olt(&OltInput { name: "OLT Z".into(), host: "10.0.0.3".into(),
            port: 161, community: None, profile: "generic".into(), polling_enabled: false,
            poll_secs: 300, rx_weak_threshold: -24.0 }).unwrap();
        let err = poll_one_with(&db, &olt_z, &walk).unwrap_err();
        assert!(err.contains("OLT Z") && err.contains("Community"));
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn poll_parsial_tidak_menimpa_cache() {
        use crate::db::OltInput;
        let path = std::env::temp_dir().join(format!("rust-acs-partial-{}-{}.db",
            std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let olt = db.create_olt(&OltInput {
            name: "OLT P".into(), host: "10.0.0.9".into(), port: 161,
            community: Some("x".into()), profile: "HSGQ_E04ID_50224".into(),
            polling_enabled: true, poll_secs: 300, rx_weak_threshold: -24.0,
        }).unwrap();
        // Status 4 ONU (PON1-4), MAC hanya 1 (walk terpotong).
        let walk = |_h: &str, _p: u16, _c: &str, base: &str| -> Result<HashMap<String, String>, String> {
            let mut m = HashMap::new();
            if base.ends_with(".2.1.3") || base.ends_with(".2.1.2") {
                for pon in 0..4 { m.insert(format!("{}", 16777472 + pon * 256), "1".into()); }
            } else if base.ends_with(".2.1.7") {
                m.insert("16777472".into(), "AA:BB:CC:DD:EE:01".into());
            }
            Ok(m)
        };
        let err = poll_one_with(&db, &olt, &walk).unwrap_err();
        assert!(err.contains("tidak lengkap"), "{err}");
        assert!(db.list_olt_onus(Some(olt.id)).unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn jam_histori_sampel_pertama_sama_dengan_detail() {
        use crate::db::OltInput;
        let path = std::env::temp_dir().join(format!("rust-acs-hist-{}-{}.db",
            std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let olt = db.create_olt(&OltInput {
            name: "OLT H".into(), host: "10.0.0.7".into(), port: 161,
            community: Some("x".into()), profile: "HSGQ_E04ID_50224".into(),
            polling_enabled: true, poll_secs: 300, rx_weak_threshold: -24.0,
        }).unwrap();
        let walk = |_h: &str, _p: u16, _c: &str, base: &str|
            -> Result<HashMap<String, String>, String> {
            let mut m = HashMap::new();
            let idx = "16777472".to_string();
            if base.ends_with(".2.1.3") { m.insert(idx, "1".into()); }
            else if base.ends_with(".2.1.2") { m.insert(idx, "TMP5".into()); }
            else if base.ends_with(".2.1.7") { m.insert(idx, "AA:BB:CC:DD:EE:05".into()); }
            else if base.ends_with(".2.1.15") { m.insert(idx, "700".into()); }
            else if base.ends_with(".3.1.4") { m.insert(format!("{idx}.0.0"), "-2315".into()); }
            else if base.ends_with(".3.1.5") { m.insert(format!("{idx}.0.0"), "212".into()); }
            Ok(m)
        };
        assert_eq!(poll_one_with(&db, &olt, &walk).unwrap(), 1);
        let detail = &db.list_olt_onus(Some(olt.id)).unwrap()[0];
        let history = db.olt_history(olt.id, &detail.idx, Some(10)).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].created_at, detail.last_seen,
            "sampel histori yang dicatat memakai jam bacaan detail yang sama");
        // Poll kedua tanpa perubahan dalam <5 menit: detail maju,
        // histori tidak ditambah sampel karangan (UI melabelinya).
        assert_eq!(poll_one_with(&db, &olt, &walk).unwrap(), 1);
        assert_eq!(db.olt_history(olt.id, &detail.idx, Some(10)).unwrap().len(), 1,
            "histori tertinggal karena sampling, bukan sampel palsu");
        assert!(friendly_olt_db_error("database is locked").contains("gagal dicatat"));
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }
}
