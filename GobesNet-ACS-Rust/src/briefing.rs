//! Briefing Harian WhatsApp untuk teknisi + laporan berkala 1 jam rinci.
//!
//! Mengirim laporan kondisi jaringan (modem, OLT/PON, MikroTik
//! trafik/PPPoE/voucher/isolir, gangguan, perubahan dari laporan
//! sebelumnya, dan kesegaran data) ke nomor WhatsApp penerima pada jam
//! yang diatur admin (bawaan 07.00 dan 17.00 WIB; preset tiap jam
//! 00.00-23.00 tersedia di panel dan hanya berlaku sesudah admin
//! memilih + menyimpan + mengaktifkan). Isi yang sama persis dipakai
//! pratinjau panel, unduhan .txt, tes kirim, dan kiriman terjadwal:
//! satu sumber, tidak ada versi panel yang lebih lengkap dari WA.
//! Klien WhatsApp memakai library tidak resmi `whatsapp-rust`: sesi
//! bisa logout sendiri dan nomor berisiko dibatasi/diblokir WhatsApp —
//! peringatan itu wajib ditampilkan di UI. Kegagalan WhatsApp tidak
//! boleh mengganggu ACS: semua error hanya dicatat di log dan riwayat.
//!
//! Snapshot metrik ditangkap penjadwal sekali per jam (PK tanggal+slot
//! di DB, tangkapan pertama menang) walau WhatsApp nonaktif/belum ada
//! penerima, agar perubahan jam sebelumnya tetap bisa dihitung sesudah
//! restart. Snapshot hanya angka hitungan: tanpa nama, nomor, atau
//! rahasia. Bot hanya dimulai bila briefing diaktifkan atau admin
//! menekan tombol hubungkan. Sesi tersimpan di berkas SQLite terpisah
//! di samping DB ACS (`whatsapp-briefing.db`), tidak pernah di repo.

use crate::db::{BriefingHourlySnapshot, BriefingReportData, BriefingSnapshot, Db};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use whatsapp_rust::prelude::*;

/// Jam kirim bawaan (keputusan Imam: pagi dan sore, setiap hari).
/// Jadwal lama tidak pernah diubah otomatis menjadi tiap jam.
pub const DEFAULT_TIMES: [&str; 2] = ["07:00", "17:00"];

/// Preset laporan tiap jam: 00:00 sampai 23:00 (24 slot, batas
/// maksimum normalize_times). Hanya daftar jam; aktif/nonaktif dan
/// penerima tetap keputusan admin.
pub fn hourly_times() -> Vec<String> {
    (0..24).map(|h| format!("{h:02}:00")).collect()
}

pub fn is_hourly_schedule(times: &[String]) -> bool {
    times == hourly_times().as_slice()
}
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
    /// Detik Unix waktu ini (untuk umur snapshot pembanding).
    pub unix: i64,
}

impl WibNow {
    /// Awal jam berjalan "07:00" (kunci snapshot per jam).
    pub fn hour_slot(&self) -> String {
        format!("{}:00", &self.hhmm[..2])
    }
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
        unix: unix_secs,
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

/// Pembanding RX modem vs RX OLT untuk briefing: angka + contoh yang
/// sama persis dengan Pusat Kendali (`Db::insights` -> `rx_compare`),
/// bukan hitungan kedua yang bisa beda. None = data pembanding gagal
/// dibaca; briefing menyatakannya belum diketahui, bukan nol.
/// WhatsApp tetap nonaktif/aktif sesuai pengaturan admin; struct ini
/// hanya isi teks, tidak pernah mengirim apa pun.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RxCompareBriefing {
    pub confirmed: i64,
    pub unconfirmed: i64,
    pub needs_check: i64,
    pub examples: Vec<RxCompareExample>,
    /// Jam snapshot panel asal angka ini (generated_at insights).
    pub generated_at: Option<String>,
    /// Antrean dari snapshot yang sama (bukan bacaan terpisah).
    pub pending_tasks: Option<i64>,
    pub running_tasks: Option<i64>,
    pub failed_tasks: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RxCompareExample {
    pub name: String,
    pub rx_modem: Option<f64>,
    pub rx_olt: Option<f64>,
    pub rx_diff_db: Option<f64>,
    pub modem_at: Option<String>,
    pub olt_at: Option<String>,
    pub modem_fresh: bool,
    pub olt_fresh: bool,
    pub classification: String,
    pub needs_check: bool,
    pub status: String,
    pub ambiguous: bool,
    pub confirmed_basis: Option<String>,
    pub confirmation_reason: String,
    pub needs_check_reason: Option<String>,
}

/// Ambil pembanding RX dari JSON insights yang sama dengan Pusat.
/// Field hilang/bukan angka = None (belum diketahui), tidak dikarang.
pub fn rx_compare_from_insights(data: &serde_json::Value) -> Option<RxCompareBriefing> {
    let cmp = &data["rx_compare"];
    let confirmed = cmp["rx_weak_confirmed"].as_i64()
        .or_else(|| data["summary"]["rx_weak_confirmed"].as_i64())?;
    let unconfirmed = cmp["rx_weak_unconfirmed"].as_i64()
        .or_else(|| data["summary"]["rx_weak_unconfirmed"].as_i64())?;
    let needs_check = cmp["rx_needs_check"].as_i64()
        .or_else(|| data["summary"]["rx_needs_check"].as_i64())?;
    if confirmed < 0 || unconfirmed < 0 || needs_check < 0 {
        return None;
    }
    // Contoh per kategori dari snapshot yang sama: perlu-cek
    // SEMUA nama (backend memuat maks 50; sisanya dinyatakan +N
    // di teks), lalu terkonfirmasi, lalu belum terkonfirmasi.
    // Bentuk lama mengambil 5 pertama daftar gabungan sehingga
    // 7 perlu-cek hanya tampil 5 nama tanpa keterangan sisa.
    let parse_rows = |rows: &[serde_json::Value]| -> Vec<RxCompareExample> {
        rows.iter().map(|r| RxCompareExample {
            name: r["name"].as_str().unwrap_or("").to_string(),
            rx_modem: r["rx_modem"].as_f64().filter(|v| v.is_finite()),
            rx_olt: r["rx_olt"].as_f64().filter(|v| v.is_finite()),
            rx_diff_db: r["rx_diff_db"].as_f64().filter(|v| v.is_finite()),
            modem_at: r["modem_at"].as_str().map(|v| v.to_string()),
            olt_at: r["olt_at"].as_str().map(|v| v.to_string()),
            modem_fresh: r["modem_fresh"].as_bool().unwrap_or(false),
            olt_fresh: r["olt_fresh"].as_bool().unwrap_or(false),
            classification: r["classification"].as_str().unwrap_or("").to_string(),
            needs_check: r["needs_check"].as_bool().unwrap_or(false)
                || r["rx_compare"]["needs_check"].as_bool().unwrap_or(false),
            status: r["status"].as_str()
                .or_else(|| r["rx_compare"]["status"].as_str())
                .unwrap_or("").to_string(),
            ambiguous: r["ambiguous"].as_bool()
                .or_else(|| r["rx_compare"]["ambiguous"].as_bool())
                .unwrap_or(false),
            confirmed_basis: r["confirmed_basis"].as_str()
                .or_else(|| r["rx_compare"]["confirmed_basis"].as_str())
                .map(|v| v.to_string()),
            confirmation_reason: r["confirmation_reason"].as_str()
                .or_else(|| r["rx_compare"]["confirmation_reason"].as_str())
                .unwrap_or("").to_string(),
            needs_check_reason: r["needs_check_reason"].as_str()
                .or_else(|| r["rx_compare"]["needs_check_reason"].as_str())
                .map(|v| v.to_string()),
        }).filter(|e| !e.name.trim().is_empty()).collect()
    };
    let mut examples: Vec<RxCompareExample> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for key in ["examples_needs_check", "examples_confirmed",
                "examples_unconfirmed", "examples"] {
        if let Some(rows) = cmp[key].as_array() {
            for e in parse_rows(rows) {
                let dedup = format!("{}|{}|{}", e.name,
                    e.rx_modem.map(|v| v.to_string()).unwrap_or_default(),
                    e.rx_olt.map(|v| v.to_string()).unwrap_or_default());
                if seen.contains(&dedup) { continue; }
                seen.push(dedup);
                examples.push(e);
            }
        }
        // Daftar gabungan lama hanya cadangan bila per-kategori kosong.
        if key == "examples_unconfirmed" && !examples.is_empty() {
            break;
        }
    }
    Some(RxCompareBriefing {
        confirmed, unconfirmed, needs_check, examples,
        generated_at: data["generated_at"].as_str().map(|v| v.to_string()),
        pending_tasks: data["summary"]["pending_tasks"].as_i64(),
        running_tasks: data["summary"]["running_tasks"].as_i64(),
        failed_tasks: data["summary"]["failed_tasks"].as_i64(),
    })
}

fn rx_compare_from_db(db: &Db) -> Option<RxCompareBriefing> {
    db.insights("viewer", None).ok()
        .and_then(|v| rx_compare_from_insights(&v))
}

fn fmt_rx2(v: Option<f64>) -> String {
    match v {
        Some(v) => format!("{v:.2}").replace('.', ","),
        None => "belum terbaca".to_string(),
    }
}

/// Jam WIB "HH.MM" dari timestamp RFC3339; tidak terbaca = jujur.
fn fmt_wib_hhmm(ts: Option<&str>) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    match ts.and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok()) {
        Some(dt) => {
            let wib = dt + time::Duration::hours(7);
            format!("{:02}.{:02} WIB", wib.hour(), wib.minute())
        }
        None => "jam belum diketahui".to_string(),
    }
}

