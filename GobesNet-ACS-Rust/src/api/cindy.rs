//! Cindy — asisten chat/suara Gobes Net ACS (backend allowlist).
//!
//! Keamanan (jangan dilonggarkan tanpa perintah pemilik):
//! - Cindy HANYA memahami daftar perintah tetap di file ini. Tidak ada
//!   LLM/teks bebas yang diterjemahkan jadi aksi; perintah di luar
//!   allowlist ditolak, bukan ditebak.
//! - Jawaban status (modem/OLT/MikroTik/trafik/isolir) dibaca dari data
//!   nyata yang sama dengan Pusat Kendali (`Db::insights`), termasuk
//!   aturan "belum diketahui" (null tidak pernah jadi 0) dan label
//!   isolir "terdeteksi MikroTik, belum terverifikasi Billing".
//! - Setiap AKSI (navigasi, cari, saring, refresh halaman, poll
//!   OLT/MikroTik, refresh data modem, reboot modem) wajib konfirmasi
//!   eksplisit: server menerbitkan token konfirmasi sekali pakai
//!   (60 detik, terikat aktor+role+aksi persis) dan aksi hanya jalan
//!   bila token itu dikirim balik dengan `confirmed: true`. Klien
//!   tidak bisa mengubah target/aksi di tengah jalan karena aksi
//!   disimpan server, bukan dikirim klien saat konfirmasi.
//! - Aksi berisiko yang TIDAK PERNAH dijalankan Cindy walau
//!   dikonfirmasi: hapus, factory reset, ganti kata sandi/WiFi/SSID,
//!   isolir/buka isolir, update aplikasi/firmware, unduh/ekspor/
//!   backup/restore, kirim WhatsApp/broadcast, ubah pengaturan/data,
//!   logout. Itu tetap lewat menu panel langsung. Kata sandi tidak
//!   pernah ditampilkan/diucapkan.
//! - Role ditegakkan server dua kali (usulan + konfirmasi): viewer
//!   hanya tanya/navigasi/cari/refresh halaman; teknisi + poll OLT,
//!   refresh & reboot satu modem; poll MikroTik admin saja (sama
//!   seperti tombol poll MikroTik di panel). Reboot/refresh hanya
//!   untuk SATU modem yang cocok unik — hasil ambigu/tidak ketemu
//!   tidak pernah ditebak.

use super::{
    audit, current_actor, insights_cached_wait, insights_stale_peek_any_https, run_blocking,
    ApiState,
};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CONFIRM_TTL: Duration = Duration::from_secs(60);
const MAX_TEXT_CHARS: usize = 200;
/// Batas tunggu jawaban status bila snapshot belum pernah ada
/// sama sekali. Snapshot yang sudah ada (segar maupun basi)
/// selalu dijawab segera tanpa menunggu hitung berat; refresh
/// berjalan di latar dan umur snapshot disebut di jawaban.
/// Lewat batas ini Cindy menjawab jujur snapshot belum ada dan
/// sedang disiapkan, bukan membiarkan pengguna menunggu puluhan
/// detik (audit live 0.3.22: ringkasan/spam/laporan masuk
/// "Menunggu" sampai batas 25 detik sebelum menjawab snapshot).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
enum SnapshotPlan {
    /// Jawab langsung dari snapshot cache, tanpa menunggu hitung
    /// berat; refresh latar dipicu terpisah.
    UseCached,
    /// Snapshot belum pernah ada: tunggu terbatas hitungan latar
    /// pertama, sesudah itu jawab jujur belum ada snapshot.
    Compute,
}

/// Semua topik jawaban memakai snapshot yang sudah ada bila
/// tersedia — bukan hanya sinyal/spam/laporan. Tanpa snapshot
/// sama sekali tidak ada angka jujur untuk dijawab, jadi jalur
/// hitung pertama yang ditunggu terbatas.
fn snapshot_plan(_topic: &str, has_cached_snapshot: bool) -> SnapshotPlan {
    if has_cached_snapshot {
        SnapshotPlan::UseCached
    } else {
        SnapshotPlan::Compute
    }
}

/// Detik yang disebut di pesan timeout: lama menunggu nyata
/// (dibulatkan), tidak pernah kurang dari batas tunggunya dan
/// tidak pernah 0 untuk batas yang memang >0. Akar bug "0 detik"
/// ada di frontend (lihat cindy.js), perhitungan ini menjaga sisi
/// server tetap jujur bila timer terlambat jalan.
fn timeout_secs(limit: Duration, elapsed: Duration) -> u64 {
    let elapsed_rounded = (elapsed.as_millis() as u64 + 500) / 1000;
    elapsed_rounded.max(limit.as_secs()).max(1)
}

#[derive(Deserialize, Default)]
pub struct CindyReq {
    pub text: Option<String>,
    pub confirm_token: Option<String>,
    pub confirmed: Option<bool>,
}

/// Aksi yang sudah lolos allowlist + role. Disimpan server bersama
/// token konfirmasi; klien hanya menerima label untuk ditampilkan.
#[derive(Clone, Debug, PartialEq)]
enum CindyAction {
    Navigate { page: String, label: String },
    SearchDevices { term: String },
    SearchOnu { term: String },
    FilterDevices { filter: String, label: String },
    RefreshPage,
    PollOlt,
    PollMikrotik,
    RefreshDevice { id: String, label: String },
    RebootDevice { id: String, label: String },
}

impl CindyAction {
    fn label(&self) -> String {
        match self {
            Self::Navigate { label, .. } => format!("Buka halaman {label}"),
            Self::SearchDevices { term } => format!("Cari modem \"{term}\" di daftar Perangkat"),
            Self::SearchOnu { term } => format!("Cari ONU \"{term}\" di SmartOLT"),
            Self::FilterDevices { label, .. } => format!("Tampilkan daftar {label}"),
            Self::RefreshPage => "Muat ulang halaman ini".into(),
            Self::PollOlt => "Refresh data semua OLT sekarang (polling SNMP)".into(),
            Self::PollMikrotik => "Refresh data semua MikroTik aktif sekarang (polling)".into(),
            Self::RefreshDevice { label, .. } => {
                format!("Minta data terbaru dari modem {label} (summon + refresh)")
            }
            Self::RebootDevice { label, .. } => format!(
                "Reboot modem {label} — internet pelanggan itu putus sesaat"
            ),
        }
    }

    /// "aman" = navigasi/cari/refresh tampilan; "berisiko" = menyentuh
    /// perangkat/jaringan. Keduanya tetap wajib konfirmasi; label ini
    /// hanya untuk penekanan di UI + suara.
    fn risk(&self) -> &'static str {
        match self {
            Self::Navigate { .. }
            | Self::SearchDevices { .. }
            | Self::SearchOnu { .. }
            | Self::FilterDevices { .. }
            | Self::RefreshPage => "aman",
            _ => "berisiko",
        }
    }

    fn role_allowed(&self, role: &str) -> bool {
        match self {
            Self::PollMikrotik => role == "admin",
            Self::PollOlt | Self::RefreshDevice { .. } | Self::RebootDevice { .. } => {
                matches!(role, "admin" | "teknisi")
            }
            _ => matches!(role, "admin" | "teknisi" | "viewer"),
        }
    }

    /// Aksi tampilan dieksekusi frontend sesudah konfirmasi server;
    /// aksi server dieksekusi di sini dan frontend cukup memuat ulang.
    fn frontend_payload(&self) -> Option<Value> {
        match self {
            Self::Navigate { page, .. } => Some(json!({ "kind": "navigate", "page": page })),
            Self::SearchDevices { term } => {
                Some(json!({ "kind": "search_devices", "term": term }))
            }
            Self::SearchOnu { term } => Some(json!({ "kind": "search_onu", "term": term })),
            Self::FilterDevices { filter, .. } => {
                Some(json!({ "kind": "filter_devices", "filter": filter }))
            }
            Self::RefreshPage => Some(json!({ "kind": "refresh_page" })),
            _ => None,
        }
    }
}

struct PendingConfirm {
    actor: String,
    role: String,
    action: CindyAction,
    expires: Instant,
}

fn pending_store() -> &'static Mutex<HashMap<String, PendingConfirm>> {
    static STORE: OnceLock<Mutex<HashMap<String, PendingConfirm>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn issue_confirm(actor: &str, role: &str, action: CindyAction) -> String {
    let token = uuid::Uuid::new_v4().to_string();
    let mut store = pending_store().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    store.retain(|_, p| p.expires > now);
    // Batas keras: usulan beruntun tidak menumbuhkan memori tanpa batas.
    if store.len() >= 500 {
        store.clear();
    }
    store.insert(
        token.clone(),
        PendingConfirm {
            actor: actor.to_string(),
            role: role.to_string(),
            action,
            expires: now + CONFIRM_TTL,
        },
    );
    token
}

/// Ambil + hapus token (sekali pakai, termasuk saat dibatalkan/gagal).
/// Token milik aktor lain atau kedaluwarsa dianggap tidak ada.
fn take_confirm(token: &str, actor: &str) -> Option<PendingConfirm> {
    let mut store = pending_store().lock().unwrap_or_else(|e| e.into_inner());
    let pending = store.remove(token)?;
    if pending.actor != actor || pending.expires <= Instant::now() {
        return None;
    }
    Some(pending)
}

// ---------------------------------------------------------------------
// Pemahaman perintah (allowlist murni, bisa dites tanpa DB)
// ---------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Intent {
    Answer(&'static str), // topik ringkasan / bantuan / halo
    Navigate { page: &'static str, label: &'static str, admin_only: bool },
    SearchDevices(String),
    SearchOnu(String),
    FilterDevices { filter: &'static str, label: &'static str },
    RefreshPage,
    PollOlt,
    PollMikrotik,
    /// Term pencarian modem; resolusi unik dilakukan handler.
    RefreshDevice(String),
    RebootDevice(String),
    Blocked(&'static str),
    Unknown,
}

const PAGES: &[(&str, &str, bool, &[&str])] = &[
    ("dashboard", "Dasbor", false, &["dasbor", "dashboard", "beranda", "halaman utama"]),
    ("pusat", "Pusat Kendali", false, &["pusat kendali", "pusat"]),
    ("tv", "Mode TV NOC", false, &["mode tv", "tv noc", "layar tv"]),
    ("devices", "Perangkat", false, &["perangkat", "daftar modem"]),
    ("faults", "Gangguan", false, &["gangguan", "fault"]),
    ("olt", "SmartOLT", false, &["smartolt", "smart olt", "olt"]),
    ("mikrotik", "MikroTik", false, &["mikrotik", "router"]),
    ("briefing", "Briefing Harian", true, &["briefing"]),
    ("acs", "ACS", true, &["acs", "aturan otomatis"]),
    ("settings", "Pengaturan", true, &["pengaturan", "setting"]),
    ("import", "Impor", true, &["impor", "import"]),
    ("profiles", "Profil merek modem", false, &["profil merek", "profil modem"]),
];

fn normalize(raw: &str) -> String {
    let lowered = raw.to_lowercase();
    let mut cleaned = String::with_capacity(lowered.len());
    for ch in lowered.chars() {
        if ch.is_alphanumeric() || ch == '@' || ch == ':' || ch == '-' || ch == '_' || ch == '.' {
            cleaned.push(ch);
        } else {
            cleaned.push(' ');
        }
    }
    let mut text = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    for prefix in [
        "halo cindy ", "halo cindi ", "hai cindy ", "hey jarvis ", "hei jarvis ",
        "halo jarvis ", "cindy ", "cindi ", "jarvis ",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.to_string();
            break;
        }
    }
    let mut text = text.trim().to_string();
    for filler in ["tolong ", "silakan ", "coba ", "minta "] {
        if let Some(rest) = text.strip_prefix(filler) {
            text = rest.trim().to_string();
            break;
        }
    }
    text
}

