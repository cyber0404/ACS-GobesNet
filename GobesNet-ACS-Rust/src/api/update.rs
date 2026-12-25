//! Pembaruan ACS dari panel: cek rilis GitHub, unduh binary + SHA256,
//! backup binary+DB, pasang, restart, dan rollback otomatis bila
//! health check versi baru gagal. Hanya admin utama yang boleh memasang.

use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

pub const RELEASE_REPO: &str = "cyber0404/ACS-GobesNet";

/// Pengaman anti klik dobel: hanya satu proses update berjalan.
static UPDATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct UpdateGuard;
impl Drop for UpdateGuard {
    fn drop(&mut self) { UPDATING.store(false, std::sync::atomic::Ordering::SeqCst); }
}

fn human_wib_from_unix(secs: i64) -> String {
    use time::{OffsetDateTime};
    OffsetDateTime::from_unix_timestamp(secs + 7 * 3600)
        .map(|dt| format!("{:02}/{:02}/{} {:02}.{:02}.{:02} WIB",
            dt.day(), u8::from(dt.month()), dt.year(),
            dt.hour(), dt.minute(), dt.second()))
        .unwrap_or_else(|_| "waktu tidak terbaca".to_string())
}

fn human_wib_rfc3339(raw: &str) -> Option<String> {
    crate::db::rfc3339_unix(raw).map(human_wib_from_unix)
}

/// Baris log lama diawali cap epoch mentah "[179...]": tampilkan
/// sebagai jam manusiawi WIB, bukan angka mentah di UI.
fn sanitize_update_log_line(line: &str) -> String {
    let line = crate::db::audit_detail_label(line);
    if let Some(rest) = line.strip_prefix('[') {
        if let Some((stamp, msg)) = rest.split_once(']') {
            if let Ok(secs) = stamp.trim().parse::<i64>() {
                if secs > 1_000_000_000 {
                    return format!("[{}]{}", human_wib_from_unix(secs), msg);
                }
            }
        }
    }
    line
}

fn log_line(dir: &std::path::Path, msg: &str) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true)
        .open(dir.join("update.log")) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64).unwrap_or(0);
        let _ = writeln!(f, "[{}] {}", human_wib_from_unix(secs), msg);
    }
}

pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let mut parts = v.split(['.', '-']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Nama asset rilis untuk arsitektur ini, mis. rust-acs-0.3.6-aarch64.
pub fn asset_name(version: &str, arch: &str) -> String {
    format!("rust-acs-{}-{}", version.trim().trim_start_matches('v'), arch)
}

pub fn pick_asset<'a>(assets: &'a [serde_json::Value], version: &str, arch: &str) -> Option<&'a serde_json::Value> {
    let want = asset_name(version, arch);
    assets.iter().find(|a| a["name"].as_str() == Some(want.as_str()))
        .or_else(|| assets.iter().find(|a| {
            let n = a["name"].as_str().unwrap_or("");
            n.contains(arch) && !n.ends_with(".sha256") && !n.ends_with(".txt")
        }))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

async fn fetch_latest_release() -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com/repos/{RELEASE_REPO}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("GobesNet-ACS")
        .build().map_err(|e| e.to_string())?;
    let resp = client.get(&url).header("Accept", "application/vnd.github+json")
        .send().await.map_err(|e| format!("Tidak bisa menghubungi GitHub: {e}"))?;
    if resp.status().as_u16() == 404 {
        return Err("Belum ada rilis (Release) di GitHub. Rilis dibuat dari tag versi, contoh v0.3.29.".into());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub menjawab HTTP {}. Coba lagi nanti.", resp.status().as_u16()));
    }
    resp.json().await.map_err(|e| format!("Jawaban GitHub tidak terbaca: {e}"))
}

