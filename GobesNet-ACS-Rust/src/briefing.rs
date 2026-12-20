//! Briefing Harian WhatsApp untuk teknisi.
//!
//! Mengirim ringkasan kondisi jaringan (modem ACS + ONU SmartOLT) ke nomor
//! WhatsApp teknisi pada jam yang diatur admin (bawaan 07.00 dan 17.00 WIB,
//! setiap hari). Klien WhatsApp memakai library tidak resmi `whatsapp-rust`:
//! sesi bisa logout sendiri dan nomor berisiko dibatasi/diblokir WhatsApp —
//! peringatan itu wajib ditampilkan di UI. Kegagalan WhatsApp tidak boleh
//! mengganggu ACS: semua error hanya dicatat di log dan riwayat briefing.
//!
//! Bot hanya dimulai bila briefing diaktifkan atau admin menekan tombol
//! hubungkan. Sesi tersimpan di berkas SQLite terpisah di samping DB ACS
//! (`whatsapp-briefing.db`), tidak pernah di dalam repo.

use crate::db::{BriefingSnapshot, Db};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use whatsapp_rust::prelude::*;

/// Jam kirim bawaan (keputusan Imam: pagi dan sore, setiap hari).
pub const DEFAULT_TIMES: [&str; 2] = ["07:00", "17:00"];
/// Jeda antar pesan ke teknisi berikutnya agar tidak terlihat seperti spam.
const SEND_GAP: Duration = Duration::from_secs(2);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Fungsi murni (diuji unit): nomor, jam, tanggal WIB, isi pesan.
// ---------------------------------------------------------------------------

/// Normalisasi nomor HP Indonesia ke bentuk internasional tanpa '+'.
/// "0812-3456-7890" / "+62 812 3456 7890" / "6281234567890" -> "6281234567890".
pub fn normalize_phone(raw: &str) -> Result<String, String> {
    let mut digits = String::new();
    for (i, c) in raw.trim().chars().enumerate() {
        match c {
            '0'..='9' => digits.push(c),
            '+' if i == 0 => {}
            ' ' | '-' | '.' | '(' | ')' => {}
            _ => return Err("Nomor hanya boleh berisi angka".into()),
        }
    }
    let normalized = if let Some(rest) = digits.strip_prefix("62") {
        format!("62{rest}")
    } else if let Some(rest) = digits.strip_prefix('0') {
        format!("62{rest}")
    } else if digits.starts_with('8') {
        format!("62{digits}")
    } else {
        return Err("Nomor harus nomor HP Indonesia (awalan 08 atau 628)".into());
    };
    if !normalized.starts_with("628") {
        return Err("Nomor harus nomor HP Indonesia (awalan 08 atau 628)".into());
    }
    if !(9..=15).contains(&normalized.len()) {
        return Err("Nomor harus 9-15 digit".into());
    }
    Ok(normalized)
}

/// "7:00" / "07:00" -> Some("07:00"); jam di luar 00-23 / menit 00-59 -> None.
pub fn normalize_time(raw: &str) -> Option<String> {
    let (h, m) = raw.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    if !h.chars().all(|c| c.is_ascii_digit()) || !m.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    Some(format!("{h:02}:{m:02}"))
}

/// Validasi daftar jam kirim: fleksibel 1-24 jam sehari (bawaan 07.00 dan
/// 17.00, boleh ditambah/dihapus admin), semua valid, tidak boleh sama.
/// Hasil terurut naik dan ternormalisasi "HH:MM".
pub fn normalize_times(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.is_empty() || raw.len() > 24 {
        return Err("Jam briefing harus 1 sampai 24 jam".into());
    }
    let mut times = Vec::new();
    for item in raw {
        let t = normalize_time(item)
            .ok_or_else(|| format!("Jam tidak valid: {item} (pakai format HH:MM)"))?;
        if times.contains(&t) {
            return Err("Jam briefing tidak boleh sama".into());
        }
        times.push(t);
    }
    times.sort();
    Ok(times)
}