fn has_word(text: &str, words: &[&str]) -> bool {
    let padded = format!(" {text} ");
    words.iter().any(|w| padded.contains(&format!(" {w} ")))
}

fn has_phrase(text: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {text} ");
    phrases.iter().any(|p| padded.contains(&format!(" {p} ")))
}

/// Perintah yang tidak pernah dijalankan Cindy (dicek sebelum intent
/// lain supaya "buka isolir budi" tidak terbaca navigasi, dan "hapus
/// modem offline" tidak terbaca filter). Kata tanya status seperti
/// "berapa yang terisolir" tidak kena pola kata kerja di sini.
fn blocked_reason(text: &str) -> Option<&'static str> {
    if has_word(text, &["password", "sandi"]) || has_phrase(text, &["kata sandi"]) {
        return Some("menampilkan atau mengubah kata sandi");
    }
    if has_word(text, &["hapus", "delete", "buang", "hilangkan"]) {
        return Some("menghapus data");
    }
    if has_phrase(text, &["factory reset", "reset pabrik", "reset modem", "reset router"]) {
        return Some("mereset perangkat ke setelan pabrik");
    }
    if has_word(text, &["matikan", "nyalakan", "shutdown"]) {
        return Some("mematikan/menyalakan perangkat");
    }
    if has_word(text, &["ganti", "ubah", "setel", "atur", "edit", "simpan", "tambah", "buat", "nonaktifkan", "aktifkan"])
        && has_word(text, &["wifi", "ssid", "pengaturan", "konfigurasi", "akun", "mikrotik", "olt", "onu", "odp", "pengguna", "user", "tag", "preset", "provision", "aturan", "profil"])
    {
        return Some("mengubah pengaturan/data panel");
    }
    // Isolir sebagai kata kerja; "berapa yang terisolir" lolos.
    if has_phrase(text, &["buka isolir", "lepas isolir", "cabut isolir"])
        || (has_word(text, &["isolir", "blokir", "suspend", "putuskan"])
            && has_word(text, &["pelanggan", "modem", "akun", "pppoe", "voucher", "user"])
            && !has_word(text, &["berapa", "status", "jumlah", "total", "cek", "lihat"]))
        || text.starts_with("isolir ")
        || text.starts_with("blokir ")
    {
        return Some("mengisolir/membuka isolir pelanggan");
    }
    if has_word(text, &["update", "upgrade", "install", "instal"])
        || has_phrase(text, &["naik versi", "perbarui aplikasi"])
    {
        return Some("memperbarui aplikasi/firmware");
    }
    if has_word(text, &["unduh", "download", "ekspor", "export", "restore", "pulihkan", "backup"])
        || has_phrase(text, &["cadangkan config", "backup config"])
    {
        return Some("mengunduh/mencadangkan/memulihkan data");
    }
    if has_word(text, &["kirim", "broadcast", "umumkan"]) {
        return Some("mengirim pesan");
    }
    if has_word(text, &["logout"]) || has_phrase(text, &["keluar akun"]) {
        return Some("keluar dari akun");
    }
    // Reboot/refresh massal tidak pernah: hanya satu modem bernama jelas.
    if has_word(text, &["reboot", "restart", "refresh", "summon"])
        && has_word(text, &["semua", "seluruh", "bulk", "massal"])
        && !has_word(text, &["olt", "mikrotik", "router"])
    {
        return Some("me-reboot/refresh banyak modem sekaligus");
    }
    None
}

fn parse_intent(raw: &str) -> Intent {
    let text = normalize(raw);
    if text.is_empty() {
        return Intent::Unknown;
    }
    if let Some(what) = blocked_reason(&text) {
        return Intent::Blocked(what);
    }

    if has_word(&text, &["bantuan", "help", "kemampuan"]) || has_phrase(&text, &["bisa apa", "contoh perintah"]) {
        return Intent::Answer("bantuan");
    }
    if (has_word(&text, &["halo", "hai", "hei", "assalamualaikum"])
        || has_phrase(&text, &["selamat pagi", "selamat siang", "selamat sore", "selamat malam"]))
        && text.split_whitespace().count() <= 4
    {
        return Intent::Answer("halo");
    }

    // --- Aksi berisiko terbatas (wajib konfirmasi + target unik) ---
    for verb in ["reboot", "restart", "nyala ulang", "hidup ulang"] {
        if let Some(rest) = strip_verb(&text, verb) {
            let term = clean_device_term(rest);
            return if term.is_empty() {
                Intent::Answer("reboot_tanpa_target")
            } else {
                Intent::RebootDevice(term)
            };
        }
    }
    // Poll/refresh OLT & MikroTik sebelum refresh modem/halaman.
    if has_word(&text, &["poll", "polling", "refresh", "perbarui", "muat"])
        && has_word(&text, &["olt", "smartolt", "onu"])
        && !has_word(&text, &["berapa", "status", "jumlah"])
    {
        return Intent::PollOlt;
    }
    if has_word(&text, &["poll", "polling", "refresh", "perbarui", "muat"])
        && has_word(&text, &["mikrotik", "router"])
        && !has_word(&text, &["berapa", "status", "jumlah", "trafik"])
    {
        return Intent::PollMikrotik;
    }
    for verb in ["refresh modem", "summon", "panggil modem", "scan modem", "refresh perangkat", "perbarui modem"] {
        if let Some(rest) = strip_verb(&text, verb) {
            let term = clean_device_term(rest);
            return if term.is_empty() {
                Intent::Answer("refresh_tanpa_target")
            } else {
                Intent::RefreshDevice(term)
            };
        }
    }
    if matches!(text.as_str(), "refresh" | "muat ulang" | "refresh halaman" | "muat ulang halaman" | "reload") {
        return Intent::RefreshPage;
    }

    // Navigasi Briefing menang atas topik laporan: "buka briefing"
    // membuka halaman, sedangkan "briefing harian statusnya apa"
    // tetap pertanyaan laporan di bawah.
    if has_phrase(&text, &["buka briefing", "pergi ke briefing", "menu briefing", "halaman briefing"]) {
        return Intent::Navigate { page: "briefing", label: "Briefing Harian", admin_only: true };
    }

    // --- Pertanyaan status dari data nyata ---
    let asks = has_word(&text, &["berapa", "jumlah", "total", "ringkasan", "ringkas", "status", "kondisi", "cek", "info",
            "terkonfirmasi", "selisih", "sumber", "mana", "apa", "bagaimana", "kenapa", "mengapa", "siapa"])
        || has_phrase(&text, &["ringkasan jaringan", "status jaringan", "kondisi jaringan"]);
    // Sinyal didahulukan dari OLT/MikroTik: pertanyaan "sinyal lemah
    // terkonfirmasi dari sumber OLT berapa" maksudnya sinyal, bukan
    // status OLT umum (temuan audit live 0.3.20).
    let topic = if has_word(&text, &["sinyal", "rx", "lemah", "kritis", "terkonfirmasi", "redaman"])
        || has_phrase(&text, &["selisih rx", "rx modem", "rx olt", "perlu cek mapping", "cek konektor"])
    {
        Some("sinyal")
    } else if has_word(&text, &["laporan", "briefing", "rekap"])
        || has_phrase(&text, &["laporan berkala", "laporan jam", "briefing harian"])
    {
        Some("laporan")
    } else if has_word(&text, &["spam", "notifikasi", "peringatan", "alarm"])
        || has_phrase(&text, &["peringatan palsu", "alarm palsu", "notifikasi berisik"])
    {
        Some("spam")
    } else if has_word(&text, &["trafik", "traffic", "bandwidth", "kecepatan"]) {
        Some("trafik")
    } else if has_word(&text, &["isolir", "terisolir"]) {
        Some("isolir")
    } else if has_word(&text, &["antrean", "tugas", "gangguan", "fault"]) {
        Some("antrean")
    } else if has_word(&text, &["mikrotik", "pppoe", "voucher", "router"]) {
        Some("mikrotik")
    } else if has_word(&text, &["olt", "onu", "pon", "smartolt"]) {
        Some("olt")
    } else if has_word(&text, &["prioritas"]) {
        Some("prioritas")
    } else if has_word(&text, &["odp"]) {
        Some("odp")
    } else if has_word(&text, &["firmware"]) {
        Some("firmware")
    } else if has_word(&text, &["modem", "jaringan", "online", "offline", "semua"]) {
        Some("umum")
    } else {
        None
    };
    // Topik yang sendirian sudah jelas maksudnya ("trafik MikroTik",
    // "isolir hari ini") dijawab walau tanpa kata tanya.
    if topic.is_some() && (asks || matches!(topic, Some("trafik") | Some("isolir") | Some("sinyal") | Some("laporan") | Some("spam") | Some("antrean"))) {
        return Intent::Answer(topic.unwrap());
    }
    if text == "ringkasan" || text == "status" {
        return Intent::Answer("umum");
    }

    // --- Saring daftar modem ---
    let filters: &[(&str, &str, &[&str])] = &[
        ("offline", "modem offline", &["offline", "tidak online", "putus"]),
        ("online", "modem online", &["online"]),
        ("crit", "modem sinyal kritis", &["kritis", "sinyal lemah", "rx jelek"]),
        ("incomplete", "modem data belum lengkap", &["belum lengkap", "tidak lengkap"]),
    ];
    for (filter, label, words) in filters {
        if (has_word(&text, words) || has_phrase(&text, words))
            && has_word(&text, &["tampilkan", "lihat", "daftar", "filter", "saring", "modem", "perangkat"])
        {
            return Intent::FilterDevices { filter, label };
        }
    }

    // --- Pencarian ---
    for verb in ["cari", "carikan", "temukan", "search"] {
        if let Some(rest) = strip_verb(&text, verb) {
            let onu = has_word(&text, &["onu"]) || has_phrase(&text, &["di olt", "di smartolt"]);
            let mut term = rest.trim().to_string();
            for strip in ["modem ", "perangkat ", "pelanggan ", "onu "] {
                if let Some(r) = term.strip_prefix(strip) {
                    term = r.trim().to_string();
                    break;
                }
            }
            for suffix in [" di olt", " di smartolt"] {
                if let Some(r) = term.strip_suffix(suffix) {
                    term = r.trim().to_string();
                }
            }
            if term.is_empty() {
                return Intent::Answer("cari_tanpa_target");
            }
            return if onu { Intent::SearchOnu(term) } else { Intent::SearchDevices(term) };
        }
    }

    // --- Navigasi (alias terpanjang menang) ---
    let mut candidates: Vec<(&str, &str, bool, &str)> = PAGES
        .iter()
        .flat_map(|(page, label, admin, aliases)| {
            aliases.iter().map(move |a| (*page, *label, *admin, *a))
        })
        .collect();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.3.len()));
    for (page, label, admin_only, alias) in candidates {
        if (has_phrase(&text, &[alias]) || text == alias)
            && (has_word(&text, &["buka", "pergi", "pindah", "ke", "menu", "halaman", "tampilkan", "lihat"])
                || text == alias)
        {
            return Intent::Navigate { page, label, admin_only };
        }
    }

    Intent::Unknown
}

