//! Perbandingan RX modem (TR-069) vs RX OLT (SmartOLT) untuk satu
//! pelanggan yang sama, beserta aturan konfirmasi sinyal lemah/kritis
//! yang disetujui Imam:
//!
//! - Lemah terkonfirmasi hanya bila dua sumber segar sama-sama
//!   `<= ambang lemah` (thresholds.good), ATAU satu sumber segar
//!   `<= ambang lemah` pada dua sampel berturut-turut.
//! - Kritis (thresholds.alarm) memakai aturan yang sama.
//! - Satu bacaan lemah/kritis = "belum terkonfirmasi", tanpa alarm.
//! - Selisih absolut dua bacaan > 1 dB = perlu cek mapping/konektor.
//! - Sumber hilang/basi dinyatakan jujur (null/basi), tidak dikarang nol.
//! - Pasangan modem<->ONU hanya dari mapping yang sudah ada
//!   (olt_for_device_full / olt_device_match); modul ini tidak menebak
//!   pasangan, ia hanya menilai bacaan yang diberikan pemanggil.
//!
//! Modul ini murni: tidak membaca DB/jam sistem. Pemanggil (db) mengisi
//! bacaan, histori (terbaru dulu), ambang, dan `now_unix`.

use serde::Serialize;

/// Bacaan modem dianggap segar bila umurnya <= 30 menit.
pub const MODEM_FRESH_SECS: i64 = 1800;
/// Bacaan OLT segar bila umurnya <= max(900, 2 * poll_secs OLT itu).
pub const OLT_FRESH_MIN_SECS: i64 = 900;
/// Sampel histori hanya dihitung sebagai bukti berturut-turut bila
/// masih dalam 24 jam terakhir.
pub const HISTORY_WINDOW_SECS: i64 = 24 * 3600;
/// Selisih absolut di atas ini (dB) = perlu cek mapping/konektor.
pub const DIFF_CHECK_DB: f64 = 1.0;

/// Satu sampel histori RX sumber yang sama (rx_history / olt_history).
#[derive(Debug, Clone, Copy)]
pub struct HistorySample {
    pub rx: Option<f64>,
    pub at_unix: Option<i64>,
}

/// Bacaan RX satu sumber saat ini + histori sumber itu (terbaru dulu).
#[derive(Debug, Clone)]
pub struct SourceReading {
    pub rx: Option<f64>,
    /// Jam data bacaan (RFC3339) apa adanya dari sumber; None bila
    /// bacaan/jamnya memang tidak ada.
    pub at: Option<String>,
    pub at_unix: Option<i64>,
    pub history: Vec<HistorySample>,
}

/// Bacaan sisi OLT: bacaan RX + identitas ONU/OLT + jeda polling OLT
/// asal (sudah dinormalisasi pemanggil) untuk patokan kesegaran.
#[derive(Debug, Clone)]
pub struct OltReading {
    pub reading: SourceReading,
    pub olt_name: Option<String>,
    pub onu_name: Option<String>,
    pub pon_port: Option<i64>,
    pub poll_secs: i64,
}

#[derive(Debug, Clone)]
pub struct RxCompareInput {
    /// True hanya bila modem dan ONU terbukti pasangan (mapping yang
    /// ada). Bila false, sisi pasangan harus None dan konfirmasi antar
    /// sumber/selisih tidak dihitung.
    pub matched: bool,
    pub match_basis: Option<String>,
    /// Kandidat pasangan ambigu (lebih dari satu): belum cocok dan
    /// perlu mapping manual, bukan ditebak.
    pub ambiguous: bool,
    pub modem: Option<SourceReading>,
    pub olt: Option<OltReading>,
    /// Ambang lemah = thresholds.good (live -26).
    pub weak_threshold: f64,
    /// Ambang kritis = thresholds.alarm (live -27).
    pub critical_threshold: f64,
    pub now_unix: i64,
}