/// Total sinyal RX modem satu definisi dengan Cindy/Dasbor/Pusat:
/// total = lemah non-kritis + kritis. `rx_weak_count` di snapshot
/// briefing adalah lemah NON-kritis saja (kritis dihitung terpisah
/// di DB), jadi label lama "lemah 3 • kritis 1" di samping
/// "terkonfirmasi 4" terbaca tidak nyambung. Sekarang totalnya
/// disebut dulu: "total 4 (3 lemah + 1 kritis)".
fn rx_modem_total_text(weak_non_critical: i64, critical: i64) -> String {
    let weak = weak_non_critical.max(0);
    let critical = critical.max(0);
    format!(
        "total {} ({} lemah + {} kritis)",
        fmt_int_id(weak + critical), fmt_int_id(weak), fmt_int_id(critical))
}

/// Baris pembanding RX untuk briefing ringkas + laporan rinci.
/// Teks hitungan persis format yang disetujui; contoh memuat nama,
/// RX modem, RX OLT, selisih, dan jam kedua sumber.
fn rx_compare_lines(rx: Option<&RxCompareBriefing>) -> String {
    let Some(rx) = rx else {
        return "\nSinyal lemah/kritis terkonfirmasi total/belum terkonfirmasi dan perlu cek mapping/konektor: belum diketahui (data pembanding RX modem vs RX OLT gagal dibaca), bukan nol.".to_string();
    };
    let mut out = format!(
        "\nSinyal lemah/kritis terkonfirmasi total {} • belum terkonfirmasi {} • perlu cek mapping/konektor {} (selisih >1 dB atau pasangan ambigu)",
        fmt_int_id(rx.confirmed), fmt_int_id(rx.unconfirmed),
        fmt_int_id(rx.needs_check));
    if rx.unconfirmed > 0 {
        out.push_str("\nYang belum terkonfirmasi bukan alarm: baru satu bacaan lemah atau sumber pembandingnya basi/hilang.");
    }
    // Jam snapshot + antrean dari snapshot yang sama, disebut
    // eksplisit agar tidak tercampur bacaan halaman lain.
    if let Some(at) = &rx.generated_at {
        out.push_str(&format!(
            "\nSnapshot panel {} (antrean per snapshot ini: {} menunggu, {} berjalan, {} gagal).",
            fmt_wib_full(Some(at)),
            rx.pending_tasks.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into()),
            rx.running_tasks.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into()),
            rx.failed_tasks.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into())));
    }
    let shown_needs = rx.examples.iter().filter(|e| e.needs_check).count() as i64;
    for e in &rx.examples {
        // Alasan backend dipakai apa adanya agar dasar konfirmasi
        // tidak disalahartikan (mis. SUSANTI kritis terkonfirmasi
        // dari bacaan modem berturut-turut, RX OLT belum cocok =
        // bukan konfirmasi dua sumber).
        let label = if !e.confirmation_reason.trim().is_empty() {
            strip_diff_phrase(e.confirmation_reason.trim())
        } else {
            match e.classification.as_str() {
                "terkonfirmasi" => "lemah terkonfirmasi".to_string(),
                "belum_terkonfirmasi" => "lemah belum terkonfirmasi".to_string(),
                "perlu_cek" => "perlu cek mapping/konektor".to_string(),
                _ => "pembanding RX".to_string(),
            }
        };
        let mut notes: Vec<String> = Vec::new();
        if e.needs_check {
            if let Some(reason) = &e.needs_check_reason {
                let reason = strip_diff_phrase(reason);
                if !reason.is_empty() && !label.contains(reason.as_str()) {
                    notes.push(reason);
                }
            } else if e.classification != "perlu_cek" {
                notes.push("perlu cek mapping/konektor".to_string());
            }
        }
        // Basi hanya bila bacaannya ada tetapi tidak segar; sisi
        // yang belum cocok/belum terbaca sudah disebut di alasan.
        // Jam sampel masa depan disebut apa adanya (bukan segar).
        let future = |ts: &Option<String>| {
            use time::{format_description::well_known::Rfc3339, OffsetDateTime};
            ts.as_deref()
                .and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok())
                .map(|dt| dt.unix_timestamp()
                    - OffsetDateTime::now_utc().unix_timestamp() > 300)
                .unwrap_or(false)
        };
        if e.rx_modem.is_some() && future(&e.modem_at) {
            notes.push("jam sampel modem di masa depan, dianggap basi".to_string());
        } else if e.rx_modem.is_some() && !e.modem_fresh {
            notes.push("data modem basi".to_string());
        }
        if e.rx_olt.is_some() && future(&e.olt_at) {
            notes.push("jam sampel OLT di masa depan, dianggap basi".to_string());
        } else if e.rx_olt.is_some() && !e.olt_fresh {
            notes.push("data OLT basi".to_string());
        }
        out.push_str(&format!(
            "\n- {}: RX modem {} dBm ({}) • RX OLT {} dBm ({}) • selisih {} dB — {}{}",
            e.name, fmt_rx2(e.rx_modem), fmt_wib_hhmm(e.modem_at.as_deref()),
            fmt_rx2(e.rx_olt), fmt_wib_hhmm(e.olt_at.as_deref()),
            if e.rx_diff_db.is_some() { fmt_rx2(e.rx_diff_db) }
                else { "belum dihitung".to_string() },
            label,
            if notes.is_empty() { String::new() }
                else { format!("; {}", notes.join("; ")) }));
    }
    let sisa_needs = rx.needs_check - shown_needs;
    if sisa_needs > 0 {
        out.push_str(&format!(
            "\n- ...dan {} perlu cek lainnya (daftar lengkap di Pusat Kendali/SmartOLT).",
            fmt_int_id(sisa_needs)));
    }
    out
}

/// Buang frasa selisih dari alasan bila angka selisihnya sudah
/// dicetak di baris yang sama (frasa berulang di satu baris).
fn strip_diff_phrase(text: &str) -> String {
    let cleaned = text
        .replace("Selisih RX modem vs RX OLT > 1 dB, perlu cek mapping/konektor",
                 "Perlu cek mapping/konektor")
        .replace("dan selisih RX modem vs RX OLT > 1 dB, perlu mapping manual dan cek konektor",
                 "perlu mapping manual dan cek konektor")
        .replace("selisih RX modem vs RX OLT > 1 dB", "selisih besar");
    cleaned.trim().to_string()
}

/// Jam WIB lengkap "24/12/2026 07.05 WIB" dari RFC3339.
fn fmt_wib_full(ts: Option<&str>) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    match ts.and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok()) {
        Some(dt) => {
            let wib = dt + time::Duration::hours(7);
            format!("{:02}/{:02}/{} {:02}.{:02} WIB",
                wib.day(), u8::from(wib.month()), wib.year(),
                wib.hour(), wib.minute())
        }
        None => "jam belum diketahui".to_string(),
    }
}

/// Isi pesan briefing ringkas lama, dipertahankan untuk kompatibilitas
/// tes; jalur produksi memakai compose_hourly_report.
#[allow(dead_code)]
pub fn compose_message(data: &BriefingSnapshot, now: &WibNow, rx: Option<&RxCompareBriefing>) -> String {
    let offline_total = (data.total_devices - data.online_devices
        - data.belum_melapor_devices).max(0);
    let mut msg = format!(
        "*Briefing Gobes Net*\n{} • {} WIB\n\n*Modem*\nTotal {} • Online {} • Belum melapor sejak ACS restart {} • Offline {}",
        now.label,
        now.hhmm.replace(':', "."),
        data.total_devices,
        data.online_devices,
        data.belum_melapor_devices,
        offline_total,
    );
    if data.belum_melapor_devices > 0 {
        msg.push_str("\nBelum melapor sejak ACS restart (PPPoE/ONU menunjukkan hidup atau masa tenggang restart, bukan offline terbukti):");
        for name in &data.belum_melapor_names {
            msg.push_str(&format!("\n- {name}"));
        }
    }
    if offline_total == 0 && data.belum_melapor_devices == 0 {
        msg.push_str("\nSemua modem online.");
    } else if offline_total > 0 {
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
        "\n\n*Sinyal RX modem*\n{} (laporan modem ke ACS)",
        rx_modem_total_text(data.rx_weak_count, data.rx_critical_count)
    ));
    if data.rx_list.is_empty() && data.rx_weak_count + data.rx_critical_count <= 0 {
        msg.push_str("\nSinyal semua modem aman.");
    } else if data.rx_list.is_empty() {
        msg.push_str("\nNama modem sinyal lemah belum tersedia di data ini.");
    } else {
        for (name, rx) in &data.rx_list {
            msg.push_str(&format!("\n- {name}: {} dBm", fmt_rx(*rx)));
        }
        let sisa = data.rx_weak_count + data.rx_critical_count - data.rx_list.len() as i64;
        if sisa > 0 {
            msg.push_str(&format!("\n...dan {sisa} modem lainnya"));
        }
    }

    msg.push_str(&rx_compare_lines(rx));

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

// ---------------------------------------------------------------------------
// Laporan berkala rinci: satu isi untuk pratinjau, unduh, tes, dan WA.
// ---------------------------------------------------------------------------

fn fmt_int_id(v: i64) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push('.'); }
        out.push(c);
    }
    format!("{sign}{out}")
}

fn fmt_signed(v: i64) -> String {
    if v > 0 { format!("+{}", fmt_int_id(v)) } else { fmt_int_id(v) }
}

fn fmt_age(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 { format!("{secs} detik") }
    else if secs < 3600 { format!("{} menit", secs / 60) }
    else if secs < 86_400 {
        let (h, m) = (secs / 3600, (secs % 3600) / 60);
        if m > 0 { format!("{h} jam {m} menit") } else { format!("{h} jam") }
    } else {
        let (d, h) = (secs / 86_400, (secs % 86_400) / 3600);
        if h > 0 { format!("{d} hari {h} jam") } else { format!("{d} hari") }
    }
}

fn fmt_decimal(v: f64, digits: usize) -> String {
    format!("{v:.digits$}").replace('.', ",")
}