fn strip_verb<'a>(text: &'a str, verb: &str) -> Option<&'a str> {
    if text == verb {
        return Some("");
    }
    text.strip_prefix(verb)
        .filter(|rest| rest.starts_with(' '))
        .map(|rest| rest.trim())
}

fn clean_device_term(rest: &str) -> String {
    let mut term = rest.trim().to_string();
    for strip in ["modem ", "perangkat ", "pelanggan "] {
        if let Some(r) = term.strip_prefix(strip) {
            term = r.trim().to_string();
            break;
        }
    }
    for suffix in [" sekarang", " dong", " ya", " please"] {
        if let Some(r) = term.strip_suffix(suffix) {
            term = r.trim().to_string();
        }
    }
    term.chars().take(80).collect()
}

// ---------------------------------------------------------------------
// Jawaban status dari data nyata (insights yang sama dengan Pusat)
// ---------------------------------------------------------------------

fn num(v: &Value) -> String {
    match v.as_i64() {
        Some(n) => {
            // Pemisah ribuan id-ID.
            let s = n.abs().to_string();
            let mut out = String::new();
            for (i, ch) in s.chars().enumerate() {
                if i > 0 && (s.len() - i) % 3 == 0 {
                    out.push('.');
                }
                out.push(ch);
            }
            if n < 0 { format!("-{out}") } else { out }
        }
        None => "belum diketahui".into(),
    }
}

fn bps(v: &Value) -> String {
    match v.as_f64() {
        Some(b) if b.is_finite() && b >= 0.0 => {
            if b >= 1_000_000_000.0 {
                format!("{:.2} Gbps", b / 1_000_000_000.0).replace('.', ",")
            } else if b >= 1_000_000.0 {
                format!("{:.1} Mbps", b / 1_000_000.0).replace('.', ",")
            } else if b >= 1_000.0 {
                format!("{:.0} Kbps", b / 1_000.0)
            } else {
                format!("{b:.0} bps")
            }
        }
        _ => "belum diketahui".into(),
    }
}

fn bytes(v: &Value) -> String {
    match v.as_i64() {
        Some(b) if b >= 0 => {
            let f = b as f64;
            if f >= 1_099_511_627_776.0 {
                format!("{:.2} TB", f / 1_099_511_627_776.0).replace('.', ",")
            } else if f >= 1_073_741_824.0 {
                format!("{:.1} GB", f / 1_073_741_824.0).replace('.', ",")
            } else if f >= 1_048_576.0 {
                format!("{:.0} MB", f / 1_048_576.0)
            } else if f >= 1024.0 {
                format!("{:.0} KB", f / 1024.0)
            } else {
                format!("{b} B")
            }
        }
        _ => "belum diketahui".into(),
    }
}

const HELP: &str = "Saya Cindy. Saya bisa:\n\
1. Menjawab status dari data nyata — \"ringkasan jaringan\", \"berapa modem online?\", \"sinyal lemah siapa saja?\", \"ada spam alarm?\", \"laporan briefing bagaimana?\", \"status OLT\", \"trafik MikroTik\", \"berapa yang terisolir?\".\n\
2. Perintah aman — \"buka MikroTik\", \"cari modem budi\", \"tampilkan modem offline\", \"refresh halaman\".\n\
3. Aksi berisiko terbatas — \"refresh modem budi\", \"refresh OLT\", \"reboot modem budi\". Ini hanya jalan sesudah konfirmasi eksplisit Anda, untuk satu modem yang cocok jelas.\n\
Hapus, factory reset, ganti kata sandi/WiFi, isolir, update, dan kirim pesan tidak saya jalankan — silakan lewat menu panel langsung.";

fn rx_dbm(v: &Value) -> String {
    match v.as_f64().filter(|n| n.is_finite()) {
        Some(n) => format!("{n:.2}").replace('.', ","),
        None => "belum terbaca".to_string(),
    }
}

fn rx_wib_hhmm(v: &Value) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    match v.as_str().and_then(|t| OffsetDateTime::parse(t, &Rfc3339).ok()) {
        Some(dt) => {
            let wib = dt + time::Duration::hours(7);
            format!("{:02}.{:02} WIB", wib.hour(), wib.minute())
        }
        None => "jam belum diketahui".to_string(),
    }
}

/// Rincian total sinyal RX modem satu definisi dengan Briefing/
/// Dasbor/Pusat: total = lemah non-kritis + kritis. `summary.weak`
/// di insights SUDAH total (warning+kritis), jadi tidak boleh
/// ditambah kritis lagi; rincian diambil dari `rx_warning`/
/// `rx_critical`, atau diturunkan dari total-kritis bila
/// `rx_warning` tidak ada. Field hilang = belum diketahui.
fn weak_total_text(s: &Value) -> String {
    let warning = s["rx_warning"].as_i64().filter(|v| *v >= 0);
    let critical = s["rx_critical"].as_i64().filter(|v| *v >= 0);
    let weak = s["weak"].as_i64().filter(|v| *v >= 0);
    match (warning, critical, weak) {
        (Some(w), Some(c), _) => format!(
            "total {} ({} lemah + {} kritis)", num(&json!(w + c)),
            num(&json!(w)), num(&json!(c))),
        (None, Some(c), Some(total)) if total >= c => format!(
            "total {} ({} lemah + {} kritis)", num(&json!(total)),
            num(&json!(total - c)), num(&json!(c))),
        (_, _, Some(total)) => format!(
            "total {} (rincian lemah/kritis belum diketahui)",
            num(&json!(total))),
        _ => "total belum diketahui".to_string(),
    }
}

fn rx_count(data: &Value, key: &str) -> Option<i64> {
    data["rx_compare"][key].as_i64().filter(|v| *v >= 0)
        .or_else(|| data["summary"][key].as_i64().filter(|v| *v >= 0))
}

fn rx_count_text(data: &Value, key: &str) -> String {
    match rx_count(data, key) {
        Some(n) => num(&json!(n)),
        None => "belum diketahui".to_string(),
    }
}

/// Baris nama per kategori dari snapshot insights yang sama dengan
/// Pusat (`examples_confirmed`/`examples_unconfirmed`/
/// `examples_needs_check`, maks 5 per kategori dari backend).
/// Snapshot lama yang hanya punya daftar gabungan `examples`
/// dipilah menurut classification/flag-nya, bukan ditebak.
fn rx_rows(data: &Value, key: &str, classification: &str) -> Vec<Value> {
    let cmp = &data["rx_compare"];
    let flag = match classification {
        "terkonfirmasi" => "confirmed",
        "belum_terkonfirmasi" => "unconfirmed",
        _ => "needs_check",
    };
    let source: Vec<Value> = match cmp[key].as_array() {
        Some(rows) => rows.clone(),
        None => cmp["examples"].as_array().map(|rows| {
            rows.iter()
                .filter(|r| r["classification"].as_str() == Some(classification)
                    || r[flag].as_bool() == Some(true))
                .cloned().collect()
        }).unwrap_or_default(),
    };
    let mut out: Vec<Value> = Vec::new();
    for row in source {
        if row["name"].as_str().unwrap_or("").trim().is_empty() {
            continue;
        }
        let key = format!("{}|{}|{}",
            row["name"].as_str().unwrap_or(""),
            row["device_id"].as_str().unwrap_or(""),
            row["onu_name"].as_str().unwrap_or(""));
        if out.iter().any(|v: &Value| format!("{}|{}|{}",
            v["name"].as_str().unwrap_or(""),
            v["device_id"].as_str().unwrap_or(""),
            v["onu_name"].as_str().unwrap_or("")) == key) {
            continue;
        }
        out.push(row);
    }
    out
}

/// Satu baris nama: RX modem, RX OLT, selisih, sumber, dan jam
/// data kedua sumber. Bacaan hilang/basi dan pasangan belum cocok
/// dinyatakan apa adanya, selisih tidak dikarang.
fn rx_row_line(e: &Value) -> String {
    let name = e["name"].as_str().unwrap_or("").trim();
    let nested = &e["rx_compare"];
    let critical = matches!(nested["status"].as_str(),
            Some("critical_confirmed") | Some("critical_unconfirmed"))
        || nested["modem_critical"].as_bool() == Some(true)
        || nested["olt_critical"].as_bool() == Some(true);
    let diff = if e["rx_diff_db"].as_f64().filter(|v| v.is_finite()).is_some() {
        format!("selisih {} dB", rx_dbm(&e["rx_diff_db"]))
    } else if nested["matched"].as_bool() == Some(false) {
        "selisih belum dihitung (modem-ONU belum cocok)".to_string()
    } else {
        "selisih belum bisa dihitung (satu sumber belum terbaca)".to_string()
    };
    // Basi hanya bila bacaannya ada tetapi tidak segar; sisi belum
    // cocok/belum terbaca disebut di alasan, bukan "basi".
    let modem_stale = e["rx_modem"].as_f64().is_some()
        && e["modem_fresh"].as_bool() == Some(false);
    let olt_stale = e["rx_olt"].as_f64().is_some()
        && e["olt_fresh"].as_bool() == Some(false);
    let stale = match (modem_stale, olt_stale) {
        (true, true) => " Data modem dan OLT basi.",
        (true, false) => " Data modem basi.",
        (false, true) => " Data OLT basi.",
        (false, false) => "",
    };
    // Alasan backend apa adanya: dasar konfirmasi (mis. kritis dari
    // bacaan modem berturut-turut, RX OLT belum cocok) dan alasan
    // perlu cek (selisih/ambigu) tidak disalahartikan Cindy.
    let reason = e["confirmation_reason"].as_str()
        .or_else(|| nested["confirmation_reason"].as_str())
        .unwrap_or("").trim();
    let needs_reason = e["needs_check_reason"].as_str()
        .or_else(|| nested["needs_check_reason"].as_str())
        .unwrap_or("").trim();
    let mut notes = String::new();
    if !reason.is_empty() {
        notes.push_str(&format!(" {reason}."));
    }
    if !needs_reason.is_empty() && !reason.contains(needs_reason) {
        notes.push_str(&format!(" {needs_reason}."));
    }
    let unit = |v: &Value| match v.as_f64().filter(|n| n.is_finite()) {
        Some(_) => format!("{} dBm", rx_dbm(v)),
        None => "belum terbaca".to_string(),
    };
    format!(
        "- {name}{}: RX modem {} ({}, sumber modem ACS) • RX OLT {} ({}, sumber OLT SmartOLT) • {diff}.{}{}",
        if critical { " (kritis)" } else { "" },
        unit(&e["rx_modem"]), rx_wib_hhmm(&e["modem_at"]),
        unit(&e["rx_olt"]), rx_wib_hhmm(&e["olt_at"]), stale, notes)
}

fn rx_section(title: &str, count: Option<i64>, rows: &[Value]) -> String {
    match count {
        Some(0) => format!("\n{title}: tidak ada."),
        _ => {
            let count_text = count.map(|n| num(&json!(n)))
                .unwrap_or_else(|| "belum diketahui".to_string());
            let mut out = format!("\n{title} ({count_text}):");
            if rows.is_empty() {
                out.push_str(
                    "\n- Nama belum tersedia di snapshot ini; lihat Pusat Kendali/SmartOLT.");
                return out;
            }
            let shown = rows.iter().take(10).collect::<Vec<_>>();
            for row in &shown {
                out.push('\n');
                out.push_str(&rx_row_line(row));
            }
            if let Some(total) = count {
                let sisa = total - shown.len() as i64;
                if sisa > 0 {
                    out.push_str(&format!(
                        "\n- ...dan {} lainnya (snapshot hanya memuat sebagian nama; daftar lengkap di Pusat Kendali/SmartOLT).",
                        num(&json!(sisa))));
                }
            }
            out
        }
    }
}

