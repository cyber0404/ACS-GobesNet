//! Backup database ACS ke Telegram admin (keputusan Imam
//! 2026-12-25: backup ke Telegram saja, sayang disk, jadwal tiap
//! hari 00.00 WIB). Token bot + chat ID diisi Imam sendiri di
//! Pengaturan panel (tersamar, kosong = yang lama dipertahankan);
//! tidak pernah ditulis ke log/chat/repo.
//!
//! Alur: VACUUM INTO berkas sementara -> gzip -> pecah per 45 MB
//! bila perlu (batas dokumen bot Telegram 50 MB) -> sendDocument
//! tiap bagian, respons Telegram diverifikasi (ok + message_id).
//! Rotasi lokal ketat HANYA sesudah Telegram terverifikasi:
//! simpan 1 kelompok backup terbaru di folder backups dan 2
//! backup update terbaru. Gagal kirim: backup lokal terakhir
//! TIDAK dihapus, status gagal jujur, coba lagi maks 3x/hari
//! berjeda 15 menit (anti spam).

use crate::briefing::{wib_from_unix, wib_now, WibNow};
use crate::db::Db;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const DEFAULT_TIME: &str = "00:00";
const PART_BYTES: u64 = 45_000_000;
const MAX_ATTEMPTS_PER_DAY: i64 = 3;
const RETRY_SPACING_SECS: i64 = 900;

static RUN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn enabled(settings: &HashMap<String, String>) -> bool {
    // Bawaan aktif sesuai perintah Imam; hanya mati bila Imam
    // sendiri memilih Nonaktif di Pengaturan.
    settings.get("telegram_backup_enabled").map(|v| v != "false").unwrap_or(true)
}

pub fn schedule_time(settings: &HashMap<String, String>) -> String {
    settings.get("telegram_backup_time")
        .and_then(|v| parse_time(v))
        .unwrap_or_else(|| DEFAULT_TIME.to_string())
}

pub fn parse_time(raw: &str) -> Option<String> {
    let raw = raw.trim().replace('.', ":");
    let (h, m) = raw.split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    if h > 23 || m > 59 { return None; }
    Some(format!("{h:02}:{m:02}"))
}

pub fn valid_token(raw: &str) -> bool {
    let raw = raw.trim();
    // Bentuk token bot: <angka>:<huruf/angka/-/_>
    match raw.split_once(':') {
        Some((id, secret)) => !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
            && secret.len() >= 20
            && secret.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        None => false,
    }
}