/// Hasil perbandingan; bentuk JSON-nya adalah kontrak dengan frontend.
/// Medan `*_confirmed_internal` / `*_consecutive_critical` hanya untuk
/// gating alarm di backend dan tidak ikut diserialisasi.
#[derive(Debug, Clone, Serialize)]
pub struct RxCompare {
    pub matched: bool,
    pub match_basis: Option<String>,
    pub ambiguous: bool,
    /// Label ambigu eksplisit untuk semua permukaan (daftar,
    /// detail, SmartOLT, Pusat); kosong bila tidak ambigu.
    /// Membedakan ambigu dari belum cocok biasa.
    pub ambiguous_label: String,
    pub modem_rx: Option<f64>,
    pub modem_at: Option<String>,
    pub modem_age_secs: Option<i64>,
    pub modem_stale: bool,
    pub modem_weak: bool,
    pub modem_critical: bool,
    pub modem_consecutive_weak: u32,
    pub olt_rx: Option<f64>,
    pub olt_at: Option<String>,
    pub olt_age_secs: Option<i64>,
    pub olt_stale: bool,
    pub olt_weak: bool,
    pub olt_critical: bool,
    pub olt_consecutive_weak: u32,
    pub olt_name: Option<String>,
    pub onu_name: Option<String>,
    pub pon_port: Option<i64>,
    pub diff_db: Option<f64>,
    pub needs_check: bool,
    /// Alasan perlu cek dalam bahasa biasa (selisih > 1 dB dan/atau
    /// pasangan ambigu); None bila tidak perlu cek.
    pub needs_check_reason: Option<String>,
    pub status: String,
    pub confirmed: bool,
    /// Dasar konfirmasi status terkonfirmasi:
    /// "both_sources" | "modem_consecutive" | "olt_consecutive".
    /// None bila statusnya bukan terkonfirmasi, supaya permukaan
    /// lain tidak mengarang konfirmasi dua sumber padahal yang
    /// mengonfirmasi hanya bacaan berturut-turut satu sumber
    /// (mis. SUSANTI: kritis dari modem, RX OLT belum cocok).
    pub confirmed_basis: Option<String>,
    /// Penjelasan dasar konfirmasi/belum terkonfirmasi dalam
    /// bahasa biasa; kosong bila tidak ada yang perlu dijelaskan.
    pub confirmation_reason: String,
    pub label: String,
    pub weak_threshold: f64,
    pub critical_threshold: f64,
    /// Lemah terkonfirmasi menurut aturan dua sumber / dua sampel,
    /// terlepas dari status akhir (status kritis belum terkonfirmasi
    /// bisa menang prioritas padahal lemahnya sudah terkonfirmasi).
    #[serde(skip)]
    pub weak_confirmed_internal: bool,
    #[serde(skip)]
    pub critical_confirmed_internal: bool,
    pub modem_consecutive_critical: u32,
    pub olt_consecutive_critical: u32,
}

fn finite(rx: Option<f64>) -> Option<f64> {
    rx.filter(|v| v.is_finite())
}

fn age_secs(now_unix: i64, at_unix: Option<i64>) -> Option<i64> {
    // Jam sampel jauh di masa depan bukan umur 0/segar: umurnya
    // belum diketahui dan bacaannya dianggap basi (label jujur),
    // bukan ditampilkan seolah baru saja terbaca.
    at_unix.and_then(|at| {
        let age = now_unix - at;
        if age < -300 { None } else { Some(age.max(0)) }
    })
}

fn is_future(now_unix: i64, reading: &SourceReading) -> bool {
    reading.at_unix.map(|at| at - now_unix > 300).unwrap_or(false)
}

/// Segar = ada bacaan, ada jam data, umur tidak melewati batas, dan jam
/// data tidak jauh di masa depan (selisih jam wajar ditoleransi).
fn is_fresh(now_unix: i64, reading: &SourceReading, max_age_secs: i64) -> bool {
    if finite(reading.rx).is_none() {
        return false;
    }
    match reading.at_unix {
        Some(at) => {
            let age = now_unix - at;
            age <= max_age_secs && age >= -300
        }
        None => false,
    }
}

/// Hitung sampel berurutan `<= threshold` mulai dari bacaan sekarang,
/// dilanjutkan histori sumber yang sama (terbaru dulu).
///
/// Sampel histori yang sebenarnya bacaan sekarang itu sendiri tidak
/// dihitung dobel: histori dicatat pada inform/polling yang sama
/// (waktu sama persis, atau beda <= 5 detik dengan nilai RX sama —
/// sampel asli berikutnya mustahil secepat itu dengan nilai sama
/// karena histori hanya dicatat bila berubah >= 0,5 dB atau > 5 menit).
/// Rantai putus pada sampel normal, sampel tanpa nilai/jam, atau
/// sampel lebih tua dari 24 jam.
fn consecutive_at_or_below(
    now_unix: i64,
    reading: &SourceReading,
    threshold: f64,
) -> u32 {
    let Some(current) = finite(reading.rx) else {
        return 0;
    };
    if current > threshold {
        return 0;
    }
    let mut count: u32 = 1;
    for sample in &reading.history {
        let (Some(rx), Some(at)) = (finite(sample.rx), sample.at_unix) else {
            break;
        };
        if let Some(current_at) = reading.at_unix {
            let same_reading = at == current_at
                || ((at - current_at).abs() <= 5 && (rx - current).abs() < 0.001);
            if same_reading {
                continue;
            }
            // Sampel sesudah bacaan sekarang bukan bukti sebelumnya.
            if at > current_at {
                continue;
            }
        }
        if now_unix - at > HISTORY_WINDOW_SECS || at - now_unix > 300 {
            break;
        }
        if rx <= threshold {
            count += 1;
        } else {
            break;
        }
    }
    count
}

struct SourceEval {
    rx: Option<f64>,
    at: Option<String>,
    age_secs: Option<i64>,
    stale: bool,
    weak: bool,
    critical: bool,
    fresh: bool,
    fresh_weak: bool,
    fresh_critical: bool,
    future: bool,
    consecutive_weak: u32,
    consecutive_critical: u32,
}