/// Tanggal/jam WIB (UTC+7 tetap, Indonesia barat tidak mengenal DST).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WibNow {
    /// "2026-12-19"
    pub date: String,
    /// "07:00"
    pub hhmm: String,
    /// "Sabtu, 19 Desember 2026"
    pub label: String,
}

pub fn wib_from_unix(unix_secs: i64) -> WibNow {
    let wib = unix_secs + 7 * 3600;
    let days = wib.div_euclid(86_400);
    let secs = wib.rem_euclid(86_400);
    // Algoritma civil-from-days (Howard Hinnant), epoch 1970-01-01.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    // 1970-01-01 hari Kamis; indeks 0 = Minggu.
    let weekday = (days + 4).rem_euclid(7) as usize;
    const HARI: [&str; 7] = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];
    const BULAN: [&str; 12] = [
        "Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus",
        "September", "Oktober", "November", "Desember",
    ];
    WibNow {
        date: format!("{year:04}-{m:02}-{d:02}"),
        hhmm: format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60),
        label: format!("{}, {} {} {}", HARI[weekday], d, BULAN[(m - 1) as usize], year),
    }
}

pub fn wib_now() -> WibNow {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    wib_from_unix(secs)
}

/// Slot jam yang jatuh tempo sekarang, bila briefing aktif.
pub fn due_slot(enabled: bool, times: &[String], now: &WibNow) -> Option<String> {
    if !enabled {
        return None;
    }
    times.iter().find(|t| *t == &now.hhmm).cloned()
}

fn fmt_rx(rx: f64) -> String {
    format!("{rx:.1}").replace('.', ",")
}

/// Isi pesan briefing dari data nyata. Bahasa simpel, daftar maks 10 baris.
pub fn compose_message(data: &BriefingSnapshot, now: &WibNow) -> String {
    let offline_total = (data.total_devices - data.online_devices).max(0);
    let mut msg = format!(
        "*Briefing Gobes Net*\n{} • {} WIB\n\n*Modem*\nTotal {} • Online {} • Offline {}",
        now.label,
        now.hhmm.replace(':', "."),
        data.total_devices,
        data.online_devices,
        offline_total,
    );
    if offline_total == 0 {
        msg.push_str("\nSemua modem online.");
    } else {
        msg.push_str("\nModem offline:");
        for name in &data.offline_names {
            msg.push_str(&format!("\n- {name}"));
        }
        let sisa = offline_total - data.offline_names.len() as i64;
        if sisa > 0 {
            msg.push_str(&format!("\n...dan {sisa} modem lainnya"));
        }
    }

    msg.push_str(&format!(
        "\n\n*Sinyal RX*\nLemah {} • Kritis {}",
        data.rx_weak_count, data.rx_critical_count
    ));
    if data.rx_list.is_empty() {
        msg.push_str("\nSinyal semua modem aman.");
    } else {
        for (name, rx) in &data.rx_list {
            msg.push_str(&format!("\n- {name}: {} dBm", fmt_rx(*rx)));
        }
        let sisa = data.rx_weak_count + data.rx_critical_count - data.rx_list.len() as i64;
        if sisa > 0 {
            msg.push_str(&format!("\n...dan {sisa} modem lainnya"));
        }
    }

    if let Some(onu) = &data.onu {
        msg.push_str(&format!(
            "\n\n*ONU SmartOLT*\nTotal {} • Online {} • Offline {} • RX lemah {}",
            onu.total, onu.online, onu.offline, onu.rx_weak
        ));
    }

    msg.push_str(&format!(
        "\n\n*Gangguan & antrean*\nFault aktif: {}\nAntrean perintah: {} menunggu, {} berjalan, {} gagal",
        data.total_faults, data.pending_tasks, data.running_tasks, data.failed_tasks
    ));
    msg.push_str("\n\nSemangat bertugas!");
    msg
}