pub fn valid_chat_id(raw: &str) -> bool {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix('@') {
        return name.len() >= 5 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    }
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

fn setting_i64(settings: &HashMap<String, String>, key: &str) -> i64 {
    settings.get(key).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// Keputusan jadwal murni (diuji unit): Some(alasan) bila backup
/// harus jalan sekarang. `after_update_ready` = proses sudah
/// sehat sesudah update dan versi ini belum pernah terkirim.
pub fn schedule_due(
    settings: &HashMap<String, String>,
    now: &WibNow,
    unix: i64,
    after_update_ready: bool,
) -> Option<&'static str> {
    if !enabled(settings) { return None; }
    let token = settings.get("telegram_backup_token").map(|v| v.trim()).unwrap_or("");
    let chat = settings.get("telegram_backup_chat_id").map(|v| v.trim()).unwrap_or("");
    if !valid_token(token) || !valid_chat_id(chat) { return None; }
    let attempts_today = if settings.get("telegram_backup_attempts_date").map(|v| v.as_str()) == Some(now.date.as_str()) {
        setting_i64(settings, "telegram_backup_attempts")
    } else { 0 };
    if attempts_today >= MAX_ATTEMPTS_PER_DAY { return None; }
    let last_attempt = setting_i64(settings, "telegram_backup_last_attempt_unix");
    if last_attempt > 0 && unix - last_attempt < RETRY_SPACING_SECS { return None; }
    let sent_today = settings.get("telegram_backup_last_success_date").map(|v| v.as_str()) == Some(now.date.as_str());
    if !sent_today && now.hhmm >= schedule_time(settings) {
        return Some("jadwal");
    }
    // Sesudah update sehat: kirim sekali untuk versi ini walau
    // jadwal hari ini sudah terkirim versi lama, lalu rotasi.
    if after_update_ready
        && settings.get("telegram_backup_last_version").map(|v| v.as_str())
            != Some(env!("CARGO_PKG_VERSION"))
    {
        return Some("sesudah update");
    }
    None
}

pub fn status_json(db: &Db) -> serde_json::Value {
    let s = db.get_all_settings().unwrap_or_default();
    let db_path = PathBuf::from(db.db_path());
    let dir = db_path.parent().filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let free = crate::api::update::free_bytes(&dir);
    let token_set = s.get("telegram_backup_token").map(|v| valid_token(v)).unwrap_or(false);
    let chat_set = s.get("telegram_backup_chat_id").map(|v| valid_chat_id(v)).unwrap_or(false);
    let last_status = s.get("telegram_backup_last_status").cloned().unwrap_or_default();
    let status_label = if !enabled(&s) {
        "Nonaktif (setelan Imam)".to_string()
    } else if !token_set || !chat_set {
        "Aktif, menunggu token bot + chat ID diisi di Pengaturan".to_string()
    } else if last_status == "terkirim" {
        format!("Terkirim ke Telegram {}", s.get("telegram_backup_last_success_at").cloned().unwrap_or_default())
    } else if last_status == "gagal" {
        format!("Gagal kirim: {}", s.get("telegram_backup_last_error").cloned().unwrap_or_default())
    } else {
        "Aktif, belum pernah terkirim".to_string()
    };
    serde_json::json!({
        "ok": true,
        "enabled": enabled(&s),
        "time": schedule_time(&s),
        "token_set": token_set,
        "chat_set": chat_set,
        "status": status_label,
        "last_status": last_status,
        "last_success_at": s.get("telegram_backup_last_success_at").cloned().unwrap_or_default(),
        "last_attempt_at": s.get("telegram_backup_last_attempt_at").cloned().unwrap_or_default(),
        "last_error": s.get("telegram_backup_last_error").cloned().unwrap_or_default(),
        "last_file": s.get("telegram_backup_last_file").cloned().unwrap_or_default(),
        "last_size_bytes": setting_i64(&s, "telegram_backup_last_size"),
        "last_parts": setting_i64(&s, "telegram_backup_last_parts"),
        "attempts_today": if s.get("telegram_backup_attempts_date").map(|v| v.as_str()) == Some(wib_now().date.as_str()) {
            setting_i64(&s, "telegram_backup_attempts")
        } else { 0 },
        "disk_free_bytes": free,
        "disk_free_label": free.map(|b| format!("{:.1} GB bebas", b as f64 / 1_000_000_000.0))
            .unwrap_or_else(|| "ruang disk belum terbaca".into()),
    })
}

fn save_status(db: &Db, items: &[(&str, String)]) {
    let map: HashMap<String, String> = items.iter()
        .map(|(k, v)| (k.to_string(), v.clone())).collect();
    let _ = db.save_settings(&map);
}

fn backups_dir(db: &Db) -> PathBuf {
    let db_path = PathBuf::from(db.db_path());
    db_path.parent().filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("backups"))
        .unwrap_or_else(|| PathBuf::from("backups"))
}

fn gzip_file(src: &Path, dest: &Path) -> Result<u64, String> {
    let mut input = std::fs::File::open(src).map_err(|e| format!("Baca backup gagal: {e}"))?;
    let out = std::fs::File::create(dest).map_err(|e| format!("Buat berkas kompres gagal: {e}"))?;
    // Kompresi cepat: STB kecil, CPU jangan dimakan lama; ukuran
    // tetap jauh di bawah database mentah dan dipecah bila perlu.
    let mut encoder = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
    std::io::copy(&mut input, &mut encoder).map_err(|e| format!("Kompres backup gagal: {e}"))?;
    let out = encoder.finish().map_err(|e| format!("Kompres backup gagal: {e}"))?;
    out.sync_all().ok();
    Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
}