fn release_info(rel: &serde_json::Value) -> serde_json::Value {
    let tag = rel["tag_name"].as_str().unwrap_or("");
    let version = tag.trim_start_matches('v');
    let current = env!("CARGO_PKG_VERSION");
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let arch = std::env::consts::ARCH;
    let asset = pick_asset(&assets, version, arch);
    serde_json::json!({
        "ok": true,
        "current_version": current,
        "latest_version": version,
        "tag": tag,
        "update_available": is_newer(version, current),
        "arch": arch,
        "asset_name": asset.and_then(|a| a["name"].as_str()),
        "asset_ready": asset.is_some(),
        "release_url": rel["html_url"].as_str().unwrap_or(""),
        "published_at": rel["published_at"].as_str().unwrap_or(""),
        "notes": rel["body"].as_str().unwrap_or("").chars().take(2000).collect::<String>(),
    })
}

pub async fn check_update(State(_st): State<ApiState>) -> impl IntoResponse {
    match fetch_latest_release().await {
        Ok(rel) => (StatusCode::OK, Json(release_info(&rel))).into_response(),
        Err(e) => (StatusCode::OK, Json(serde_json::json!({
            "ok": false, "current_version": env!("CARGO_PKG_VERSION"),
            "update_available": false, "error": e,
        }))).into_response(),
    }
}

fn is_main_admin(st: &ApiState, headers: &HeaderMap) -> bool {
    let Some(info) = session_info(st, headers) else { return false };
    if info.role != "admin" { return false; }
    let main = main_admin_name(st).unwrap_or_else(|_| "admin".into());
    info.username.eq_ignore_ascii_case(&main)
}

pub async fn apply_update(State(st): State<ApiState>, headers: HeaderMap) -> impl IntoResponse {
    if !is_main_admin(&st, &headers) {
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({
            "ok": false, "error": "Hanya admin utama yang boleh memasang pembaruan."}))).into_response();
    }
    if UPDATING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return (StatusCode::CONFLICT, Json(serde_json::json!({
            "ok": false, "error": "Update sedang berjalan. Tunggu sampai selesai, jangan klik lagi."}))).into_response();
    }
    // Jalan di latar: unduh binary bisa melewati batas waktu
    // proxy (error 524 palsu padahal update jalan). Frontend
    // memantau tahap lewat /api/update/status + health.
    let st2 = st.clone();
    tokio::spawn(async move {
        let _guard = UpdateGuard;
        if let Err(e) = apply_inner(&st2).await {
            audit(&st2, "update_acs_gagal", RELEASE_REPO, &e);
            tracing::warn!("Update ACS gagal: {e}");
        }
    });
    (StatusCode::ACCEPTED, Json(serde_json::json!({
        "ok": true, "started": true,
        "message": "Update dimulai di server; tahapnya tampil di laporan verifikasi di bawah."
    }))).into_response()
}