fn fmt_bps(bps: Option<f64>) -> String {
    match bps {
        Some(v) if v.is_finite() && v >= 0.0 => {
            if v >= 1e9 { format!("{} Gbps", fmt_decimal(v / 1e9, 2)) }
            else if v >= 1e6 { format!("{} Mbps", fmt_decimal(v / 1e6, 1)) }
            else if v >= 1e3 { format!("{} Kbps", fmt_decimal(v / 1e3, 0)) }
            else { format!("{} bps", fmt_decimal(v, 0)) }
        }
        _ => "belum diketahui".into(),
    }
}

fn fmt_bytes(bytes: Option<i64>) -> String {
    match bytes {
        Some(v) if v >= 0 => {
            let v = v as f64;
            if v >= 1e12 { format!("{} TB", fmt_decimal(v / 1e12, 2)) }
            else if v >= 1e9 { format!("{} GB", fmt_decimal(v / 1e9, 2)) }
            else if v >= 1e6 { format!("{} MB", fmt_decimal(v / 1e6, 1)) }
            else if v >= 1e3 { format!("{} KB", fmt_decimal(v / 1e3, 0)) }
            else { format!("{} B", fmt_decimal(v, 0)) }
        }
        _ => "belum diketahui".into(),
    }
}

fn json_i64(v: &serde_json::Value) -> Option<i64> { v.as_i64() }
fn json_f64(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}
fn json_bool(v: &serde_json::Value) -> bool { v.as_bool().unwrap_or(false) }

/// Angka mustahil (negatif, aktif/isolir melebihi total akun) menjadi
/// belum diketahui, sama seperti sanitasi totals di Pusat Kendali.
fn sane_group(
    active: Option<i64>, total: Option<i64>, isolir: Option<i64>,
) -> (Option<i64>, Option<i64>, Option<i64>) {
    let mut active = active.filter(|v| *v >= 0);
    let total = total.filter(|v| *v >= 0);
    let mut isolir = isolir.filter(|v| *v >= 0);
    if let (Some(a), Some(t)) = (active, total) {
        if a > t { active = None; }
    }
    if let (Some(i), Some(t)) = (isolir, total) {
        if i > t { isolir = None; }
    }
    (active, total, isolir)
}

fn fmt_pair(active: Option<i64>, total: Option<i64>) -> String {
    match (active, total) {
        (Some(a), Some(t)) => format!("{} / {} akun", fmt_int_id(a), fmt_int_id(t)),
        (Some(a), None) => format!("{} aktif, total akun belum diketahui", fmt_int_id(a)),
        _ => "belum diketahui".into(),
    }
}

struct MtTotals {
    routers: i64, enabled: i64, online: i64, offline: i64, unknown: i64,
    rx_bps: Option<f64>, tx_bps: Option<f64>, traffic_fresh: bool,
    traffic_usable: bool, max_data_age_secs: Option<i64>,
    usage_today_rx: Option<i64>, usage_today_tx: Option<i64>,
    usage_partial: bool, usage_stale: bool,
    ppp_active: Option<i64>, ppp_total: Option<i64>,
    ppp_isolir: Option<i64>,
    hotspot_active: Option<i64>, hotspot_total: Option<i64>,
    hotspot_isolir: Option<i64>,
    isolir_detected: Option<i64>, isolir_active: Option<i64>,
    alerts: Vec<String>,
}

fn mt_totals(data: &BriefingReportData) -> Option<MtTotals> {
    let mt = data.mikrotik.as_ref()?;
    let t = &mt["totals"];
    let (ppp_active, ppp_total, ppp_isolir) = sane_group(
        json_i64(&t["ppp_active"]), json_i64(&t["ppp_total"]),
        json_i64(&t["ppp_isolir"]));
    let (hotspot_active, hotspot_total, hotspot_isolir) = sane_group(
        json_i64(&t["hotspot_active"]), json_i64(&t["hotspot_total"]),
        json_i64(&t["hotspot_isolir"]));
    let ppp_isolir_active = json_i64(&t["ppp_isolir_active"])
        .filter(|a| *a >= 0 && ppp_isolir.map(|i| *a <= i).unwrap_or(false));
    let hotspot_isolir_active = json_i64(&t["hotspot_isolir_active"])
        .filter(|a| *a >= 0 && hotspot_isolir.map(|i| *a <= i).unwrap_or(false));
    // Total isolir gabungan hanya bila PPPoE dan voucher sama-sama
    // lengkap+segar; angka sebagian tidak dijumlahkan.
    let isolir_detected = match (ppp_isolir, hotspot_isolir) {
        (Some(a), Some(b)) => Some(a + b), _ => None,
    };
    let isolir_active = match (ppp_isolir_active, hotspot_isolir_active) {
        (Some(a), Some(b)) if isolir_detected.is_some() => Some(a + b),
        _ => None,
    };
    let usage = &t["usage"]["today"];
    Some(MtTotals {
        routers: json_i64(&t["routers"]).unwrap_or(0),
        enabled: json_i64(&t["enabled_routers"]).unwrap_or(0),
        online: json_i64(&t["online"]).unwrap_or(0),
        offline: json_i64(&t["offline"]).unwrap_or(0),
        unknown: json_i64(&t["unknown_status"]).unwrap_or(0),
        rx_bps: json_f64(&t["rx_bps"]), tx_bps: json_f64(&t["tx_bps"]),
        traffic_fresh: json_bool(&t["traffic_fresh"]),
        traffic_usable: json_bool(&t["traffic_usable"]),
        max_data_age_secs: json_i64(&t["max_data_age_secs"]),
        usage_today_rx: json_i64(&usage["rx_bytes"]),
        usage_today_tx: json_i64(&usage["tx_bytes"]),
        usage_partial: json_bool(&usage["partial"]),
        usage_stale: json_bool(&usage["stale"]),
        ppp_active, ppp_total, ppp_isolir,
        hotspot_active, hotspot_total, hotspot_isolir,
        isolir_detected, isolir_active,
        alerts: mt["alerts"].as_array().map(|rows| rows.iter()
            .filter_map(|a| a["title"].as_str().map(|s| s.to_string()))
            .collect()).unwrap_or_default(),
    })
}

/// Metrik angka untuk snapshot per jam + pembanding. Null = belum
/// diketahui/basi, tidak pernah diganti 0.
pub fn report_metrics(data: &BriefingReportData, rx: Option<&RxCompareBriefing>) -> serde_json::Value {
    let b = &data.base;
    let mt = mt_totals(data);
    let get = |f: &dyn Fn(&MtTotals) -> Option<i64>| mt.as_ref().and_then(f);
    serde_json::json!({
        "modem_total": b.total_devices,
        "modem_online": b.online_devices,
        "modem_belum_melapor_sejak_restart": b.belum_melapor_devices,
        "modem_offline": (b.total_devices - b.online_devices
            - b.belum_melapor_devices).max(0),
        "rx_weak": b.rx_weak_count,
        "rx_critical": b.rx_critical_count,
        "rx_weak_confirmed": rx.map(|r| r.confirmed),
        "rx_weak_unconfirmed": rx.map(|r| r.unconfirmed),
        "rx_needs_check": rx.map(|r| r.needs_check),
        "onu_total": b.onu.as_ref().map(|o| o.total),
        "onu_online": b.onu.as_ref().map(|o| o.online),
        "onu_offline": b.onu.as_ref().map(|o| o.offline),
        "onu_rx_weak": b.onu.as_ref().map(|o| o.rx_weak),
        "mt_online": mt.as_ref().map(|m| m.online),
        "mt_offline": mt.as_ref().map(|m| m.offline),
        "traffic_rx_bps": mt.as_ref().and_then(|m| m.rx_bps),
        "traffic_tx_bps": mt.as_ref().and_then(|m| m.tx_bps),
        "usage_today_rx_bytes": get(&|m| m.usage_today_rx),
        "usage_today_tx_bytes": get(&|m| m.usage_today_tx),
        "ppp_active": get(&|m| m.ppp_active),
        "ppp_total": get(&|m| m.ppp_total),
        "hotspot_active": get(&|m| m.hotspot_active),
        "hotspot_total": get(&|m| m.hotspot_total),
        "isolir_detected": get(&|m| m.isolir_detected),
        "isolir_active": get(&|m| m.isolir_active),
        "faults": b.total_faults,
        "faults_last_hour": data.faults_last_hour,
        "pending_tasks": b.pending_tasks,
        "running_tasks": b.running_tasks,
        "failed_tasks": b.failed_tasks,
    })
}

fn router_stale_sources(r: &serde_json::Value) -> Vec<&'static str> {
    let mut stale = Vec::new();
    if !json_bool(&r["telemetry_fresh"]) { stale.push("telemetri"); }
    if !json_bool(&r["traffic_fresh"]) { stale.push("trafik"); }
    if !json_bool(&r["ppp_fresh"]) { stale.push("PPPoE"); }
    if !json_bool(&r["hotspot_fresh"]) { stale.push("voucher"); }
    if !json_bool(&r["ppp_isolir_fresh"]) { stale.push("isolir PPPoE"); }
    if !json_bool(&r["hotspot_isolir_fresh"]) { stale.push("isolir voucher"); }
    stale
}