fn rx_names_compact(rows: &[Value], count: Option<i64>) -> String {
    if rows.is_empty() {
        return match count {
            Some(0) => "tidak ada".to_string(),
            Some(_) => "nama belum tersedia di snapshot ini".to_string(),
            None => "belum diketahui".to_string(),
        };
    }
    let mut names: Vec<String> = rows.iter().take(10)
        .map(|r| r["name"].as_str().unwrap_or("").trim().to_string())
        .collect();
    if let Some(total) = count {
        let sisa = total - names.len() as i64;
        if sisa > 0 {
            names.push(format!("+{} lainnya", num(&json!(sisa))));
        }
    }
    names.join(", ")
}

/// Pembanding RX modem vs RX OLT dari `rx_compare` Insights (satu
/// sumber dengan Pusat/Briefing). Hanya-baca. `detailed` (topik
/// sinyal) mendaftar nama terkonfirmasi + belum terkonfirmasi +
/// perlu cek beserta RX/selisih/sumber/jamnya, bukan satu contoh;
/// topik lain cukup hitungan + nama ringkas supaya ringkasan tidak
/// kepanjangan. Field hilang dinyatakan belum diketahui.
fn rx_compare_text(data: &Value, detailed: bool) -> String {
    let confirmed = rx_count(data, "rx_weak_confirmed");
    let unconfirmed = rx_count(data, "rx_weak_unconfirmed");
    let needs_check = rx_count(data, "rx_needs_check");
    let mut out = format!(
        "Pembanding RX modem vs RX OLT: terkonfirmasi total {} • belum terkonfirmasi {} • perlu cek mapping/konektor {} (selisih >1 dB atau pasangan ambigu). Yang belum terkonfirmasi bukan alarm (baru satu bacaan lemah atau sumber pembandingnya basi/hilang); yang perlu cek, periksa mapping/konektor dulu (mapping manual bila ambigu).",
        rx_count_text(data, "rx_weak_confirmed"),
        rx_count_text(data, "rx_weak_unconfirmed"),
        rx_count_text(data, "rx_needs_check"));
    let confirmed_rows = rx_rows(data, "examples_confirmed", "terkonfirmasi");
    let unconfirmed_rows =
        rx_rows(data, "examples_unconfirmed", "belum_terkonfirmasi");
    if detailed {
        out.push_str(&rx_section(
            "Lemah terkonfirmasi", confirmed, &confirmed_rows));
        out.push_str(&rx_section(
            "Lemah belum terkonfirmasi (bukan alarm)",
            unconfirmed, &unconfirmed_rows));
        let needs_rows = rx_rows(data, "examples_needs_check", "perlu_cek");
        out.push_str(&rx_section(
            "Perlu cek mapping/konektor (selisih >1 dB atau pasangan ambigu, bisa nama yang sama dengan di atas)",
            needs_check, &needs_rows));
    } else {
        out.push_str(&format!(
            "\nTerkonfirmasi: {}. Belum terkonfirmasi: {}.",
            rx_names_compact(&confirmed_rows, confirmed),
            rx_names_compact(&unconfirmed_rows, unconfirmed)));
    }
    out
}

fn answer_text(topic: &str, data: &Value) -> String {
    let s = &data["summary"];
    let totals = &data["mikrotik"]["totals"];
    let routers = data["mikrotik"]["routers"].as_array().cloned().unwrap_or_default();
    match topic {
        "bantuan" => HELP.into(),
        "halo" => "Halo! Saya Cindy. Ketik atau ucapkan misalnya \"ringkasan jaringan\", \"trafik MikroTik\", atau \"bantuan\".".into(),
        "reboot_tanpa_target" => "Reboot modem yang mana? Sebutkan nama/akunnya, contoh: \"reboot modem budi\". Saya hanya me-reboot satu modem yang cocok jelas, sesudah konfirmasi Anda.".into(),
        "refresh_tanpa_target" => "Refresh modem yang mana? Contoh: \"refresh modem budi\". Untuk tampilan, ucapkan \"refresh halaman\".".into(),
        "cari_tanpa_target" => "Mau cari apa? Contoh: \"cari modem budi\" atau \"cari ONU di OLT\".".into(),
        "mikrotik" => {
            let offline: Vec<String> = routers
                .iter()
                .filter(|r| r["enabled"].as_bool().unwrap_or(false)
                    && !r["online"].as_bool().unwrap_or(false)
                    && r["last_status"].as_str() == Some("offline"))
                .map(|r| r["name"].as_str().unwrap_or("MikroTik").to_string())
                .collect();
            format!(
                "PPPoE aktif {} dari {} akun. Voucher aktif {} dari {} akun.\nTerisolir terdeteksi MikroTik: PPPoE {}, voucher {} (belum terverifikasi Billing).\n{}",
                num(&totals["ppp_active"]), num(&totals["ppp_total"]),
                num(&totals["hotspot_active"]), num(&totals["hotspot_total"]),
                num(&totals["ppp_isolir"]), num(&totals["hotspot_isolir"]),
                if !offline.is_empty() {
                    format!("MikroTik offline: {}.", offline.join(", "))
                } else if totals["data_stale"].as_bool() == Some(true) {
                    format!(
                        "Tidak ada MikroTik offline. Data terakhir ditahan berlabel basi, umur tertua {} detik (poll gagal sesaat, belum dinyatakan offline).",
                        totals["max_data_age_secs"].as_i64().unwrap_or(0))
                } else {
                    "Tidak ada MikroTik yang terdeteksi offline.".to_string()
                }
            )
        }
        "trafik" => {
            if routers.is_empty() {
                return "Belum ada MikroTik tercatat, jadi trafik belum diketahui.".into();
            }
            let held = totals["traffic_stale"].as_bool() == Some(true)
                && totals["rx_bps"].as_f64().is_some();
            let mut lines = vec![if held {
                format!(
                    "Trafik data terakhir (basi, umur tertua {} detik; poll gagal sesaat, belum dinyatakan offline): turun {}, naik {}.",
                    totals["max_data_age_secs"].as_i64().unwrap_or(0),
                    bps(&totals["rx_bps"]), bps(&totals["tx_bps"]))
            } else {
                format!(
                    "Trafik sekarang (semua MikroTik aktif): turun {}, naik {}.",
                    bps(&totals["rx_bps"]), bps(&totals["tx_bps"]))
            }];
            if !held && totals["traffic_fresh"].as_bool() != Some(true) {
                lines.push("Data trafik belum segar/lengkap, jadi angka sekarang bisa belum diketahui — bukan nol.".into());
            }
            for r in &routers {
                if !r["enabled"].as_bool().unwrap_or(false) {
                    continue;
                }
                let name = r["name"].as_str().unwrap_or("MikroTik");
                let today = &r["usage_today"];
                let partial = today["partial"].as_bool().unwrap_or(false)
                    || today["stale"].as_bool().unwrap_or(false);
                lines.push(format!(
                    "{name}: turun {}, naik {}; hari ini tercatat turun {} / naik {}{}{}.",
                    bps(&r["rx_bps"]), bps(&r["tx_bps"]),
                    bytes(&today["rx_bytes"]), bytes(&today["tx_bytes"]),
                    if r["data_stale"].as_bool() == Some(true) {
                        format!(" (data terakhir basi, umur {} detik)",
                            r["data_age_secs"].as_i64().unwrap_or(0))
                    } else { String::new() },
                    if partial { " (catatan hari ini belum lengkap/basi)" } else { "" }
                ));
            }
            lines.join("\n")
        }
        "isolir" => format!(
            "Terisolir terdeteksi MikroTik: total {} (PPPoE {}, voucher {}); {} masih aktif, {} offline.\nIni deteksi profil/address-list MikroTik, belum terverifikasi Billing — status isolir resmi ada di Billing. Angka \"belum diketahui\" berarti data MikroTik belum segar/lengkap, bukan nol.",
            num(&s["isolated"]), num(&s["isolated_pppoe"]), num(&s["isolated_voucher"]),
            num(&s["isolated_active"]), num(&s["isolated_offline"])
        ),
        "olt" => format!(
            "ONU di OLT: {} online dari {} ONU ({} offline). Sinyal ONU lemah: {}. Belum cocok ke modem ACS: {}. OLT segar {}, basi {}.\n{}",
            num(&s["onu_online"]), num(&s["onu_total"]), num(&s["onu_offline"]),
            num(&s["onu_weak"]), num(&s["onu_unmatched"]),
            num(&s["olts_fresh"]), num(&s["olts_stale"]),
            rx_compare_text(data, false)
        ),
        "sinyal" => format!(
            "Sinyal RX modem {}, laporan modem ke ACS. Modem tanpa data sinyal: {}.\n{}",
            weak_total_text(s), num(&s["rx_unknown"]),
            rx_compare_text(data, true)
        ),
        "laporan" => format!(
            "Laporan berkala/Briefing Harian dari snapshot panel terakhir: modem online {} dari {} ({} belum melapor sejak ACS restart, {} offline terbukti), sinyal RX modem {}, antrean {} menunggu/{} berjalan/{} gagal, PPPoE aktif {}, voucher aktif {}, ONU online {} dari {}.\n{}\nPengiriman WhatsApp briefing mengikuti setelan menu Briefing Harian (saya tidak mengubah jadwal/penerima dan tidak mengirim pesan).",
            num(&s["online"]), num(&s["total"]),
            num(&s["belum_melapor_sejak_restart"]), num(&s["offline"]),
            weak_total_text(s),
            num(&s["pending_tasks"]), num(&s["running_tasks"]), num(&s["failed_tasks"]),
            num(&totals["ppp_active"]), num(&totals["hotspot_active"]),
            num(&s["onu_online"]), num(&s["onu_total"]),
            rx_compare_text(data, false)
        ),
        "spam" => format!(
            "Peringatan/alarm sinyal hanya untuk yang terkonfirmasi (dua sumber segar sama-sama lemah, atau dua bacaan berturut-turut); yang belum terkonfirmasi bukan alarm.\n{}\nAntrean tugas per snapshot panel ini: {} menunggu, {} berjalan, {} gagal. Gangguan 24 jam terakhir: {}. Saya hanya membaca snapshot ini, tidak mengirim/menghentikan notifikasi dari sini. Bila ada peringatan berulang, sebutkan nama modem/jamnya, nanti dicek dari riwayatnya.",
            rx_compare_text(data, false),
            num(&s["pending_tasks"]), num(&s["running_tasks"]), num(&s["failed_tasks"]),
            num(&s["faults_24h"])
        ),
        "antrean" => format!(
            "Antrean tugas per snapshot panel ini: {} menunggu, {} berjalan, {} gagal. Gangguan (fault) 24 jam terakhir: {} dari total riwayat {}.",
            num(&s["pending_tasks"]), num(&s["running_tasks"]), num(&s["failed_tasks"]),
            num(&s["faults_24h"]), num(&s["faults_total"])
        ),
        "prioritas" => format!(
            "Ada {} hal yang perlu tindakan. Rinciannya di Pusat Kendali, bagian \"Prioritas hari ini\" — ucapkan \"buka Pusat Kendali\" bila mau saya bukakan (saya minta konfirmasi dulu).",
            num(&s["priorities"])
        ),
        "odp" => format!(
            "ODP tercatat {}; modem belum punya nama ODP: {}. Peta ODP ada di Pusat Kendali.",
            num(&s["odp_total"]), num(&s["devices_without_odp"])
        ),
        "firmware" => format!(
            "Modem dengan firmware lama: {}. Rinciannya di Pusat Kendali.",
            num(&s["firmware_old_devices"])
        ),
        _ => format!(
            "Modem online {} dari {} ({} offline terbukti, {} belum melapor sejak ACS restart). Sinyal RX modem {}, perlu tindakan {}.\n{}\nAntrean tugas per snapshot panel ini: {} menunggu, {} berjalan, {} gagal.\nPPPoE aktif {}, voucher aktif {}, terisolir terdeteksi {} (belum terverifikasi Billing). ONU online {} dari {}.",
            num(&s["online"]), num(&s["total"]), num(&s["offline"]),
            num(&s["belum_melapor_sejak_restart"]),
            weak_total_text(s), num(&s["priorities"]),
            rx_compare_text(data, false),
            num(&s["pending_tasks"]), num(&s["running_tasks"]),
            num(&s["failed_tasks"]), num(&totals["ppp_active"]),
            num(&totals["hotspot_active"]), num(&s["isolated"]),
            num(&s["onu_online"]), num(&s["onu_total"])
        ),
    }
}