/// Pengaturan briefing dari tabel settings. `briefing_times` berisi CSV
/// "07:00,17:00"; `briefing_time` lama (satu jam) tetap dibaca bila ada.
pub fn briefing_settings(db: &Db) -> (bool, Vec<String>) {
    let settings = db.get_all_settings().unwrap_or_default();
    let enabled = settings.get("briefing_enabled").map(|v| v == "true").unwrap_or(false);
    let raw: Vec<String> = settings
        .get("briefing_times")
        .filter(|v| !v.trim().is_empty())
        .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
        .or_else(|| {
            settings
                .get("briefing_time")
                .filter(|v| !v.trim().is_empty())
                .map(|v| vec![v.trim().to_string()])
        })
        .unwrap_or_default();
    let times = normalize_times(&raw)
        .unwrap_or_else(|_| DEFAULT_TIMES.iter().map(|s| s.to_string()).collect());
    (enabled, times)
}

/// Render string QR pairing menjadi SVG (crate qrcode yang sudah dipakai
/// untuk label perangkat).
pub fn qr_svg(code: &str) -> Option<String> {
    let qr = qrcode::QrCode::new(code.as_bytes()).ok()?;
    Some(
        qr.render::<qrcode::render::svg::Color>()
            .min_dimensions(280, 280)
            .quiet_zone(true)
            .build(),
    )
}

// ---------------------------------------------------------------------------
// Manajer koneksi WhatsApp.
// ---------------------------------------------------------------------------

struct WaState {
    /// belum_terhubung | menunggu_scan | terhubung | terputus
    status: String,
    qr_svg: Option<String>,
    client: Option<Arc<Client>>,
    /// Naik tiap start/stop agar callback bot lama tidak menimpa status baru.
    generation: u64,
}

pub struct WaManager {
    session_path: PathBuf,
    state: Arc<Mutex<WaState>>,
    /// Serialisasi operasi connect/disconnect.
    gate: tokio::sync::Mutex<()>,
}