/// Isi laporan berkala rinci dari data nyata. Angka basi/belum
/// diketahui dinyatakan apa adanya; isolir selalu dilabeli belum
/// terverifikasi Billing.
pub fn compose_hourly_report(
    data: &BriefingReportData,
    now: &WibNow,
    previous: Option<&BriefingHourlySnapshot>,
    rx: Option<&RxCompareBriefing>,
) -> String {
    let b = &data.base;
    let offline_total = (b.total_devices - b.online_devices
        - b.belum_melapor_devices).max(0);
    let mt = mt_totals(data);
    let mut msg = format!(
        "*Laporan Berkala Gobes Net*\n{} • {} WIB",
        now.label, now.hhmm.replace(':', "."));

    // ---- Modem ----
    msg.push_str(&format!(
        "\n\n*Modem (ACS)*\nTotal {} • Online {} • Belum melapor sejak ACS restart {} • Offline {}",
        fmt_int_id(b.total_devices), fmt_int_id(b.online_devices),
        fmt_int_id(b.belum_melapor_devices), fmt_int_id(offline_total)));
    if b.belum_melapor_devices > 0 {
        msg.push_str("\nBelum melapor sejak ACS restart (bukan offline terbukti):");
        for name in &b.belum_melapor_names {
            msg.push_str(&format!("\n- {name}"));
        }
        let sisa = b.belum_melapor_devices - b.belum_melapor_names.len() as i64;
        if sisa > 0 { msg.push_str(&format!("\n...dan {} modem lainnya", fmt_int_id(sisa))); }
    }
    if offline_total == 0 && b.belum_melapor_devices == 0 {
        msg.push_str("\nSemua modem online.");
    } else if offline_total > 0 {
        msg.push_str("\nModem offline (terlama dulu):");
        for name in &b.offline_names {
            msg.push_str(&format!("\n- {name}"));
        }
        let sisa = offline_total - b.offline_names.len() as i64;
        if sisa > 0 { msg.push_str(&format!("\n...dan {} modem lainnya", fmt_int_id(sisa))); }
    }
    msg.push_str(&format!(
        "\nSinyal RX modem {} (laporan modem ke ACS)",
        rx_modem_total_text(b.rx_weak_count, b.rx_critical_count)));
    if b.rx_list.is_empty() && b.rx_weak_count + b.rx_critical_count <= 0 {
        msg.push_str("\nSinyal semua modem aman.");
    } else if b.rx_list.is_empty() {
        msg.push_str("\nNama modem sinyal lemah belum tersedia di data ini.");
    } else {
        for (name, rx) in &b.rx_list {
            msg.push_str(&format!("\n- {name}: {} dBm", fmt_rx(*rx)));
        }
        let sisa = b.rx_weak_count + b.rx_critical_count - b.rx_list.len() as i64;
        if sisa > 0 { msg.push_str(&format!("\n...dan {} modem lainnya", fmt_int_id(sisa))); }
    }

    msg.push_str(&rx_compare_lines(rx));

    // ---- OLT / PON ----
    msg.push_str("\n\n*OLT & ONU (SmartOLT)*");
    if data.olts.is_empty() {
        msg.push_str("\nBelum ada OLT terdaftar, data ONU belum diketahui.");
    } else {
        if let Some(onu) = &b.onu {
            msg.push_str(&format!(
                "\nONU total {} • Online {} • Offline {} • RX lemah {}",
                fmt_int_id(onu.total), fmt_int_id(onu.online),
                fmt_int_id(onu.offline), fmt_int_id(onu.rx_weak)));
        } else {
            msg.push_str("\nBelum ada cache ONU dari polling OLT; jumlah ONU belum diketahui.");
        }
        for olt in data.olts.iter().take(10) {
            let freshness = if !olt.has_cache {
                "belum pernah terbaca".to_string()
            } else if olt.stale {
                match olt.age_secs {
                    Some(age) => format!("basi, terakhir terbaca {} lalu", fmt_age(age)),
                    None => "basi".into(),
                }
            } else {
                match olt.age_secs {
                    Some(age) => format!("segar, terbaca {} lalu", fmt_age(age)),
                    None => "segar".into(),
                }
            };
            let polling = if olt.polling_enabled { "" } else { " • polling nonaktif" };
            let error = if olt.has_error { " • polling terakhir gagal" } else { "" };
            if olt.has_cache {
                msg.push_str(&format!(
                    "\n- {}: ONU {} • online {} • offline {} • RX lemah {} ({}{}{})",
                    olt.name, fmt_int_id(olt.total), fmt_int_id(olt.online),
                    fmt_int_id(olt.offline), fmt_int_id(olt.rx_weak),
                    freshness, polling, error));
            } else {
                msg.push_str(&format!(
                    "\n- {}: ONU belum diketahui ({}{}{})",
                    olt.name, freshness, polling, error));
            }
            for pon in &olt.pons {
                let capacity = if pon.total >= 64 { " • PON penuh (patokan 1:64)" }
                    else if pon.total >= 58 { " • PON hampir penuh (patokan 1:64)" }
                    else { "" };
                msg.push_str(&format!(
                    "\n  PON {}: {} ONU • online {} • offline {} • RX lemah {}{}",
                    pon.port, fmt_int_id(pon.total), fmt_int_id(pon.online),
                    fmt_int_id(pon.offline), fmt_int_id(pon.rx_weak), capacity));
            }
        }
        if data.olts.len() > 10 {
            msg.push_str(&format!("\n...dan {} OLT lainnya", data.olts.len() - 10));
        }
        if data.olts.iter().any(|o| o.stale && o.has_cache) {
            msg.push_str("\nCatatan: angka ONU/PON dari OLT basi adalah cache terakhir, bukan kondisi sekarang.");
        }
    }

    // ---- MikroTik ----
    msg.push_str("\n\n*MikroTik, trafik, PPPoE, voucher, isolir*");
    match &mt {
        None => msg.push_str(
            "\nData MikroTik gagal dibaca; trafik/PPPoE/voucher/isolir belum diketahui."),
        Some(m) if m.routers == 0 => msg.push_str(
            "\nBelum ada MikroTik terdaftar; trafik/PPPoE/voucher/isolir belum diketahui."),
        Some(m) => {
            msg.push_str(&format!(
                "\nMikroTik aktif {} dari {} terdaftar • Online {} • Offline {} • Belum diketahui {}",
                fmt_int_id(m.enabled), fmt_int_id(m.routers), fmt_int_id(m.online),
                fmt_int_id(m.offline), fmt_int_id(m.unknown)));
            if m.traffic_fresh {
                msg.push_str(&format!(
                    "\nTrafik sekarang: download {} • upload {}",
                    fmt_bps(m.rx_bps), fmt_bps(m.tx_bps)));
            } else if m.traffic_usable && m.rx_bps.is_some() && m.tx_bps.is_some() {
                // Poll gagal sesaat (<2 menit): trafik terakhir
                // ditahan dan tetap dilaporkan, berlabel basi+umur,
                // bukan 0 dan bukan belum diketahui.
                msg.push_str(&format!(
                    "\nTrafik data terakhir (basi, umur tertua {}; poll gagal sesaat, belum dinyatakan offline): download {} • upload {}",
                    m.max_data_age_secs.map(fmt_age)
                        .unwrap_or_else(|| "belum diketahui".into()),
                    fmt_bps(m.rx_bps), fmt_bps(m.tx_bps)));
            } else {
                msg.push_str(
                    "\nTrafik sekarang belum diketahui lengkap (ada MikroTik aktif basi/offline/interface belum terbaca); angka sebagian tidak dijumlahkan.");
            }
            let usage_label = if m.usage_partial || m.usage_stale {
                " (sebagian/basi, bukan total pasti)"
            } else { "" };
            msg.push_str(&format!(
                "\nPemakaian tercatat hari ini: download {} • upload {}{}",
                fmt_bytes(m.usage_today_rx), fmt_bytes(m.usage_today_tx), usage_label));
            msg.push_str(&format!("\nPPPoE aktif {}", fmt_pair(m.ppp_active, m.ppp_total)));
            msg.push_str(&format!(
                "\nVoucher aktif {}", fmt_pair(m.hotspot_active, m.hotspot_total)));
            match m.isolir_detected {
                Some(total) => {
                    let detail = match m.isolir_active {
                        Some(active) => format!(
                            ": {} masih aktif, {} offline",
                            fmt_int_id(active), fmt_int_id((total - active).max(0))),
                        None => "; aktif/offline belum diketahui".into(),
                    };
                    msg.push_str(&format!(
                        "\nIsolir terdeteksi {} (belum terverifikasi Billing){}",
                        fmt_int_id(total), detail));
                    msg.push_str(&format!(
                        "\n  PPPoE {} • Voucher {}",
                        m.ppp_isolir.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into()),
                        m.hotspot_isolir.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into())));
                }
                None => {
                    msg.push_str(
                        "\nIsolir terdeteksi total belum diketahui lengkap (belum terverifikasi Billing); data sebagian/basi tidak dijumlahkan.");
                    msg.push_str(&format!(
                        "\n  PPPoE {} • Voucher {}",
                        m.ppp_isolir.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into()),
                        m.hotspot_isolir.map(fmt_int_id).unwrap_or_else(|| "belum diketahui".into())));
                }
            }
            // Rincian per router aktif (maks 10).
            let routers = data.mikrotik.as_ref()
                .and_then(|v| v["routers"].as_array()).cloned().unwrap_or_default();
            let enabled_routers: Vec<_> = routers.iter()
                .filter(|r| json_bool(&r["enabled"])).collect();
            for r in enabled_routers.iter().take(10) {
                let name = r["name"].as_str().unwrap_or("MikroTik");
                let status = match r["last_status"].as_str().unwrap_or("") {
                    "online" => "online", "offline" => "offline",
                    _ => "belum diketahui",
                };
                let stale = router_stale_sources(r);
                let freshness = if json_bool(&r["data_stale"]) {
                    format!(
                        "data terakhir basi, umur {} (poll gagal sesaat, belum dinyatakan offline)",
                        json_i64(&r["data_age_secs"]).map(fmt_age)
                            .unwrap_or_else(|| "belum diketahui".into()))
                } else if stale.is_empty() {
                    "segar".to_string()
                } else {
                    format!("basi/belum terbaca: {}", stale.join(", "))
                };
                msg.push_str(&format!(
                    "\n- {name}: {status} • download {} • upload {} • PPPoE {} • voucher {} • {freshness}",
                    fmt_bps(json_f64(&r["rx_bps"])), fmt_bps(json_f64(&r["tx_bps"])),
                    fmt_pair(json_i64(&r["ppp_active"]), json_i64(&r["ppp_total"])),
                    fmt_pair(json_i64(&r["hotspot_active"]), json_i64(&r["hotspot_total"]))));
            }
            if enabled_routers.len() > 10 {
                msg.push_str(&format!(
                    "\n...dan {} MikroTik aktif lainnya", enabled_routers.len() - 10));
            }
        }
    }

    // ---- Gangguan ----
    let mut issues: Vec<String> = Vec::new();
    if offline_total > 0 {
        issues.push(format!("{} modem offline", fmt_int_id(offline_total)));
    }
    if b.rx_critical_count > 0 {
        issues.push(format!("{} modem sinyal RX kritis (laporan modem)",
            fmt_int_id(b.rx_critical_count)));
    }
    if let Some(rx) = rx {
        if rx.confirmed > 0 {
            issues.push(format!(
                "{} sinyal lemah/kritis terkonfirmasi total (RX modem vs OLT)",
                fmt_int_id(rx.confirmed)));
        }
        if rx.needs_check > 0 {
            issues.push(format!("{} perlu cek mapping/konektor (selisih RX > 1 dB atau pasangan ambigu)",
                fmt_int_id(rx.needs_check)));
        }
        // Belum terkonfirmasi sengaja BUKAN gangguan/alarm.
    }
    if let Some(onu) = &b.onu {
        if onu.offline > 0 {
            issues.push(format!("{} ONU offline", fmt_int_id(onu.offline)));
        }
    }
    for olt in &data.olts {
        if !olt.has_cache {
            issues.push(format!("OLT {} belum pernah terbaca", olt.name));
        } else if olt.stale {
            issues.push(format!("Data OLT {} basi", olt.name));
        }
        if olt.has_error {
            issues.push(format!("Polling OLT {} terakhir gagal", olt.name));
        }
        for pon in &olt.pons {
            if pon.total >= 64 {
                issues.push(format!("PON {} {} penuh ({} ONU, patokan 1:64)",
                    pon.port, olt.name, fmt_int_id(pon.total)));
            }
        }
    }
    if let Some(m) = &mt {
        if m.offline > 0 {
            issues.push(format!("{} MikroTik offline", fmt_int_id(m.offline)));
        }
        if m.unknown > 0 {
            issues.push(format!("{} MikroTik belum diketahui statusnya", fmt_int_id(m.unknown)));
        }
        for alert in m.alerts.iter().take(5) {
            if !issues.contains(alert) { issues.push(alert.clone()); }
        }
    }
    if data.faults_last_hour > 0 {
        issues.push(format!("{} fault baru dalam 1 jam terakhir",
            fmt_int_id(data.faults_last_hour)));
    }
    if b.failed_tasks > 0 {
        issues.push(format!("{} perintah gagal di antrean", fmt_int_id(b.failed_tasks)));
    }
    let has_unknown_source = data.mikrotik.is_none()
        || data.olts.iter().any(|o| o.stale || !o.has_cache)
        || mt.as_ref().map(|m| m.routers > 0 && (!m.traffic_fresh
            || m.ppp_active.is_none() || m.hotspot_active.is_none()
            || m.isolir_detected.is_none())).unwrap_or(false);
    msg.push_str("\n\n*Gangguan & antrean*");
    if issues.is_empty() {
        msg.push_str("\nTidak ada gangguan terdeteksi dari data yang terbaca.");
        if has_unknown_source {
            msg.push_str(" Sebagian sumber basi/belum diketahui, jadi ini bukan jaminan semua sehat.");
        }
    } else {
        for issue in issues.iter().take(12) {
            msg.push_str(&format!("\n- {issue}"));
        }
        if issues.len() > 12 {
            msg.push_str(&format!("\n...dan {} gangguan lainnya", issues.len() - 12));
        }
    }
    msg.push_str(&format!(
        "\nFault aktif total {} ({} baru dalam 1 jam terakhir)",
        fmt_int_id(b.total_faults), fmt_int_id(data.faults_last_hour)));
    msg.push_str(&format!(
        "\nAntrean perintah: {} menunggu, {} berjalan, {} gagal",
        fmt_int_id(b.pending_tasks), fmt_int_id(b.running_tasks),
        fmt_int_id(b.failed_tasks)));

    // ---- Perubahan dari laporan sebelumnya ----
    msg.push_str("\n\n*Perubahan dari laporan sebelumnya*");
    let current = report_metrics(data, rx);
    match previous {
        None => msg.push_str(
            "\nBelum ada laporan pembanding tersimpan; perubahan belum bisa dihitung. Pembanding ditangkap otomatis tiap jam, laporan berikutnya akan memuat perubahannya."),
        Some(prev) => {
            let age = now.unix - prev.captured_unix;
            if age < 0 {
                msg.push_str(
                    "\nWaktu laporan pembanding tidak masuk akal (jam server berubah); perubahan tidak dihitung.");
            } else {
                let prev_wib = wib_from_unix(prev.captured_unix);
                let when = if prev.date == now.date {
                    format!("{} WIB", prev_wib.hhmm.replace(':', "."))
                } else {
                    format!("{} {} WIB", prev_wib.label, prev_wib.hhmm.replace(':', "."))
                };
                msg.push_str(&format!(
                    "\nPembanding: laporan {} ({} lalu).",
                    when, fmt_age(age)));
                if age > 3 * 3600 {
                    msg.push_str(
                        " Jeda lebih dari 1 jam (penjadwal/proses sempat berhenti), jadi ini bukan perubahan tepat 1 jam.");
                }
                let mut lines: Vec<String> = Vec::new();
                for (key, label) in [
                    ("modem_online", "Modem online"),
                    ("modem_offline", "Modem offline"),
                    ("rx_weak", "RX modem lemah non-kritis"),
                    ("rx_critical", "RX modem kritis"),
                    ("rx_weak_confirmed", "Sinyal lemah/kritis terkonfirmasi total"),
                    ("rx_weak_unconfirmed", "Sinyal lemah belum terkonfirmasi"),
                    ("rx_needs_check", "Perlu cek mapping/konektor"),
                    ("onu_online", "ONU online"),
                    ("onu_offline", "ONU offline"),
                    ("onu_rx_weak", "ONU RX lemah"),
                    ("ppp_active", "PPPoE aktif"),
                    ("hotspot_active", "Voucher aktif"),
                    ("isolir_detected", "Isolir terdeteksi"),
                    ("mt_online", "MikroTik online"),
                    ("pending_tasks", "Antrean menunggu"),
                    ("failed_tasks", "Perintah gagal"),
                ] {
                    if let (Some(cur), Some(old)) =
                        (json_i64(&current[key]), json_i64(&prev.metrics[key]))
                    {
                        lines.push(format!("{label} {}", fmt_signed(cur - old)));
                    }
                }
                if let (Some(cur), Some(old)) =
                    (json_i64(&current["faults"]), json_i64(&prev.metrics["faults"]))
                {
                    if cur >= old {
                        lines.push(format!("Fault baru {}", fmt_int_id(cur - old)));
                    }
                }
                for (key, label) in [
                    ("traffic_rx_bps", "Download sekarang"),
                    ("traffic_tx_bps", "Upload sekarang"),
                ] {
                    if let (Some(cur), Some(old)) =
                        (json_f64(&current[key]), json_f64(&prev.metrics[key]))
                    {
                        let delta_mbps = (cur - old) / 1e6;
                        let sign = if delta_mbps > 0.0 { "+" } else { "" };
                        lines.push(format!(
                            "{label} {sign}{} Mbps", fmt_decimal(delta_mbps, 1)));
                    }
                }
                if prev.date == now.date {
                    let usage = |m: &serde_json::Value| -> Option<i64> {
                        match (json_i64(&m["usage_today_rx_bytes"]),
                               json_i64(&m["usage_today_tx_bytes"])) {
                            (Some(a), Some(b)) => Some(a + b), _ => None,
                        }
                    };
                    if let (Some(cur), Some(old)) = (usage(&current), usage(&prev.metrics)) {
                        if cur >= old {
                            lines.push(format!(
                                "Pemakaian tercatat bertambah {}",
                                fmt_bytes(Some(cur - old))));
                        }
                    }
                }
                if lines.is_empty() {
                    msg.push_str(
                        "\nPerubahan belum bisa dihitung: angka pembanding atau angka sekarang belum diketahui/basi.");
                } else {
                    msg.push_str(&format!("\n{}", lines.join(" • ")));
                    msg.push_str(
                        "\nAngka yang belum diketahui/basi di salah satu laporan tidak ikut dibandingkan.");
                }
            }
        }
    }

    // ---- Kesegaran data ----
    msg.push_str("\n\n*Kesegaran data*");
    match data.modem_last_inform_age_secs {
        Some(age) => msg.push_str(&format!(
            "\n- Modem: online dihitung dari inform 10 menit terakhir; inform terakhir {} lalu.",
            fmt_age(age))),
        None => msg.push_str(
            "\n- Modem: belum ada inform tercatat; status modem belum diketahui."),
    }
    if data.olts.is_empty() {
        msg.push_str("\n- OLT: belum ada OLT terdaftar.");
    } else {
        for olt in data.olts.iter().take(10) {
            let text = if !olt.has_cache {
                "belum pernah terbaca (basi/belum diketahui)".to_string()
            } else if olt.stale {
                match olt.age_secs {
                    Some(age) => format!("basi (terakhir terbaca {} lalu)", fmt_age(age)),
                    None => "basi".into(),
                }
            } else {
                match olt.age_secs {
                    Some(age) => format!("segar (terbaca {} lalu)", fmt_age(age)),
                    None => "segar".into(),
                }
            };
            msg.push_str(&format!("\n- OLT {}: {}", olt.name, text));
        }
    }
    match &mt {
        None => msg.push_str("\n- MikroTik: gagal dibaca (belum diketahui)."),
        Some(m) if m.routers == 0 => {
            msg.push_str("\n- MikroTik: belum ada yang terdaftar.")
        }
        Some(_) => {
            let routers = data.mikrotik.as_ref()
                .and_then(|v| v["routers"].as_array()).cloned().unwrap_or_default();
            let enabled_routers: Vec<_> = routers.iter()
                .filter(|r| json_bool(&r["enabled"])).collect();
            if enabled_routers.is_empty() {
                msg.push_str("\n- MikroTik: semua nonaktif, tidak ada data segar.");
            }
            for r in enabled_routers.iter().take(10) {
                let name = r["name"].as_str().unwrap_or("MikroTik");
                let stale = router_stale_sources(r);
                if stale.is_empty() {
                    msg.push_str(&format!("\n- MikroTik {name}: segar."));
                } else {
                    msg.push_str(&format!(
                        "\n- MikroTik {name}: basi/belum terbaca ({})",
                        stale.join(", ")));
                }
            }
            if enabled_routers.len() > 10 {
                msg.push_str(&format!(
                    "\n- ...dan {} MikroTik aktif lainnya", enabled_routers.len() - 10));
            }
        }
    }
    msg.push_str("\n\nSemangat bertugas!");
    msg
}