fn eval_source(
    now_unix: i64,
    reading: Option<&SourceReading>,
    max_age_secs: i64,
    weak_threshold: f64,
    critical_threshold: f64,
) -> SourceEval {
    let Some(reading) = reading else {
        return SourceEval {
            rx: None,
            at: None,
            age_secs: None,
            stale: false,
            weak: false,
            critical: false,
            fresh: false,
            fresh_weak: false,
            fresh_critical: false,
            future: false,
            consecutive_weak: 0,
            consecutive_critical: 0,
        };
    };
    let rx = finite(reading.rx);
    let fresh = is_fresh(now_unix, reading, max_age_secs);
    let weak = rx.map(|v| v <= weak_threshold).unwrap_or(false);
    let critical = rx.map(|v| v <= critical_threshold).unwrap_or(false);
    SourceEval {
        rx,
        // Jam data hanya bermakna bila ada bacaannya; tanpa bacaan
        // jangan tampilkan jam seolah itu jam RX.
        at: if rx.is_some() {
            reading.at.clone().filter(|s| !s.trim().is_empty())
        } else {
            None
        },
        age_secs: if rx.is_some() {
            age_secs(now_unix, reading.at_unix)
        } else {
            None
        },
        // Basi = ada bacaan tetapi tidak terbukti segar (umur lewat
        // batas atau jam data tidak ada). Bacaan hilang bukan "basi",
        // itu belum terbaca.
        stale: rx.is_some() && !fresh,
        weak,
        critical,
        fresh,
        fresh_weak: fresh && weak,
        fresh_critical: fresh && critical,
        future: is_future(now_unix, reading),
        consecutive_weak: consecutive_at_or_below(now_unix, reading, weak_threshold),
        consecutive_critical: consecutive_at_or_below(now_unix, reading, critical_threshold),
    }
}