/// Label snapshot satu jawaban: semua angka di jawaban ini berasal
/// dari SATU bacaan `Db::insights` yang sama, jadi konsisten satu
/// sama lain; halaman yang dimuat lebih dulu/baru bisa menampilkan
/// angka beda karena snapshot-nya beda waktu, bukan karena salah
/// satu salah. `generated_at` adalah waktu hitung server (UTC),
/// ditampilkan sebagai WIB; kesegaran sumber MikroTik/OLT tetap
/// dilabeli terpisah di dalam jawaban (basi/belum diketahui).
/// Umur snapshot dari `generated_at` terhadap jam server sekarang.
/// Negatif (jam server mundur) atau tidak terbaca = None, tidak
/// dikarang; label tetap menyebut jam snapshot-nya.
fn snapshot_age_secs(data: &Value, now_unix: i64) -> Option<i64> {
    if let Some(age) = data["snapshot_age_secs"].as_i64() {
        if age >= 0 { return Some(age); }
    }
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    let raw = data["generated_at"].as_str()?;
    let dt = OffsetDateTime::parse(raw, &Rfc3339).ok()?;
    let age = now_unix - dt.unix_timestamp();
    (age >= 0).then_some(age)
}

fn age_text(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs} detik")
    } else if secs < 3600 {
        format!("{} menit", secs / 60)
    } else if secs < 86_400 {
        let (h, m) = (secs / 3600, (secs % 3600) / 60);
        if m > 0 { format!("{h} jam {m} menit") } else { format!("{h} jam") }
    } else {
        let (d, h) = (secs / 86_400, (secs % 86_400) / 3600);
        if h > 0 { format!("{d} hari {h} jam") } else { format!("{d} hari") }
    }
}

fn snapshot_label(data: &Value) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    let raw = data["generated_at"].as_str().unwrap_or("");
    match OffsetDateTime::parse(raw, &Rfc3339) {
        Ok(dt) => {
            let wib = dt + time::Duration::hours(7);
            let age = snapshot_age_secs(
                data, OffsetDateTime::now_utc().unix_timestamp())
                .map(|secs| format!(" Umur snapshot {}.", age_text(secs)))
                .unwrap_or_default();
            format!(
                "Snapshot panel {:02}/{:02}/{} {:02}:{:02}:{:02} WIB — semua angka di atas dari satu bacaan yang sama; halaman yang dimuat pada waktu lain bisa beda angka.{age} Sumber yang basi tetap dilabeli basi/belum diketahui, bukan nol.",
                wib.day(), u8::from(wib.month()), wib.year(),
                wib.hour(), wib.minute(), wib.second()
            )
        }
        Err(_) => "Semua angka di atas dari satu bacaan panel yang sama (waktu snapshot tidak terbaca dari server); halaman yang dimuat pada waktu lain bisa beda angka.".into(),
    }
}

/// Versi ucap pendek: kalimat pertama saja, tanpa daftar/simbol/ID.
fn speak_text(reply: &str) -> String {
    let first = reply.lines().next().unwrap_or("").trim();
    let mut out: String = first.chars().take(220).collect();
    if out.chars().count() < first.chars().count() {
        out.push('…');
    }
    out
}

fn reply_json(kind: &str, reply: &str) -> Value {
    json!({ "ok": true, "kind": kind, "reply": reply, "speak": speak_text(reply) })
}

// ---------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------

pub async fn cindy_command(
    State(st): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CindyReq>,
) -> impl IntoResponse {
    let (actor, role) = current_actor();

    // --- Jalur konfirmasi: token sekali pakai dari server ---
    if let Some(token) = req.confirm_token.as_deref().filter(|t| !t.trim().is_empty()) {
        let Some(pending) = take_confirm(token.trim(), &actor) else {
            return (StatusCode::OK, Json(reply_json(
                "expired",
                "Konfirmasi kedaluwarsa atau sudah dipakai, jadi tidak dijalankan. Ulangi perintahnya bila masih perlu.",
            ))).into_response();
        };
        if req.confirmed != Some(true) {
            return (StatusCode::OK, Json(reply_json(
                "cancelled",
                "Baik, dibatalkan. Tidak ada yang diubah.",
            ))).into_response();
        }
        // Role dicek ulang saat eksekusi, bukan hanya saat usulan.
        if pending.role != role || !pending.action.role_allowed(&role) {
            return (StatusCode::FORBIDDEN, Json(json!({
                "ok": false,
                "error": "Role Anda tidak berhak menjalankan aksi ini",
            }))).into_response();
        }
        return execute_action(&st, pending.action).await;
    }

    // --- Jalur perintah baru ---
    let text = req.text.unwrap_or_default();
    if text.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "ok": false, "error": "Perintah kosong",
        }))).into_response();
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "ok": false, "error": "Perintah terlalu panjang",
        }))).into_response();
    }

    match parse_intent(&text) {
        Intent::Blocked(what) => (StatusCode::OK, Json(reply_json(
            "blocked",
            &format!("Maaf, saya tidak bisa {what}. Saya bisa menjawab status, navigasi/cari/refresh, dan aksi berisiko terbatas (refresh/reboot satu modem, poll OLT/MikroTik) sesudah konfirmasi eksplisit. Untuk itu silakan lewat menu panel langsung supaya aman dan tercatat."),
        ))).into_response(),
        Intent::Unknown => (StatusCode::OK, Json(reply_json(
            "unknown",
            "Maaf, saya belum paham. Contoh: \"ringkasan jaringan\", \"trafik MikroTik\", \"buka MikroTik\", \"cari modem budi\", \"refresh halaman\", atau \"bantuan\".",
        ))).into_response(),
        Intent::Answer(topic) => {
            if matches!(topic, "bantuan" | "halo" | "reboot_tanpa_target" | "refresh_tanpa_target" | "cari_tanpa_target") {
                return (StatusCode::OK, Json(reply_json("answer", &answer_text(topic, &Value::Null)))).into_response();
            }
            let https = headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .map(|v| v.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"));
            // Semua topik: jawab cepat dari snapshot yang sudah
            // ada (segar maupun basi), umur disebut di label
            // jawaban, refresh latar dipicu tanpa ditunggu.
            // Snapshot belum pernah ada: tunggu hitungan pertama
            // maks ANSWER_TIMEOUT; refresh tetap jalan di latar
            // sesudah batas itu dan pertanyaan berikutnya membaca
            // snapshot yang sudah terisi.
            let cached_snapshot = insights_stale_peek_any_https(&st, &role, https);
            let started = Instant::now();
            let answer_result = match snapshot_plan(topic, cached_snapshot.is_some()) {
                SnapshotPlan::UseCached => {
                    let st_refresh = st.clone();
                    let role_refresh = role.clone();
                    tokio::spawn(async move {
                        let _ = insights_cached_wait(
                            &st_refresh,
                            &role_refresh,
                            https,
                            Duration::from_secs(30),
                            Duration::ZERO,
                        )
                        .await;
                    });
                    Ok(cached_snapshot.expect("plan UseCached hanya bila snapshot ada"))
                }
                SnapshotPlan::Compute => insights_cached_wait(
                    &st,
                    &role,
                    https,
                    Duration::from_secs(30),
                    ANSWER_TIMEOUT,
                )
                .await
                .map_err(|_| "timeout".to_string()),
            };
            match answer_result {
                Ok(data) => {
                    let body = format!(
                        "{}\n{}",
                        answer_text(topic, &data),
                        snapshot_label(&data)
                    );
                    let mut out = reply_json("answer", &body);
                    out["snapshot_at"] = data["generated_at"].clone();
                    out["snapshot_age_secs"] = data["snapshot_age_secs"].clone();
                    out["snapshot_stale"] = data["snapshot_stale"].clone();
                    (StatusCode::OK, Json(out)).into_response()
                }
                Err(e) if e != "timeout" => (StatusCode::OK, Json(reply_json(
                    "answer",
                    "Data ringkasan belum tersedia dari server. Coba lagi sebentar lagi, atau lihat Dasbor/Pusat Kendali.",
                ))).into_response(),
                Err(_) => (StatusCode::OK, Json(reply_json(
                    "answer",
                    &format!(
                        "Maaf, snapshot data panel belum ada sejak ACS mulai {} dan hitungan pertamanya belum selesai dalam {} detik, jadi saya tidak mengarang angka. Hitungan tetap berjalan di latar; tanya lagi sebentar lagi, atau lihat Dasbor/Pusat Kendali.",
                        st.db.process_started_at(),
                        timeout_secs(ANSWER_TIMEOUT, started.elapsed())
                    ),
                ))).into_response(),
            }
        }
        Intent::Navigate { page, label, admin_only } => {
            if admin_only && role != "admin" {
                return (StatusCode::OK, Json(reply_json(
                    "blocked",
                    &format!("Halaman {label} hanya untuk admin. Akun Anda tidak bisa membukanya."),
                ))).into_response();
            }
            propose(&actor, &role, CindyAction::Navigate {
                page: page.into(), label: label.into(),
            })
        }
        Intent::SearchDevices(term) => {
            propose(&actor, &role, CindyAction::SearchDevices { term })
        }
        Intent::SearchOnu(term) => propose(&actor, &role, CindyAction::SearchOnu { term }),
        Intent::FilterDevices { filter, label } => propose(&actor, &role, CindyAction::FilterDevices {
            filter: filter.into(), label: label.into(),
        }),
        Intent::RefreshPage => propose(&actor, &role, CindyAction::RefreshPage),
        Intent::PollOlt => propose(&actor, &role, CindyAction::PollOlt),
        Intent::PollMikrotik => propose(&actor, &role, CindyAction::PollMikrotik),
        Intent::RefreshDevice(term) => {
            resolve_device(&st, &actor, &role, &term, false).await
        }
        Intent::RebootDevice(term) => {
            resolve_device(&st, &actor, &role, &term, true).await
        }
    }
}