/// Tangkap snapshot metrik jam berjalan bila belum ada. Dipanggil
/// penjadwal tiap menit; cek keberadaan dulu agar data rinci hanya
/// dibangun sekali per jam. Error dikembalikan jujur ke pemanggil
/// (penjadwal hanya mencatatnya, kiriman WA tidak terhalang).
pub fn capture_hourly_snapshot(db: &Db, now: &WibNow) -> Result<bool, String> {
    let slot = now.hour_slot();
    if db.briefing_hourly_snapshot_exists(&now.date, &slot) {
        return Ok(false);
    }
    let data = db.briefing_report_data().map_err(|e| e.to_string())?;
    let rx = rx_compare_from_db(db);
    let metrics = report_metrics(&data, rx.as_ref());
    db.claim_briefing_hourly_snapshot(&now.date, &slot, now.unix, &metrics)
        .map_err(|e| e.to_string())
}

/// Laporan rinci saat ini dengan pembanding terakhir yang tertangkap
/// minimal 5 menit lalu (snapshot jam berjalan tidak dibandingkan
/// dengan dirinya sendiri). Satu-satunya penyusun isi pratinjau,
/// unduhan, tes, dan kiriman terjadwal.
pub fn current_report(db: &Db, now: &WibNow) -> Result<String, String> {
    // Satu snapshot insights untuk seluruh laporan (modem, OLT,
    // MikroTik, antrean, pembanding RX, jam generated_at sama).
    match db.insights("viewer", None) {
        Ok(snapshot) => compose_from_snapshot(db, &snapshot, now),
        Err(_) => {
            let rx = rx_compare_from_db(db);
            current_report_with_rx(db, now, rx.as_ref())
        }
    }
}