pub fn evaluate(input: &RxCompareInput) -> RxCompare {
    let weak_threshold = input.weak_threshold;
    let critical_threshold = input.critical_threshold;
    let modem = eval_source(
        input.now_unix,
        input.modem.as_ref(),
        MODEM_FRESH_SECS,
        weak_threshold,
        critical_threshold,
    );
    let olt_max_age = input
        .olt
        .as_ref()
        .map(|o| OLT_FRESH_MIN_SECS.max(2 * o.poll_secs.max(0)))
        .unwrap_or(OLT_FRESH_MIN_SECS);
    let olt = eval_source(
        input.now_unix,
        input.olt.as_ref().map(|o| &o.reading),
        olt_max_age,
        weak_threshold,
        critical_threshold,
    );

    // Konfirmasi antar sumber hanya untuk pasangan yang terbukti cocok;
    // konfirmasi dua sampel berturut-turut berlaku per sumber walau
    // pasangannya belum ketemu.
    // Pasangan ambigu tidak boleh mengonfirmasi antar sumber: ONU
    // yang dipasangkan belum tentu milik modem ini. Konfirmasi dua
    // sampel berturut-turut satu sumber tetap berlaku.
    // OLT berturut-turut hanya mengonfirmasi bila ONU terbukti
    // pasangan modem ini. ONU belum cocok/ambigu yang lemah di OLT
    // saja = belum terkonfirmasi modem, tidak ikut hitungan
    // terkonfirmasi (temuan audit 2026-12-25).
    let weak_confirmed = (input.matched && !input.ambiguous && modem.fresh_weak && olt.fresh_weak)
        || (modem.fresh_weak && modem.consecutive_weak >= 2)
        || (input.matched && !input.ambiguous && olt.fresh_weak && olt.consecutive_weak >= 2);
    let critical_confirmed = (input.matched && !input.ambiguous && modem.fresh_critical && olt.fresh_critical)
        || (modem.fresh_critical && modem.consecutive_critical >= 2)
        || (input.matched && !input.ambiguous && olt.fresh_critical && olt.consecutive_critical >= 2);

    let any_fresh_critical = modem.fresh_critical || olt.fresh_critical;
    let any_weak_reading = modem.weak || olt.weak;
    let any_fresh_normal =
        (modem.fresh && !modem.weak) || (olt.fresh && !olt.weak);

    let status = if critical_confirmed {
        "critical_confirmed"
    } else if any_fresh_critical {
        "critical_unconfirmed"
    } else if weak_confirmed {
        "weak_confirmed"
    } else if any_weak_reading {
        "weak_unconfirmed"
    } else if any_fresh_normal {
        "normal"
    } else {
        "unknown"
    };
    let confirmed = matches!(status, "weak_confirmed" | "critical_confirmed");

    let diff_db = if input.matched {
        match (modem.rx, olt.rx) {
            (Some(m), Some(o)) => Some(((m - o).abs() * 100.0).round() / 100.0),
            _ => None,
        }
    } else {
        None
    };
    // Perlu cek bukan hanya selisih > 1 dB: pasangan ambigu juga
    // wajib masuk hitungan/daftar perlu cek di semua permukaan,
    // walau selisihnya belum bisa dihitung karena belum cocok.
    let diff_needs_check = diff_db.map(|d| d > DIFF_CHECK_DB).unwrap_or(false);
    let needs_check = diff_needs_check || input.ambiguous;
    let needs_check_reason = match (input.ambiguous, diff_needs_check) {
        (true, true) => Some(
            "Pasangan modem-ONU ambigu dan selisih RX modem vs RX OLT > 1 dB, perlu mapping manual dan cek konektor"
                .to_string()),
        (true, false) => Some(
            "Pasangan modem-ONU ambigu, perlu mapping manual".to_string()),
        (false, true) => Some(
            "Selisih RX modem vs RX OLT > 1 dB, perlu cek mapping/konektor".to_string()),
        (false, false) => None,
    };

    // Dasar konfirmasi disebut apa adanya: dua sumber, atau bacaan
    // berturut-turut satu sumber. Ini yang membedakan kasus seperti
    // SUSANTI (kritis terkonfirmasi dari modem berturut-turut, RX
    // OLT belum cocok) dari konfirmasi dua sumber.
    let (confirmed_basis, confirmation_reason) = match status {
        "critical_confirmed" | "weak_confirmed" => {
            let level = if status == "critical_confirmed" { "Kritis" } else { "Lemah" };
            let both = input.matched && !input.ambiguous
                && if status == "critical_confirmed" {
                    modem.fresh_critical && olt.fresh_critical
                } else {
                    modem.fresh_weak && olt.fresh_weak
                };
            let modem_consec = if status == "critical_confirmed" {
                modem.fresh_critical && modem.consecutive_critical >= 2
            } else {
                modem.fresh_weak && modem.consecutive_weak >= 2
            };
            let olt_consec = if status == "critical_confirmed" {
                olt.fresh_critical && olt.consecutive_critical >= 2
            } else {
                olt.fresh_weak && olt.consecutive_weak >= 2
            };
            if both {
                (Some("both_sources".to_string()), format!(
                    "{level} terkonfirmasi dari RX modem dan RX OLT yang sama-sama {} dan segar",
                    level.to_lowercase()))
            } else if modem_consec {
                let olt_note = if input.ambiguous {
                    "RX OLT belum bisa dipastikan pasangannya (ambigu), jadi ini bukan konfirmasi dua sumber"
                } else if !input.matched {
                    "RX OLT belum cocok dengan ONU, jadi ini bukan konfirmasi dua sumber"
                } else {
                    "RX OLT tidak ikut mengonfirmasi"
                };
                (Some("modem_consecutive".to_string()), format!(
                    "{level} terkonfirmasi dari bacaan modem berturut-turut; {olt_note}"))
            } else if olt_consec {
                let modem_note = if input.ambiguous {
                    "pasangan modemnya ambigu, jadi ini bukan konfirmasi dua sumber"
                } else if !input.matched {
                    "modemnya belum cocok, jadi ini bukan konfirmasi dua sumber"
                } else {
                    "RX modem tidak ikut mengonfirmasi"
                };
                (Some("olt_consecutive".to_string()), format!(
                    "{level} terkonfirmasi dari bacaan OLT berturut-turut; {modem_note}"))
            } else {
                // Tidak tercapai menurut aturan di atas; jujur saja.
                (None, format!("{level} terkonfirmasi"))
            }
        }
        "critical_unconfirmed" if weak_confirmed => (
            None,
            "Lemah terkonfirmasi, tetapi kritisnya belum terkonfirmasi (baru satu bacaan kritis atau sumber pembandingnya tidak ikut kritis)".to_string()),
        "critical_unconfirmed" | "weak_unconfirmed" => (
            None,
            if olt.weak && !modem.weak && !input.matched {
                "Lemah dari bacaan OLT saja, modemnya belum cocok: belum terkonfirmasi modem, bukan alarm".to_string()
            } else if olt.weak && !modem.weak && input.ambiguous {
                "Lemah dari bacaan OLT saja, pasangan modemnya ambigu: belum terkonfirmasi, perlu mapping manual".to_string()
            } else {
                "Belum terkonfirmasi: baru satu bacaan lemah/kritis atau sumber pembandingnya basi/hilang, bukan alarm".to_string()
            }),
        _ => (None, String::new()),
    };

    let mut label = match status {
        "normal" => "Normal".to_string(),
        "weak_confirmed" | "critical_confirmed" => {
            // Label ikut menyebut dasarnya, bukan hanya "terkonfirmasi".
            let mut text = confirmation_reason.clone();
            // Bagian sesudah ';' diringkas di label; alasan lengkap
            // tetap ada di confirmation_reason.
            if let Some((head, _)) = text.clone().split_once(';') {
                text = head.trim().to_string();
            }
            text
        }
        "weak_unconfirmed" => "Lemah belum terkonfirmasi".to_string(),
        "critical_unconfirmed" => "Kritis belum terkonfirmasi".to_string(),
        _ => "Sinyal belum diketahui".to_string(),
    };
    if diff_needs_check && !input.ambiguous {
        label.push_str(" • perlu cek mapping/konektor");
    }
    if modem.future {
        label.push_str(" • jam data modem di masa depan, dianggap basi");
    } else if modem.stale {
        label.push_str(" • data modem basi");
    }
    if olt.future {
        label.push_str(" • jam data OLT di masa depan, dianggap basi");
    } else if olt.stale {
        label.push_str(" • data OLT basi");
    }
    if input.ambiguous {
        label.push_str(" • pasangan ambigu, perlu mapping manual");
    } else if !input.matched {
        if input.modem.is_some() && input.olt.is_none() {
            label.push_str(" • RX OLT belum cocok dengan ONU");
        } else if input.olt.is_some() && input.modem.is_none() {
            label.push_str(" • belum cocok dengan modem");
        }
    } else {
        if input.modem.is_some() && modem.rx.is_none() {
            label.push_str(" • RX modem belum terbaca");
        }
        if input.olt.is_some() && olt.rx.is_none() {
            label.push_str(" • RX OLT belum terbaca");
        }
    }

    RxCompare {
        matched: input.matched,
        ambiguous: input.ambiguous,
        ambiguous_label: if input.ambiguous {
            "Pasangan ambigu, perlu mapping manual".to_string()
        } else {
            String::new()
        },
        match_basis: if input.matched {
            input.match_basis.clone().filter(|s| !s.trim().is_empty())
        } else {
            None
        },
        modem_rx: modem.rx,
        modem_at: modem.at,
        modem_age_secs: modem.age_secs,
        modem_stale: modem.stale,
        modem_weak: modem.weak,
        modem_critical: modem.critical,
        modem_consecutive_weak: modem.consecutive_weak,
        olt_rx: olt.rx,
        olt_at: olt.at,
        olt_age_secs: olt.age_secs,
        olt_stale: olt.stale,
        olt_weak: olt.weak,
        olt_critical: olt.critical,
        olt_consecutive_weak: olt.consecutive_weak,
        olt_name: input
            .olt
            .as_ref()
            .and_then(|o| o.olt_name.clone())
            .filter(|s| !s.trim().is_empty()),
        onu_name: input
            .olt
            .as_ref()
            .and_then(|o| o.onu_name.clone())
            .filter(|s| !s.trim().is_empty()),
        pon_port: input.olt.as_ref().and_then(|o| o.pon_port).filter(|p| *p > 0),
        diff_db,
        needs_check,
        needs_check_reason,
        status: status.to_string(),
        confirmed,
        confirmed_basis,
        confirmation_reason,
        label,
        weak_threshold,
        critical_threshold,
        weak_confirmed_internal: weak_confirmed,
        critical_confirmed_internal: critical_confirmed,
        modem_consecutive_critical: modem.consecutive_critical,
        olt_consecutive_critical: olt.consecutive_critical,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Patokan live Imam: lemah <= -26, kritis <= -27.
    const WEAK: f64 = -26.0;
    const CRIT: f64 = -27.0;
    const NOW: i64 = 1_800_000_000;

    fn reading(rx: Option<f64>, age_secs: i64, history: Vec<(f64, i64)>) -> SourceReading {
        // history: (rx, umur detik dari sekarang), terbaru dulu.
        SourceReading {
            rx,
            at: rx.map(|_| "2027-01-15T08:00:00Z".to_string()),
            at_unix: rx.map(|_| NOW - age_secs),
            history: history
                .into_iter()
                .map(|(hrx, hage)| HistorySample {
                    rx: Some(hrx),
                    at_unix: Some(NOW - hage),
                })
                .collect(),
        }
    }

    fn olt(rx: Option<f64>, age_secs: i64, history: Vec<(f64, i64)>) -> OltReading {
        OltReading {
            reading: reading(rx, age_secs, history),
            olt_name: Some("OLT Utama".into()),
            onu_name: Some("ONU-1".into()),
            pon_port: Some(1),
            poll_secs: 300,
        }
    }

    fn input(modem: Option<SourceReading>, olt: Option<OltReading>, matched: bool) -> RxCompareInput {
        RxCompareInput {
            matched,
            ambiguous: false,
            match_basis: matched.then(|| "mac_serial".to_string()),
            modem,
            olt,
            weak_threshold: WEAK,
            critical_threshold: CRIT,
            now_unix: NOW,
        }
    }

    #[test]
    fn dua_sumber_segar_lemah_terkonfirmasi() {
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-26.1), 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "weak_confirmed");
        assert!(out.confirmed);
        assert!(out.weak_confirmed_internal);
        assert!(!out.critical_confirmed_internal);
        assert_eq!(out.label, "Lemah terkonfirmasi dari RX modem dan RX OLT yang sama-sama lemah dan segar");
        assert_eq!(out.confirmed_basis.as_deref(), Some("both_sources"));
        assert_eq!(out.diff_db, Some(0.3));
        assert!(!out.needs_check);
    }

    #[test]
    fn satu_sumber_lemah_sekali_belum_terkonfirmasi() {
        // Modem lemah segar sekali, OLT normal segar: belum terkonfirmasi.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-21.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "weak_unconfirmed");
        assert!(!out.confirmed);
        assert!(!out.weak_confirmed_internal);
        assert_eq!(out.modem_consecutive_weak, 1);
        assert_eq!(out.label, "Lemah belum terkonfirmasi • perlu cek mapping/konektor");
    }

    #[test]
    fn dua_sampel_berturut_satu_sumber_terkonfirmasi() {
        // Modem lemah sekarang + sampel histori lemah 10 menit lalu,
        // OLT normal: terkonfirmasi dari modem sendiri.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![(-26.2, 660)])),
            Some(olt(Some(-25.9), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_weak, 2);
        assert_eq!(out.status, "weak_confirmed");
        assert!(out.weak_confirmed_internal);

        // OLT berturut-turut TANPA pasangan modem terbukti tidak
        // ikut terkonfirmasi (audit 2026-12-25): lemah OLT saja,
        // belum terkonfirmasi modem.
        let out = evaluate(&input(
            None,
            Some(olt(Some(-26.8), 120, vec![(-26.5, 720)])),
            false,
        ));
        assert_eq!(out.olt_consecutive_weak, 2);
        assert_eq!(out.status, "weak_unconfirmed");
        assert!(!out.weak_confirmed_internal);
        assert!(out.confirmation_reason.contains("OLT saja"), "{}", out.confirmation_reason);

        // OLT berturut-turut dengan pasangan terbukti: terkonfirmasi.
        let out = evaluate(&input(
            Some(reading(Some(-25.9), 60, vec![])),
            Some(olt(Some(-26.8), 120, vec![(-26.5, 720)])),
            true,
        ));
        assert_eq!(out.status, "weak_confirmed");
        assert!(out.weak_confirmed_internal);
    }

    #[test]
    fn susanti_kritis_belum_terkonfirmasi_perlu_cek() {
        // Kasus nyata SUSANTI: modem -27,45 vs OLT -25,6864.
        let out = evaluate(&input(
            Some(reading(Some(-27.45), 60, vec![])),
            Some(olt(Some(-25.6864), 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "critical_unconfirmed");
        assert!(!out.confirmed);
        assert!(!out.critical_confirmed_internal);
        assert!(!out.weak_confirmed_internal, "OLT -25,6864 di atas ambang lemah -26");
        assert!(out.needs_check);
        assert_eq!(out.diff_db, Some(1.76));
        assert!(out.modem_critical);
        assert!(!out.olt_weak);
        assert_eq!(out.label, "Kritis belum terkonfirmasi • perlu cek mapping/konektor");
    }

    #[test]
    fn selisih_kecil_tidak_perlu_cek() {
        let out = evaluate(&input(
            Some(reading(Some(-22.10), 60, vec![])),
            Some(olt(Some(-21.92), 120, vec![])),
            true,
        ));
        assert_eq!(out.diff_db, Some(0.18));
        assert!(!out.needs_check);
        assert_eq!(out.status, "normal");
        assert_eq!(out.label, "Normal");

        // Tepat 1,00 dB belum perlu cek; 1,01 perlu.
        let out = evaluate(&input(
            Some(reading(Some(-22.0), 60, vec![])),
            Some(olt(Some(-21.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.diff_db, Some(1.0));
        assert!(!out.needs_check);
        let out = evaluate(&input(
            Some(reading(Some(-22.01), 60, vec![])),
            Some(olt(Some(-21.0), 120, vec![])),
            true,
        ));
        assert!(out.needs_check);
    }

    #[test]
    fn sumber_hilang_unknown_dan_normal_satu_sumber_jujur() {
        // Tidak ada bacaan sama sekali: unknown, semua null, bukan nol.
        let out = evaluate(&input(
            Some(reading(None, 60, vec![])),
            Some(olt(None, 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "unknown");
        assert_eq!(out.modem_rx, None);
        assert_eq!(out.olt_rx, None);
        assert_eq!(out.diff_db, None);
        assert!(!out.modem_stale && !out.olt_stale);
        assert!(out.label.starts_with("Sinyal belum diketahui"));

        // Satu sumber normal segar, sumber lain hilang: normal jujur,
        // sisi hilang tetap null dan disebut belum terbaca.
        let out = evaluate(&input(
            Some(reading(Some(-20.5), 60, vec![])),
            Some(olt(None, 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "normal");
        assert_eq!(out.olt_rx, None);
        assert_eq!(out.diff_db, None);
        assert!(out.label.contains("RX OLT belum terbaca"), "{}", out.label);
    }

    #[test]
    fn basi_tidak_mengkonfirmasi() {
        // Dua-duanya lemah tetapi bacaan OLT basi (umur 2 jam, poll 300
        // -> batas segar 900 detik): tidak terkonfirmasi.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-26.6), 7200, vec![])),
            true,
        ));
        assert!(out.olt_stale);
        assert_eq!(out.status, "weak_unconfirmed");
        assert!(!out.weak_confirmed_internal);
        assert!(out.label.contains("data OLT basi"), "{}", out.label);

        // Bacaan modem basi walau dua sampel lemah berturut-turut:
        // tetap tidak terkonfirmasi (konfirmasi wajib bacaan segar).
        let out = evaluate(&input(
            Some(reading(Some(-28.0), 7200, vec![(-28.2, 7800)])),
            Some(olt(Some(-20.0), 120, vec![])),
            true,
        ));
        assert!(out.modem_stale);
        assert_eq!(out.modem_consecutive_weak, 2);
        assert!(!out.critical_confirmed_internal);
        assert!(!out.weak_confirmed_internal);
        assert_eq!(out.status, "weak_unconfirmed");
        assert!(out.label.contains("data modem basi"), "{}", out.label);

        // Tanpa jam data = tidak segar, tidak mengkonfirmasi.
        let mut no_clock = reading(Some(-26.4), 60, vec![]);
        no_clock.at = None;
        no_clock.at_unix = None;
        let out = evaluate(&input(
            Some(no_clock),
            Some(olt(Some(-26.6), 120, vec![])),
            true,
        ));
        assert!(out.modem_stale);
        assert_eq!(out.modem_age_secs, None);
        assert!(!out.weak_confirmed_internal);
    }

    #[test]
    fn mapping_belum_cocok_matched_false_tanpa_tebakan() {
        // Sisi modem saja: OLT null semua, tidak ada selisih.
        let out = evaluate(&input(
            Some(reading(Some(-20.5), 60, vec![])),
            None,
            false,
        ));
        assert!(!out.matched);
        assert_eq!(out.match_basis, None);
        assert_eq!(out.olt_rx, None);
        assert_eq!(out.olt_name, None);
        assert_eq!(out.onu_name, None);
        assert_eq!(out.pon_port, None);
        assert_eq!(out.diff_db, None);
        assert_eq!(out.status, "normal");
        assert!(out.label.contains("RX OLT belum cocok dengan ONU"), "{}", out.label);

        // Sisi ONU saja: modem null, identitas ONU tetap tampil.
        let out = evaluate(&input(
            None,
            Some(olt(Some(-26.4), 120, vec![])),
            false,
        ));
        assert!(!out.matched);
        assert_eq!(out.modem_rx, None);
        assert_eq!(out.olt_name.as_deref(), Some("OLT Utama"));
        assert_eq!(out.pon_port, Some(1));
        assert_eq!(out.status, "weak_unconfirmed");
        assert!(out.label.contains("belum cocok dengan modem"), "{}", out.label);
    }

    #[test]
    fn kritis_dua_sumber_dan_dua_sampel_terkonfirmasi() {
        let out = evaluate(&input(
            Some(reading(Some(-27.4), 60, vec![])),
            Some(olt(Some(-27.1), 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "critical_confirmed");
        assert!(out.confirmed);
        assert!(out.critical_confirmed_internal);
        assert_eq!(out.label, "Kritis terkonfirmasi dari RX modem dan RX OLT yang sama-sama kritis dan segar");
        assert_eq!(out.confirmed_basis.as_deref(), Some("both_sources"));

        // Kritis dua sampel berturut-turut di modem, OLT hanya lemah:
        // kritis terkonfirmasi dari modem.
        let out = evaluate(&input(
            Some(reading(Some(-27.4), 60, vec![(-27.2, 660)])),
            Some(olt(Some(-26.2), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_critical, 2);
        assert_eq!(out.status, "critical_confirmed");

        // Sama dari sisi OLT dua sampel kritis berturut-turut.
        let out = evaluate(&input(
            Some(reading(Some(-25.0), 60, vec![])),
            Some(olt(Some(-27.4), 120, vec![(-27.2, 720)])),
            true,
        ));
        assert_eq!(out.olt_consecutive_critical, 2);
        assert_eq!(out.status, "critical_confirmed");

        // Modem kritis sekali + OLT lemah segar: lemah terkonfirmasi
        // (dua sumber <= ambang lemah) tetapi kritis belum; status
        // kritis belum terkonfirmasi menang prioritas, gating alarm
        // lemah tetap boleh lewat weak_confirmed_internal.
        let out = evaluate(&input(
            Some(reading(Some(-27.4), 60, vec![])),
            Some(olt(Some(-26.2), 120, vec![])),
            true,
        ));
        assert_eq!(out.status, "critical_unconfirmed");
        assert!(out.weak_confirmed_internal);
        assert!(!out.critical_confirmed_internal);
        assert!(!out.confirmed);
    }

    #[test]
    fn histori_sama_waktu_tidak_dobel_dan_rantai_putus() {
        // Sampel histori pada waktu+nilai yang sama dengan bacaan
        // sekarang adalah bacaan itu sendiri: tidak jadi bukti kedua.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![(-26.4, 60)])),
            Some(olt(Some(-20.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_weak, 1);
        assert_eq!(out.status, "weak_unconfirmed");

        // Beda 1 detik nilai sama (batas detik inform vs catat histori)
        // juga bacaan yang sama.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![(-26.4, 59)])),
            Some(olt(Some(-20.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_weak, 1);

        // Sampel normal di antara memutus rantai.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![(-20.0, 660), (-26.9, 1260)])),
            Some(olt(Some(-20.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_weak, 1);
        assert!(!out.weak_confirmed_internal);

        // Sampel lemah lebih tua dari 24 jam tidak dihitung.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![(-26.9, 25 * 3600)])),
            Some(olt(Some(-20.0), 120, vec![])),
            true,
        ));
        assert_eq!(out.modem_consecutive_weak, 1);

        // Tiga berturut-turut terhitung tiga.
        let out = evaluate(&input(
            None,
            Some(olt(Some(-26.4), 120, vec![(-26.5, 720), (-26.1, 1320), (-20.0, 1920)])),
            false,
        ));
        assert_eq!(out.olt_consecutive_weak, 3);
    }

    #[test]
    fn batas_ambang_dan_kesegaran() {
        // Tepat di ambang lemah/kritis dihitung lemah/kritis.
        let out = evaluate(&input(
            Some(reading(Some(-26.0), 60, vec![])),
            Some(olt(Some(-27.0), 120, vec![])),
            true,
        ));
        assert!(out.modem_weak && !out.modem_critical);
        assert!(out.olt_weak && out.olt_critical);
        assert!(out.weak_confirmed_internal);

        // Modem umur tepat 1800 segar, 1801 basi.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 1800, vec![])),
            Some(olt(Some(-26.4), 120, vec![])),
            true,
        ));
        assert!(!out.modem_stale);
        assert!(out.weak_confirmed_internal);
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 1801, vec![])),
            Some(olt(Some(-26.4), 120, vec![])),
            true,
        ));
        assert!(out.modem_stale);
        assert!(!out.weak_confirmed_internal);

        // OLT poll 300 -> batas segar max(900, 600) = 900.
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-26.4), 900, vec![])),
            true,
        ));
        assert!(!out.olt_stale);
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-26.4), 901, vec![])),
            true,
        ));
        assert!(out.olt_stale);

        // OLT poll 3600 -> batas segar 7200.
        let mut slow = olt(Some(-26.4), 7000, vec![]);
        slow.poll_secs = 3600;
        let out = evaluate(&input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(slow),
            true,
        ));
        assert!(!out.olt_stale);
        assert!(out.weak_confirmed_internal);
    }

    #[test]
    fn susanti_kritis_terkonfirmasi_modem_berturut_olt_belum_cocok() {
        // SUSANTI memburuk: modem kritis dua bacaan berturut-turut,
        // ONU-nya belum cocok. Status kritis terkonfirmasi, tetapi
        // dasarnya wajib jelas bukan konfirmasi dua sumber.
        let out = evaluate(&input(
            Some(reading(Some(-29.79), 60, vec![(-28.10, 660)])),
            None,
            false,
        ));
        assert_eq!(out.status, "critical_confirmed");
        assert!(out.confirmed);
        assert_eq!(out.confirmed_basis.as_deref(), Some("modem_consecutive"));
        assert_eq!(out.modem_consecutive_critical, 2);
        assert_eq!(out.olt_rx, None);
        assert!(out.confirmation_reason.contains(
            "Kritis terkonfirmasi dari bacaan modem berturut-turut"), "{}", out.confirmation_reason);
        assert!(out.confirmation_reason.contains("RX OLT belum cocok"),
            "{}", out.confirmation_reason);
        assert!(out.confirmation_reason.contains("bukan konfirmasi dua sumber"),
            "{}", out.confirmation_reason);
        assert!(out.label.contains("dari bacaan modem berturut-turut"), "{}", out.label);
        assert!(out.label.contains("RX OLT belum cocok dengan ONU"), "{}", out.label);
        // Belum cocok saja (tidak ambigu, tidak ada selisih) bukan
        // needs_check; yang perlu cek adalah ambigu/selisih.
        assert!(!out.needs_check);
        let v = serde_json::to_value(&out).unwrap();
        assert_eq!(v["confirmed_basis"], "modem_consecutive");
        assert_eq!(v["modem_consecutive_critical"], 2);
    }

    #[test]
    fn ambigu_needs_check_dan_tidak_konfirmasi_antar_sumber() {
        // Pasangan ambigu: needs_check true walau selisih kecil,
        // label perlu mapping manual, dan dua sumber lemah tidak
        // saling mengonfirmasi karena ONU-nya belum tentu milik
        // modem ini.
        let mut inp = input(
            Some(reading(Some(-26.4), 60, vec![])),
            Some(olt(Some(-26.1), 120, vec![])),
            true,
        );
        inp.ambiguous = true;
        let out = evaluate(&inp);
        assert!(out.ambiguous);
        assert!(out.needs_check, "ambigu wajib ikut needs_check");
        assert!(out.needs_check_reason.as_deref().unwrap_or("")
            .contains("perlu mapping manual"), "{:?}", out.needs_check_reason);
        assert!(out.label.contains("pasangan ambigu, perlu mapping manual"), "{}", out.label);
        assert!(!out.weak_confirmed_internal);
        assert_eq!(out.status, "weak_unconfirmed");
        assert_eq!(out.confirmed_basis, None);

        // Ambigu tanpa pasangan (satu ONU diperebutkan dua modem):
        // selisih tidak dihitung, needs_check tetap true.
        let mut inp = input(
            Some(reading(Some(-20.5), 60, vec![])),
            None,
            false,
        );
        inp.ambiguous = true;
        let out = evaluate(&inp);
        assert_eq!(out.diff_db, None);
        assert!(out.needs_check);
        assert!(out.label.contains("perlu mapping manual"), "{}", out.label);
        assert!(!out.label.contains("RX OLT belum cocok"), "{}", out.label);
    }

    #[test]
    fn kontrak_json_persis() {
        let out = evaluate(&input(
            Some(reading(Some(-27.45), 60, vec![])),
            Some(olt(Some(-25.6864), 120, vec![])),
            true,
        ));
        let v = serde_json::to_value(&out).unwrap();
        let obj = v.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        keys.sort_unstable();
        let mut expected = vec![
            "matched", "match_basis", "ambiguous", "ambiguous_label", "modem_rx", "modem_at", "modem_age_secs",
            "modem_stale", "modem_weak", "modem_critical", "modem_consecutive_weak",
            "olt_rx", "olt_at", "olt_age_secs", "olt_stale", "olt_weak",
            "olt_critical", "olt_consecutive_weak", "olt_name", "onu_name",
            "pon_port", "diff_db", "needs_check", "needs_check_reason",
            "status", "confirmed", "confirmed_basis", "confirmation_reason",
            "label", "weak_threshold", "critical_threshold",
            "modem_consecutive_critical", "olt_consecutive_critical",
        ];
        expected.sort_unstable();
        assert_eq!(keys, expected);
        assert_eq!(v["matched"], true);
        assert_eq!(v["match_basis"], "mac_serial");
        assert_eq!(v["modem_age_secs"], 60);
        assert_eq!(v["olt_age_secs"], 120);
        assert_eq!(v["weak_threshold"], -26.0);
        assert_eq!(v["critical_threshold"], -27.0);
        assert_eq!(v["status"], "critical_unconfirmed");
    }
}