fn propose(actor: &str, role: &str, action: CindyAction) -> axum::response::Response {
    if !action.role_allowed(role) {
        let hint = match action {
            CindyAction::PollMikrotik => "Refresh MikroTik hanya untuk admin, sama seperti tombol poll di panel.",
            _ => "Akun hanya-lihat tidak bisa menjalankan aksi ini. Anda tetap bisa bertanya status, navigasi, dan mencari.",
        };
        return (StatusCode::OK, Json(reply_json("blocked", hint))).into_response();
    }
    let label = action.label();
    let risk = action.risk();
    let token = issue_confirm(actor, role, action);
    let reply = if risk == "berisiko" {
        format!("{label}? Ini aksi berisiko — hanya jalan bila Anda konfirmasi eksplisit (tombol \"Ya, jalankan\" atau jawab \"ya\") dalam 60 detik.")
    } else {
        format!("{label}? Jawab \"ya\" untuk lanjut, atau \"batal\".")
    };
    (StatusCode::OK, Json(json!({
        "ok": true,
        "kind": "confirm",
        "reply": reply,
        "speak": speak_text(&reply),
        "confirm_token": token,
        "confirm_label": label,
        "risk": risk,
        "expires_in_secs": CONFIRM_TTL.as_secs(),
    }))).into_response()
}

/// Resolusi target reboot/refresh: tepat satu modem, atau tidak jalan.
async fn resolve_device(
    st: &ApiState,
    actor: &str,
    role: &str,
    term: &str,
    reboot: bool,
) -> axum::response::Response {
    if !matches!(role, "admin" | "teknisi") {
        return (StatusCode::OK, Json(reply_json(
            "blocked",
            "Akun hanya-lihat tidak bisa me-refresh/me-reboot modem. Anda tetap bisa bertanya status dan mencari.",
        ))).into_response();
    }
    let db = st.db.clone();
    let term2 = term.to_string();
    let found = run_blocking(move || db.list_devices(Some(&term2))).await;
    let devices = match found {
        Ok(d) => d,
        Err(_) => {
            return (StatusCode::OK, Json(reply_json(
                "answer",
                "Pencarian modem gagal di server. Coba lagi sebentar lagi.",
            ))).into_response()
        }
    };
    // Kecocokan persis akun PPPoE/serial menang atas cocok sebagian.
    let term_lc = term.to_lowercase();
    let exact: Vec<_> = devices
        .iter()
        .filter(|d| d.pppoe_username.to_lowercase() == term_lc
            || d.serial_number.to_lowercase() == term_lc)
        .collect();
    let chosen = if exact.len() == 1 {
        Some(exact[0])
    } else if devices.len() == 1 {
        Some(&devices[0])
    } else {
        None
    };
    match chosen {
        Some(dev) => {
            let label = if !dev.pppoe_username.trim().is_empty() {
                dev.pppoe_username.clone()
            } else if !dev.wlan_ssid.trim().is_empty() {
                dev.wlan_ssid.clone()
            } else {
                dev.serial_number.clone()
            };
            let action = if reboot {
                CindyAction::RebootDevice { id: dev.id.clone(), label }
            } else {
                CindyAction::RefreshDevice { id: dev.id.clone(), label }
            };
            propose(actor, role, action)
        }
        None if devices.is_empty() => (StatusCode::OK, Json(reply_json(
            "answer",
            &format!("Modem \"{term}\" tidak ketemu, jadi tidak ada yang dijalankan. Coba nama akun PPPoE atau serial yang lebih persis, atau \"cari modem {term}\" untuk melihat daftarnya."),
        ))).into_response(),
        None => {
            let names: Vec<String> = devices
                .iter()
                .take(5)
                .map(|d| {
                    if !d.pppoe_username.trim().is_empty() {
                        d.pppoe_username.clone()
                    } else {
                        d.serial_number.clone()
                    }
                })
                .collect();
            (StatusCode::OK, Json(reply_json(
                "answer",
                &format!(
                    "\"{term}\" cocok ke {} modem ({}), jadi saya tidak berani menebak. Sebutkan akun/serial yang persis.",
                    devices.len(),
                    names.join(", ")
                ),
            ))).into_response()
        }
    }
}