async fn apply_inner(st: &ApiState) -> Result<String, String> {
    let rel = fetch_latest_release().await?;
    let info = release_info(&rel);
    let version = info["latest_version"].as_str().unwrap_or("").to_string();
    if !info["update_available"].as_bool().unwrap_or(false) {
        return Err(format!("Sudah versi terbaru ({}). Tidak ada yang dipasang.", env!("CARGO_PKG_VERSION")));
    }
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let arch = std::env::consts::ARCH;
    let asset = pick_asset(&assets, &version, arch)
        .ok_or_else(|| format!("Asset binary untuk {arch} belum ada di rilis v{version}. Tunggu rilis lengkap atau update lewat PuTTY."))?;
    let asset_name = asset["name"].as_str().unwrap_or("").to_string();
    let asset_url = asset["browser_download_url"].as_str().unwrap_or("").to_string();
    let sha_asset = assets.iter().find(|a| a["name"].as_str() == Some(format!("{asset_name}.sha256").as_str()))
        .ok_or("File .sha256 asset tidak ada di rilis; pembaruan dibatalkan demi keamanan.")?;
    let sha_url = sha_asset["browser_download_url"].as_str().unwrap_or("").to_string();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .user_agent("GobesNet-ACS").build().map_err(|e| e.to_string())?;
    let sha_text = client.get(&sha_url).send().await.map_err(|e| e.to_string())?
        .text().await.map_err(|e| e.to_string())?;
    let expected = sha_text.split_whitespace().next().unwrap_or("").to_lowercase();
    if expected.len() != 64 {
        return Err("Isi file .sha256 tidak valid; pembaruan dibatalkan.".into());
    }
    let bytes = client.get(&asset_url).send().await.map_err(|e| format!("Unduh binary gagal: {e}"))?
        .bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() < 1_000_000 {
        return Err("Binary hasil unduhan terlalu kecil; pembaruan dibatalkan.".into());
    }
    let actual = sha256_hex(&bytes);
    if actual != expected {
        return Err("SHA256 binary tidak cocok; pembaruan dibatalkan, versi lama tetap jalan.".into());
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_dir = exe.parent().ok_or("Folder binary tidak diketahui")?.to_path_buf();
    let db_path = st.db.db_path();
    let stamp = chrono_stamp();
    let backup_dir = exe_dir.join("update-backups").join(format!("backup-{stamp}"));
    std::fs::create_dir_all(&backup_dir).map_err(|e| format!("Buat folder backup gagal: {e}"))?;
    let counts_before = st.db.data_counts()
        .unwrap_or(serde_json::Value::Null);
    log_line(&backup_dir, &format!("Mulai update {} -> {} (asset {}). Data sebelum update: {}.",
        env!("CARGO_PKG_VERSION"), version, asset_name, counts_label(&counts_before)));
    // Catatan verifikasi sesudah restart (kunci ini dikecualikan
    // dari hitungan pengaturan agar sebelum/sesudah sebanding).
    let mut record = std::collections::HashMap::new();
    record.insert("update_verification".to_string(), serde_json::json!({
        "before": counts_before,
        "from_version": env!("CARGO_PKG_VERSION"),
        "to_version": version,
        "at": crate::db::now_rfc3339(),
    }).to_string());
    let _ = st.db.save_settings(&record);
    log_line(&backup_dir, "SHA256 binary cocok");
    // Backup binary lama + DB (VACUUM INTO = salinan konsisten).
    std::fs::copy(&exe, backup_dir.join("rust-acs.bak"))
        .map_err(|e| format!("Backup binary lama gagal: {e}"))?;
    st.db.backup_db_to(&backup_dir.join("rust-acs.db.bak"))
        .map_err(|e| format!("Backup database gagal: {e}"))?;

    // Tulis binary baru di samping, uji --version, baru tukar.
    let tmp = exe_dir.join(format!(".rust-acs.new-{stamp}"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let out = std::process::Command::new(&tmp).arg("--version").output()
        .map_err(|e| format!("Binary baru tidak bisa dijalankan: {e}"))?;
    let ver_out = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() || !ver_out.contains(&version) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Binary baru gagal uji versi ({ver_out}); versi lama tetap jalan."));
    }
    log_line(&backup_dir, &format!("Backup binary+DB selesai di {}", backup_dir.display()));
    std::fs::rename(&tmp, &exe).map_err(|e| format!("Pasang binary baru gagal: {e}"))?;
    log_line(&backup_dir, "Binary baru terpasang, restart + penjaga rollback dimulai");
    // Audit permukaan biasa tanpa path folder server; path hanya
    // di log teknis update.log di folder cadangan itu sendiri.
    audit(st, "update_acs", RELEASE_REPO, &format!(
        "Update {} -> {version} terpasang (SHA256 cocok), cadangan binary+DB tersimpan di server. Data sebelum update: {}.",
        env!("CARGO_PKG_VERSION"), counts_label(&counts_before)));

    // Penjaga rollback: sesudah restart, cek /api/health versi baru;
    // gagal -> kembalikan binary backup + restart lagi.
    let admin_port = std::env::var("ADMIN_PORT").unwrap_or_else(|_| "15100".into());
    let script = format!(r#"#!/bin/sh
sleep 2
systemctl restart rust-acs 2>/dev/null || true
i=0
while [ $i -lt 30 ]; do
  sleep 2
  if curl -fs "http://127.0.0.1:{admin_port}/api/health" 2>/dev/null | grep -q '"version":"{version}"'; then
    echo "update {version} sehat $(date '+%d/%m/%Y %H.%M.%S %Z')" >> "{log}"
    exit 0
  fi
  i=$((i+1))
done
echo "health gagal, rollback $(date '+%d/%m/%Y %H.%M.%S %Z')" >> "{log}"
cp "{bak}" "{exe}"
chmod 755 "{exe}"
systemctl restart rust-acs 2>/dev/null || true
"#,
        admin_port = admin_port, version = version,
        log = backup_dir.join("update.log").display(),
        bak = backup_dir.join("rust-acs.bak").display(),
        exe = exe.display());
    let script_path = backup_dir.join("rollback-guard.sh");
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));
    // systemd-run agar penjaga tidak ikut mati saat service restart.
    let spawned = std::process::Command::new("systemd-run")
        .args(["--collect", "--unit", &format!("rust-acs-update-{stamp}"), "/bin/sh"])
        .arg(&script_path).output();
    match spawned {
        Ok(o) if o.status.success() => {}
        _ => {
            std::process::Command::new("setsid").arg("/bin/sh").arg(&script_path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn().map_err(|e| format!("Binary terpasang tetapi restart otomatis gagal dimulai: {e}. Restart manual: systemctl restart rust-acs"))?;
        }
    }
    let _ = db_path;
    Ok(format!("Pembaruan {version} terpasang (SHA256 cocok). Cadangan binary+DB tersimpan di server. ACS restart sendiri; bila health gagal, rollback otomatis ke versi lama. Muat ulang panel sebentar lagi."))
}

fn chrono_stamp() -> String {
    // Cap waktu sederhana dari epoch, cukup untuk nama folder unik.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifikasi_update_data_tidak_berkurang() {
        let before = serde_json::json!({
            "devices": 226, "olt_onus": 230, "olts": 1,
            "settings": 40, "panel_users": 5,
            "onu_device_map": 3, "mikrotiks": 2,
        });
        let after_same = before.clone();
        let (intact, decreased) = verification_compare(&before, &after_same);
        assert!(intact && decreased.is_empty());
        let mut after_grew = before.clone();
        after_grew["devices"] = serde_json::json!(227);
        assert!(verification_compare(&before, &after_grew).0);
        let mut after_lost = before.clone();
        after_lost["devices"] = serde_json::json!(200);
        after_lost["settings"] = serde_json::json!(39);
        let (intact, decreased) = verification_compare(&before, &after_lost);
        assert!(!intact);
        assert_eq!(decreased.len(), 2);
        // Tabel tidak terbaca: belum terbukti, bukan utuh.
        let (intact, _) = verification_compare(
            &serde_json::json!({}), &serde_json::json!({}));
        assert!(!intact);
    }

    #[test]
    fn log_update_epoch_jadi_jam_manusiawi_dan_health_lama_riwayat() {
        let line = sanitize_update_log_line("[1790000000] Mulai update");
        assert!(!line.contains("1790000000"), "{line}");
        assert!(line.contains("WIB"), "{line}");
        let log = "[1790000000] health gagal, rollback\nupdate 0.3.25 sehat 25/12/2026";
        let (status, riwayat, _) = update_health_status(log, "0.3.25");
        assert!(riwayat);
        assert!(status.contains("sehat"), "{status}");
        let (status, riwayat, _) = update_health_status(
            "health gagal, rollback", "0.3.24");
        assert!(riwayat);
        assert!(status.contains("rollback"), "{status}");
    }

    #[test]
    fn update_version_compare() {
        assert!(is_newer("v0.3.6", "0.3.5"));
        assert!(is_newer("0.4.0", "0.3.9"));
        assert!(!is_newer("v0.3.5", "0.3.5"));
        assert!(!is_newer("v0.3.3", "0.3.5"));
        assert!(!is_newer("rusak", "0.3.5"));
        assert_eq!(asset_name("v0.3.6", "aarch64"), "rust-acs-0.3.6-aarch64");
        let assets = vec![
            serde_json::json!({"name": "rust-acs-0.3.6-x86_64"}),
            serde_json::json!({"name": "rust-acs-0.3.6-aarch64"}),
            serde_json::json!({"name": "rust-acs-0.3.6-aarch64.sha256"}),
        ];
        assert_eq!(pick_asset(&assets, "0.3.6", "aarch64").unwrap()["name"], "rust-acs-0.3.6-aarch64");
        assert_eq!(sha256_hex(b"abc").len(), 64);
    }
}