/// Susun laporan dari snapshot panel yang sudah ada (pratinjau
/// Briefing memakai snapshot yang sama dengan Dasbor/Pusat/TV/
/// Cindy, bukan hitungan kedua beda jam). Snapshot lama tanpa
/// briefing_data jatuh ke jalur lama dengan pembanding RX dari
/// snapshot itu.
pub fn compose_from_snapshot(
    db: &Db,
    snapshot: &serde_json::Value,
    now: &WibNow,
) -> Result<String, String> {
    let rx = rx_compare_from_insights(snapshot);
    let previous = db.briefing_hourly_snapshot_before(now.unix - 300);
    if let Ok(data) = serde_json::from_value::<BriefingReportData>(
        snapshot["briefing_data"].clone(),
    ) {
        return Ok(compose_hourly_report(&data, now, previous.as_ref(), rx.as_ref()));
    }
    current_report_with_rx(db, now, rx.as_ref())
}

/// Sama seperti `current_report`, tetapi pembanding RX dipasok
/// pemanggil dari snapshot insights yang sudah ada. Jalur pratinjau
/// memakai ini supaya refresh latarnya tidak memicu hitung
/// insights berat kedua (audit live 0.3.22: pratinjau timeout
/// >12 detik karena laporan + insights penuh dihitung sinkron).
/// `rx = None` dinyatakan jujur di teks sebagai belum diketahui.
pub fn current_report_with_rx(
    db: &Db,
    now: &WibNow,
    rx: Option<&RxCompareBriefing>,
) -> Result<String, String> {
    let data = db.briefing_report_data().map_err(|e| e.to_string())?;
    let previous = db.briefing_hourly_snapshot_before(now.unix - 300);
    Ok(compose_hourly_report(&data, now, previous.as_ref(), rx))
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
    let message = match current_report(db, now) {
        Ok(message) => message,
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
/// Snapshot metrik per jam ditangkap walau briefing nonaktif/belum ada
/// penerima (hanya angka hitungan, tanpa kiriman apa pun) agar
/// pembanding perubahan tersedia begitu laporan dipakai/dikirim.
pub async fn run_scheduler(db: Db, wa: Arc<WaManager>) {
    loop {
        // Cek segera (menangkap slot saat proses baru start), lalu tiap
        // awal menit berikutnya.
        let (enabled, times) = briefing_settings(&db);
        let now = wib_now();
        {
            let db2 = db.clone();
            let now2 = now.clone();
            match tokio::task::spawn_blocking(move || {
                capture_hourly_snapshot(&db2, &now2)
            }).await {
                Ok(Ok(true)) => tracing::info!(
                    "Snapshot laporan berkala {} {} tertangkap", now.date, now.hour_slot()),
                Ok(Ok(false)) => {}
                Ok(Err(e)) => tracing::warn!("Snapshot laporan berkala gagal: {e}"),
                Err(e) => tracing::warn!("Snapshot laporan berkala gagal: {e}"),
            }
        }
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
    #[test]
    fn perlu_cek_semua_nama_dan_frasa_selisih_sekali() {
        // 7 perlu-cek: semua 7 nama tampil (dulu hanya 5),
        // frasa selisih tidak berulang dalam satu baris.
        let rows: Vec<serde_json::Value> = (1..=7).map(|i| serde_json::json!({
            "name": format!("PNG-CEK{i}"),
            "rx_modem": -20.0, "rx_olt": -24.0, "rx_diff_db": 4.0,
            "modem_fresh": true, "olt_fresh": true,
            "classification": "needs_check",
            "needs_check": true,
            "status": "Perlu cek",
            "ambiguous": false,
            "needs_check_reason":
                "Selisih RX modem vs RX OLT > 1 dB, perlu cek mapping/konektor",
        })).collect();
        let data = serde_json::json!({
            "generated_at": "2026-12-24T00:05:00Z",
            "summary": { "pending_tasks": 2, "running_tasks": 1,
                         "failed_tasks": 0 },
            "rx_compare": {
                "rx_weak_confirmed": 0, "rx_weak_unconfirmed": 0,
                "rx_needs_check": 7,
                "examples_needs_check": rows,
                "examples": [],
            },
        });
        let rx = rx_compare_from_insights(&data).unwrap();
        assert_eq!(rx.examples.len(), 7);
        let text = rx_compare_lines(Some(&rx));
        for i in 1..=7 {
            assert!(text.contains(&format!("PNG-CEK{i}")), "{text}");
        }
        assert!(!text.contains("lainnya"), "{text}");
        for line in text.lines() {
            assert!(line.matches("selisih").count()
                + line.matches("Selisih").count() <= 1, "{line}");
        }
        assert!(text.contains("Snapshot panel"), "{text}");
        assert!(text.contains("antrean per snapshot ini: 2 menunggu"), "{text}");
        // Sisa di luar contoh dinyatakan +N jujur.
        let mut data2 = data.clone();
        data2["rx_compare"]["rx_needs_check"] = serde_json::json!(9);
        let rx2 = rx_compare_from_insights(&data2).unwrap();
        let text2 = rx_compare_lines(Some(&rx2));
        assert!(text2.contains("dan 2 perlu cek lainnya"), "{text2}");
    }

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
            belum_melapor_devices: 0,
            belum_melapor_names: vec![],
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

    fn sample_rx_compare() -> RxCompareBriefing {
        RxCompareBriefing {
            confirmed: 2, unconfirmed: 1, needs_check: 1,
            examples: vec![RxCompareExample {
                name: "SUSANTI".into(),
                rx_modem: Some(-27.45), rx_olt: Some(-25.69),
                rx_diff_db: Some(1.76),
                modem_at: Some("2026-12-23T01:50:00Z".into()),
                olt_at: Some("2026-12-23T01:52:00Z".into()),
                modem_fresh: true, olt_fresh: true,
                classification: "belum_terkonfirmasi".into(),
                needs_check: true,
                status: "critical_unconfirmed".into(),
                ambiguous: false,
                confirmed_basis: None,
                confirmation_reason: String::new(),
                needs_check_reason: Some(
                    "Selisih RX modem vs RX OLT > 1 dB, perlu cek mapping/konektor".into()),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn isi_briefing_dari_data() {
        let now = wib_from_unix(1_797_638_400);
        let msg = compose_message(&sample_snapshot(), &now, Some(&sample_rx_compare()));
        assert!(msg.contains("Sabtu, 19 Desember 2026 • 07.00 WIB"), "{msg}");
        assert!(msg.contains("Total 228 • Online 220 • Belum melapor sejak ACS restart 0 • Offline 8"), "{msg}");
        assert!(msg.contains("- budi@pppoe"), "{msg}");
        assert!(msg.contains("...dan 6 modem lainnya"), "{msg}");
        // Total satu definisi: 4 = 3 lemah non-kritis + 1 kritis.
        assert!(msg.contains(
            "*Sinyal RX modem*\ntotal 4 (3 lemah + 1 kritis)"), "{msg}");
        assert!(!msg.contains("Lemah 3 • Kritis 1"), "{msg}");
        assert!(msg.contains("- sari@pppoe: -28,5 dBm"), "{msg}");
        assert!(msg.contains("Total 229 • Online 227 • Offline 2 • RX lemah 1"), "{msg}");
        assert!(msg.contains(
            "Sinyal lemah/kritis terkonfirmasi total 2 • belum terkonfirmasi 1 • perlu cek mapping/konektor 1 (selisih >1 dB atau pasangan ambigu)"),
            "{msg}");
        assert!(msg.contains(
            "- SUSANTI: RX modem -27,45 dBm (08.50 WIB) • RX OLT -25,69 dBm (08.52 WIB) • selisih 1,76 dB — lemah belum terkonfirmasi; Perlu cek mapping/konektor"),
            "{msg}");
        assert!(msg.contains("bukan alarm"), "{msg}");
        assert!(msg.contains("Fault aktif: 2"), "{msg}");
        assert!(msg.contains("1 menunggu, 0 berjalan, 3 gagal"), "{msg}");

        // Tanpa cache SmartOLT bagian ONU tidak ditampilkan; semua sehat
        // dinyatakan jujur.
        let sehat = BriefingSnapshot {
            total_devices: 10,
            online_devices: 10,
            belum_melapor_devices: 0,
            belum_melapor_names: vec![],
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
        let msg = compose_message(&sehat, &now, None);
        assert!(msg.contains("Semua modem online."), "{msg}");
        assert!(msg.contains("Sinyal semua modem aman."), "{msg}");
        assert!(!msg.contains("SmartOLT"), "{msg}");
        // Pembanding gagal dibaca: belum diketahui, bukan nol.
        assert!(msg.contains("belum diketahui (data pembanding RX modem vs RX OLT gagal dibaca), bukan nol"), "{msg}");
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

    fn sample_report() -> BriefingReportData {
        use crate::db::{BriefingOltSummary, BriefingPonSummary};
        BriefingReportData {
            base: sample_snapshot(),
            faults_last_hour: 1,
            modem_last_inform_age_secs: Some(120),
            olts: vec![BriefingOltSummary {
                name: "OLT Utama".into(), polling_enabled: true, has_cache: true,
                stale: true, age_secs: Some(7200), has_error: true,
                total: 229, online: 227, offline: 2, rx_weak: 1,
                pons: vec![
                    BriefingPonSummary { port: 1, total: 64, online: 63, offline: 1, rx_weak: 1, stale: true, age_secs: Some(7200) },
                    BriefingPonSummary { port: 2, total: 63, online: 63, offline: 0, rx_weak: 0, stale: true, age_secs: Some(7200) },
                ],
            }],
            mikrotik: Some(serde_json::json!({
                "routers": [{
                    "name": "PPPoE Utama", "enabled": true, "last_status": "online",
                    "rx_bps": 250_000_000.0, "tx_bps": 50_000_000.0,
                    "telemetry_fresh": true, "traffic_fresh": true,
                    "ppp_fresh": true, "hotspot_fresh": true,
                    "ppp_isolir_fresh": true, "hotspot_isolir_fresh": true,
                    "ppp_active": 229, "ppp_total": 234,
                    "hotspot_active": 153, "hotspot_total": 400
                }],
                "totals": {
                    "routers": 2, "enabled_routers": 2, "online": 2,
                    "offline": 0, "unknown_status": 0,
                    "rx_bps": 250_000_000.0, "tx_bps": 50_000_000.0,
                    "traffic_fresh": true,
                    "usage": { "today": {
                        "rx_bytes": 5_000_000_000i64, "tx_bytes": 1_000_000_000i64,
                        "partial": false, "stale": false } },
                    "ppp_active": 229, "ppp_total": 234,
                    "ppp_isolir": 5, "ppp_isolir_active": 4,
                    "hotspot_active": 153, "hotspot_total": 400,
                    "hotspot_isolir": 2, "hotspot_isolir_active": 1
                },
                "alerts": [{ "title": "CPU MikroTik PPPoE Utama tinggi (90%)" }]
            })),
        }
    }

    #[test]
    fn preset_tiap_jam_valid_dan_tidak_mengubah_bawaan() {
        let hourly = hourly_times();
        assert_eq!(hourly.len(), 24);
        assert_eq!(hourly[0], "00:00");
        assert_eq!(hourly[23], "23:00");
        assert_eq!(normalize_times(&hourly).unwrap(), hourly);
        assert!(is_hourly_schedule(&hourly));
        assert!(!is_hourly_schedule(
            &DEFAULT_TIMES.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
    }

    #[test]
    fn laporan_rinci_semua_bagian_dan_delta() {
        let now = wib_from_unix(1_797_638_400); // 07.00 WIB
        let data = sample_report();
        let rx = sample_rx_compare();
        let mut prev_metrics = report_metrics(&data, Some(&rx));
        prev_metrics["modem_online"] = serde_json::json!(218);
        prev_metrics["modem_offline"] = serde_json::json!(10);
        prev_metrics["ppp_active"] = serde_json::json!(230);
        prev_metrics["faults"] = serde_json::json!(1);
        prev_metrics["rx_weak_confirmed"] = serde_json::json!(1);
        prev_metrics["rx_weak_unconfirmed"] = serde_json::json!(3);
        prev_metrics["rx_needs_check"] = serde_json::json!(0);
        prev_metrics["traffic_rx_bps"] = serde_json::json!(200_000_000.0);
        prev_metrics["usage_today_rx_bytes"] = serde_json::json!(4_000_000_000i64);
        let previous = BriefingHourlySnapshot {
            date: now.date.clone(), slot: "06:00".into(),
            captured_at: String::new(), captured_unix: now.unix - 3600,
            metrics: prev_metrics,
        };
        let msg = compose_hourly_report(&data, &now, Some(&previous), Some(&rx));
        for needle in [
            "*Laporan Berkala Gobes Net*",
            "Total 228 • Online 220 • Belum melapor sejak ACS restart 0 • Offline 8",
            "PON 1: 64 ONU", "PON penuh (patokan 1:64)",
            "basi, terakhir terbaca 2 jam lalu",
            "cache terakhir, bukan kondisi sekarang",
            "Trafik sekarang: download 250,0 Mbps • upload 50,0 Mbps",
            "Pemakaian tercatat hari ini: download 5,00 GB • upload 1,00 GB",
            "PPPoE aktif 229 / 234 akun",
            "Voucher aktif 153 / 400 akun",
            "Isolir terdeteksi 7 (belum terverifikasi Billing): 5 masih aktif, 2 offline",
            "*Gangguan & antrean*", "8 modem offline",
            "CPU MikroTik PPPoE Utama tinggi (90%)",
            "Fault aktif total 2 (1 baru dalam 1 jam terakhir)",
            "Pembanding: laporan 06.00 WIB (1 jam lalu).",
            "Modem online +2", "Modem offline -2", "PPPoE aktif -1",
            "Sinyal RX modem total 4 (3 lemah + 1 kritis)",
            "Sinyal lemah/kritis terkonfirmasi total 2 • belum terkonfirmasi 1 • perlu cek mapping/konektor 1 (selisih >1 dB atau pasangan ambigu)",
            "- SUSANTI: RX modem -27,45 dBm (08.50 WIB)",
            "Sinyal lemah/kritis terkonfirmasi total +1",
            "Sinyal lemah belum terkonfirmasi -2",
            "Perlu cek mapping/konektor +1",
            "Fault baru 1", "Download sekarang +50,0 Mbps",
            "Pemakaian tercatat bertambah 1,00 GB",
            "*Kesegaran data*", "OLT OLT Utama: basi",
            "MikroTik PPPoE Utama: segar.",
        ] {
            assert!(msg.contains(needle), "hilang: {needle}\n{msg}");
        }
        assert!(!msg.contains("6281234567890"), "{msg}");
    }

    #[test]
    fn laporan_poll_gagal_sesaat_data_ditahan_bukan_offline() {
        // Poll gagal sesaat (<2 menit): totals backend tetap memuat
        // trafik/PPPoE/voucher terakhir berlabel basi+umur; briefing
        // tidak menyebutnya offline, 0, atau belum diketahui.
        let now = wib_from_unix(1_797_638_400);
        let mut data = sample_report();
        let mt = data.mikrotik.as_mut().unwrap();
        mt["totals"]["traffic_fresh"] = serde_json::json!(false);
        mt["totals"]["traffic_usable"] = serde_json::json!(true);
        mt["totals"]["traffic_stale"] = serde_json::json!(true);
        mt["totals"]["data_stale"] = serde_json::json!(true);
        mt["totals"]["stale_routers"] = serde_json::json!(1);
        mt["totals"]["max_data_age_secs"] = serde_json::json!(45);
        mt["routers"][0]["data_stale"] = serde_json::json!(true);
        mt["routers"][0]["data_age_secs"] = serde_json::json!(45);
        mt["routers"][0]["traffic_fresh"] = serde_json::json!(false);
        mt["alerts"] = serde_json::json!([]);
        let msg = compose_hourly_report(&data, &now, None, None);
        assert!(msg.contains(
            "Trafik data terakhir (basi, umur tertua 45 detik; poll gagal sesaat, belum dinyatakan offline): download 250,0 Mbps"),
            "{msg}");
        assert!(msg.contains("PPPoE aktif 229 / 234 akun"), "{msg}");
        assert!(msg.contains("data terakhir basi, umur 45 detik"), "{msg}");
        assert!(!msg.contains("MikroTik offline"), "{msg}");
        assert!(!msg.contains("Trafik sekarang belum diketahui"), "{msg}");
    }

    #[test]
    fn laporan_basi_tidak_dijumlahkan_dan_tanpa_pembanding_jujur() {
        let now = wib_from_unix(1_797_638_400);
        let mut data = sample_report();
        // Totals basi = null dari backend; isolir sebagian tidak
        // boleh dijumlahkan menjadi total gabungan.
        data.mikrotik.as_mut().unwrap()["totals"]["rx_bps"] = serde_json::Value::Null;
        data.mikrotik.as_mut().unwrap()["totals"]["tx_bps"] = serde_json::Value::Null;
        data.mikrotik.as_mut().unwrap()["totals"]["traffic_fresh"] = serde_json::json!(false);
        data.mikrotik.as_mut().unwrap()["totals"]["ppp_active"] = serde_json::Value::Null;
        data.mikrotik.as_mut().unwrap()["totals"]["hotspot_isolir"] = serde_json::Value::Null;
        data.mikrotik.as_mut().unwrap()["totals"]["hotspot_isolir_active"] = serde_json::Value::Null;
        let metrics = report_metrics(&data, None);
        assert!(metrics["ppp_active"].is_null(), "{metrics}");
        assert!(metrics["isolir_detected"].is_null(), "{metrics}");
        assert!(metrics["traffic_rx_bps"].is_null(), "{metrics}");
        assert!(metrics["rx_weak_confirmed"].is_null(), "{metrics}");
        assert!(metrics["rx_weak_unconfirmed"].is_null(), "{metrics}");
        assert!(metrics["rx_needs_check"].is_null(), "{metrics}");
        let msg = compose_hourly_report(&data, &now, None, None);
        assert!(msg.contains("Trafik sekarang belum diketahui lengkap"), "{msg}");
        assert!(msg.contains("PPPoE aktif belum diketahui"), "{msg}");
        assert!(msg.contains("Isolir terdeteksi total belum diketahui lengkap"), "{msg}");
        assert!(msg.contains("PPPoE 5 • Voucher belum diketahui"), "{msg}");
        assert!(msg.contains("Belum ada laporan pembanding tersimpan"), "{msg}");
        assert!(!msg.contains("Isolir terdeteksi 7"), "{msg}");

        // Tanpa OLT/MikroTik sama sekali: belum diketahui, bukan 0.
        let kosong = BriefingReportData {
            base: BriefingSnapshot {
                total_devices: 0, online_devices: 0, belum_melapor_devices: 0, belum_melapor_names: vec![], offline_names: vec![],
                rx_weak_count: 0, rx_critical_count: 0, rx_list: vec![],
                onu: None, total_faults: 0, pending_tasks: 0,
                running_tasks: 0, failed_tasks: 0,
            },
            faults_last_hour: 0, modem_last_inform_age_secs: None,
            olts: vec![], mikrotik: None,
        };
        let msg = compose_hourly_report(&kosong, &now, None, None);
        assert!(msg.contains("Belum ada OLT terdaftar"), "{msg}");
        assert!(msg.contains("Data MikroTik gagal dibaca"), "{msg}");
        assert!(msg.contains("bukan jaminan semua sehat"), "{msg}");
    }

    #[test]
    fn snapshot_per_jam_anti_dobel_restart_dan_pembanding() {
        let path = std::env::temp_dir().join(format!(
            "rust-acs-briefing-hourly-{}-{}.db",
            std::process::id(),
            crate::db::now_rfc3339().replace(':', "-")
        ));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let jam6 = wib_from_unix(1_797_638_400 - 3600);
        let jam7 = wib_from_unix(1_797_638_400);
        // Tangkapan pertama jam 06 menang; tangkapan ulang jam yang
        // sama (restart) tidak menimpa dan tidak dobel.
        assert!(capture_hourly_snapshot(&db, &jam6).unwrap());
        assert!(!capture_hourly_snapshot(&db, &jam6).unwrap());
        let first = db.latest_briefing_hourly_snapshot().unwrap();
        assert_eq!(first.slot, "06:00");
        assert!(!db.claim_briefing_hourly_snapshot(
            &jam6.date, "06:00", jam6.unix + 60,
            &serde_json::json!({ "modem_online": 999 })).unwrap());
        assert_eq!(
            db.latest_briefing_hourly_snapshot().unwrap().captured_unix,
            jam6.unix);
        // Laporan jam 07 membandingkan ke snapshot 06; snapshot jam
        // berjalan sendiri tidak jadi pembanding dirinya.
        assert!(capture_hourly_snapshot(&db, &jam7).unwrap());
        let msg = current_report(&db, &jam7).unwrap();
        assert!(msg.contains("Pembanding: laporan 06.00 WIB (1 jam lalu)."), "{msg}");
        assert_eq!(db.latest_briefing_hourly_snapshot().unwrap().slot, "07:00");
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn wording_total_lemah_kritis_terkonfirmasi_satu_definisi() {
        // Audit live 0.3.21: "lemah 3 + kritis 1" di samping
        // "terkonfirmasi 4" terbaca beda definisi. Sekarang total
        // modem = lemah non-kritis + kritis disebut eksplisit, dan
        // terkonfirmasi dilabeli total (termasuk kritis).
        assert_eq!(rx_modem_total_text(3, 1), "total 4 (3 lemah + 1 kritis)");
        assert_eq!(rx_modem_total_text(0, 0), "total 0 (0 lemah + 0 kritis)");
        let now = wib_from_unix(1_797_638_400);
        let rx = RxCompareBriefing {
            confirmed: 4, unconfirmed: 2, needs_check: 5, examples: vec![],
            ..Default::default()
        };
        let msg = compose_message(&sample_snapshot(), &now, Some(&rx));
        assert!(msg.contains("total 4 (3 lemah + 1 kritis)"), "{msg}");
        assert!(msg.contains(
            "Sinyal lemah/kritis terkonfirmasi total 4 • belum terkonfirmasi 2 • perlu cek mapping/konektor 5 (selisih >1 dB atau pasangan ambigu)"),
            "{msg}");
        let report = compose_hourly_report(&sample_report(), &now, None, Some(&rx));
        assert!(report.contains(
            "Sinyal RX modem total 4 (3 lemah + 1 kritis)"), "{report}");
        assert!(report.contains(
            "Sinyal lemah/kritis terkonfirmasi total 4 • belum terkonfirmasi 2 • perlu cek mapping/konektor 5 (selisih >1 dB atau pasangan ambigu)"),
            "{report}");
        assert!(report.contains(
            "4 sinyal lemah/kritis terkonfirmasi total (RX modem vs OLT)"),
            "{report}");
        assert!(report.contains("1 modem sinyal RX kritis (laporan modem)"),
            "{report}");
    }

    #[test]
    fn rx_compare_dari_insights_tidak_mengarang() {
        let data = serde_json::json!({
            "summary": {"rx_weak_confirmed": 2, "rx_weak_unconfirmed": 1,
                        "rx_needs_check": 1},
            "rx_compare": {
                "rx_weak_confirmed": 2, "rx_weak_unconfirmed": 1,
                "rx_needs_check": 1,
                "examples": [{
                    "name": "SUSANTI", "rx_modem": -27.45, "rx_olt": -25.69,
                    "rx_diff_db": 1.76, "modem_at": "2026-12-23T01:50:00Z",
                    "olt_at": "2026-12-23T01:52:00Z", "modem_fresh": true,
                    "olt_fresh": true,
                    "classification": "belum_terkonfirmasi",
                    "needs_check": true
                }]
            }
        });
        let rx = rx_compare_from_insights(&data).unwrap();
        assert_eq!((rx.confirmed, rx.unconfirmed, rx.needs_check), (2, 1, 1));
        assert_eq!(rx.examples[0].name, "SUSANTI");
        // Field hilang/negatif = belum diketahui, bukan nol.
        assert!(rx_compare_from_insights(&serde_json::json!({})).is_none());
        assert!(rx_compare_from_insights(&serde_json::json!({
            "rx_compare": {"rx_weak_confirmed": -1, "rx_weak_unconfirmed": 0,
                           "rx_needs_check": 0}
        })).is_none());
    }

    #[test]
    fn susanti_kritis_modem_berturut_olt_belum_cocok_jelas_di_briefing() {
        let data = serde_json::json!({
            "rx_compare": {
                "rx_weak_confirmed": 1, "rx_weak_unconfirmed": 0,
                "rx_needs_check": 0,
                "examples": [{
                    "name": "SUSANTI", "rx_modem": -29.79, "rx_olt": null,
                    "rx_diff_db": null, "modem_at": "2026-12-23T01:50:00Z",
                    "olt_at": null, "modem_fresh": true, "olt_fresh": false,
                    "classification": "terkonfirmasi", "needs_check": false,
                    "status": "critical_confirmed", "ambiguous": false,
                    "confirmed_basis": "modem_consecutive",
                    "confirmation_reason": "Kritis terkonfirmasi dari bacaan modem berturut-turut; RX OLT belum cocok dengan ONU, jadi ini bukan konfirmasi dua sumber"
                }]
            }
        });
        let rx = rx_compare_from_insights(&data).unwrap();
        assert_eq!(rx.examples[0].confirmed_basis.as_deref(),
            Some("modem_consecutive"));
        let lines = rx_compare_lines(Some(&rx));
        assert!(lines.contains("SUSANTI"), "{lines}");
        assert!(lines.contains(
            "Kritis terkonfirmasi dari bacaan modem berturut-turut"), "{lines}");
        assert!(lines.contains("RX OLT belum cocok"), "{lines}");
        assert!(lines.contains("bukan konfirmasi dua sumber"), "{lines}");
        assert!(!lines.contains("data OLT basi"), "{lines}");
    }

    #[test]
    fn laporan_dari_snapshot_rx_tanpa_hitung_insights_baru() {
        // Jalur pratinjau: pembanding RX dipasok dari snapshot
        // insights yang sudah ada; laporan tetap memuat angka itu
        // persis. Tanpa snapshot dinyatakan belum diketahui.
        let path = std::env::temp_dir().join(format!(
            "rust-acs-briefing-preview-{}-{}.db",
            std::process::id(),
            crate::db::now_rfc3339().replace(':', "-")
        ));
        let db = Db::open(path.to_str().unwrap()).unwrap();
        let now = wib_from_unix(1_797_638_400);
        let rx = RxCompareBriefing {
            confirmed: 2,
            unconfirmed: 1,
            needs_check: 1,
            examples: vec![],
            ..Default::default()
        };
        let msg = current_report_with_rx(&db, &now, Some(&rx)).unwrap();
        assert!(
            msg.contains("terkonfirmasi total 2"),
            "{msg}"
        );
        let msg_none = current_report_with_rx(&db, &now, None).unwrap();
        assert!(msg_none.contains("belum diketahui"), "{msg_none}");
        assert!(!msg_none.contains("terkonfirmasi total 0"), "{msg_none}");
        let _ = std::fs::remove_file(&path);
    }

}