fn sha256_file(path: &Path) -> String {
    let mut hasher = Sha256::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut buf = [0u8; 65536];
        loop {
            match f.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => hasher.update(&buf[..n]),
            }
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Pecah berkas kompres jadi bagian <= PART_BYTES. Berkas kecil
/// tetap satu bagian utuh (tanpa akhiran .part).
pub fn split_file(path: &Path, part_bytes: u64) -> Result<Vec<PathBuf>, String> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size <= part_bytes { return Ok(vec![path.to_path_buf()]); }
    let mut input = std::fs::File::open(path).map_err(|e| format!("Baca berkas kompres gagal: {e}"))?;
    let mut parts = Vec::new();
    let mut index = 0usize;
    loop {
        index += 1;
        let part_path = PathBuf::from(format!("{}.part{index:03}", path.display()));
        let mut out = std::fs::File::create(&part_path)
            .map_err(|e| format!("Buat bagian backup gagal: {e}"))?;
        let mut remaining = part_bytes;
        let mut buf = [0u8; 65536];
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            let n = input.read(&mut buf[..want]).map_err(|e| format!("Pecah backup gagal: {e}"))?;
            if n == 0 { break; }
            out.write_all(&buf[..n]).map_err(|e| format!("Pecah backup gagal: {e}"))?;
            remaining -= n as u64;
        }
        out.sync_all().ok();
        let written = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        if written == 0 {
            let _ = std::fs::remove_file(&part_path);
            break;
        }
        parts.push(part_path);
        if written < part_bytes { break; }
    }
    if parts.len() > 1 {
        // Berkas utuh tidak disimpan dobel di disk.
        let _ = std::fs::remove_file(path);
    }
    Ok(parts)
}

fn backup_group_key(name: &str) -> Option<String> {
    if !name.starts_with("gobesnet-acs-") { return None; }
    let base = match name.rfind(".part") {
        Some(i) if name[i + 5..].chars().all(|c| c.is_ascii_digit()) && name.len() > i + 5 => &name[..i],
        _ => name,
    };
    Some(base.trim_end_matches(".gz").trim_end_matches(".db").to_string())
}

/// Rotasi kelompok backup di folder backups: simpan `keep`
/// kelompok terbaru (satu kelompok = .db.gz utuh atau semua
/// .part-nya), hapus kelompok lebih lama. Hanya berkas pola
/// gobesnet-acs-* milik ACS; berkas lain tidak disentuh.
pub fn rotate_backup_groups(dir: &Path, keep: usize) -> (usize, u64) {
    let mut groups: Vec<(String, Vec<PathBuf>, u64)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(key) = backup_group_key(&name) else { continue };
            if !(name.ends_with(".db") || name.ends_with(".db.gz")
                || name.rsplit(".part").next().map(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)) {
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            match groups.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, files, total)) => { files.push(e.path()); *total += size; }
                None => groups.push((key, vec![e.path()], size)),
            }
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    let remove_count = groups.len().saturating_sub(keep);
    let mut removed = 0usize;
    let mut freed = 0u64;
    for (_, files, size) in groups.into_iter().take(remove_count) {
        for f in files {
            if std::fs::remove_file(&f).is_ok() { removed += 1; }
        }
        freed += size;
    }
    (removed, freed)
}

fn rotate_after_success(db: &Db) {
    let dir = backups_dir(db);
    // Telegram sudah terverifikasi: lokal cukup 1 kelompok terbaru.
    rotate_backup_groups(&dir, 1);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            crate::api::update::prune_update_backups(&exe_dir.join("update-backups"), 2);
        }
    }
    // Laporan CSV lama >30 hari ikut dibersihkan agar disk lega.
    if let Some(parent) = dir.parent() {
        let reports = parent.join("reports");
        if let Ok(entries) = std::fs::read_dir(&reports) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".csv") {
                    let old = e.metadata().ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs() > 30 * 86400).unwrap_or(false);
                    if old { let _ = std::fs::remove_file(e.path()); }
                }
            }
        }
    }
}