/// Bandingkan jumlah data sebelum/sesudah update: data utuh bila
/// tidak ada hitungan yang berkurang (bertambah sesudah restart
/// wajar: modem inform/ONU baru). Null = tabel tidak terbaca,
/// dinyatakan belum terbukti, bukan dianggap utuh.
pub fn verification_compare(
    before: &serde_json::Value,
    after: &serde_json::Value,
) -> (bool, Vec<String>) {
    let labels = [
        ("devices", "modem"), ("olt_onus", "ONU"), ("olts", "OLT"),
        ("settings", "pengaturan"), ("panel_users", "pengguna panel"),
        ("onu_device_map", "mapping manual"), ("mikrotiks", "MikroTik"),
    ];
    let mut decreased = Vec::new();
    let mut any_compared = false;
    for (key, label) in labels {
        if let (Some(b), Some(a)) = (before[key].as_i64(), after[key].as_i64()) {
            any_compared = true;
            if a < b {
                decreased.push(format!("{label} {b} -> {a}"));
            }
        }
    }
    (any_compared && decreased.is_empty(), decreased)
}

fn counts_label(counts: &serde_json::Value) -> String {
    let get = |k: &str| counts[k].as_i64()
        .map(|n| n.to_string()).unwrap_or_else(|| "?".into());
    format!("modem {}, ONU {}, OLT {}, pengaturan {}, pengguna panel {}, mapping manual {}, MikroTik {}",
        get("devices"), get("olt_onus"), get("olts"), get("settings"),
        get("panel_users"), get("onu_device_map"), get("mikrotiks"))
}