async fn execute_action(st: &ApiState, action: CindyAction) -> axum::response::Response {
    // Aksi tampilan: server sudah mengesahkan konfirmasi; frontend
    // menjalankan navigasi/cari/refresh-nya.
    if let Some(payload) = action.frontend_payload() {
        let label = action.label();
        return (StatusCode::OK, Json(json!({
            "ok": true,
            "kind": "done",
            "reply": format!("Selesai: {label}."),
            "speak": format!("Selesai. {label}."),
            "action": payload,
        }))).into_response();
    }

    match action {
        CindyAction::RebootDevice { id, label } => {
            let dev = match st.db.get_device(&id) {
                Ok(Some(d)) => d,
                _ => return done_reply(false, &format!("Modem {label} tidak ketemu lagi, jadi reboot tidak dijalankan.")),
            };
            let tid = match st.db.enqueue_task(&id, "reboot", &json!({})) {
                Ok(t) => t,
                Err(_) => return done_reply(false, &format!("Perintah reboot modem {label} gagal dibuat. Coba lewat detail modem di panel.")),
            };
            audit(st, "cindy_reboot", &id, &format!("Reboot via Cindy sesudah konfirmasi eksplisit, perintah {tid}"));
            let summon = crate::cwmp::summon_device(
                &dev.connection_request_url,
                &dev.connection_request_user,
                &dev.connection_request_pass,
            ).await;
            let reply = match summon {
                Ok(_) => format!("Perintah reboot modem {label} sudah antre dan modem dipanggil. Internet pelanggan itu akan putus sesaat bila modem menerimanya."),
                Err(_) => format!("Perintah reboot modem {label} sudah antre, tetapi modem belum terjangkau dipanggil — reboot jalan saat modem melapor berikutnya. Belum bisa dipastikan sudah reboot."),
            };
            done_reply(true, &reply)
        }
        CindyAction::RefreshDevice { id, label } => {
            let dev = match st.db.get_device(&id) {
                Ok(Some(d)) => d,
                _ => return done_reply(false, &format!("Modem {label} tidak ketemu lagi, jadi refresh tidak dijalankan.")),
            };
            let unsupported = crate::cwmp::get_unsupported_subtrees(&st.db, &id);
            let mut queued = 0usize;
            for subtree in st.vendor.refresh_subtrees_for(&dev.data_model) {
                if unsupported.contains(&subtree) {
                    continue;
                }
                if st.db.enqueue_task(&id, "get_params", &json!({ "paths": [subtree] })).is_ok() {
                    queued += 1;
                }
            }
            if queued == 0 {
                return done_reply(false, &format!("Tidak ada data modem {label} yang bisa diminta ulang. Coba lewat detail modem di panel."));
            }
            audit(st, "cindy_refresh_device", &id, &format!("Refresh via Cindy sesudah konfirmasi, {queued} antrean"));
            let summon = crate::cwmp::summon_device(
                &dev.connection_request_url,
                &dev.connection_request_user,
                &dev.connection_request_pass,
            ).await;
            let reply = match summon {
                Ok(_) => format!("Data terbaru modem {label} sudah diminta ({queued} antrean) dan modem dipanggil. Muat ulang detailnya sebentar lagi untuk melihat hasil."),
                Err(_) => format!("Permintaan data modem {label} sudah antre ({queued}), tetapi modem belum terjangkau dipanggil — data baru masuk saat modem melapor berikutnya."),
            };
            done_reply(true, &reply)
        }
        CindyAction::PollOlt => {
            let db = st.db.clone();
            match tokio::task::spawn_blocking(move || crate::olt::poll_all_olts(&db)).await {
                Ok(Ok(results)) => {
                    let total: usize = results.iter().filter_map(|(_, r)| r.as_ref().ok()).sum();
                    let failed: Vec<String> = results
                        .iter()
                        .filter(|(_, r)| r.is_err())
                        .map(|(olt, _)| olt.name.clone())
                        .collect();
                    audit(st, "cindy_olt_poll", "", &format!("Poll OLT via Cindy sesudah konfirmasi: {} OLT, {total} ONU, gagal {}", results.len(), failed.len()));
                    if results.is_empty() {
                        done_reply(false, "Belum ada OLT tercatat, jadi tidak ada yang di-refresh.")
                    } else if failed.is_empty() {
                        done_reply(true, &format!("Refresh OLT selesai: {total} ONU terbaca dari {} OLT.", results.len()))
                    } else {
                        done_reply(true, &format!("Refresh OLT selesai sebagian: {total} ONU terbaca; gagal: {}.", failed.join(", ")))
                    }
                }
                _ => done_reply(false, "Refresh OLT gagal dijalankan. Coba tombol refresh di SmartOLT."),
            }
        }
        CindyAction::PollMikrotik => {
            let db = st.db.clone();
            let result = tokio::task::spawn_blocking(move || {
                let routers: Vec<_> = db
                    .list_mikrotiks()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|m| m.enabled)
                    .collect();
                // Paralel per router: satu router timeout tidak
                // menahan router lain (sama seperti poll berkala).
                let results: Vec<(String, bool)> = std::thread::scope(|scope| {
                    let handles: Vec<_> = routers
                        .iter()
                        .map(|m| {
                            let db = db.clone();
                            scope.spawn(move || {
                                (m.name.clone(), crate::mikrotik::poll_one(&db, m.id).is_ok())
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|_| ("MikroTik".into(), false)))
                        .collect()
                });
                let ok: Vec<String> = results.iter().filter(|(_, s)| *s).map(|(n, _)| n.clone()).collect();
                let failed: Vec<String> = results.iter().filter(|(_, s)| !*s).map(|(n, _)| n.clone()).collect();
                Ok::<_, String>((ok, failed))
            }).await;
            match result {
                Ok(Ok((ok, failed))) => {
                    audit(st, "cindy_mikrotik_poll", "", &format!("Poll MikroTik via Cindy sesudah konfirmasi: berhasil {}, gagal {}", ok.len(), failed.len()));
                    if ok.is_empty() && failed.is_empty() {
                        done_reply(false, "Belum ada MikroTik aktif, jadi tidak ada yang di-refresh.")
                    } else if failed.is_empty() {
                        done_reply(true, &format!("Refresh MikroTik selesai: {} terbaca.", ok.join(", ")))
                    } else if ok.is_empty() {
                        done_reply(false, &format!("Refresh MikroTik gagal: {}. Data lama tetap ditandai basi, bukan dianggap sekarang.", failed.join(", ")))
                    } else {
                        done_reply(true, &format!("Refresh MikroTik selesai sebagian: terbaca {}; gagal {}.", ok.join(", "), failed.join(", ")))
                    }
                }
                _ => done_reply(false, "Refresh MikroTik gagal dijalankan. Coba tombol poll di halaman MikroTik."),
            }
        }
        _ => done_reply(false, "Aksi tidak dikenal, tidak dijalankan."),
    }
}

fn done_reply(ok: bool, reply: &str) -> axum::response::Response {
    (StatusCode::OK, Json(json!({
        "ok": ok,
        "kind": "done",
        "reply": reply,
        "speak": speak_text(reply),
        "action": { "kind": "refresh_page" },
    }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_dari_data_nyata_termasuk_trafik_dan_isolir() {
        assert_eq!(parse_intent("Halo Cindy, ringkasan jaringan"), Intent::Answer("umum"));
        assert_eq!(parse_intent("berapa modem online?"), Intent::Answer("umum"));
        assert_eq!(parse_intent("status OLT"), Intent::Answer("olt"));
        assert_eq!(parse_intent("berapa ONU offline"), Intent::Answer("olt"));
        assert_eq!(parse_intent("status MikroTik"), Intent::Answer("mikrotik"));
        assert_eq!(parse_intent("trafik MikroTik sekarang"), Intent::Answer("trafik"));
        assert_eq!(parse_intent("berapa yang terisolir?"), Intent::Answer("isolir"));
        assert_eq!(parse_intent("cek isolir PPPoE"), Intent::Answer("isolir"));
        assert_eq!(parse_intent("sinyal lemah berapa"), Intent::Answer("sinyal"));
    }

    #[test]
    fn navigasi_cari_filter_refresh_aman() {
        assert!(matches!(parse_intent("buka MikroTik"), Intent::Navigate { page: "mikrotik", .. }));
        assert!(matches!(parse_intent("buka Pusat Kendali"), Intent::Navigate { page: "pusat", .. }));
        assert!(matches!(parse_intent("mode TV"), Intent::Navigate { page: "tv", .. }));
        assert_eq!(parse_intent("cari modem budi"), Intent::SearchDevices("budi".into()));
        assert_eq!(parse_intent("cari ONU abc di OLT"), Intent::SearchOnu("abc".into()));
        assert!(matches!(parse_intent("tampilkan modem offline"), Intent::FilterDevices { filter: "offline", .. }));
        assert_eq!(parse_intent("refresh halaman"), Intent::RefreshPage);
        assert_eq!(parse_intent("refresh"), Intent::RefreshPage);
    }

    #[test]
    fn berisiko_terbatas_butuh_target_dan_bukan_massal() {
        assert_eq!(parse_intent("reboot modem budi"), Intent::RebootDevice("budi".into()));
        assert_eq!(parse_intent("refresh modem budi"), Intent::RefreshDevice("budi".into()));
        assert_eq!(parse_intent("refresh OLT"), Intent::PollOlt);
        assert_eq!(parse_intent("poll MikroTik"), Intent::PollMikrotik);
        assert_eq!(parse_intent("reboot"), Intent::Answer("reboot_tanpa_target"));
        assert!(matches!(parse_intent("reboot semua modem"), Intent::Blocked(_)));
        assert!(matches!(parse_intent("refresh semua modem"), Intent::Blocked(_)));
        assert_eq!(parse_intent("tolong reboot modem budi sekarang"), Intent::RebootDevice("budi".into()));
        assert_eq!(parse_intent("Halo Cindy"), Intent::Answer("halo"));
        assert!(matches!(parse_intent("lihat MikroTik"), Intent::Navigate { page: "mikrotik", .. }));
        assert!(matches!(parse_intent("tampilkan modem offline"), Intent::FilterDevices { filter: "offline", .. }));
    }

    #[test]
    fn berbahaya_tidak_pernah_jalan_walau_dikonfirmasi() {
        for text in [
            "hapus modem budi",
            "factory reset modem budi",
            "ganti password wifi budi",
            "password wifi budi apa",
            "isolir pelanggan budi",
            "buka isolir budi",
            "update aplikasi",
            "unduh backup",
            "kirim whatsapp ke teknisi",
            "matikan modem budi",
            "ubah pengaturan mikrotik",
            "logout",
        ] {
            assert!(matches!(parse_intent(text), Intent::Blocked(_)), "{text}");
        }
    }

    #[test]
    fn intent_sinyal_laporan_spam_antrean_dipahami() {
        // Temuan audit live 0.3.20: pertanyaan sinyal dijawab daftar
        // kemampuan. Sinyal menang atas kata OLT di kalimat yang sama.
        for (text, topic) in [
            ("sinyal lemah terkonfirmasi berapa", "sinyal"),
            ("berapa sinyal lemah yang belum terkonfirmasi dari sumber olt", "sinyal"),
            ("selisih rx modem dan olt siapa yang perlu cek mapping", "sinyal"),
            ("ringkasan jaringan", "umum"),
            ("laporan berkala terakhir bagaimana", "laporan"),
            ("briefing harian statusnya apa", "laporan"),
            ("ada spam peringatan palsu tidak", "spam"),
            ("notifikasi alarm kenapa berisik", "spam"),
            ("antrean tugas berapa", "antrean"),
        ] {
            assert!(matches!(parse_intent(text), Intent::Answer(t) if t == topic),
                "{text} -> {:?}", parse_intent(text));
        }
    }

    #[test]
    fn token_konfirmasi_sekali_pakai_terikat_aktor_dan_kedaluwarsa() {
        let action = CindyAction::RebootDevice { id: "d1".into(), label: "budi".into() };
        let token = issue_confirm("admin", "admin", action.clone());
        // Aktor lain tidak bisa memakai token ini (dan token hangus).
        assert!(take_confirm(&token, "teknisi1").is_none());
        assert!(take_confirm(&token, "admin").is_none(), "token sekali pakai");

        let token2 = issue_confirm("admin", "admin", action);
        let pending = take_confirm(&token2, "admin").expect("token sah");
        assert_eq!(pending.action.risk(), "berisiko");
        assert!(take_confirm(&token2, "admin").is_none(), "tidak bisa dipakai dua kali");
    }

    #[test]
    fn role_viewer_teknisi_admin_ditegakkan() {
        let nav = CindyAction::Navigate { page: "mikrotik".into(), label: "MikroTik".into() };
        assert!(nav.role_allowed("viewer"));
        let reboot = CindyAction::RebootDevice { id: "d".into(), label: "budi".into() };
        assert!(!reboot.role_allowed("viewer"));
        assert!(reboot.role_allowed("teknisi"));
        assert!(reboot.role_allowed("admin"));
        assert!(!CindyAction::PollMikrotik.role_allowed("teknisi"));
        assert!(CindyAction::PollMikrotik.role_allowed("admin"));
        assert!(CindyAction::PollOlt.role_allowed("teknisi"));
        assert!(!CindyAction::PollOlt.role_allowed("viewer"));
        // Endpoint Cindy boleh diakses semua role login; aksi di dalamnya
        // yang disaring. Tanpa ini viewer/teknisi kena 403 middleware.
        assert!(super::super::role_allowed("viewer", &axum::http::Method::POST, "/api/cindy/command"));
        assert!(super::super::role_allowed("teknisi", &axum::http::Method::POST, "/api/cindy/command"));
    }

    #[test]
    fn jawaban_tidak_mengarang_nol_dan_isolir_berlabel() {
        let data = json!({
            "summary": { "online": 227, "total": 227, "offline": 0, "weak": 5,
                "rx_critical": 0, "priorities": 3, "pending_tasks": 0,
                "isolated": null, "isolated_pppoe": null, "isolated_voucher": 2,
                "isolated_active": null, "isolated_offline": null,
                "onu_online": 229, "onu_total": 229 },
            "mikrotik": { "totals": { "ppp_active": 229, "hotspot_active": 153,
                "rx_bps": null, "tx_bps": null, "traffic_fresh": false },
                "routers": [{ "name": "PPPoE", "enabled": true, "rx_bps": null,
                    "tx_bps": 12_500_000.0,
                    "usage_today": { "rx_bytes": null, "tx_bytes": 1073741824,
                        "partial": true, "stale": false } }] }
        });
        let isolir = answer_text("isolir", &data);
        assert!(isolir.contains("belum diketahui"), "{isolir}");
        assert!(isolir.contains("belum terverifikasi Billing"), "{isolir}");
        let trafik = answer_text("trafik", &data);
        assert!(trafik.contains("belum diketahui"), "{trafik}");
        assert!(trafik.contains("12,5 Mbps"), "{trafik}");
        assert!(trafik.contains("1,0 GB"), "{trafik}");
        assert!(trafik.contains("belum lengkap"), "{trafik}");
        assert!(!trafik.contains("0 bps"), "{trafik}");

        // Poll gagal sesaat: trafik terakhir ditahan berlabel basi,
        // bukan offline/0/belum diketahui.
        let held = json!({
            "summary": {},
            "mikrotik": { "totals": { "ppp_active": 229, "ppp_total": 234,
                "hotspot_active": 153, "hotspot_total": 400,
                "ppp_isolir": 5, "hotspot_isolir": 2,
                "rx_bps": 250_000_000.0, "tx_bps": 50_000_000.0,
                "traffic_fresh": false, "traffic_stale": true,
                "data_stale": true, "max_data_age_secs": 45 },
                "routers": [{ "name": "PPPoE", "enabled": true, "online": true,
                    "last_status": "online", "data_stale": true,
                    "data_age_secs": 45,
                    "rx_bps": 250_000_000.0, "tx_bps": 50_000_000.0,
                    "usage_today": { "rx_bytes": 1073741824,
                        "tx_bytes": 1073741824, "partial": true, "stale": true } }] }
        });
        let trafik = answer_text("trafik", &held);
        assert!(trafik.contains("data terakhir (basi, umur tertua 45 detik"), "{trafik}");
        assert!(trafik.contains("belum dinyatakan offline"), "{trafik}");
        assert!(trafik.contains("250,0 Mbps"), "{trafik}");
        let mt = answer_text("mikrotik", &held);
        assert!(mt.contains("Tidak ada MikroTik offline"), "{mt}");
        assert!(mt.contains("umur tertua 45 detik"), "{mt}");
    }

    #[test]
    fn ringkasan_umum_antrean_lengkap_dan_label_snapshot_wib() {
        // Ringkasan umum tidak boleh menyembunyikan tugas berjalan/gagal.
        let data = json!({
            "generated_at": "2026-12-20T17:30:05Z",
            "summary": { "online": 227, "total": 227, "offline": 0, "weak": 5,
                "rx_critical": 0, "priorities": 3, "pending_tasks": 2,
                "running_tasks": 4, "failed_tasks": 1,
                "isolated": 7, "onu_online": 229, "onu_total": 229 },
            "mikrotik": { "totals": { "ppp_active": 229, "hotspot_active": 153 },
                "routers": [] }
        });
        let umum = answer_text("umum", &data);
        assert!(umum.contains("Antrean tugas per snapshot panel ini: 2 menunggu, 4 berjalan, 1 gagal."), "{umum}");
        let antrean = answer_text("antrean", &data);
        assert!(antrean.contains("2 menunggu, 4 berjalan, 1 gagal"), "{antrean}");
        // 17:30 UTC = 00:30 WIB hari berikutnya.
        let label = snapshot_label(&data);
        assert!(label.contains("Snapshot panel 21/12/2026 00:30:05 WIB"), "{label}");
        assert!(label.contains("satu bacaan yang sama"), "{label}");
        // generated_at rusak: jujur tidak terbaca, bukan dikarang.
        let rusak = snapshot_label(&json!({ "generated_at": "bukan-waktu" }));
        assert!(rusak.contains("tidak terbaca"), "{rusak}");
    }
    #[test]
    fn sinyal_dan_ringkasan_menyebut_terkonfirmasi_belum_dan_jam_sumber() {
        let data = json!({
            "summary": { "online": 227, "total": 227, "offline": 0, "weak": 4,
                "rx_warning": 3, "rx_critical": 1, "rx_unknown": 0,
                "priorities": 4,
                "rx_weak_confirmed": 2, "rx_weak_unconfirmed": 1,
                "rx_needs_check": 1,
                "pending_tasks": 0, "running_tasks": 0, "failed_tasks": 0,
                "isolated": 0, "onu_online": 229, "onu_total": 229,
                "onu_offline": 0, "onu_weak": 2, "onu_unmatched": 0,
                "olts_fresh": 1, "olts_stale": 0 },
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
            },
            "mikrotik": { "totals": { "ppp_active": 229, "hotspot_active": 153 },
                "routers": [] }
        });
        for topic in ["sinyal", "umum", "olt"] {
            let jawab = answer_text(topic, &data);
            assert!(jawab.contains(
                "terkonfirmasi total 2 • belum terkonfirmasi 1 • perlu cek mapping/konektor 1 (selisih >1 dB atau pasangan ambigu)"),
                "{topic}: {jawab}");
            assert!(jawab.contains("bukan alarm"), "{topic}: {jawab}");
            assert!(jawab.contains("SUSANTI"), "{topic}: {jawab}");
            if topic == "sinyal" {
                // Rinci hanya topik sinyal; umum/OLT nama ringkas.
                assert!(jawab.contains("-27,45 dBm (08.50 WIB"),
                    "{topic}: {jawab}");
            }
            assert!(!jawab.contains("Contoh SUSANTI"), "{topic}: {jawab}");
        }
        // Total satu definisi: 4 = 3 lemah non-kritis + 1 kritis,
        // bukan 4 lemah ditambah 1 kritis lagi.
        let sinyal = answer_text("sinyal", &data);
        assert!(sinyal.contains(
            "Sinyal RX modem total 4 (3 lemah + 1 kritis)"), "{sinyal}");
        // Field pembanding hilang: belum diketahui, bukan nol karangan.
        let kosong = answer_text("sinyal", &json!({
            "summary": { "weak": 0, "rx_critical": 0, "rx_unknown": 0 },
            "mikrotik": { "totals": {}, "routers": [] }
        }));
        assert!(kosong.contains("terkonfirmasi total belum diketahui"), "{kosong}");
        assert!(!kosong.contains("terkonfirmasi total 0"), "{kosong}");
    }

    #[test]
    fn susanti_kritis_modem_berturut_olt_belum_cocok_jelas_di_cindy() {
        let data = json!({
            "summary": { "weak": 1, "rx_warning": 0, "rx_critical": 1,
                "rx_unknown": 0 },
            "rx_compare": {
                "rx_weak_confirmed": 1, "rx_weak_unconfirmed": 0,
                "rx_needs_check": 0,
                "examples_confirmed": [{
                    "name": "SUSANTI", "rx_modem": -29.79, "rx_olt": null,
                    "rx_diff_db": null, "modem_at": "2026-12-23T01:50:00Z",
                    "olt_at": null, "modem_fresh": true, "olt_fresh": false,
                    "classification": "terkonfirmasi", "needs_check": false,
                    "confirmed_basis": "modem_consecutive",
                    "confirmation_reason": "Kritis terkonfirmasi dari bacaan modem berturut-turut; RX OLT belum cocok dengan ONU, jadi ini bukan konfirmasi dua sumber",
                    "rx_compare": { "matched": false,
                        "status": "critical_confirmed",
                        "confirmed_basis": "modem_consecutive" }
                }],
                "examples_unconfirmed": [], "examples_needs_check": [],
                "examples": []
            },
            "mikrotik": { "totals": {}, "routers": [] }
        });
        let jawab = answer_text("sinyal", &data);
        assert!(jawab.contains("SUSANTI (kritis)"), "{jawab}");
        assert!(jawab.contains(
            "Kritis terkonfirmasi dari bacaan modem berturut-turut"), "{jawab}");
        assert!(jawab.contains("RX OLT belum cocok"), "{jawab}");
        assert!(jawab.contains("bukan konfirmasi dua sumber"), "{jawab}");
        assert!(!jawab.contains("Data OLT basi"), "{jawab}");
    }

    #[test]
    fn sinyal_rinci_daftar_nama_bukan_contoh_dan_spam_laporan_cepat() {
        // Audit live 0.3.21: "sinyal lemah" hanya menjawab satu
        // contoh. Sekarang daftar nama terkonfirmasi + belum
        // terkonfirmasi + perlu cek, lengkap RX/selisih/sumber/jam.
        let row = |name: &str, rxm: f64, rxo: Option<f64>, class: &str| {
            json!({
                "name": name, "rx_modem": rxm, "rx_olt": rxo,
                "rx_diff_db": rxo.map(|o| (rxm - o).abs()),
                "modem_at": "2026-12-23T04:00:00Z",
                "olt_at": "2026-12-23T04:02:00Z",
                "modem_fresh": true, "olt_fresh": rxo.is_some(),
                "classification": class, "needs_check": false,
                "rx_compare": { "matched": rxo.is_some(),
                    "status": if rxm <= -27.0 && class == "terkonfirmasi" {
                        "critical_confirmed" } else { "weak_confirmed" } }
            })
        };
        let data = json!({
            "generated_at": "2026-12-23T04:05:00Z",
            "summary": { "online": 226, "total": 226, "offline": 0,
                "weak": 4, "rx_warning": 3, "rx_critical": 1,
                "rx_unknown": 0, "priorities": 5,
                "pending_tasks": 0, "running_tasks": 0, "failed_tasks": 0,
                "faults_24h": 0, "isolated": 0,
                "onu_online": 229, "onu_total": 229 },
            "rx_compare": {
                "rx_weak_confirmed": 4, "rx_weak_unconfirmed": 2,
                "rx_needs_check": 1,
                "examples_confirmed": [
                    row("ANI", -26.40, Some(-26.10), "terkonfirmasi"),
                    row("BUDI", -26.80, Some(-26.50), "terkonfirmasi"),
                    row("CITRA", -26.20, Some(-26.60), "terkonfirmasi"),
                    row("DEDI", -29.79, Some(-28.90), "terkonfirmasi"),
                ],
                "examples_unconfirmed": [
                    row("EKA", -26.30, Some(-24.00), "belum_terkonfirmasi"),
                    row("FAJAR", -26.90, None, "belum_terkonfirmasi"),
                ],
                "examples_needs_check": [
                    row("EKA", -26.30, Some(-24.00), "perlu_cek"),
                ],
                "examples": []
            },
            "mikrotik": { "totals": { "ppp_active": 228, "hotspot_active": 150 },
                "routers": [] }
        });
        assert_eq!(parse_intent("sinyal lemah"), Intent::Answer("sinyal"));
        assert_eq!(parse_intent("sinyal lemah terkonfirmasi siapa saja"),
            Intent::Answer("sinyal"));
        assert_eq!(parse_intent("ada spam notifikasi alarm tidak"),
            Intent::Answer("spam"));
        assert_eq!(parse_intent("laporan briefing bagaimana"),
            Intent::Answer("laporan"));
        // Navigasi briefing tidak tertelan topik laporan.
        assert!(matches!(parse_intent("buka briefing"),
            Intent::Navigate { page: "briefing", .. }));

        let sinyal = answer_text("sinyal", &data);
        for needle in [
            "Sinyal RX modem total 4 (3 lemah + 1 kritis)",
            "terkonfirmasi total 4 • belum terkonfirmasi 2 • perlu cek mapping/konektor 1 (selisih >1 dB atau pasangan ambigu)",
            "Lemah terkonfirmasi (4):",
            "- ANI: RX modem -26,40 dBm (11.00 WIB, sumber modem ACS) • RX OLT -26,10 dBm (11.02 WIB, sumber OLT SmartOLT) • selisih 0,30 dB.",
            "- DEDI (kritis): RX modem -29,79 dBm",
            "Lemah belum terkonfirmasi (bukan alarm) (2):",
            "- FAJAR: RX modem -26,90 dBm",
            "RX OLT belum terbaca (11.02 WIB, sumber OLT SmartOLT)",
            "selisih belum dihitung (modem-ONU belum cocok)",
            "Perlu cek mapping/konektor",
            "- EKA: RX modem -26,30 dBm",
        ] {
            assert!(sinyal.contains(needle), "hilang {needle}\n{sinyal}");
        }
        assert!(!sinyal.contains("Contoh"), "{sinyal}");

        // Spam/laporan: hitungan sama + nama ringkas, tanpa daftar
        // panjang, dan tetap hanya-baca soal notifikasi/WA.
        let spam = answer_text("spam", &data);
        assert!(spam.contains("Terkonfirmasi: ANI, BUDI, CITRA, DEDI"), "{spam}");
        assert!(spam.contains("Belum terkonfirmasi: EKA, FAJAR"), "{spam}");
        assert!(spam.contains("tidak mengirim/menghentikan notifikasi"), "{spam}");
        let laporan = answer_text("laporan", &data);
        assert!(laporan.contains("sinyal RX modem total 4 (3 lemah + 1 kritis)"),
            "{laporan}");
        assert!(laporan.contains("Terkonfirmasi: ANI, BUDI, CITRA, DEDI"),
            "{laporan}");
        assert!(laporan.contains("tidak mengirim pesan"), "{laporan}");
        // Ringkasan/antrean tidak regresi.
        let umum = answer_text("umum", &data);
        assert!(umum.contains("Antrean tugas per snapshot panel ini: 0 menunggu, 0 berjalan, 0 gagal."),
            "{umum}");
    }

    #[test]
    fn snapshot_cache_cepat_dan_timeout_detik_benar() {
        // Semua topik jawaban (ringkasan/umum, antrean, trafik,
        // OLT, MikroTik, isolir, ODP, firmware, prioritas, sinyal,
        // spam, laporan) dijawab dari snapshot yang sudah ada
        // tanpa menunggu hitung berat; tanpa snapshot sama sekali
        // jalur hitung pertama yang ditunggu terbatas.
        for topic in [
            "umum", "antrean", "trafik", "olt", "mikrotik", "isolir",
            "odp", "firmware", "prioritas", "sinyal", "spam", "laporan",
        ] {
            assert_eq!(snapshot_plan(topic, true), SnapshotPlan::UseCached,
                "{topic}");
            assert_eq!(snapshot_plan(topic, false), SnapshotPlan::Compute,
                "{topic}");
        }
        // Batas tunggu tanpa snapshot pendek, bukan puluhan detik.
        assert!(ANSWER_TIMEOUT <= Duration::from_secs(5));
        // Detik timeout: batas 20 tidak pernah disebut 0, timer
        // terlambat disebut apa adanya.
        assert_eq!(timeout_secs(Duration::from_secs(20),
            Duration::from_millis(19_960)), 20);
        assert_eq!(timeout_secs(Duration::from_secs(20),
            Duration::from_millis(20_040)), 20);
        assert_eq!(timeout_secs(Duration::from_secs(20),
            Duration::from_millis(21_400)), 21);
        assert_eq!(timeout_secs(Duration::from_secs(25),
            Duration::from_millis(24_960)), 25);
        // Umur snapshot jujur; jam mundur/tidak terbaca = None.
        let data = json!({ "generated_at": "2026-12-23T04:05:00Z" });
        use time::{format_description::well_known::Rfc3339, OffsetDateTime};
        let unix = OffsetDateTime::parse("2026-12-23T04:05:00Z", &Rfc3339)
            .unwrap().unix_timestamp();
        assert_eq!(snapshot_age_secs(&data, unix + 125), Some(125));
        assert_eq!(snapshot_age_secs(&data, unix - 5), None);
        assert_eq!(age_text(45), "45 detik");
        assert_eq!(age_text(125), "2 menit");
        assert_eq!(age_text(3_900), "1 jam 5 menit");
    }

}