impl WaManager {
    pub fn new(session_path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            session_path,
            state: Arc::new(Mutex::new(WaState {
                status: "belum_terhubung".into(),
                qr_svg: None,
                client: None,
                generation: 0,
            })),
            gate: tokio::sync::Mutex::new(()),
        })
    }

    /// (status, qr_svg) untuk API. Status direkonsiliasi dengan keadaan
    /// klien sebenarnya (login/socket) agar tidak basi sesudah putus.
    pub fn snapshot(&self) -> (String, Option<String>) {
        let mut st = self.state.lock().unwrap();
        match &st.client {
            None => {
                st.qr_svg = None;
                (st.status.clone(), None)
            }
            Some(client) if client.is_logged_in() => {
                st.status = "terhubung".into();
                st.qr_svg = None;
                ("terhubung".into(), None)
            }
            Some(_) if st.qr_svg.is_some() => ("menunggu_scan".into(), st.qr_svg.clone()),
            Some(_) if st.status == "terhubung" => {
                // Pernah terhubung lalu socket putus: bot mencoba menyambung
                // ulang sendiri di latar belakang.
                ("terputus".into(), None)
            }
            Some(_) => (st.status.clone(), None),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.snapshot().0 == "terhubung"
    }

    fn client(&self) -> Option<Arc<Client>> {
        self.state.lock().unwrap().client.clone()
    }

    /// Mulai bot (idempoten). Bot yang sudah jalan dan menunggu scan /
    /// terhubung dibiarkan; bot mati (logout) dimulai ulang agar QR baru
    /// muncul. Error dikembalikan jujur ke pemanggil, ACS tidak terganggu.
    pub async fn connect(&self) -> Result<(), String> {
        let _guard = self.gate.lock().await;
        {
            let st = self.state.lock().unwrap();
            if let Some(client) = &st.client {
                let alive = client.is_logged_in()
                    || st.qr_svg.is_some()
                    || st.status == "menunggu_scan";
                if alive {
                    return Ok(());
                }
            }
        }
        // Bot lama mati/logout: matikan bersih sebelum mulai yang baru.
        let old = {
            let mut st = self.state.lock().unwrap();
            st.generation += 1;
            st.qr_svg = None;
            st.client.take()
        };
        if let Some(client) = old {
            let _ = tokio::time::timeout(Duration::from_secs(10), client.shutdown()).await;
        }

        if let Some(parent) = self.session_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let store = SqliteStore::open(&self.session_path.to_string_lossy())
            .await
            .map_err(|e| format!("Gagal membuka sesi WhatsApp: {e}"))?;

        let generation = {
            let mut st = self.state.lock().unwrap();
            st.generation += 1;
            st.status = "menunggu_scan".into();
            st.qr_svg = None;
            st.generation
        };
        let state_qr = self.state.clone();
        let state_conn = self.state.clone();
        let state_out = self.state.clone();
        let bot = Bot::builder()
            .with_backend(store)
            .on_qr_code(move |code, _timeout| {
                let state = state_qr.clone();
                async move {
                    let svg = qr_svg(&code);
                    let mut st = state.lock().unwrap();
                    if st.generation == generation {
                        st.status = "menunggu_scan".into();
                        st.qr_svg = svg;
                    }
                }
            })
            .on_connected(move |_client| {
                let state = state_conn.clone();
                async move {
                    let mut st = state.lock().unwrap();
                    if st.generation == generation {
                        st.status = "terhubung".into();
                        st.qr_svg = None;
                    }
                    tracing::info!("Briefing WhatsApp terhubung");
                }
            })
            .on_logged_out(move |_info| {
                let state = state_out.clone();
                async move {
                    let mut st = state.lock().unwrap();
                    if st.generation == generation {
                        st.status = "terputus".into();
                        st.qr_svg = None;
                    }
                    tracing::warn!("Briefing WhatsApp logout (perangkat dilepas dari HP)");
                }
            })
            .build()
            .await
            .map_err(|e| {
                let mut st = self.state.lock().unwrap();
                if st.generation == generation {
                    st.status = "terputus".into();
                }
                format!("Gagal memulai WhatsApp: {e}")
            })?;

        let handle = bot.spawn();
        let client = handle.client();
        {
            let mut st = self.state.lock().unwrap();
            st.client = Some(client);
        }
        // Pengawas: run loop berakhir (logout/terminal) -> bersihkan klien
        // agar connect berikutnya memulai bot baru. Generasi mencegah
        // pengawas lama menimpa sesi sesudah disconnect manual.
        let state = self.state.clone();
        tokio::spawn(async move {
            let outcome = handle.await;
            let mut st = state.lock().unwrap();
            if st.generation == generation {
                st.client = None;
                st.qr_svg = None;
                if st.status == "terhubung" || st.status == "menunggu_scan" {
                    st.status = "terputus".into();
                }
                tracing::warn!("Briefing WhatsApp berhenti: {outcome:?}");
            }
        });
        Ok(())
    }

    /// Putuskan dan logout sesi, lalu hapus berkas sesi dengan aman
    /// (hanya whatsapp-briefing.db beserta -wal/-shm/-journal miliknya).
    pub async fn disconnect(&self) -> Result<(), String> {
        let _guard = self.gate.lock().await;
        let client = {
            let mut st = self.state.lock().unwrap();
            st.generation += 1;
            st.status = "belum_terhubung".into();
            st.qr_svg = None;
            st.client.take()
        };
        if let Some(client) = client {
            let released = client.store_release();
            // Logout melepas perangkat pendamping di server WhatsApp;
            // kegagalannya tidak menghalangi penghapusan sesi lokal.
            let _ = tokio::time::timeout(Duration::from_secs(15), client.logout()).await;
            let _ = tokio::time::timeout(Duration::from_secs(10), released.wait()).await;
        }
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let path = PathBuf::from(format!("{}{}", self.session_path.display(), suffix));
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!("Gagal menghapus sesi WhatsApp {}: {e}", path.display());
                }
            }
        }
        Ok(())
    }

    /// Kirim satu pesan teks. Error jujur bila belum terhubung.
    pub async fn send_text(&self, phone: &str, text: &str) -> Result<(), String> {
        let Some(client) = self.client() else {
            return Err("WhatsApp belum terhubung".into());
        };
        if !client.is_logged_in() {
            return Err("WhatsApp belum terhubung".into());
        }
        let jid: Jid = format!("{phone}@s.whatsapp.net")
            .parse()
            .map_err(|_| "Nomor WhatsApp tidak valid".to_string())?;
        match tokio::time::timeout(
            SEND_TIMEOUT,
            client.send_message(jid, wa::Message::text(text.to_string())),
        )
        .await
        {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(format!("Gagal mengirim WhatsApp: {e}")),
            Err(_) => Err("Gagal mengirim WhatsApp: waktu habis".into()),
        }
    }
}