fn backup_dir_stamp(path: &std::path::Path) -> Option<i64> {
    let name = path.file_name()?.to_str()?;
    let stamp = name.strip_prefix("backup-")?;
    stamp.parse::<i64>().ok().filter(|v| *v > 0)
}

fn latest_backup_dir_in(base: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut best: Option<(i64, std::path::PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(base) {
        for e in entries.flatten() {
            let path = e.path();
            if !path.is_dir() { continue; }
            let Some(stamp) = backup_dir_stamp(&path) else { continue };
            if best.as_ref().map(|(s, _)| stamp > *s).unwrap_or(true) {
                best = Some((stamp, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn latest_backup_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    latest_backup_dir_in(&exe.parent()?.join("update-backups"))
}

fn read_update_log(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("update.log")).unwrap_or_default()
}

/// Pisahkan riwayat health gagal lama dari status kini: versi
/// yang sedang jalan sehat = health gagal sebelumnya riwayat;
/// rollback = versi lama yang jalan sekarang dinyatakan jujur.
fn update_health_status(
    log: &str,
    current_version: &str,
) -> (String, bool, Option<String>) {
    let mut last_health_fail: Option<String> = None;
    let mut last_healthy_version: Option<String> = None;
    let mut rolled_back = false;
    for line in log.lines() {
        let clean = sanitize_update_log_line(line);
        if clean.contains("health gagal") {
            last_health_fail = Some(clean.clone());
            if clean.contains("rollback") { rolled_back = true; }
        }
        if clean.contains(" sehat") {
            if let Some(pos) = clean.find("update ") {
                let rest = &clean[pos + "update ".len()..];
                if let Some(v) = rest.split_whitespace().next() {
                    last_healthy_version = Some(v.to_string());
                }
            }
        }
    }
    let status = if last_healthy_version.as_deref() == Some(current_version) {
        format!("Versi {current_version} yang berjalan sekarang sehat menurut catatan update terakhir")
    } else if rolled_back {
        format!("Update terakhir rollback; versi {current_version} yang berjalan sekarang adalah versi sebelum update itu")
    } else if last_health_fail.is_some() {
        format!("Ada catatan health gagal pada percobaan update; versi {current_version} yang berjalan sekarang perlu dilihat dari log terakhir di bawah")
    } else {
        format!("Versi {current_version} sedang berjalan; tidak ada catatan health gagal pada log update terakhir")
    };
    (status, last_health_fail.is_some(), last_health_fail)
}

/// Verifikasi data sesudah Update: "sebelum" dari catatan yang
/// ditulis saat update dimulai, atau — untuk update yang
/// dijalankan versi lama yang belum mencatat — dari database
/// cadangan terakhir (dibaca read-only). "Sesudah" dari database
/// aktif sekarang. Membuktikan data tidak hilang, bukan klaim.
fn update_verification(st: &ApiState) -> serde_json::Value {
    let after = st.db.data_counts().unwrap_or(serde_json::Value::Null);
    let recorded = st.db.get_all_settings().ok()
        .and_then(|m| m.get("update_verification").cloned())
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
    let backup_dir = latest_backup_dir();
    let backup_stamp = backup_dir.as_deref().and_then(backup_dir_stamp);
    let backup_before = backup_dir.as_ref()
        .map(|dir| dir.join("rust-acs.db.bak"))
        .as_deref()
        .and_then(crate::db::data_counts_from_file);
    let log = backup_dir.as_deref().map(read_update_log).unwrap_or_default();
    let (status_kini, riwayat_health_gagal, health_gagal_terakhir) =
        update_health_status(&log, env!("CARGO_PKG_VERSION"));
    let recorded_at = recorded.as_ref()
        .and_then(|rec| rec["at"].as_str().map(|v| v.to_string()));
    let recorded_unix = recorded_at.as_deref()
        .and_then(crate::db::rfc3339_unix);
    // Sumber "sebelum" yang paling baru menang: catatan lama tidak
    // boleh menutupi backup/update yang lebih baru, dan sebaliknya.
    let use_backup = match (recorded_unix, backup_stamp) {
        (Some(rec), Some(bak)) => bak > rec + 60,
        (None, Some(_)) => backup_before.is_some(),
        _ => false,
    };
    let (before, source, from_version, to_version, at) = if use_backup {
        (
            backup_before.unwrap_or(serde_json::Value::Null),
            "database cadangan update terakhir".to_string(),
            None, None,
            backup_stamp.map(|secs| {
                time::OffsetDateTime::from_unix_timestamp(secs)
                    .map(|dt| dt.format(
                        &time::format_description::well_known::Rfc3339)
                        .unwrap_or_default())
                    .unwrap_or_default()
            }),
        )
    } else {
        match recorded {
            Some(rec) if !rec["before"].is_null() => (
                rec["before"].clone(),
                "catatan saat update dimulai".to_string(),
                rec["from_version"].as_str().map(|v| v.to_string()),
                rec["to_version"].as_str().map(|v| v.to_string()),
                recorded_at,
            ),
            _ => (
                backup_before.unwrap_or(serde_json::Value::Null),
                "database cadangan update terakhir".to_string(),
                None, None,
                backup_stamp.map(|secs| {
                    time::OffsetDateTime::from_unix_timestamp(secs)
                        .map(|dt| dt.format(
                            &time::format_description::well_known::Rfc3339)
                            .unwrap_or_default())
                        .unwrap_or_default()
                }),
            ),
        }
    };
    // Jam selesai tidak boleh mendahului backup/sehat: pakai yang
    // paling akhir antara catatan mulai dan cap folder backup.
    let at = match (at.as_deref().and_then(crate::db::rfc3339_unix), backup_stamp) {
        (Some(rec), Some(bak)) if bak > rec => Some(
            time::OffsetDateTime::from_unix_timestamp(bak)
                .map(|dt| dt.format(&time::format_description::well_known::Rfc3339).unwrap_or_default())
                .unwrap_or_default()),
        _ => at,
    };
    let at_human = at.as_deref().and_then(human_wib_rfc3339);
    let last_backup_at = backup_stamp.map(|secs| {
        time::OffsetDateTime::from_unix_timestamp(secs)
            .map(|dt| dt.format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default())
            .unwrap_or_default()
    });
    let last_backup_label = backup_stamp.map(|secs| format!(
        "Cadangan update terakhir {} tersimpan di server",
        human_wib_from_unix(secs)));
    if before.is_null() || after.is_null() {
        return serde_json::json!({
            "available": false,
            "data_intact": serde_json::Value::Null,
            "decreased": [],
            "detail": "Belum ada cadangan/catatan update untuk dibandingkan; jumlah data sekarang tetap ditampilkan.",
            "before": before,
            "after": after,
            "source": source,
            "from_version": from_version,
            "to_version": to_version,
            "at": at,
            "at_human": at_human,
            "last_backup_at": last_backup_at,
            "last_backup_label": last_backup_label,
            "status_kini": status_kini,
            "riwayat_health_gagal": riwayat_health_gagal,
            "health_gagal_terakhir": health_gagal_terakhir,
            "current_version": env!("CARGO_PKG_VERSION"),
        });
    }
    let (intact, decreased) = verification_compare(&before, &after);
    serde_json::json!({
        "available": true,
        "data_intact": intact,
        "decreased": decreased,
        "detail": if intact {
            format!("Data utuh sesudah update: sebelum ({}) -> sesudah ({}). {}",
                counts_label(&before), counts_label(&after), status_kini)
        } else {
            format!("Ada data berkurang sesudah update: {}. Sebelum ({}), sesudah ({}). {}",
                decreased.join(", "), counts_label(&before),
                counts_label(&after), status_kini)
        },
        "before": before,
        "after": after,
        "source": source,
        "from_version": from_version,
        "to_version": to_version,
        "at": at,
        "at_human": at_human,
        "last_backup_at": last_backup_at,
        "last_backup_label": last_backup_label,
        "status_kini": status_kini,
        "riwayat_health_gagal": riwayat_health_gagal,
        "health_gagal_terakhir": health_gagal_terakhir,
        "current_version": env!("CARGO_PKG_VERSION"),
    })
}

/// Status + log update terakhir, agar hasil jelas di UI.
pub async fn update_status(State(st): State<ApiState>) -> impl IntoResponse {
    let latest = latest_backup_dir();
    let log = latest.as_deref().map(read_update_log).unwrap_or_default();
    let tail: Vec<&str> = log.lines().rev().take(20).collect();
    let verification = update_verification(&st);
    Json(serde_json::json!({
        "ok": true,
        "current_version": env!("CARGO_PKG_VERSION"),
        "updating": UPDATING.load(std::sync::atomic::Ordering::SeqCst),
        "last_backup": verification["last_backup_label"].clone(),
        "last_backup_label": verification["last_backup_label"].clone(),
        "last_backup_at": verification["last_backup_at"].clone(),
        "status_kini": verification["status_kini"].clone(),
        "riwayat_health_gagal": verification["riwayat_health_gagal"].clone(),
        "verification": verification,
        "log": tail.into_iter().rev()
            .map(sanitize_update_log_line)
            .collect::<Vec<_>>(),
    }))
}