async fn send_part(
    client: &reqwest::Client,
    token: &str,
    chat_id: &str,
    part: &Path,
    caption: &str,
) -> Result<i64, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(5 * attempt)).await;
        }
        let file = match tokio::fs::File::open(part).await {
            Ok(f) => f,
            Err(e) => return Err(format!("Baca bagian backup gagal: {e}")),
        };
        let len = tokio::fs::metadata(part).await.map(|m| m.len()).unwrap_or(0);
        let filename = part.file_name().map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "gobesnet-acs-backup.db.gz".into());
        let document = reqwest::multipart::Part::stream_with_length(file, len)
            .file_name(filename)
            .mime_str("application/gzip")
            .map_err(|e| format!("Siapkan kiriman Telegram gagal: {e}"))?;
        let form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("caption", caption.to_string())
            .part("document", document);
        // Token hanya di URL permintaan ke api.telegram.org; tidak
        // pernah ditulis ke log/status (error disanitasi di bawah).
        let url = format!("https://api.telegram.org/bot{token}/sendDocument");
        match client.post(&url).multipart(form).send().await {
            Ok(resp) => {
                let status = resp.status();
                let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
                if status.is_success() && body["ok"].as_bool() == Some(true) {
                    if let Some(id) = body["result"]["message_id"].as_i64() {
                        return Ok(id);
                    }
                    last_err = "Telegram menjawab ok tanpa message_id".into();
                } else {
                    let desc = body["description"].as_str().unwrap_or("tanpa keterangan");
                    last_err = format!("Telegram menolak ({status}): {desc}");
                    if status.as_u16() == 429 {
                        let wait = body["parameters"]["retry_after"].as_u64().unwrap_or(30).min(300);
                        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                        continue;
                    }
                    if status.is_client_error() { break; }
                }
            }
            Err(e) => {
                // Error reqwest bisa memuat URL bertoken: jangan
                // tampilkan mentah, cukup jenis kegagalannya.
                last_err = if e.is_timeout() {
                    "Kirim ke Telegram timeout".into()
                } else if e.is_connect() {
                    "Tidak bisa terhubung ke Telegram".into()
                } else {
                    "Kirim ke Telegram gagal (jaringan)".into()
                };
            }
        }
    }
    Err(last_err)
}

/// Buat backup sekarang dan kirim ke Telegram. `reason`:
/// "jadwal" | "sesudah update" | "tes".
pub async fn run_backup(db: &Db, reason: &str) -> Result<serde_json::Value, String> {
    let _guard = RUN_LOCK.try_lock()
        .map_err(|_| "Backup Telegram sedang berjalan, tunggu sampai selesai".to_string())?;
    let settings = db.get_all_settings().unwrap_or_default();
    let token = settings.get("telegram_backup_token").map(|v| v.trim().to_string()).unwrap_or_default();
    let chat_id = settings.get("telegram_backup_chat_id").map(|v| v.trim().to_string()).unwrap_or_default();
    if !valid_token(&token) || !valid_chat_id(&chat_id) {
        let err = "Token bot + chat ID Telegram belum diisi di Pengaturan".to_string();
        save_status(db, &[
            ("telegram_backup_last_status", "menunggu_token".into()),
            ("telegram_backup_last_error", err.clone()),
        ]);
        return Err(err);
    }
    let now = wib_now();
    let unix = now.unix;
    if reason != "tes" {
        let attempts = if settings.get("telegram_backup_attempts_date").map(|v| v.as_str()) == Some(now.date.as_str()) {
            setting_i64(&settings, "telegram_backup_attempts")
        } else { 0 };
        save_status(db, &[
            ("telegram_backup_attempts_date", now.date.clone()),
            ("telegram_backup_attempts", (attempts + 1).to_string()),
            ("telegram_backup_last_attempt_unix", unix.to_string()),
            ("telegram_backup_last_attempt_at", format!("{} {} WIB", now.date, now.hhmm.replace(':', "."))),
            ("telegram_backup_last_status", "mengirim".into()),
        ]);
    }

    let result = run_backup_inner(db, &token, &chat_id, reason, &now).await;
    match &result {
        Ok(v) => {
            save_status(db, &[
                ("telegram_backup_last_status", "terkirim".into()),
                ("telegram_backup_last_error", String::new()),
                ("telegram_backup_last_success_date", now.date.clone()),
                ("telegram_backup_last_success_at", format!("{} {} WIB", now.date, now.hhmm.replace(':', "."))),
                ("telegram_backup_last_version", env!("CARGO_PKG_VERSION").into()),
                ("telegram_backup_last_file", v["file"].as_str().unwrap_or_default().into()),
                ("telegram_backup_last_size", v["size_bytes"].as_i64().unwrap_or(0).to_string()),
                ("telegram_backup_last_parts", v["parts"].as_i64().unwrap_or(0).to_string()),
            ]);
            rotate_after_success(db);
            let _ = db.add_audit_log("system", "telegram_backup", "",
                &format!("Backup {} terkirim ke Telegram ({} bagian, {} byte)",
                    v["file"].as_str().unwrap_or("-"),
                    v["parts"].as_i64().unwrap_or(0),
                    v["size_bytes"].as_i64().unwrap_or(0)));
        }
        Err(e) => {
            let clean = e.replace(&token, "***");
            save_status(db, &[
                ("telegram_backup_last_status", "gagal".into()),
                ("telegram_backup_last_error", clean),
            ]);
            // Gagal: backup lokal terakhir tidak dihapus; cukup
            // jaga agar kelompok lama tidak menumpuk tanpa batas.
            rotate_backup_groups(&backups_dir(db), 2);
        }
    }
    result
}