// ---------------------------------------------------------------------------
// Penjadwal: cek tiap menit, kirim pada slot jam WIB yang diatur.
// ---------------------------------------------------------------------------

/// Kirim briefing satu slot ke semua teknisi aktif. Klaim baris log
/// (tanggal+jam+nomor, kind harian) dilakukan sebelum kirim sehingga
/// restart / cek ganda tidak pernah mengirim dobel; gagal tercatat
/// status gagal dan tidak diulang otomatis pada slot yang sama.
async fn send_daily(db: &Db, wa: &WaManager, now: &WibNow, slot: &str) {
    let technicians: Vec<_> = db
        .briefing_technicians()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.enabled)
        .collect();
    if technicians.is_empty() {
        tracing::warn!("Briefing {slot} dilewati: belum ada teknisi aktif");
        return;
    }
    // Pastikan bot jalan, beri waktu menyambung bila baru dimulai.
    if !wa.is_connected() {
        if let Err(e) = wa.connect().await {
            tracing::warn!("Briefing {slot}: {e}");
        }
        for _ in 0..30 {
            if wa.is_connected() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
    let message = match db.briefing_snapshot() {
        Ok(data) => compose_message(&data, now),
        Err(e) => {
            tracing::warn!("Briefing {slot}: gagal membaca data: {e}");
            return;
        }
    };
    for (i, tech) in technicians.iter().enumerate() {
        let claim = db.claim_briefing_log(&now.date, slot, &tech.phone, &tech.name, "harian");
        let log_id = match claim {
            Ok(Some(id)) => id,
            Ok(None) => continue, // sudah terkirim/terklaim slot ini
            Err(e) => {
                tracing::warn!("Briefing {slot}: gagal klaim log {}: {e}", tech.phone);
                continue;
            }
        };
        if i > 0 {
            tokio::time::sleep(SEND_GAP).await;
        }
        match wa.send_text(&tech.phone, &message).await {
            Ok(()) => {
                let _ = db.finish_briefing_log(log_id, "terkirim", "");
                tracing::info!("Briefing {slot} terkirim ke {} ({})", tech.name, tech.phone);
            }
            Err(e) => {
                let _ = db.finish_briefing_log(log_id, "gagal", &e);
                tracing::warn!("Briefing {slot} gagal ke {} ({}): {e}", tech.name, tech.phone);
            }
        }
    }
}

/// Loop penjadwal. Berjalan selamanya; error WhatsApp/DB hanya di-log.
pub async fn run_scheduler(db: Db, wa: Arc<WaManager>) {
    loop {
        // Cek segera (menangkap slot saat proses baru start), lalu tiap
        // awal menit berikutnya.
        let (enabled, times) = briefing_settings(&db);
        let now = wib_now();
        if enabled {
            // Bot hanya hidup bila briefing aktif; hidupkan kembali bila
            // sempat mati/logout agar siap sebelum jam kirim.
            if wa.client().is_none() {
                if let Err(e) = wa.connect().await {
                    tracing::warn!("Briefing WhatsApp gagal dimulai: {e}");
                }
            }
            if let Some(slot) = due_slot(enabled, &times, &now) {
                send_daily(&db, &wa, &now, &slot).await;
            }
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let to_next_minute = 60 - (secs % 60);
        tokio::time::sleep(Duration::from_secs(to_next_minute + 1)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::BriefingOnuSummary;

    #[test]
    fn normalize_phone_indonesia() {
        assert_eq!(normalize_phone("0812-3456-7890").unwrap(), "6281234567890");
        assert_eq!(normalize_phone("+62 812 3456 7890").unwrap(), "6281234567890");
        assert_eq!(normalize_phone("6281234567890").unwrap(), "6281234567890");
        assert_eq!(normalize_phone("81234567890").unwrap(), "6281234567890");
        assert!(normalize_phone("0215551234").is_err()); // telepon rumah
        assert!(normalize_phone("08123").is_err()); // terlalu pendek
        assert!(normalize_phone("081234567890123456").is_err()); // terlalu panjang
        assert!(normalize_phone("08abc4567890").is_err());
        assert!(normalize_phone("").is_err());
    }

    #[test]
    fn normalize_times_dua_jam() {
        assert_eq!(
            normalize_times(&["17:00".into(), "7:00".into()]).unwrap(),
            vec!["07:00".to_string(), "17:00".to_string()]
        );
        assert!(normalize_times(&[]).is_err());
        assert!(normalize_times(&["07:00".into(), "07:00".into()]).is_err());
        assert!(normalize_times(&["24:00".into()]).is_err());
        assert!(normalize_times(&["07:60".into()]).is_err());
        assert!(normalize_times(&["07.00".into()]).is_err());
        // Fleksibel: 7x sehari pun boleh, maks 24 jam.
        let tujuh: Vec<String> = ["05:00", "07:00", "09:00", "12:00", "15:00", "17:00", "20:00"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(normalize_times(&tujuh).unwrap().len(), 7);
        let kebanyakan: Vec<String> = (0..25).map(|h| format!("{:02}:00", h % 24)).collect();
        assert!(normalize_times(&kebanyakan).is_err());
    }

    #[test]
    fn wib_dan_jadwal() {
        // 1797638400 = Sabtu 19 Desember 2026 07.00 WIB.
        let now = wib_from_unix(1_797_638_400);
        assert_eq!(now.date, "2026-12-19");
        assert_eq!(now.hhmm, "07:00");
        assert_eq!(now.label, "Sabtu, 19 Desember 2026");
        let times = vec!["07:00".to_string(), "17:00".to_string()];
        assert_eq!(due_slot(true, &times, &now).as_deref(), Some("07:00"));
        assert_eq!(due_slot(false, &times, &now), None);
        let sore = wib_from_unix(1_797_638_400 + 10 * 3600);
        assert_eq!(sore.hhmm, "17:00");
        assert_eq!(due_slot(true, &times, &sore).as_deref(), Some("17:00"));
        let lewat = wib_from_unix(1_797_638_400 + 60);
        assert_eq!(due_slot(true, &times, &lewat), None);
        // Lewat tengah malam WIB tanggal berganti.
        let besok = wib_from_unix(1_797_638_400 + 17 * 3600);
        assert_eq!(besok.date, "2026-12-20");
        assert_eq!(besok.hhmm, "00:00");
    }

    fn sample_snapshot() -> BriefingSnapshot {
        BriefingSnapshot {
            total_devices: 228,
            online_devices: 220,
            offline_names: vec!["budi@pppoe".into(), "ZTE123".into()],
            rx_weak_count: 3,
            rx_critical_count: 1,
            rx_list: vec![("sari@pppoe".into(), -28.54)],
            onu: Some(BriefingOnuSummary { total: 229, online: 227, offline: 2, rx_weak: 1 }),
            total_faults: 2,
            pending_tasks: 1,
            running_tasks: 0,
            failed_tasks: 3,
        }
    }

    #[test]
    fn isi_briefing_dari_data() {
        let now = wib_from_unix(1_797_638_400);
        let msg = compose_message(&sample_snapshot(), &now);
        assert!(msg.contains("Sabtu, 19 Desember 2026 • 07.00 WIB"), "{msg}");
        assert!(msg.contains("Total 228 • Online 220 • Offline 8"), "{msg}");
        assert!(msg.contains("- budi@pppoe"), "{msg}");
        assert!(msg.contains("...dan 6 modem lainnya"), "{msg}");
        assert!(msg.contains("Lemah 3 • Kritis 1"), "{msg}");
        assert!(msg.contains("- sari@pppoe: -28,5 dBm"), "{msg}");
        assert!(msg.contains("Total 229 • Online 227 • Offline 2 • RX lemah 1"), "{msg}");
        assert!(msg.contains("Fault aktif: 2"), "{msg}");
        assert!(msg.contains("1 menunggu, 0 berjalan, 3 gagal"), "{msg}");

        // Tanpa cache SmartOLT bagian ONU tidak ditampilkan; semua sehat
        // dinyatakan jujur.
        let sehat = BriefingSnapshot {
            total_devices: 10,
            online_devices: 10,
            offline_names: vec![],
            rx_weak_count: 0,
            rx_critical_count: 0,
            rx_list: vec![],
            onu: None,
            total_faults: 0,
            pending_tasks: 0,
            running_tasks: 0,
            failed_tasks: 0,
        };
        let msg = compose_message(&sehat, &now);
        assert!(msg.contains("Semua modem online."), "{msg}");
        assert!(msg.contains("Sinyal semua modem aman."), "{msg}");
        assert!(!msg.contains("SmartOLT"), "{msg}");
    }

    #[test]
    fn anti_dobel_per_tanggal_jam_nomor() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-briefing-{}-{}.db",
            std::process::id(),
            crate::db::now_rfc3339().replace(':', "-")
        ));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        // Teknisi: anti dobel nomor.
        assert!(db.add_briefing_technician("Budi", "Teknisi Lapangan", "6281234567890", true).unwrap().is_some());
        assert!(db.add_briefing_technician("Budi Lagi", "Admin", "6281234567890", true).unwrap().is_none());
        let techs = db.briefing_technicians().unwrap();
        assert_eq!(techs.len(), 1);
        assert_eq!(techs[0].role, "Teknisi Lapangan");

        // Klaim harian: tanggal+jam+nomor sama tidak boleh dua kali,
        // jam berbeda (17.00) dan hari berbeda boleh.
        let first = db.claim_briefing_log("2026-12-19", "07:00", "6281234567890", "Budi", "harian").unwrap();
        assert!(first.is_some());
        assert!(db.claim_briefing_log("2026-12-19", "07:00", "6281234567890", "Budi", "harian").unwrap().is_none());
        assert!(db.claim_briefing_log("2026-12-19", "17:00", "6281234567890", "Budi", "harian").unwrap().is_some());
        assert!(db.claim_briefing_log("2026-12-20", "07:00", "6281234567890", "Budi", "harian").unwrap().is_some());
        // Tes manual boleh berulang.
        assert!(db.claim_briefing_log("2026-12-19", "07:00", "6281234567890", "Budi", "test").unwrap().is_some());
        assert!(db.claim_briefing_log("2026-12-19", "07:00", "6281234567890", "Budi", "test").unwrap().is_some());

        db.finish_briefing_log(first.unwrap(), "terkirim", "").unwrap();
        let history = db.briefing_history(50).unwrap();
        assert_eq!(history.len(), 5);
        assert!(history.iter().any(|h| h.status == "terkirim" && h.kind == "harian"));
        let _ = std::fs::remove_file(path);
    }
}
