use crate::db::{now_rfc3339, Db, OltOnuRecord, OltRecord};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

// SmartOLT HSGQ-E04ID EPON 4 PON, profil HSGQ_E04ID_50224 (MIB 50224)
// yang terbukti di Billing: status .3.3.2.1.3, nama .2, SN/MAC .7,
// jarak .15, RX .3.3.3.1.4, TX .5; RX/TX dibagi 100; dekode port
// basis 16777472 jarak 256; kunci RX/TX berakhiran .0.0.
const BASE: &str = "1.3.6.1.4.1.50224.3.3";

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
            let pon_port = if first >= 16777472 { (first - 16777472) / 256 + 1 } else { 0 };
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
                distance_m: dist.get(idx).and_then(|v| v.parse().ok()).filter(|v| *v >= 0),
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
        cur = (cur << 7) | (b & 0x7f) as u32;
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

/// Walk GETBULK satu subtree, tenggat total 10 detik (cara Billing).
/// Community tidak pernah masuk log/error.
pub fn snmp_walk(
    host: &str,
    port: u16,
    community: &str,
    base: &str,
) -> Result<HashMap<String, String>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|_| "Gagal membuka socket SNMP".to_string())?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut out = HashMap::new();
    let mut cur = base.to_string();
    for _ in 0..2000 {
        if Instant::now() >= deadline {
            break;
        }
        let mut vb = tlv(0x06, &oid_enc(&cur));
        vb.extend(tlv(0x05, &[]));
        let mut pdu = tlv(0x02, &[0x2b]);
        pdu.extend(tlv(0x02, &[0]));
        pdu.extend(tlv(0x02, &[50]));
        pdu.extend(tlv(0x30, &tlv(0x30, &vb)));
        let mut msg = tlv(0x02, &[1]);
        msg.extend(tlv(0x04, community.as_bytes()));
        msg.extend(tlv(0xa5, &pdu));
        let msg = tlv(0x30, &msg);
        let mut buf = [0u8; 65535];
        let mut got = None;
        for _ in 0..3 {
            let remain = deadline.saturating_duration_since(Instant::now());
            if remain.is_zero() {
                break;
            }
            sock.set_read_timeout(Some(remain.min(Duration::from_secs(3)))).ok();
            sock.send_to(&msg, (host, port))
                .map_err(|_| format!("Tidak bisa mengirim SNMP ke {host}:{port} (cek host/NAT MikroTik)"))?;
            if let Ok((n, _)) = sock.recv_from(&mut buf) {
                got = Some(n);
                break;
            }
        }
        let Some(n) = got else {
            return if out.is_empty() {
                Err(format!(
                    "Timeout SNMP ke {host}:{port} — cek community, izin sumber ACS di MikroTik (UDP 161), dan host OLT"
                ))
            } else {
                Ok(out)
            };
        };
        let data = &buf[..n];
        let mut i = 0usize;
        let mut found: Vec<(String, String)> = Vec::new();
        while let Some((tag, start, l)) = read_tlv(data, i) {
            if tag == 0x06 {
                let oid = oid_dec(&data[start..start + l]);
                if let Some((vtag, vstart, vl)) = read_tlv(data, start + l) {
                    if oid.starts_with(&format!("{base}.")) && vtag != 0x80 && vtag != 0x81 && vtag != 0x82 {
                        let body = &data[vstart..vstart + vl];
                        let val = if vtag == 0x04 {
                            if vl == 6 && body.iter().any(|b| *b < 9) {
                                body.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
                            } else {
                                String::from_utf8_lossy(body).trim().to_string()
                            }
                        } else {
                            let neg = vl > 0 && body[0] & 0x80 != 0;
                            let mut v: i64 = if neg { -1 } else { 0 };
                            for &b in body {
                                v = (v << 8) | b as i64;
                            }
                            v.to_string()
                        };
                        found.push((oid, val));
                    }
                }
            }
            i = if matches!(tag, 0x30 | 0xa2) { start } else { start + l };
            if i >= data.len() {
                break;
            }
        }
        if found.is_empty() {
            break;
        }
        let last_oid = found.last().unwrap().0.clone();
        for (oid, val) in found {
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
pub fn poll_olt(db: &Db, olt_id: i64) -> Result<usize, String> {
    let olt = db.get_olt(olt_id).ok().flatten()
        .ok_or_else(|| "OLT tidak ditemukan".to_string())?;
    let result = poll_one(db, &olt);
    let _ = db.set_olt_poll_result(olt_id, result.is_ok(),
        result.as_ref().err().map(|e| e.as_str()).unwrap_or_default());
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
    let macs = walk(&host, port, &community, &format!("{BASE}.2.1.7"))?;
    let dist = walk(&host, port, &community, &format!("{BASE}.2.1.15")).unwrap_or_default();
    let rx = walk(&host, port, &community, &format!("{BASE}.3.1.4")).unwrap_or_default();
    let tx = walk(&host, port, &community, &format!("{BASE}.3.1.5")).unwrap_or_default();
    let mut onus = merge_onus(&status, &names, &macs, &dist, &rx, &tx);
    if onus.is_empty() {
        return Err("Tidak ada ONU terbaca dari OLT".into());
    }
    for onu in &mut onus {
        onu.olt_id = olt.id;
        onu.olt_name = olt.name.clone();
    }
    db.replace_olt_onus(olt.id, &onus).map_err(|e| e.to_string())?;
    Ok(onus.len())
}

/// Refresh semua OLT berurutan (SNMP berat, STB kecil: jangan paralel).
/// Kegagalan satu OLT tidak menghentikan OLT berikutnya.
pub fn poll_all_olts(db: &Db) -> Vec<(OltRecord, Result<usize, String>)> {
    db.list_olts().unwrap_or_default().into_iter()
        .map(|olt| {
            let result = poll_olt(db, olt.id);
            (olt, result)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn poll_sukses_dua_olt_isolasi_cache() {
        use crate::db::OltInput;
        let path = std::env::temp_dir().join(format!("rust-acs-poll-{}-{}.db",
            std::process::id(), now_rfc3339().replace(':', "-")));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let mk = |name: &str, host: &str| db.create_olt(&OltInput {
            name: name.into(), host: host.into(), port: 161,
            community: Some("rahasia".into()), profile: "HSGQ_E04ID_50224".into(),
            polling_enabled: true, poll_secs: 300, rx_weak_threshold: -27.0,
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
            poll_secs: 300, rx_weak_threshold: -27.0 }).unwrap();
        let err = poll_one_with(&db, &olt_z, &walk).unwrap_err();
        assert!(err.contains("OLT Z") && err.contains("Community"));
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }
}