async fn run_backup_inner(
    db: &Db,
    token: &str,
    chat_id: &str,
    reason: &str,
    now: &WibNow,
) -> Result<serde_json::Value, String> {
    let dir = backups_dir(db);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Buat folder backups gagal: {e}"))?;
    let db_bytes = std::fs::metadata(db.db_path()).map(|m| m.len()).unwrap_or(0);
    if let Some(free) = crate::api::update::free_bytes(&dir) {
        // Perlu ruang berkas mentah sementara + hasil kompres.
        if free < db_bytes.saturating_add(64_000_000) {
            return Err(format!(
                "Ruang disk tidak cukup untuk backup: bebas {:.1} GB, database {:.0} MB. Bebaskan ruang dulu; backup lokal terakhir tidak dihapus.",
                free as f64 / 1_000_000_000.0, db_bytes as f64 / 1_000_000.0));
        }
    }
    let stamp = format!("{}-{}-{:02}",
        now.date.replace('-', ""), now.hhmm.replace(':', ""), now.unix.rem_euclid(60));
    let raw = dir.join(format!(".telegram-tmp-{stamp}.db"));
    let gz_name = format!("gobesnet-acs-{stamp}.db.gz");
    let gz = dir.join(&gz_name);
    let db_clone = db.clone();
    let raw_clone = raw.clone();
    tokio::task::spawn_blocking(move || {
        db_clone.backup_database(raw_clone.to_str().ok_or("Path backup tidak valid".to_string())?)
            .map_err(|e| e.to_string())?;
        gzip_file(&raw_clone, &raw_clone.with_extension("db.gz.tmp"))
    }).await.map_err(|_| "Backup terputus".to_string())?
        .map_err(|e| { let _ = std::fs::remove_file(&raw); e })?;
    let tmp_gz = raw.with_extension("db.gz.tmp");
    std::fs::rename(&tmp_gz, &gz).map_err(|e| format!("Simpan berkas kompres gagal: {e}"))?;
    let _ = std::fs::remove_file(&raw);
    let size = std::fs::metadata(&gz).map(|m| m.len()).unwrap_or(0);
    let sha = sha256_file(&gz);
    let parts = split_file(&gz, PART_BYTES)?;
    let total_parts = parts.len();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build().map_err(|_| "Gagal membuat klien Telegram".to_string())?;
    let mut message_ids = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let caption = format!(
            "Backup GobesNet ACS v{} ({})\n{} {} WIB · {:.1} MB{}\nSHA256 berkas utuh: {}\nGabung bagian berurutan lalu ekstrak gzip untuk restore.",
            env!("CARGO_PKG_VERSION"), reason, now.date, now.hhmm.replace(':', "."),
            size as f64 / 1_000_000.0,
            if total_parts > 1 { format!(" · bagian {}/{}", i + 1, total_parts) } else { String::new() },
            sha);
        match send_part(&client, token, chat_id, part, &caption).await {
            Ok(id) => message_ids.push(id),
            Err(e) => return Err(format!("Bagian {}/{}: {e}", i + 1, total_parts)),
        }
    }
    Ok(serde_json::json!({
        "ok": true,
        "file": gz_name,
        "size_bytes": size,
        "parts": total_parts,
        "sha256": sha,
        "message_ids": message_ids,
        "reason": reason,
    }))
}

pub async fn run_scheduler(db: Db) {
    let started = std::time::Instant::now();
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let settings = db.get_all_settings().unwrap_or_default();
        if !enabled(&settings) { continue; }
        let token_set = settings.get("telegram_backup_token").map(|v| valid_token(v)).unwrap_or(false);
        let chat_set = settings.get("telegram_backup_chat_id").map(|v| valid_chat_id(v)).unwrap_or(false);
        if !token_set || !chat_set {
            if settings.get("telegram_backup_last_status").map(|v| v.as_str()) != Some("menunggu_token") {
                save_status(&db, &[
                    ("telegram_backup_last_status", "menunggu_token".into()),
                    ("telegram_backup_last_error", "Token bot + chat ID Telegram belum diisi di Pengaturan".into()),
                ]);
            }
            continue;
        }
        let now = wib_now();
        // Sesudah update: tunggu proses sehat 2 menit dulu.
        let after_update_ready = started.elapsed().as_secs() >= 120;
        if let Some(reason) = schedule_due(&settings, &now, now.unix, after_update_ready) {
            match run_backup(&db, reason).await {
                Ok(v) => tracing::info!(
                    "Backup Telegram ({reason}) terkirim: {} ({} bagian)",
                    v["file"].as_str().unwrap_or("-"), v["parts"].as_i64().unwrap_or(0)),
                Err(e) => tracing::warn!("Backup Telegram ({reason}) gagal: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    fn creds() -> HashMap<String, String> {
        settings(&[
            ("telegram_backup_token", "123456789:AAEabcdefghijklmnopqrstuvwxyz0123"),
            ("telegram_backup_chat_id", "-1001234567890"),
        ])
    }

    #[test]
    fn jadwal_bawaan_tengah_malam_wib() {
        // 2026-12-25 00.00 WIB = 2026-12-24 17.00 UTC.
        let midnight = wib_from_unix(1_798_131_600);
        assert_eq!(midnight.date, "2026-12-25");
        assert_eq!(midnight.hhmm, "00:00");
        let s = creds();
        assert_eq!(schedule_time(&s), "00:00");
        assert!(enabled(&s), "bawaan aktif sesuai perintah Imam");
        assert_eq!(schedule_due(&s, &midnight, midnight.unix, false), Some("jadwal"));
        // Sehari sebelumnya 23.59 WIB belum jatuh tempo.
        let before = wib_from_unix(1_798_131_600 - 60);
        assert_eq!(before.hhmm, "23:59");
        // Versi sama sudah terkirim agar jalur sesudah-update tidak ikut.
        let mut s2 = creds();
        s2.insert("telegram_backup_last_success_date".into(), before.date.clone());
        s2.insert("telegram_backup_last_version".into(), env!("CARGO_PKG_VERSION").into());
        assert_eq!(schedule_due(&s2, &before, before.unix, true), None);
        // Sudah terkirim hari ini: tidak dobel.
        let mut s3 = creds();
        s3.insert("telegram_backup_last_success_date".into(), "2026-12-25".into());
        s3.insert("telegram_backup_last_version".into(), env!("CARGO_PKG_VERSION").into());
        assert_eq!(schedule_due(&s3, &midnight, midnight.unix, true), None);
        // Jam bisa diubah Imam.
        let mut s4 = creds();
        s4.insert("telegram_backup_time".into(), "03:30".into());
        s4.insert("telegram_backup_last_version".into(), env!("CARGO_PKG_VERSION").into());
        assert_eq!(schedule_due(&s4, &midnight, midnight.unix, true), None);
        let half3 = wib_from_unix(1_798_131_600 + 3 * 3600 + 30 * 60);
        assert_eq!(schedule_due(&s4, &half3, half3.unix, true), Some("jadwal"));
    }

    #[test]
    fn gagal_coba_lagi_terbatas_anti_spam() {
        let midnight = wib_from_unix(1_798_131_600);
        let mut s = creds();
        s.insert("telegram_backup_attempts_date".into(), "2026-12-25".into());
        s.insert("telegram_backup_attempts".into(), "3".into());
        assert_eq!(schedule_due(&s, &midnight, midnight.unix, true), None, "maks 3x/hari");
        s.insert("telegram_backup_attempts".into(), "1".into());
        s.insert("telegram_backup_last_attempt_unix".into(), midnight.unix.to_string());
        assert_eq!(schedule_due(&s, &midnight, midnight.unix + 60, true), None, "jeda 15 menit");
        assert_eq!(schedule_due(&s, &midnight, midnight.unix + 901, true), Some("jadwal"));
        // Nonaktif / token kosong tidak pernah jalan.
        let mut off = creds();
        off.insert("telegram_backup_enabled".into(), "false".into());
        assert_eq!(schedule_due(&off, &midnight, midnight.unix, true), None);
        assert_eq!(schedule_due(&HashMap::new(), &midnight, midnight.unix, true), None);
    }

    #[test]
    fn token_dan_chat_divalidasi() {
        assert!(valid_token("123456789:AAEabcdefghijklmnopqrstuvwxyz0123"));
        assert!(!valid_token("bukan-token"));
        assert!(!valid_token("123:pendek"));
        assert!(valid_chat_id("-1001234567890"));
        assert!(valid_chat_id("123456789"));
        assert!(valid_chat_id("@gobesnet_backup"));
        assert!(!valid_chat_id("halo dunia"));
        assert_eq!(parse_time("0.00").as_deref(), Some("00:00"));
        assert_eq!(parse_time("24:00"), None);
    }

    #[test]
    fn pecah_dan_rotasi_sesudah_sukses() {
        let dir = std::env::temp_dir().join(format!("acs-tg-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // Berkas besar dipecah, utuh tidak disimpan dobel.
        let big = dir.join("gobesnet-acs-20261225-000000.db.gz");
        std::fs::write(&big, vec![7u8; 2500]).unwrap();
        let parts = split_file(&big, 1000).unwrap();
        assert_eq!(parts.len(), 3);
        assert!(!big.exists());
        let joined: Vec<u8> = parts.iter().flat_map(|p| std::fs::read(p).unwrap()).collect();
        assert_eq!(joined.len(), 2500);
        // Kelompok lama dirotasi, kelompok terbaru utuh.
        std::fs::write(dir.join("gobesnet-acs-20261224-000000.db.gz"), b"lama").unwrap();
        std::fs::write(dir.join("gobesnet-acs-20261223-000000.db"), b"lebih lama").unwrap();
        std::fs::write(dir.join("bukan-backup.txt"), b"jangan disentuh").unwrap();
        let (removed, _) = rotate_backup_groups(&dir, 1);
        assert_eq!(removed, 2);
        assert!(parts.iter().all(|p| p.exists()), "kelompok terbaru utuh");
        assert!(dir.join("bukan-backup.txt").exists());
        // Gagal: simpan 2 kelompok, yang terakhir tidak dihapus.
        std::fs::write(dir.join("gobesnet-acs-20261226-000000.db.gz"), b"gagal").unwrap();
        std::fs::write(dir.join("gobesnet-acs-20261227-000000.db.gz"), b"gagal lagi").unwrap();
        rotate_backup_groups(&dir, 2);
        assert!(dir.join("gobesnet-acs-20261227-000000.db.gz").exists());
        assert!(dir.join("gobesnet-acs-20261226-000000.db.gz").exists());
        assert!(parts.iter().all(|p| !p.exists()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gzip_bisa_dibaca_kembali() {
        let dir = std::env::temp_dir().join(format!("acs-tg-gz-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("data.db");
        std::fs::write(&src, vec![42u8; 100_000]).unwrap();
        let dest = dir.join("data.db.gz");
        let size = gzip_file(&src, &dest).unwrap();
        assert!(size < 10_000, "terkompresi jauh lebih kecil: {size}");
        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&dest).unwrap());
        let mut back = Vec::new();
        decoder.read_to_end(&mut back).unwrap();
        assert_eq!(back.len(), 100_000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
