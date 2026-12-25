mod cindy;
mod mikrotik;
pub mod update;

use crate::cwmp;
use crate::db::{Db, DeviceListQuery, OltInput, OltOnuRecord, OltRecord};
use crate::integrations::importer;
use crate::vendor::{VendorEngine, VendorProfile};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{delete, get, post, put},
    Json, Router,
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(RustEmbed)]
#[folder = "web/"]
struct WebAssets;

#[derive(Clone)]
pub struct ApiState {
    pub db: Db,
    pub vendor: VendorEngine,
    pub auth_tokens: Arc<Mutex<HashMap<String, SessionInfo>>>,
    pub login_limits: Arc<Mutex<HashMap<String, LoginAttempt>>>,
    pub briefing_wa: Arc<crate::briefing::WaManager>,
    /// Cache snapshot insights per role+https: Pusat, Mode TV, dan
    /// Cindy memakai bacaan yang sama; hitungan berat tidak diulang
    /// tiap request dan tidak menumpuk antrean DB saat panel ramai
    /// (temuan audit 0.3.20: Briefing/TV macet >1 menit, Cindy
    /// timeout). Nilai basi tetap dilabeli lewat generated_at.
    pub insights_cache: Arc<Mutex<HashMap<String, (Instant, serde_json::Value)>>>,
    pub insights_lock: Arc<tokio::sync::Mutex<()>>,
    /// Status hitungan snapshot kanonis: sequence, yang sedang
    /// berjalan, antrean force, error/sukses terakhir. Force wajib
    /// memulai hitungan yang dimulai sesudah klik, bukan menunggu
    /// hitungan lama lalu menyebutnya baru.
    pub snapshot_state: Arc<Mutex<SnapshotState>>,
    /// Cache pratinjau laporan briefing (isi sama, maks 45 detik).
    pub briefing_preview_cache: Arc<Mutex<Option<(Instant, String)>>>,
}

/// Batas hitung snapshot latar. Lewat batas ini hitungan ditinggal
/// (thread blocking-nya bisa tetap jalan sampai selesai sendiri,
/// hasilnya dibuang) dan kunci single-flight dilepas supaya
/// permintaan berikutnya boleh mencoba lagi — cache basi tetap
/// dilayani, tidak ada antrean yang menumpuk di belakang hitungan
/// macet (temuan audit live 0.3.22: ringkasan basi 8–11 menit dan
/// retry ±75 detik ikut gagal karena semua request menunggu satu
/// kunci global selama hitung berat berjalan).
#[derive(Default)]
pub struct SnapshotState {
    pub next_seq: u64,
    pub running_seq: Option<u64>,
    pub running_since: Option<Instant>,
    pub queued_seq: Option<u64>,
    pub last_success_seq: u64,
    pub last_error: Option<String>,
    pub last_error_seq: u64,
    pub last_error_at: Option<String>,
    pub last_compute_ms: Option<i64>,
}

impl SnapshotState {
    fn claim(&mut self) -> (u64, bool) {
        self.next_seq += 1;
        let seq = self.next_seq;
        if self.running_seq.is_none() {
            self.running_seq = Some(seq);
            self.running_since = Some(Instant::now());
            (seq, true)
        } else if self.queued_seq.is_none() {
            self.queued_seq = Some(seq);
            (seq, false)
        } else {
            (self.queued_seq.unwrap(), false)
        }
    }
    fn claim_force(&mut self) -> (u64, bool) {
        // Force selalu sequence baru sesudah permintaan: bila ada
        // hitungan berjalan, force mengantre tepat satu hitungan
        // berikutnya (force berikutnya bergabung ke antrean itu).
        if let Some(q) = self.queued_seq { return (q, false); }
        self.claim()
    }
    fn claim_if_idle(&mut self) -> Option<(u64, bool)> {
        if self.refreshing() { None } else { Some(self.claim()) }
    }
    fn finish(&mut self, seq: u64, ok: bool, error: Option<String>, ms: i64) {
        if self.running_seq == Some(seq) {
            self.running_seq = self.queued_seq.take();
            self.running_since = self.running_seq.map(|_| Instant::now());
        } else if self.queued_seq == Some(seq) {
            self.queued_seq = None;
        }
        self.last_compute_ms = Some(ms);
        if ok {
            self.last_success_seq = seq;
            if self.last_error_seq < seq {
                self.last_error = None;
                self.last_error_at = None;
            }
        } else {
            self.last_error = error;
            self.last_error_seq = seq;
            self.last_error_at = Some(crate::db::now_rfc3339());
        }
    }
    fn refreshing(&self) -> bool {
        self.running_seq.is_some() || self.queued_seq.is_some()
    }
}

/// Batas hitung snapshot latar. Hitungan TIDAK ditinggal dengan
/// timeout yang melepas kunci sementara thread blocking tetap
/// jalan (akar penumpukan hitungan berat + pool DB habis pada
/// audit live 0.3.24): satu hitungan single-flight sampai
/// selesai/gagal, hasilnya disimpan atau errornya dicatat, dan
/// force berikutnya mengantre tepat satu hitungan sesudahnya.
/// Batas tunggu bila snapshot belum pernah ada sama sekali (mis.
/// baru restart). Refresh latar tetap berjalan sesudah batas ini;
/// pemanggil menerima error jujur dan retry berikutnya membaca
/// cache yang sudah terisi.
const SNAPSHOT_WAIT: Duration = Duration::from_secs(20);

struct SwrOutcome<T> {
    value: T,
    age: Duration,
    /// Refresh latar sedang berjalan (baru dimulai pemanggil ini
    /// atau sudah jalan dari pemanggil lain).
    refreshing: bool,
    error: Option<String>,
    timed_out: bool,
}

impl<T> SwrOutcome<T> {
    fn new(value: T, age: Duration, refreshing: bool) -> Self {
        Self { value, age, refreshing, error: None, timed_out: false }
    }
}

/// Cache stale-while-revalidate single-flight:
/// - segar (umur <= max_age): langsung kembali;
/// - basi: kembali SEGERA dengan nilai basi (umur dilaporkan ke
///   pemanggil untuk dilabeli jujur), refresh berjalan di latar
///   bila belum ada yang menghitung — yang menunggu tidak ikut
///   menahan hitungan berat;
/// - belum pernah ada: satu pemanggil memulai refresh latar,
///   semua menunggu terbatas `wait` sampai cache terisi; lewat
///   batas itu error jujur, refresh tetap jalan di latar.
/// Kunci `lock` hanya diklaim dengan try_lock (tidak pernah
/// antre), jadi hitungan berat tidak pernah menumpuk.
async fn swr_cached<T, P, S, F, Fut>(
    lock: Arc<tokio::sync::Mutex<()>>,
    label: &'static str,
    max_age: Duration,
    wait: Duration,
    peek: P,
    store: S,
    compute: F,
) -> Result<SwrOutcome<T>, String>
where
    T: Clone + Send + 'static,
    P: Fn() -> Option<(Duration, T)> + Send + Sync + 'static,
    S: Fn(T) + Send + Sync + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    fn spawn_refresh<T, S, F, Fut>(
        guard: tokio::sync::OwnedMutexGuard<()>,
        label: &'static str,
        store: S,
        compute: F,
    ) where
        T: Send + 'static,
        S: Fn(T) + Send + Sync + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
    {
        tokio::spawn(async move {
            let _guard = guard;
            // Tanpa timeout yang melepas kunci: thread blocking
            // hitungan tetap jalan walau future ditinggal, jadi
            // meninggalkannya hanya menumpuk hitungan berat.
            match compute().await {
                Ok(value) => store(value),
                Err(e) => {
                    tracing::warn!("Refresh snapshot {label} gagal, cache basi dipertahankan: {e}");
                }
            }
        });
    }

    if let Some((age, value)) = peek() {
        if age <= max_age {
            return Ok(SwrOutcome::new(value, age, false));
        }
        // Basi: layani sekarang, segarkan di latar.
        if let Ok(guard) = lock.clone().try_lock_owned() {
            spawn_refresh(guard, label, store, compute);
        }
        return Ok(SwrOutcome::new(value, age, true));
    }

    // Belum pernah ada snapshot: mulai satu refresh, tunggu terbatas.
    let deadline = Instant::now() + wait;
    let mut compute = Some(compute);
    let mut store = Some(store);
    loop {
        if let Some((age, value)) = peek() {
            return Ok(SwrOutcome::new(value, age, false));
        }
        if compute.is_some() {
            if let Ok(guard) = lock.clone().try_lock_owned() {
                spawn_refresh(
                    guard,
                    label,
                    store.take().expect("store sepasang compute"),
                    compute.take().expect("compute belum dipakai"),
                );
            }
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "Snapshot {label} belum tersedia dan hitungan latar belum selesai dalam {} detik; coba lagi sebentar lagi",
                wait.as_secs()
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Force refresh (tombol Muat ulang): paksa hitung segar
/// single-flight dan tunggu terbatas sampai nilai BARU masuk
/// cache. Beda dari jalur basi biasa yang mengembalikan nilai
/// lama segera — di sini pemanggil menunggu hasil segar, atau
/// menerima nilai lama dengan refreshing=true sebagai tanda
/// jujur hitungan belum selesai dalam batas tunggu (bukan
/// diam-diam menampilkan cap waktu lama seolah baru).
async fn swr_force_refresh<T, P, S, F, Fut>(
    lock: Arc<tokio::sync::Mutex<()>>,
    label: &'static str,
    wait: Duration,
    peek: P,
    store: S,
    compute: F,
) -> Result<SwrOutcome<T>, String>
where
    T: Clone + PartialEq + Send + 'static,
    P: Fn() -> Option<(Duration, T)> + Send + Sync + 'static,
    S: Fn(T) + Send + Sync + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    let initial = peek();
    let deadline = Instant::now() + wait;
    let mut compute = Some(compute);
    let mut store = Some(store);
    loop {
        if let Some((age, value)) = peek() {
            let is_new = match &initial {
                None => true,
                Some((_, old)) => &value != old,
            };
            if is_new {
                return Ok(SwrOutcome::new(value, age, false));
            }
        }
        if compute.is_some() {
            // Force mengantre di belakang hitungan yang sedang
            // berjalan lalu menghitung BARU sesudah klik force;
            // tidak cukup menunggu hitungan lama yang dimulai
            // sebelum klik.
            let store = store.take().expect("store sepasang compute");
            let compute = compute.take().expect("compute belum dipakai");
            let lock2 = lock.clone();
            tokio::spawn(async move {
                let _guard = lock2.lock_owned().await;
                match compute().await {
                    Ok(value) => store(value),
                    Err(e) => {
                        tracing::warn!("Force refresh snapshot {label} gagal, cache basi dipertahankan: {e}");
                    }
                }
            });
        }
        if Instant::now() >= deadline {
            return match initial {
                Some((age, value)) => {
                    let mut out = SwrOutcome::new(value, age, true);
                    out.timed_out = true;
                    Ok(out)
                }
                None => Err(format!(
                    "Snapshot {label} belum tersedia dan hitungan segar belum selesai dalam {} detik; coba lagi sebentar lagi",
                    wait.as_secs())),
            };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Satu snapshot kanonis untuk semua permukaan: Dasbor
/// (/api/stats), Pusat, Mode TV, Cindy, Briefing, dan badge
/// anomali membaca bacaan yang sama dengan generated_at yang
/// sama. Dulu cache per role+https + stats terpisah membuat
/// tiap halaman menghitung sendiri-sendiri, saling mengunci
/// (satu kunci global), dan cap waktunya beda-beda/basi
/// 11-12 menit. Snapshot kanonis dihitung sebagai admin lalu
/// bagian sensitif disaring per role saat disajikan.
const SNAPSHOT_KEY: &str = "canonical";

fn snapshot_age_of(value: &serde_json::Value, stored: Instant) -> Duration {
    // Umur dari generated_at (awal bacaan data), bukan dari saat
    // hasil disimpan: hitungan lama tidak tampil lebih segar dari
    // data yang dibacanya. Semua permukaan memakai umur ini.
    value["generated_at"].as_str()
        .and_then(crate::db::rfc3339_age_secs)
        .filter(|age| *age >= 0)
        .map(|age| Duration::from_secs(age as u64))
        .unwrap_or_else(|| stored.elapsed())
}

fn snapshot_peek(
    st: &ApiState,
) -> Option<(Duration, serde_json::Value)> {
    st.insights_cache.lock().ok().and_then(|cache| {
        cache.get(SNAPSHOT_KEY)
            .map(|(at, v)| (snapshot_age_of(v, *at), v.clone()))
    })
}

pub fn snapshot_status(st: &ApiState) -> serde_json::Value {
    let (refreshing, last_error, last_error_at, compute_ms, running_secs) =
        st.snapshot_state.lock().map(|state| (
            state.refreshing(),
            state.last_error.clone(),
            state.last_error_at.clone(),
            state.last_compute_ms,
            state.running_since.map(|t| t.elapsed().as_secs()),
        )).unwrap_or((false, None, None, None, None));
    serde_json::json!({
        "refreshing": refreshing,
        "last_error": last_error,
        "last_error_at": last_error_at,
        "compute_ms": compute_ms,
        "running_secs": running_secs,
        "process_started_at": st.db.process_started_at(),
    })
}

/// Saring snapshot kanonis untuk role pemanggil: non-admin
/// menerima placeholder jujur yang sama seperti Db::insights
/// role itu (keamanan/audit/cadangan hanya admin, prioritas
/// keamanan/cadangan ikut dibuang dan hitungannya disesuaikan).
/// Baris HTTPS disesuaikan dengan skema permintaan ini.
pub fn insights_for_role(
    canonical: &serde_json::Value,
    role: &str,
    https: Option<bool>,
) -> serde_json::Value {
    let mut out = canonical.clone();
    out["role"] = serde_json::json!(role);
    if role != "admin" {
        out["security"] = serde_json::json!([{
            "key": "admin_only",
            "label": "Pemeriksaan keamanan",
            "detail": "Hanya admin yang bisa melihat hasil cek keamanan",
        }]);
        out["backup"] = serde_json::json!({
            "status": "Hanya admin yang bisa melihat status cadangan",
            "items": [],
        });
        out["audit"] = serde_json::json!([{
            "title": "Catatan audit",
            "detail": "Hanya admin yang bisa melihat catatan audit",
            "at": serde_json::Value::Null,
        }]);
        if let Some(items) = out["priorities"].as_array_mut() {
            items.retain(|item| {
                !matches!(item["kind"].as_str(), Some("security") | Some("backup"))
            });
            let total = items.len() as i64;
            out["summary"]["priorities"] = serde_json::json!(total);
        }
    } else if let Some(rows) = out["security"].as_array_mut() {
        for row in rows.iter_mut() {
            if row["key"].as_str() == Some("https") {
                let (state, detail) = match https {
                    Some(true) => ("ok",
                        "Permintaan ini datang lewat HTTPS (menurut header proxy)"),
                    Some(false) => ("warn",
                        "Permintaan ini datang lewat HTTP biasa; gunakan alamat HTTPS panel"),
                    None => ("info",
                        "Tidak terbaca dari server; panel lokal berjalan HTTP dan HTTPS biasanya dari tunnel/proxy di depannya"),
                };
                if let Some(obj) = row.as_object_mut() {
                    obj.remove("ok");
                    obj.remove("status");
                    match state {
                        "ok" => { obj.insert("ok".into(), serde_json::json!(true)); }
                        "warn" => { obj.insert("ok".into(), serde_json::json!(false)); }
                        _ => {}
                    }
                    obj.insert("detail".into(), serde_json::json!(detail));
                }
            }
        }
    }
    out
}

fn decorate_snapshot(
    st: &ApiState,
    mut value: serde_json::Value,
    age: Duration,
    refreshing: bool,
) -> serde_json::Value {
    let status = snapshot_status(st);
    let refreshing = refreshing
        || status["refreshing"].as_bool().unwrap_or(false);
    if let Some(obj) = value.as_object_mut() {
        let generated_at = obj.get("generated_at").cloned()
            .unwrap_or(serde_json::Value::Null);
        obj.insert("snapshot_generated_at".into(), generated_at);
        obj.insert("snapshot_age_secs".into(),
            serde_json::json!(age.as_secs()));
        obj.insert("snapshot_refreshing".into(),
            serde_json::json!(refreshing));
        let has_error = status["last_error"].as_str()
            .map(|e| !e.trim().is_empty()).unwrap_or(false);
        let stale = age > Duration::from_secs(90) || has_error;
        obj.insert("snapshot_stale".into(), serde_json::json!(stale));
        obj.insert("snapshot_freshness".into(), serde_json::json!(
            if stale { "basi" } else { "segar" }));
        obj.insert("snapshot_freshness_label".into(), serde_json::json!(
            if has_error {
                format!("Data terakhir {} detik lalu — penyegaran gagal: {}",
                    age.as_secs(), status["last_error"].as_str().unwrap_or("error"))
            } else if age <= Duration::from_secs(90) {
                format!("Data {} detik lalu", age.as_secs())
            } else {
                format!("Data terakhir {} detik lalu{} (basi)", age.as_secs(),
                    if refreshing { ", sedang disegarkan" } else { "" })
            }));
        obj.insert("snapshot_last_error".into(),
            status["last_error"].clone());
        obj.insert("snapshot_last_error_at".into(),
            status["last_error_at"].clone());
        obj.insert("snapshot_compute_ms".into(),
            obj.get("compute_ms").cloned()
                .unwrap_or_else(|| status["compute_ms"].clone()));
        obj.insert("process_started_at".into(),
            status["process_started_at"].clone());
    }
    value
}

static INSIGHTS_REFRESHER_STATE: std::sync::OnceLock<ApiState> = std::sync::OnceLock::new();

/// Refresh latar berkala snapshot kanonis: dimulai saat server
/// naik (main memanggil ini) supaya snapshot pertama sudah
/// dihitung sebelum ada yang membuka panel, lalu disegarkan
/// tiap kali umurnya melewati 40 detik — tanpa batas atas
/// umur (dulu snapshot >15 menit ditinggal dan TV tidak pulih
/// sendiri) dan tanpa menunggu halaman dibuka. Single-flight
/// dengan jalur request: hitungan tidak pernah menumpuk dan
/// tidak memblokir pool DB (satu koneksi insights).
pub fn ensure_insights_refresher(st: &ApiState) {
    if INSIGHTS_REFRESHER_STATE.set(st.clone()).is_err() {
        return;
    }
    tokio::spawn(async move {
        loop {
            if let Some(st) = INSIGHTS_REFRESHER_STATE.get() {
                let needs = match snapshot_peek(st) {
                    None => true,
                    Some((age, _)) => age > Duration::from_secs(40),
                };
                if needs {
                    let _ = insights_cached_wait(
                        st, "admin", None,
                        Duration::from_secs(40), Duration::ZERO,
                    ).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

fn spawn_snapshot_compute(st: &ApiState, mut seq: u64) {
    let st = st.clone();
    tokio::spawn(async move {
        loop {
            let started = Instant::now();
            let db = st.db.clone();
            let result = run_blocking(move || db.insights("admin", None)).await;
            let ms = started.elapsed().as_millis() as i64;
            let (next, ok) = match result {
                Ok(value) => {
                    if let Ok(mut cache) = st.insights_cache.lock() {
                        cache.insert(SNAPSHOT_KEY.to_string(),
                            (Instant::now(), value));
                    }
                    (true, None)
                }
                Err(e) => {
                    tracing::warn!(
                        "Hitung snapshot gagal, data terakhir dipertahankan: {e}");
                    (false, Some(e))
                }
            };
            let next_seq = st.snapshot_state.lock().ok().and_then(|mut state| {
                state.finish(seq, next, ok, ms);
                state.running_seq.filter(|n| *n != seq)
            });
            match next_seq {
                Some(n) => seq = n,
                None => break,
            }
        }
    });
}

async fn snapshot_outcome(
    st: &ApiState,
    max_age: Duration,
    wait: Duration,
    force: bool,
) -> Result<SwrOutcome<serde_json::Value>, String> {
    ensure_insights_refresher(st);
    let peeked = snapshot_peek(st);
    if !force {
        if let Some((age, value)) = peeked {
            if age <= max_age {
                let refreshing = st.snapshot_state.lock()
                    .map(|state| state.refreshing()).unwrap_or(false);
                return Ok(SwrOutcome::new(value, age, refreshing));
            }
            // Basi: layani data terakhir segera, segarkan di latar
            // bila belum ada hitungan berjalan/antre. Tanpa batas
            // umur basi: snapshot 7 menit pun tetap disegarkan.
            let claim = st.snapshot_state.lock().ok()
                .and_then(|mut state| state.claim_if_idle());
            if let Some((seq, spawn)) = claim {
                if spawn { spawn_snapshot_compute(st, seq); }
            }
            return Ok(SwrOutcome::new(value, age, true));
        }
    }
    // Force, atau belum pernah ada snapshot: klaim sequence.
    // Force selalu sequence sesudah klik (mengantre di belakang
    // hitungan lama bila ada); tanpa snapshot bergabung ke
    // hitungan yang sudah berjalan.
    let (seq, spawn) = st.snapshot_state.lock()
        .map(|mut state| {
            if force {
                state.claim_force()
            } else if state.refreshing() {
                (state.queued_seq.or(state.running_seq).unwrap_or(0), false)
            } else {
                state.claim()
            }
        })
        .map_err(|_| "Status snapshot tidak terbaca".to_string())?;
    if spawn { spawn_snapshot_compute(st, seq); }
    let deadline = Instant::now() + wait;
    loop {
        let (success, error) = st.snapshot_state.lock()
            .map(|state| (
                state.last_success_seq >= seq && seq > 0,
                if state.last_error_seq >= seq && seq > 0 {
                    state.last_error.clone()
                } else { None },
            ))
            .unwrap_or((false, None));
        if success {
            if let Some((age, value)) = snapshot_peek(st) {
                let refreshing = st.snapshot_state.lock()
                    .map(|state| state.refreshing()).unwrap_or(false);
                return Ok(SwrOutcome::new(value, age, refreshing));
            }
        }
        if let Some(error) = error {
            // Gagal: data terakhir + error jelas; belum ada data =
            // error jujur yang membedakan gagal dari belum selesai.
            return match snapshot_peek(st) {
                Some((age, value)) => {
                    let mut out = SwrOutcome::new(value, age, false);
                    out.error = Some(error);
                    Ok(out)
                }
                None => Err(format!(
                    "Hitung snapshot gagal: {error}. ACS mulai {}; coba lagi sebentar lagi",
                    st.db.process_started_at())),
            };
        }
        if Instant::now() >= deadline {
            return match snapshot_peek(st) {
                Some((age, value)) => {
                    let mut out = SwrOutcome::new(value, age, true);
                    out.timed_out = true;
                    Ok(out)
                }
                None => Err(format!(
                    "Snapshot belum tersedia dan hitungan belum selesai dalam {} detik; ACS mulai {}, hitungan tetap berjalan di latar",
                    wait.as_secs(), st.db.process_started_at())),
            };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Snapshot insights bersama (stale-while-revalidate): segar bila
/// umur cache <= max_age; basi dikembalikan segera sambil refresh
/// latar single-flight; belum pernah ada ditunggu terbatas `wait`.
/// Nilai basi selalu membawa `generated_at` aslinya untuk dilabeli.
pub async fn insights_cached_wait(
    st: &ApiState,
    role: &str,
    https: Option<bool>,
    max_age: Duration,
    wait: Duration,
) -> Result<serde_json::Value, String> {
    let outcome = snapshot_outcome(st, max_age, wait, false).await?;
    let mut value = decorate_snapshot(
        st, insights_for_role(&outcome.value, role, https),
        outcome.age, outcome.refreshing,
    );
    if let Some(obj) = value.as_object_mut() {
        if let Some(error) = &outcome.error {
            obj.insert("snapshot_last_error".into(),
                serde_json::json!(error));
            obj.insert("snapshot_refresh_error".into(),
                serde_json::json!(error));
        }
        obj.insert("snapshot_timed_out".into(),
            serde_json::json!(outcome.timed_out));
    }
    Ok(value)
}

pub async fn insights_cached(
    st: &ApiState,
    role: &str,
    https: Option<bool>,
    max_age: Duration,
) -> Result<serde_json::Value, String> {
    insights_cached_wait(st, role, https, max_age, SNAPSHOT_WAIT).await
}

/// Force refresh snapshot (Muat ulang): tunggu hitungan segar
/// maks `wait`; belum selesai = nilai lama + snapshot_refreshing
/// true + snapshot_force_timed_out true (jujur, bukan cap baru
/// palsu). Belum pernah ada snapshot + timeout = error jujur.
pub async fn insights_force_refresh(
    st: &ApiState,
    role: &str,
    https: Option<bool>,
    wait: Duration,
) -> Result<serde_json::Value, String> {
    let outcome = snapshot_outcome(st, Duration::ZERO, wait, true).await?;
    let mut value = decorate_snapshot(
        st, insights_for_role(&outcome.value, role, https),
        outcome.age, outcome.refreshing,
    );
    if let Some(obj) = value.as_object_mut() {
        obj.insert("snapshot_force_timed_out".into(),
            serde_json::json!(outcome.timed_out));
        obj.insert("snapshot_timed_out".into(),
            serde_json::json!(outcome.timed_out));
        if let Some(error) = &outcome.error {
            obj.insert("snapshot_last_error".into(),
                serde_json::json!(error));
            obj.insert("snapshot_refresh_error".into(),
                serde_json::json!(error));
        }
    }
    Ok(value)
}

/// Cache basi terakhir tanpa menghitung (untuk Cindy/briefing yang
/// wajib menjawab dari snapshot yang sudah ada).
pub fn insights_stale_peek(
    st: &ApiState,
    role: &str,
    https: Option<bool>,
) -> Option<serde_json::Value> {
    ensure_insights_refresher(st);
    snapshot_peek(st).map(|(age, value)| {
        decorate_snapshot(st, insights_for_role(&value, role, https), age, false)
    })
}

/// Sama seperti `insights_stale_peek` (snapshot kanonis satu,
/// varian skema tidak lagi memisahkan cache).
pub fn insights_stale_peek_any_https(
    st: &ApiState,
    role: &str,
    https: Option<bool>,
) -> Option<serde_json::Value> {
    insights_stale_peek(st, role, https)
}

#[derive(Clone)]
pub struct SessionInfo { pub username: String, pub role: String, pub expires: Instant }
tokio::task_local! { static CURRENT_ACTOR: (String, String); }
fn current_actor() -> (String, String) {
    CURRENT_ACTOR.try_with(|a| a.clone()).unwrap_or_else(|_| ("admin".into(), "admin".into()))
}

const LOGIN_MAX_FAILURES: u32 = 5;
const LOGIN_FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
const LOGIN_LOCKOUT_DURATION: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
pub struct LoginAttempt {
    pub failures: u32,
    pub first_failure: Instant,
    pub locked_until: Option<Instant>,
}

#[derive(Deserialize)]
pub struct PaginationQuery {
    pub page: Option<u32>,
    pub limit: Option<u32>,
    pub device_id: Option<String>,
    pub q: Option<String>,
}

#[derive(Deserialize)]
pub struct ParamPageQuery {
    pub page: Option<u32>,
    pub limit: Option<u32>,
    pub q: Option<String>,
}

#[derive(Deserialize)]
pub struct SetParamsReq {
    pub params: Vec<SetParamItem>,
    pub summon: Option<bool>,
}

#[derive(Deserialize)]
pub struct SetParamItem {
    pub name: String,
    pub value: String,
    pub param_type: Option<String>,
}

#[derive(Deserialize)]
pub struct QuickWifiReq {
    pub ssid: Option<String>,
    pub password: Option<String>,
    pub security_mode: Option<String>, // 11i, WPAand11i, None
    pub wlan_index: Option<u32>,       // 1..8 (default 1)
    pub enable: Option<bool>,
}

#[derive(Deserialize)]
pub struct TagReq {
    pub tag: String,
}

#[derive(Deserialize)]
pub struct DeleteObjReq {
    pub object_name: String,
}

#[derive(Deserialize)]
pub struct PushFirmwareReq {
    pub file_type: Option<String>,
    pub url: String,
    pub size: Option<u64>,
}

#[derive(Deserialize)]
pub struct PingDiagReq {
    pub host: String,
    pub count: Option<u32>,
}

#[derive(Deserialize)]
pub struct AddWanReq {
    pub slot_type: String,           // WANPPPConnection or WANIPConnection
    pub wan_conn_dev: Option<u32>,   // default 1
    pub slot_index: Option<u32>,     // 1..4 (used for SetParameterValues)
    pub create_new_object: Option<bool>,
    pub conn_mode: String,           // IP_Routed, PPPoE_Routed, PPPoE_Bridged, IP_Bridged
    pub service_list: String,        // INTERNET, TR069,INTERNET, Other
    pub vlan_id: Option<String>,
    pub pppoe_user: Option<String>,
    pub pppoe_pass: Option<String>,
    pub bind_interfaces: Option<String>, // comma-separated LAN/WLAN interfaces
    pub is_f670l: Option<bool>,
    pub dhcp_enable: Option<bool>,       // enable/disable DHCP service on bound LAN/SSID
}

#[derive(Deserialize)]
pub struct AddPortMappingReq {
    #[serde(default)]
    pub wan_base: String,
    #[serde(default)]
    pub object_path: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub protocol: String,
    pub external_port: u32,
    pub internal_port: u32,
    pub internal_client: String,
    #[serde(default)]
    pub external_port_end: Option<u32>,
    #[serde(default)]
    pub internal_port_end: Option<u32>,
    #[serde(default)]
    pub remote_host: String,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct ImportGenieReq {
    pub nbi_url: String,
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub username: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct BulkDeleteStrReq {
    pub ids: Vec<String>,
}

pub fn admin_router(state: ApiState) -> Router {
    let _ = process_started();
    Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/me", get(auth_me))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/logo", get(get_logo).delete(delete_logo))
        .route("/api/upload-logo", post(upload_logo))
        .route("/api/stats", get(get_stats))
        .route("/api/insights", get(get_insights))
        .route("/api/cindy/command", post(cindy::cindy_command))
        .route("/api/system-health", get(system_health))
        .route("/api/report.csv", get(daily_report_csv))
        .route("/api/alarm-webhook/test", post(test_alarm_webhook))
        // DELETE /api/users?username=... adalah jalur utama UI: username
        // lama berkarakter khusus (spasi, @, /, #, %) tidak bergantung pada
        // pencocokan segmen path. Jalur path lama tetap dipertahankan.
        .route("/api/users", get(list_users).post(save_user).delete(delete_user_query))
        .route("/api/users/{username}", delete(delete_user))
        .route("/api/olts", get(list_olts).post(create_olt))
        .route("/api/olts/poll-all", post(poll_all_olts_now))
        .route("/api/olts/{id}", put(update_olt).delete(delete_olt))
        .route("/api/olts/{id}/poll", post(poll_one_olt))
        .route("/api/olts/{id}/test", post(test_one_olt))
        .route("/api/olt", get(get_olt))
        .route("/api/olt/export.csv", get(export_olt_csv))
        .route("/api/olt/{idx}", get(get_olt_onu))
        .route("/api/olt/{idx}/map", put(map_olt_onu))
        .route("/api/olt/{idx}/label-qr.svg", get(olt_label_qr))
        .route("/api/update/check", get(update::check_update))
        .route("/api/update/status", get(update::update_status))
        .route("/api/update/apply", post(update::apply_update))
        .route("/api/mikrotiks", get(mikrotik::list_mikrotiks).post(mikrotik::create_mikrotik))
        .route("/api/mikrotiks/test", post(mikrotik::test_mikrotik_form))
        .route("/api/mikrotiks/export.csv", get(mikrotik::export_mikrotik_csv))
        .route("/api/mikrotiks/export.xls", get(mikrotik::export_mikrotik_xls))
        .route("/api/mikrotiks/odp-location", put(mikrotik::save_odp_location))
        .route("/api/mikrotiks/{id}", put(mikrotik::update_mikrotik).delete(mikrotik::delete_mikrotik))
        .route("/api/mikrotiks/{id}/delete", post(mikrotik::delete_mikrotik))
        .route("/api/mikrotiks/{id}/poll", post(mikrotik::poll_mikrotik))
        .route("/api/mikrotiks/{id}/backup", post(mikrotik::backup_mikrotik))
        .route("/api/mikrotiks/{id}/backups/{backup_id}/download", get(mikrotik::download_mikrotik_backup))
        .route("/api/olt/poll", post(poll_olt_now))
        .route("/api/olt/test", post(poll_olt_now))
        .route("/api/devices/bulk-preview", post(bulk_preview))
        .route("/api/profiles", get(list_profiles).post(create_profile))
        .route(
            "/api/profiles/{id}",
            put(update_profile).delete(delete_profile),
        )
        .route("/api/devices", get(list_devices))
        .route("/api/devices/export.csv", get(export_devices_csv))
        .route("/api/devices/{id}/rx-history", get(get_rx_history))
        .route("/api/audit-log", get(list_audit_log))
        .route("/api/backup.db", get(download_backup))
        .route("/api/telegram-backup/status", get(telegram_backup_status))
        .route("/api/telegram-backup/test", post(telegram_backup_test))
        .route("/api/devices/bulk-delete", post(bulk_delete_devices))
        .route("/api/devices/deleted", get(list_deleted_devices))
        .route("/api/devices/deleted/{id}/restore", post(restore_deleted_device))
        .route("/api/devices/bulk-superuser", post(bulk_set_superuser))
        .route("/api/devices/bulk-user", post(bulk_set_regular_user))
        .route("/api/devices/bulk-wan-user", post(bulk_set_wan_user))
        .route("/api/devices/bulk-inform-interval", post(bulk_set_inform_interval))
        .route("/api/devices/bulk-acs-url", post(bulk_set_acs_url))
        .route("/api/devices/{id}", get(get_device_detail).delete(delete_device_api))
        .route("/api/devices/{id}/summon", post(summon_device))
        .route("/api/devices/{id}/refresh", post(refresh_device))
        .route("/api/devices/{id}/refresh-rx", post(refresh_device_rx))
        .route("/api/devices/{id}/full-scan", post(full_scan_device))
        .route("/api/devices/{id}/ping", post(ping_diag_device))
        .route("/api/devices/{id}/reboot", post(reboot_device))
        .route("/api/devices/{id}/factory-reset", post(factory_reset_device))
        .route("/api/devices/{id}/delete-object", post(delete_device_object))
        .route("/api/devices/{id}/download", post(push_firmware_device))
        .route("/api/devices/{id}/tags", post(add_device_tag))
        .route("/api/devices/{id}/note", post(save_device_note))
        .route("/api/devices/{id}/odp", post(save_device_odp))
        .route("/api/devices/{id}/status-history", get(get_status_history))
        .route("/api/devices/{id}/label-qr.svg", get(device_label_qr))
        .route("/api/devices/{id}/tags/{tag}", delete(remove_device_tag))
        .route("/api/devices/{id}/params", get(get_device_params_page).post(set_device_params))
        .route("/api/devices/{id}/wifi", post(quick_update_wifi))
        .route("/api/devices/{id}/add-wan", post(add_wan_config))
        .route("/api/devices/{id}/add-port-mapping", post(add_port_mapping))
        .route("/api/devices/{id}/update-port-mapping", post(update_port_mapping))
        .route("/api/devices/{id}/cr-creds", post(save_device_cr_creds))
        .route("/api/acs/presets", get(acs_list_presets).post(acs_save_preset))
        .route("/api/acs/presets/{id}", delete(acs_delete_preset))
        .route("/api/acs/provisions", get(acs_list_provisions).post(acs_save_provision))
        .route("/api/acs/provisions/{id}", delete(acs_delete_provision))
        .route("/api/acs/virtual_parameters", get(acs_list_vparams).post(acs_save_vparam))
        .route("/api/acs/virtual_parameters/{id}", delete(acs_delete_vparam))
        .route("/api/acs/files", get(acs_list_files))
        .route("/api/acs/files/{id}", delete(acs_delete_file))
        .route("/api/tasks", get(list_tasks))
        .route("/api/tasks/{id}/cancel", post(cancel_task))
        .route("/api/tasks/{id}/retry", post(retry_task))
        .route("/api/faults", get(list_faults).delete(clear_faults))
        .route("/api/settings", get(get_settings).post(save_settings))
        .route("/api/briefing", get(get_briefing))
        .route("/api/briefing/settings", put(save_briefing_settings))
        .route("/api/briefing/technicians", post(add_briefing_technician))
        .route("/api/briefing/technicians/{id}", delete(delete_briefing_technician))
        .route("/api/briefing/wa/connect", post(briefing_wa_connect))
        .route("/api/briefing/wa/disconnect", post(briefing_wa_disconnect))
        .route("/api/briefing/test", post(briefing_test))
        .route("/api/import/genieacs", post(import_genieacs))
        .route("/api/import/genieacs/preview", post(import_genieacs_preview))
        .route("/", get(serve_admin_index))
        .route("/{*path}", get(serve_static))
        .layer(middleware::from_fn_with_state(state.clone(), require_admin_auth))
        .with_state(state)
}

fn session_info(st: &ApiState, headers: &HeaderMap) -> Option<SessionInfo> {
    let tok = extract_auth_cookie(headers)?;
    let mut tokens = st.auth_tokens.lock().unwrap();
    let now = Instant::now();
    tokens.retain(|_, info| info.expires > now);
    tokens.get(&tok).cloned()
}
fn session_valid(st: &ApiState, headers: &HeaderMap) -> bool { session_info(st, headers).is_some() }

fn audit(st: &ApiState, action: &str, target: &str, detail: &str) {
    let (actor, role) = current_actor();
    let _ = st.db.add_audit_log_role(&actor, &role, action, target, detail);
}
fn audit_actor(st: &ApiState, actor: &str, action: &str, target: &str, detail: &str) {
    audit_actor_role(st, actor, "admin", action, target, detail);
}
fn audit_actor_role(st: &ApiState, actor: &str, role: &str, action: &str, target: &str, detail: &str) {
    let actor: String = actor.chars().take(64).collect();
    let _ = st.db.add_audit_log_role(&actor, role, action, target, detail);
}
fn role_allowed(role: &str, method: &axum::http::Method, path: &str) -> bool {
    if role == "admin" { return true; }
    let admin_only_get = path == "/api/settings" || path == "/api/audit-log" || path == "/api/backup.db"
        || path == "/api/devices/export.csv" || path == "/api/olt/export.csv" || path == "/api/report.csv" || path == "/api/users"
        || path.starts_with("/api/acs/") || path == "/api/profiles" || path == "/api/system-health"
        || path == "/api/faults" || path == "/api/tasks" || path.starts_with("/api/update/")
        || path == "/api/devices/deleted"
        || path == "/api/briefing" || path.starts_with("/api/briefing/")
        || path.starts_with("/api/telegram-backup/")
        || (path.starts_with("/api/mikrotiks/") && path.contains("/backups/"));
    if *method == axum::http::Method::GET { return !admin_only_get; }
    // Cindy: semua role login boleh bertanya/navigasi; aksi berisiko di
    // dalamnya disaring ulang per role di api::cindy (viewer tidak bisa
    // reboot/poll, poll MikroTik admin saja).
    if path == "/api/cindy/command" {
        return matches!(role, "admin" | "teknisi" | "viewer");
    }
    if role != "teknisi" { return false; }
    // Teknisi: lihat detail, ganti password WiFi, summon/refresh, reboot,
    // catatan/ODP, polling/tes OLT manual (per OLT + semua). CRUD OLT dan
    // sisanya admin.
    path == "/api/olt/poll" || path == "/api/olt/test" || path == "/api/olts/poll-all"
        || (path.starts_with("/api/olt/") && path.ends_with("/map"))
        || (path.starts_with("/api/olts/") && (path.ends_with("/poll") || path.ends_with("/test")))
        || (path.starts_with("/api/devices/")
            && ["/summon", "/refresh", "/refresh-rx", "/full-scan", "/ping", "/reboot", "/wifi", "/note", "/odp"]
                .iter().any(|suffix| path.ends_with(suffix)))
}


fn process_started() -> Instant {
    static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *STARTED.get_or_init(Instant::now)
}

pub fn valid_webhook_url(url: &str) -> bool {
    let url = url.trim();
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.split("://").nth(1).map(|rest| !rest.split('/').next().unwrap_or("").is_empty()).unwrap_or(false)
}

pub async fn send_alarm_webhook(db: &Db, payload: serde_json::Value) -> Result<(), String> {
    let settings = db.get_all_settings().unwrap_or_default();
    if settings.get("alarm_webhook_enabled").map(|v| v != "true").unwrap_or(true) {
        return Err("Alarm webhook nonaktif".into());
    }
    let url = settings.get("alarm_webhook_url").cloned().unwrap_or_default();
    if !valid_webhook_url(&url) { return Err("URL alarm webhook tidak valid".into()); }
    let secret = settings.get("alarm_webhook_secret").cloned().unwrap_or_default();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build().map_err(|_| "Gagal membuat klien webhook".to_string())?;
    let mut req = client.post(&url).json(&payload);
    if !secret.is_empty() { req = req.header("X-Webhook-Secret", secret); }
    let resp = req.send().await.map_err(|e| format!("Webhook gagal terkirim: {}", e.without_url()))?;
    if resp.status().is_success() { Ok(()) } else { Err(format!("Webhook HTTP {}", resp.status().as_u16())) }
}

async fn system_health(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.system_health()).await {
        Ok(h) => (StatusCode::OK, Json(serde_json::json!({
            "ok": true, "version": env!("CARGO_PKG_VERSION"),
            "uptime_secs": process_started().elapsed().as_secs(), "health": h,
        }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

async fn test_alarm_webhook(State(st): State<ApiState>) -> impl IntoResponse {
    let payload = serde_json::json!({
        "app": "Gobes Net ACS", "version": env!("CARGO_PKG_VERSION"),
        "kind": "test", "message": "Tes alarm webhook Gobes Net ACS",
        "sent_at": crate::db::now_rfc3339(),
    });
    match send_alarm_webhook(&st.db, payload).await {
        Ok(()) => { audit(&st, "alarm_webhook_test", "", "Tes webhook berhasil"); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

// ---------------------------------------------------------------------------
// Briefing Harian WhatsApp teknisi (admin saja; lihat role_allowed).
// ---------------------------------------------------------------------------


/// Pratinjau laporan briefing dari cache stale-while-revalidate:
/// membangun laporan membaca ringkasan MikroTik + pembanding RX
/// dan tidak boleh membuat halaman Briefing macet (audit live
/// 0.3.22: pratinjau timeout >12 detik dua kali, tidak tampil).
/// Cache basi dikembalikan segera sambil refresh latar
/// single-flight; belum pernah ada ditunggu maks 6 detik, sesudah
/// itu placeholder jujur (tanpa angka karangan) dan refresh tetap
/// jalan di latar. Mengembalikan (teks, umur_detik, sedang_disiapkan).
async fn briefing_preview_swr(
    st: &ApiState,
) -> (String, Option<u64>, bool, Option<String>) {
    // Pratinjau hanya dari snapshot terakhir yang sama dengan
    // Dasbor/Pusat/TV/Cindy; tidak pernah hitung berat sinkron.
    // Umur/pending dari snapshot itu + status refresh aktual, dan
    // jam snapshot yang dilaporkan berasal dari bacaan yang sama
    // dengan teks pratinjau.
    if let Some(snapshot) = insights_stale_peek_any_https(st, "admin", None) {
        let age = snapshot["snapshot_age_secs"].as_u64();
        let pending = snapshot["snapshot_refreshing"].as_bool()
            .unwrap_or(false)
            || age.map(|a| a > 90).unwrap_or(true);
        let snapshot_at = snapshot["generated_at"].as_str()
            .map(|v| v.to_string());
        if pending {
            let st2 = st.clone();
            tokio::spawn(async move {
                let _ = insights_cached_wait(
                    &st2, "admin", None,
                    Duration::from_secs(40), Duration::ZERO).await;
            });
        }
        let db = st.db.clone();
        let snap = snapshot.clone();
        let text = run_blocking(move || {
            let now = crate::briefing::wib_now();
            crate::briefing::compose_from_snapshot(&db, &snap, &now)
                .map_err(anyhow::Error::msg)
        }).await;
        return match text {
            Ok(text) => (text, age, pending, snapshot_at),
            Err(_) => (format!(
                "Pratinjau laporan belum bisa disusun dari snapshot terakhir{}; data terakhir tetap dipakai halaman lain dan penyegaran berjalan di latar. Angka tidak dikarang.",
                age.map(|a| format!(" (umur {a} detik)")).unwrap_or_default()),
                age, true, snapshot_at),
        };
    }
    // Belum pernah ada snapshot sejak ACS start: tunggu sangat
    // terbatas, sesudah itu placeholder jujur berlabel jam start.
    match insights_cached_wait(
        st, "admin", None, Duration::from_secs(40), Duration::from_secs(3),
    ).await {
        Ok(snapshot) => {
            let age = snapshot["snapshot_age_secs"].as_u64();
            let snapshot_at = snapshot["generated_at"].as_str()
                .map(|v| v.to_string());
            let db = st.db.clone();
            let snap = snapshot.clone();
            match run_blocking(move || {
                let now = crate::briefing::wib_now();
                crate::briefing::compose_from_snapshot(&db, &snap, &now)
                    .map_err(anyhow::Error::msg)
            }).await {
                Ok(text) => (text, age, false, snapshot_at),
                Err(_) => (
                    "Pratinjau laporan sedang disiapkan dari data panel terakhir. Muat ulang halaman ini sebentar lagi; angka tidak dikarang selama data belum siap.".to_string(),
                    age, true, snapshot_at,
                ),
            }
        }
        Err(_) => (format!(
            "Pratinjau laporan belum tersedia: snapshot pertama sejak ACS mulai {} belum selesai dihitung. Penyegaran berjalan di latar; muat ulang sebentar lagi. Angka tidak dikarang.",
            st.db.process_started_at()),
            None, true, None,
        ),
    }
}

fn briefing_json(
    st: &ApiState,
    preview: String,
    preview_age_secs: Option<u64>,
    preview_pending: bool,
    preview_snapshot_at: Option<String>,
) -> Result<serde_json::Value, String> {
    let (enabled, times) = crate::briefing::briefing_settings(&st.db);
    let technicians = st.db.briefing_technicians().map_err(|e| e.to_string())?;
    let history = st.db.briefing_history(50).map_err(|e| e.to_string())?;
    let (wa_status, qr_svg) = st.briefing_wa.snapshot();
    let hourly_snapshot = st.db.latest_briefing_hourly_snapshot().map(|s| {
        serde_json::json!({
            "date": s.date, "slot": s.slot,
            "captured_at": s.captured_at, "captured_unix": s.captured_unix,
        })
    });
    Ok(serde_json::json!({
        "ok": true,
        "enabled": enabled,
        "times": times,
        "time": times.first().cloned().unwrap_or_else(|| "07:00".into()),
        "hourly": crate::briefing::is_hourly_schedule(&times),
        "hourly_times": crate::briefing::hourly_times(),
        "hourly_snapshot": hourly_snapshot,
        "technicians": technicians,
        "wa_status": wa_status,
        "qr_svg": qr_svg,
        "preview": preview,
        // Umur pratinjau dari cache (null = belum pernah siap,
        // teksnya placeholder jujur) dan tanda refresh latar jalan.
        "preview_age_secs": preview_age_secs,
        "preview_pending": preview_pending,
        "preview_snapshot_at": preview_snapshot_at,
        "process_started_at": st.db.process_started_at(),
        "history": history,
    }))
}

async fn get_briefing(State(st): State<ApiState>) -> impl IntoResponse {
    let (preview, preview_age_secs, preview_pending, preview_snapshot_at) = briefing_preview_swr(&st).await;
    let st2 = st.clone();
    match run_blocking(move || {
        briefing_json(&st2, preview, preview_age_secs, preview_pending, preview_snapshot_at)
            .map_err(anyhow::Error::msg)
    })
    .await
    {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct BriefingSettingsReq {
    enabled: bool,
    #[serde(default)]
    times: Option<Vec<String>>,
    /// Bentuk lama satu jam, tetap diterima.
    #[serde(default)]
    time: Option<String>,
}

async fn save_briefing_settings(
    State(st): State<ApiState>,
    Json(req): Json<BriefingSettingsReq>,
) -> impl IntoResponse {
    let raw_times = req.times.or_else(|| req.time.map(|t| vec![t])).unwrap_or_default();
    let times = match crate::briefing::normalize_times(&raw_times) {
        Ok(t) => t,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    let mut items = HashMap::new();
    items.insert("briefing_enabled".to_string(), if req.enabled { "true".into() } else { "false".into() });
    items.insert("briefing_times".to_string(), times.join(","));
    items.insert("briefing_time".to_string(), times.first().cloned().unwrap_or_default());
    if let Err(e) = st.db.save_settings(&items) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() })));
    }
    audit(&st, "briefing_settings", "", &format!(
        "Briefing {} jam {}", if req.enabled { "aktif" } else { "nonaktif" }, times.join(", ")));
    // Briefing diaktifkan = bot boleh mulai (agar QR/sesi siap sebelum jam kirim).
    if req.enabled {
        let wa = st.briefing_wa.clone();
        tokio::spawn(async move {
            if let Err(e) = wa.connect().await {
                tracing::warn!("Briefing WhatsApp gagal dimulai: {e}");
            }
        });
    }
    let (preview, preview_age_secs, preview_pending, preview_snapshot_at) = briefing_preview_swr(&st).await;
    let st2 = st.clone();
    match run_blocking(move || {
        briefing_json(&st2, preview, preview_age_secs, preview_pending, preview_snapshot_at)
            .map_err(anyhow::Error::msg)
    })
    .await
    {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct BriefingTechnicianReq {
    name: String,
    /// Jabatan bebas, mis. "Teknisi Lapangan" / "Admin" / "Owner".
    #[serde(default)]
    role: String,
    phone: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn add_briefing_technician(
    State(st): State<ApiState>,
    Json(req): Json<BriefingTechnicianReq>,
) -> impl IntoResponse {
    let name: String = req.name.trim().chars().take(80).collect();
    if name.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nama teknisi wajib diisi" })));
    }
    let phone = match crate::briefing::normalize_phone(&req.phone) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    let role: String = req.role.trim().chars().take(60).collect();
    match st.db.add_briefing_technician(&name, &role, &phone, req.enabled) {
        Ok(Some(tech)) => {
            audit(&st, "briefing_technician_add", &phone, &format!("Penerima briefing {name} ({role}) ditambah"));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "technician": tech })))
        }
        Ok(None) => (StatusCode::CONFLICT, Json(serde_json::json!({
            "ok": false, "error": "Nomor ini sudah terdaftar sebagai teknisi briefing"
        }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn delete_briefing_technician(
    State(st): State<ApiState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match st.db.delete_briefing_technician(id) {
        Ok(true) => {
            audit(&st, "briefing_technician_delete", &id.to_string(), "Teknisi briefing dihapus");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Ok(false) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Teknisi tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn briefing_wa_connect(State(st): State<ApiState>) -> impl IntoResponse {
    match st.briefing_wa.connect().await {
        Ok(()) => {
            audit(&st, "briefing_wa_connect", "", "Hubungkan WhatsApp briefing");
            let (wa_status, qr_svg) = st.briefing_wa.snapshot();
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "wa_status": wa_status, "qr_svg": qr_svg })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

async fn briefing_wa_disconnect(State(st): State<ApiState>) -> impl IntoResponse {
    match st.briefing_wa.disconnect().await {
        Ok(()) => {
            audit(&st, "briefing_wa_disconnect", "", "Putuskan WhatsApp briefing, sesi dihapus");
            let (wa_status, qr_svg) = st.briefing_wa.snapshot();
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "wa_status": wa_status, "qr_svg": qr_svg })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize)]
struct BriefingTestReq { phone: String }

async fn briefing_test(
    State(st): State<ApiState>,
    Json(req): Json<BriefingTestReq>,
) -> impl IntoResponse {
    let phone = match crate::briefing::normalize_phone(&req.phone) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    let name = st.db.briefing_technicians().unwrap_or_default()
        .into_iter().find(|t| t.phone == phone).map(|t| t.name).unwrap_or_default();
    let now = crate::briefing::wib_now();
    let log_id = match st.db.claim_briefing_log(&now.date, &now.hhmm, &phone, &name, "test") {
        Ok(Some(id)) => id,
        _ => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": "Gagal mencatat riwayat tes" }))),
    };
    if !st.briefing_wa.is_connected() {
        let _ = st.db.finish_briefing_log(log_id, "gagal", "WhatsApp belum terhubung");
        return (StatusCode::CONFLICT, Json(serde_json::json!({
            "ok": false,
            "error": "WhatsApp belum terhubung. Hubungkan dulu lalu scan QR di HP."
        })));
    }
    let preview = match crate::briefing::current_report(&st.db, &now) {
        Ok(message) => message,
        Err(e) => {
            let _ = st.db.finish_briefing_log(log_id, "gagal", &e);
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e })));
        }
    };
    match st.briefing_wa.send_text(&phone, &preview).await {
        Ok(()) => {
            let _ = st.db.finish_briefing_log(log_id, "terkirim", "");
            audit(&st, "briefing_test", &phone, "Tes briefing terkirim");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "preview": preview })))
        }
        Err(e) => {
            let _ = st.db.finish_briefing_log(log_id, "gagal", &e);
            audit(&st, "briefing_test", &phone, &format!("Tes briefing gagal: {e}"));
            (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "ok": false, "error": e })))
        }
    }
}

#[derive(Deserialize)]
struct BulkPreviewReq { target: Option<String> }

async fn bulk_preview(State(st): State<ApiState>, Json(req): Json<BulkPreviewReq>) -> impl IntoResponse {
    let target = req.target.unwrap_or_else(|| "online".into());
    if !matches!(target.as_str(), "online" | "all") {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Target harus online/all" })));
    }
    let db = st.db.clone();
    let result = run_blocking(move || {
        let stats = db.stats()?;
        let query = DeviceListQuery { status: if target == "online" { Some("online".into()) } else { None }, page: Some(1), limit: Some(10), ..Default::default() };
        let page = db.list_devices_page(&query)?;
        let sample: Vec<_> = page.page.items.iter().map(|d| serde_json::json!({
            "pppoe": d.pppoe_username, "serial": d.serial_number, "model": d.model_name,
        })).collect();
        Ok::<_, anyhow::Error>(serde_json::json!({
            "ok": true, "target": target,
            "count": if target == "online" { stats.online_devices } else { stats.total_devices },
            "total": stats.total_devices, "online": stats.online_devices, "sample": sample,
        }))
    }).await;
    match result {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

pub(crate) fn redact_task_payload(payload: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(payload) else {
        // Payload bukan JSON tidak boleh bocor mentah (bisa memuat secret).
        return "[payload tidak terbaca]".to_string();
    };
    fn walk(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(map) => {
                let sensitive_name = map.get("name").and_then(|n| n.as_str()).map(|n| {
                    let low = n.to_lowercase();
                    low.contains("password") || low.contains("keypassphrase") || low.contains("presharedkey") || low.contains("wpakey") || low.contains("sharedsecret") || low.contains("authkey")
                }).unwrap_or(false);
                for (k, val) in map.iter_mut() {
                    let low = k.to_lowercase();
                    if sensitive_name && k == "value" || low.contains("password") || low.contains("keypassphrase")
                        || low.contains("presharedkey") || low.contains("secret") || low.contains("token")
                        || low.contains("community") || low.contains("authkey") || low.contains("wpakey") {
                        *val = serde_json::Value::String("••••••".into());
                    } else { walk(val); }
                }
            }
            serde_json::Value::Array(arr) => arr.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v.to_string()
}

/// Password WiFi saja yang boleh dibuka admin lewat tombol Lihat di
/// detail modem. Semua secret lain tetap tersamar untuk semua role,
/// dan password WiFi tetap tersamar untuk teknisi/viewer.
fn mask_param_value(path: &str, value: &str, is_admin: bool) -> String {
    let low = path.to_lowercase();
    let sensitive = low.contains("password") || low.contains("keypassphrase")
        || low.contains("presharedkey") || low.contains("wpakey")
        || low.contains("sharedsecret") || low.contains("authkey");
    let wlan_password = low.contains("wlanconfiguration")
        && (low.contains("keypassphrase") || low.contains("presharedkey")
            || low.contains("wpakey") || low.contains("wpapassphrase"));
    if sensitive && !value.is_empty() && !(is_admin && wlan_password) {
        "••••••".to_string()
    } else {
        value.to_string()
    }
}

fn sanitize_device(mut d: crate::db::DeviceRecord) -> crate::db::DeviceRecord {
    d.connection_request_pass.clear();
    d.wlan_password.clear();
    if let Some(pos) = d.connection_request_url.find('?') { d.connection_request_url.truncate(pos); }
    d
}

async fn require_admin_auth(
    State(st): State<ApiState>,
    req: Request,
    next: Next,
) -> impl IntoResponse {
    let path = req.uri().path();
    let is_public_logo = path == "/api/logo" && req.method() == axum::http::Method::GET;
    let is_protected_api = path.starts_with("/api/")
        && path != "/api/health"
        && !is_public_logo
        && !path.starts_with("/api/auth/");

    if is_protected_api && req.method() != axum::http::Method::GET {
        if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
            let origin_host = origin.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
            if !host.is_empty() && origin_host != host {
                return (StatusCode::FORBIDDEN, Json(serde_json::json!({ "ok": false, "error": "Origin tidak cocok" }))).into_response();
            }
        }
    }

    let mut actor = ("admin".to_string(), "admin".to_string());
    if is_protected_api {
        let s = st.db.get_all_settings().unwrap_or_default();
        // Fail-closed: setting hilang/rusak berarti login wajib.
        if s.get("auth_enabled").map(|v| v != "false").unwrap_or(true) {
            match session_info(&st, req.headers()) {
                Some(info) => {
                    if !role_allowed(&info.role, req.method(), path) {
                        return (StatusCode::FORBIDDEN, Json(serde_json::json!({
                            "ok": false, "error": "Role Anda tidak berhak melakukan aksi ini"
                        }))).into_response();
                    }
                    actor = (info.username, info.role);
                }
                None => {
                    return (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({ "ok": false, "error": "Unauthorized — silakan login terlebih dahulu" })),
                    ).into_response();
                }
            }
        }
    }
    let mut response = CURRENT_ACTOR.scope(actor, next.run(req)).await.into_response();
    response.headers_mut().insert(
        "x-app-version",
        env!("CARGO_PKG_VERSION").parse().unwrap(),
    );
    response
}

async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(err)) => Err(err.to_string()),
        Err(err) => Err(format!("database worker error: {err}")),
    }
}

fn csv_cell(v: &str) -> String {
    let formula = v.starts_with(['=', '@']) || ((v.starts_with('+') || v.starts_with('-')) && v[1..].chars().next().map(|c| !c.is_ascii_digit()).unwrap_or(false));
    let safe = if formula { format!("'{v}") } else { v.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

async fn export_devices_csv(State(st): State<ApiState>, Query(q): Query<DeviceListQuery>) -> impl IntoResponse {
    let db = st.db.clone();
    let mut query = q;
    query.page = Some(1);
    query.limit = Some(200);
    // Export semua yang cocok filter dengan paging internal 200.
    let result = run_blocking(move || -> anyhow::Result<String> {
        let mut out = String::from("pppoe,serial,model,manufacturer,profile,status,last_inform,rx_dbm,tx_dbm,temperature,ssid_semua,ip,vlan,tags\r\n");
        loop {
            let page = db.list_devices_page(&query)?;
            let total_pages = page.page.total_pages;
            for d in &page.page.items {
                let status = if d.online_state.is_empty() { "offline" } else { d.online_state.as_str() };
                let row = [
                    d.pppoe_username.clone(), d.serial_number.clone(), d.model_name.clone(), d.manufacturer.clone(),
                    d.vendor_profile.clone(), status.to_string(), d.last_inform.clone(),
                    d.rx_power.map(|v| format!("{v:.2}")).unwrap_or_default(),
                    d.tx_power.map(|v| format!("{v:.2}")).unwrap_or_default(),
                    d.temperature.map(|v| format!("{v:.1}")).unwrap_or_default(),
                    if d.wlan_ssids.is_empty() { d.wlan_ssid.clone() } else { d.wlan_ssids.join(" | ") },
                    if d.pppoe_ip.is_empty() { d.ip_address.clone() } else { d.pppoe_ip.clone() },
                    d.vlan_id.clone(), d.tags.join("|"),
                ];
                out.push_str(&row.iter().map(|v| csv_cell(v)).collect::<Vec<_>>().join(","));
                out.push_str("\r\n");
            }
            if query.page.unwrap_or(1) >= total_pages.max(1) { break; }
            query.page = Some(query.page.unwrap_or(1) + 1);
        }
        Ok(out)
    }).await;
    match result {
        Ok(csv) => {
            audit(&st, "export_devices_csv", "", "");
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "text/csv; charset=utf-8".parse().unwrap());
            h.insert(header::CONTENT_DISPOSITION, "attachment; filename=\"gobesnet-acs-devices.csv\"".parse().unwrap());
            (StatusCode::OK, h, csv).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

async fn get_rx_history(State(st): State<ApiState>, Path(id): Path<String>, Query(q): Query<PaginationQuery>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.list_rx_history(&id, q.limit)).await {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "items": items }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))),
    }
}

async fn list_audit_log(State(st): State<ApiState>, Query(q): Query<PaginationQuery>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.list_audit_log_page(q.page, q.limit)).await {
        Ok(page) => (StatusCode::OK, Json(serde_json::to_value(page).unwrap())),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))),
    }
}

async fn download_backup(State(st): State<ApiState>) -> impl IntoResponse {
    let dest = std::env::temp_dir().join(format!("gobesnet-acs-backup-{}.db", uuid::Uuid::new_v4()));
    let dest_str = dest.to_string_lossy().to_string();
    let db = st.db.clone();
    let made = run_blocking(move || db.backup_database(&dest_str).map(|_| dest_str)).await;
    match made {
        Ok(path) => match tokio::fs::read(&path).await {
            Ok(bytes) => {
                let _ = tokio::fs::remove_file(&path).await;
                audit(&st, "download_backup", "", &format!("{} byte", bytes.len()));
                let mut h = HeaderMap::new();
                h.insert(header::CONTENT_TYPE, "application/vnd.sqlite3".parse().unwrap());
                h.insert(header::CONTENT_DISPOSITION, "attachment; filename=\"gobesnet-acs-backup.db\"".parse().unwrap());
                (StatusCode::OK, h, bytes).into_response()
            }
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
        },
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "app": "rust-acs",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

#[derive(Deserialize, Default)]
struct SnapshotQuery {
    force: Option<String>,
}

fn force_requested(q: &SnapshotQuery) -> bool {
    matches!(q.force.as_deref().map(str::trim),
        Some("1") | Some("true") | Some("yes"))
}

/// Ringkasan Dasbor dari snapshot kanonis yang sama dengan
/// Pusat/TV/Cindy/Briefing (dashboard tertanam di snapshot):
/// generated_at dan antrean persis sama antarhalaman. ?force=1
/// (Muat ulang) memaksa hitung segar atau jujur belum selesai.
async fn get_stats(
    State(st): State<ApiState>,
    Query(q): Query<SnapshotQuery>,
) -> impl IntoResponse {
    let snapshot = if force_requested(&q) {
        insights_force_refresh(&st, "admin", None, Duration::from_secs(25)).await
    } else {
        insights_cached(&st, "admin", None, Duration::from_secs(10)).await
    };
    match snapshot {
        Ok(snapshot) => {
            let mut dashboard = snapshot["dashboard"].clone();
            if dashboard.is_null() {
                // Snapshot lama tanpa dashboard tertanam: hitung
                // stats segar dengan cap waktunya sendiri (jujur).
                let db = st.db.clone();
                match run_blocking(move || -> anyhow::Result<serde_json::Value> {
                    let mut stats = db.stats()?;
                    stats.critical_devices = stats.critical_devices
                        .into_iter().map(sanitize_device).collect();
                    let mut v = serde_json::to_value(&stats)
                        .unwrap_or(serde_json::Value::Null);
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("generated_at".into(),
                            serde_json::json!(crate::db::now_rfc3339()));
                    }
                    Ok(v)
                }).await {
                    Ok(v) => (StatusCode::OK, Json(v)).into_response(),
                    Err(e) => (StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e }))).into_response(),
                }
            } else {
                if let Some(obj) = dashboard.as_object_mut() {
                    obj.insert("generated_at".into(),
                        snapshot["generated_at"].clone());
                    obj.insert("snapshot_age_secs".into(),
                        snapshot["snapshot_age_secs"].clone());
                    obj.insert("snapshot_refreshing".into(),
                        snapshot["snapshot_refreshing"].clone());
                    obj.insert("snapshot_stale".into(),
                        snapshot["snapshot_stale"].clone());
                    for key in ["snapshot_generated_at", "computed_at",
                                "snapshot_freshness",
                                "snapshot_freshness_label",
                                "snapshot_last_error",
                                "snapshot_refresh_error",
                                "snapshot_compute_ms",
                                "snapshot_timed_out",
                                "process_started_at"] {
                        if !snapshot[key].is_null() {
                            obj.insert(key.into(), snapshot[key].clone());
                        }
                    }
                    if !snapshot["snapshot_force_timed_out"].is_null() {
                        obj.insert("snapshot_force_timed_out".into(),
                            snapshot["snapshot_force_timed_out"].clone());
                    }
                    // Antrean persis dari summary snapshot yang sama.
                    for key in ["pending_tasks", "running_tasks",
                                "failed_tasks", "queue_tasks"] {
                        if !snapshot["summary"][key].is_null() {
                            obj.insert(key.into(),
                                snapshot["summary"][key].clone());
                        }
                    }
                }
                (StatusCode::OK, Json(dashboard)).into_response()
            }
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e })),
        ).into_response(),
    }
}

/// Pusat Kendali + Mode TV NOC. Boleh dibaca semua role yang sudah login;
/// bagian sensitif (audit, cek keamanan, status cadangan) disaring
/// per role dari snapshot kanonis. ?force=1 memaksa hitung segar.
async fn get_insights(
    State(st): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<SnapshotQuery>,
) -> impl IntoResponse {
    let (_actor, role) = current_actor();
    let https = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"));
    let result = if force_requested(&q) {
        insights_force_refresh(&st, &role, https, Duration::from_secs(25)).await
    } else {
        insights_cached(&st, &role, https, Duration::from_secs(10)).await
    };
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn list_profiles(State(st): State<ApiState>) -> impl IntoResponse {
    Json(st.vendor.list_profiles())
}

async fn create_profile(
    State(st): State<ApiState>,
    Json(profile): Json<VendorProfile>,
) -> (StatusCode, Json<serde_json::Value>) {
    match st.vendor.create_profile(profile) {
        Ok(profile) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "profile": profile })),
        ),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": error })),
        ),
    }
}

async fn update_profile(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(profile): Json<VendorProfile>,
) -> (StatusCode, Json<serde_json::Value>) {
    match st.vendor.update_profile(&id, profile) {
        Ok(profile) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "profile": profile })),
        ),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": error })),
        ),
    }
}

async fn delete_profile(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> (StatusCode, Json<serde_json::Value>) {
    match st.vendor.delete_profile(&id) {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true })),
        ),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": error })),
        ),
    }
}

async fn list_devices(
    State(st): State<ApiState>,
    Query(q): Query<DeviceListQuery>,
) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mut page = db.list_devices_page(&q)?;
        // Perbandingan RX modem vs OLT per item (kontrak rx_compare).
        let compares = db.rx_compare_bulk_devices(&page.page.items)?;
        page.page.items = page.page.items.into_iter().map(sanitize_device).collect();
        let mut value = serde_json::to_value(page).unwrap();
        if let Some(items) = value.get_mut("items").and_then(|v| v.as_array_mut()) {
            for item in items.iter_mut() {
                let compare = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .and_then(|id| compares.get(id));
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("ambiguous".into(),
                        serde_json::json!(compare.map(|c| c.ambiguous).unwrap_or(false)));
                    obj.insert("ambiguous_label".into(),
                        serde_json::json!(compare.map(|c| c.ambiguous_label.clone()).unwrap_or_default()));
                    obj.insert("needs_check".into(),
                        serde_json::json!(compare.map(|c| c.needs_check).unwrap_or(false)));
                    obj.insert("needs_check_reason".into(),
                        serde_json::json!(compare.and_then(|c| c.needs_check_reason.clone())));
                    obj.insert("rx_compare".into(), serde_json::json!(compare));
                }
            }
        }
        Ok(value)
    }).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

async fn get_device_detail(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = st.db.clone();
    let vendor = st.vendor.clone();
    let device_id = id.clone();
    // CURRENT_ACTOR tidak ikut ke spawn_blocking: tangkap role di sini.
    let is_admin = current_actor().1 == "admin";
    let result = run_blocking(move || -> anyhow::Result<Option<serde_json::Value>> {
        let Some(dev) = db.get_device(&device_id)? else {
            return Ok(None);
        };
        let params = db.get_device_params_list(&device_id)?;
        let mut tasks = db.list_tasks(Some(&device_id))?;
        for t in &mut tasks { t.payload = redact_task_payload(&t.payload); }
        let thresholds = db.get_rx_thresholds()?;
        let profile = vendor.profile_for_device(&dev.oui, &dev.manufacturer, &dev.model_name);
        // Kamus parameter: label + nilai tampil ternormalisasi
        // (RX mentah 19 tampil -27,21 dBm, bukan 19), password
        // tersamar. Nilai mentah tidak dikirim untuk parameter
        // optik/voltase/suhu/uptime agar permukaan biasa tidak
        // menampilkan angka tanpa skala.
        let params_map: std::collections::HashMap<String, String> = params.iter()
            .map(|pr| (pr.path.clone(), pr.value.clone())).collect();
        let param_summary = crate::vendor::parameter_summary(&params_map);
        let params: Vec<serde_json::Value> = params.into_iter().map(|pr| {
            let (label, display, unit) =
                crate::vendor::parameter_display(&pr.path, &pr.value);
            let masked = mask_param_value(&pr.path, &pr.value, is_admin);
            // Admin boleh melihat password WiFi lewat tombol Lihat
            // (keputusan lama); selain itu nilai tampil kamus.
            let low = pr.path.to_lowercase();
            let wifi_password_admin = is_admin
                && low.contains("wlanconfiguration")
                && (low.contains("keypassphrase") || low.contains("presharedkey")
                    || low.contains("wpakey") || low.contains("wpapassphrase"));
            let value = if masked != pr.value || wifi_password_admin {
                masked.clone()
            } else if display.is_some() {
                display.clone().unwrap_or_default()
            } else {
                // Belum terbaca/tidak masuk akal: jujur kosong,
                // bukan mentah tanpa skala.
                String::new()
            };
            serde_json::json!({
                "path": pr.path,
                "value": value,
                "label": label,
                "display_value": display,
                "unit": unit,
                "known": display.is_some(),
                "param_type": pr.param_type,
                "updated_at": pr.updated_at,
            })
        }).collect();
        let note = db.device_note(&device_id)?;
        // Nama ONU OLT vs PPPoE modem ini: beda = peringatan jujur di UI,
        // jangan ditampilkan seolah sama (mis. MDM6-UKUN-AP vs MDM1-UKUN-AP).
        let rx_compare = db.rx_compare_for_device(&dev)?;
        let olt = db.olt_for_device_full(&dev)?.map(|o| {
            let mismatch = crate::db::onu_name_mismatch(&o.name, &dev.pppoe_username, &dev.serial_number, &dev.wan_mac, &o.mac);
            let warning = crate::db::onu_name_warning(&o.name, &dev.pppoe_username, mismatch);
            let mut v = serde_json::to_value(&o).unwrap_or(serde_json::Value::Null);
            if let Some(obj) = v.as_object_mut() {
                obj.insert("name_mismatch".into(), serde_json::json!(mismatch));
                obj.insert("name_warning".into(), serde_json::json!(warning));
                obj.insert("ambiguous".into(), serde_json::json!(rx_compare.ambiguous));
                obj.insert("ambiguous_label".into(),
                    serde_json::json!(crate::db::ambiguous_label(rx_compare.ambiguous)));
                obj.insert("needs_check".into(), serde_json::json!(rx_compare.needs_check));
                obj.insert("needs_check_reason".into(),
                    serde_json::json!(rx_compare.needs_check_reason));
            }
            v
        });
        let odp = db.device_odp(&device_id)?;
        let status_history = db.status_history(&device_id, Some(30))?;
        // Tab INFO satu objek backend (tanpa dobel hitung di
        // frontend): last inform, online, serial, PPPoE, IP WAN,
        // RX dua sumber, uptime, suhu, voltase, client, SSID
        // utama/5 GHz, pelanggan/ODP/catatan.
        let mut info = serde_json::json!({
            "last_inform": dev.last_inform,
            "online": dev.online,
            "serial_number": dev.serial_number,
            "model_name": dev.model_name,
            "manufacturer": dev.manufacturer,
            "software_version": dev.software_version,
            "hardware_version": dev.hardware_version,
            "pppoe_username": dev.pppoe_username,
            "ip_wan": if !dev.pppoe_ip.trim().is_empty() {
                dev.pppoe_ip.clone()
            } else {
                dev.ip_address.clone()
            },
            "wan_mac": dev.wan_mac,
            "vlan_id": dev.vlan_id,
            "rx_modem_dbm": rx_compare.modem_rx,
            "rx_modem_at": rx_compare.modem_at,
            "rx_olt_dbm": rx_compare.olt_rx,
            "rx_olt_at": rx_compare.olt_at,
            "rx_diff_db": rx_compare.diff_db,
            "ambiguous": rx_compare.ambiguous,
            "ambiguous_label": rx_compare.ambiguous_label,
            "needs_check": rx_compare.needs_check,
            "needs_check_reason": rx_compare.needs_check_reason,
            "temperature_c": param_summary["temperature_c"].clone()
                .as_f64().or(dev.temperature),
            "supply_voltage_v": param_summary["supply_voltage_v"],
            "bias_current_ma": param_summary["bias_current_ma"],
            "pon_uptime_secs": param_summary["pon_uptime_secs"],
            "pon_uptime_label": param_summary["pon_uptime_label"],
            "pppoe_uptime_secs": param_summary["pppoe_uptime_secs"],
            "pppoe_uptime_label": param_summary["pppoe_uptime_label"],
            "device_uptime_secs": param_summary["device_uptime_secs"].as_i64()
                .or(if dev.uptime_seconds > 0 { Some(dev.uptime_seconds) } else { None }),
            "device_uptime_label": param_summary["device_uptime_label"].clone()
                .as_str().map(|s| s.to_string())
                .or_else(|| crate::vendor::human_duration(dev.uptime_seconds)),
            "total_clients": param_summary["total_clients"].clone()
                .as_i64().or(if dev.active_devices > 0 {
                    Some(dev.active_devices)
                } else { None }),
            "ssid_main": param_summary["ssid_main"].clone().as_str()
                .map(|s| s.to_string())
                .or(if dev.wlan_ssid.trim().is_empty() {
                    None
                } else {
                    Some(dev.wlan_ssid.clone())
                }),
            "ssid_5ghz": param_summary["ssid_5ghz"],
            "ssid_24ghz": param_summary["ssid_24ghz"],
            "wlan_ssids": dev.wlan_ssids,
            "customer": dev.pppoe_username,
            "odp_name": odp.odp_name,
            "odp_distance_m": odp.odp_distance_m,
            "note": note,
        });
        if let Some(obj) = info.as_object_mut() {
            obj.insert("online_state".into(), serde_json::json!(dev.online_state));
            obj.insert("online_label".into(), serde_json::json!(dev.online_label));
            obj.insert("online_reason".into(), serde_json::json!(dev.online_reason));
            obj.insert("online_evidence".into(), serde_json::json!(dev.online_evidence));
        }
        Ok(Some(serde_json::json!({
            "device": sanitize_device(dev),
            "info": info,
            "parameter_summary": param_summary,
            "rx_compare": rx_compare,
            "note": note, "olt": olt, "odp": odp, "status_history": status_history,
            "parameters": params,
            "tasks": tasks,
            "thresholds": thresholds,
            "profile": profile
        })))
    })
    .await;

    match result {
        Ok(Some(value)) => (StatusCode::OK, Json(value)),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Modem tidak ditemukan" })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}


#[derive(Deserialize)]
struct NoteReq { note: String }
async fn save_device_note(State(st): State<ApiState>, Path(id): Path<String>, Json(req): Json<NoteReq>) -> impl IntoResponse {
    match st.db.get_device(&id) {
        Ok(Some(_)) => {}
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
    if req.note.chars().count() > 2000 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Catatan maksimal 2000 karakter" })));
    }
    match st.db.save_device_note(&id, req.note.trim()) {
        Ok(()) => { audit(&st, "device_note", &id, "Catatan teknisi diperbarui"); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

#[derive(Deserialize)]
struct UserReq {
    username: String,
    #[serde(default)] display_name: String,
    #[serde(default)] title: String,
    role: String,
    #[serde(default)] password: String,
    #[serde(default = "default_true")] enabled: bool,
}
#[derive(Deserialize)]
struct DeleteUserQuery { #[serde(default)] username: String }

fn main_admin_name(st: &ApiState) -> Result<String, String> {
    let settings = st.db.get_all_settings().map_err(|e| e.to_string())?;
    Ok(settings.get("admin_user").map(|v| v.trim()).filter(|v| !v.is_empty()).unwrap_or("admin").to_string())
}
fn role_label(role: &str) -> &str {
    match role { "admin" => "Admin", "teknisi" => "Teknisi", "viewer" => "Hanya lihat", _ => role }
}
async fn list_users(State(st): State<ApiState>) -> impl IntoResponse {
    let main_admin = match main_admin_name(&st) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    match st.db.list_panel_users() {
        Ok(users) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "main_admin": main_admin,
            "items": users.iter().map(|u| serde_json::json!({"username":u.username,"display_name":u.display_name,"title":u.title,"role":u.role,"enabled":u.enabled,"created_at":u.created_at,"updated_at":u.updated_at})).collect::<Vec<_>>() }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn save_user(State(st): State<ApiState>, Json(req): Json<UserReq>) -> impl IntoResponse {
    let username = req.username.trim().to_string();
    let display_name = req.display_name.trim().to_string();
    let title = req.title.trim().to_string();
    let main_admin = match main_admin_name(&st) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    if username.eq_ignore_ascii_case(&main_admin) {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Username itu dipakai admin utama (Pengaturan Identitas); admin utama tidak diedit dari daftar pengguna tambahan" })));
    }
    if !matches!(req.role.as_str(), "admin" | "teknisi" | "viewer") {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Hak akses harus Admin, Teknisi, atau Hanya lihat" })));
    }
    for (label, value) in [("Nama orang", &display_name), ("Jabatan", &title)] {
        if value.chars().count() > 64 || value.chars().any(|c| c.is_control()) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("{label} maksimal 64 karakter") })));
        }
    }
    let existing = match st.db.panel_user(&username) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    // Username baru dibatasi rapi; username lama yang sudah ada (mis.
    // berkarakter khusus dari versi lama) tetap boleh diedit nama/jabatan/
    // hak aksesnya, tidak dikunci oleh aturan username baru.
    if existing.is_none()
        && (username.len() < 3 || username.len() > 32 || !username.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.'|'_'|'-'))) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Username (untuk login) 3-32 karakter: huruf, angka, titik, garis bawah, strip" })));
    }
    if existing.is_none() && req.password.len() < 8 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Password pengguna baru minimal 8 karakter" })));
    }
    if !req.password.is_empty() && req.password.len() < 8 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Password minimal 8 karakter" })));
    }
    match st.db.upsert_panel_user(&username, &display_name, &title, &req.role, if req.password.is_empty() { None } else { Some(&req.password) }, req.enabled) {
        Ok(false) => (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Pengguna tidak ditemukan; isi password untuk membuat pengguna baru" }))),
        Ok(true) => {
            // Sesi user ini dicabut agar role/password baru berlaku seketika.
            st.auth_tokens.lock().unwrap().retain(|_, info| !info.username.eq_ignore_ascii_case(&username));
            audit(&st, "save_user", &username, &format!(
                "Nama orang: {} · Jabatan: {} · Hak akses: {} · Status: {}",
                if display_name.is_empty() { "-" } else { &display_name },
                if title.is_empty() { "-" } else { &title },
                role_label(&req.role),
                if req.enabled { "Aktif" } else { "Nonaktif" }));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn delete_user(State(st): State<ApiState>, Path(username): Path<String>) -> impl IntoResponse {
    delete_user_inner(&st, &username)
}
async fn delete_user_query(State(st): State<ApiState>, Query(q): Query<DeleteUserQuery>) -> impl IntoResponse {
    delete_user_inner(&st, &q.username)
}
fn delete_user_inner(st: &ApiState, raw_username: &str) -> (StatusCode, Json<serde_json::Value>) {
    let username = raw_username.trim();
    if username.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Username pengguna yang akan dihapus kosong" })));
    }
    let main_admin = match main_admin_name(st) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    // Admin utama (dari Pengaturan Identitas) tidak pernah bisa dihapus,
    // termasuk bila ada baris lama panel_users bernama sama yang tertutup
    // admin utama: baris itu tampil sebagai baris admin utama terlindungi.
    if username.eq_ignore_ascii_case(&main_admin) {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Admin utama tidak bisa dihapus" })));
    }
    let (actor, _) = current_actor();
    if actor.eq_ignore_ascii_case(username) {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Tidak bisa menghapus pengguna sendiri yang sedang login" })));
    }
    let existing = match st.db.panel_user(username) {
        Ok(Some(u)) => u,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": format!("Pengguna {username} tidak ditemukan (mungkin sudah terhapus)") }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    match st.db.delete_panel_user(&existing.username) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": format!("Pengguna {} tidak ditemukan (mungkin sudah terhapus)", existing.username) }))),
        Ok(_) => {
            // Sesi pengguna terhapus langsung dicabut: token lama tidak
            // bisa dipakai lagi dan login berikutnya pasti gagal.
            st.auth_tokens.lock().unwrap().retain(|_, info| !info.username.eq_ignore_ascii_case(&existing.username));
            audit(st, "delete_user", &existing.username, &format!(
                "Nama orang: {} · Jabatan: {} · Hak akses: {} · Status: {}",
                if existing.display_name.is_empty() { "-" } else { &existing.display_name },
                if existing.title.is_empty() { "-" } else { &existing.title },
                role_label(&existing.role),
                if existing.enabled { "Aktif" } else { "Nonaktif" }));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "username": existing.username })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
// ---------- Multi-OLT (0.2.0) ----------
// Community tidak pernah keluar lewat API: olt_json memetakan manual dan
// hanya menyertakan community_set. Audit CRUD/poll juga tanpa community.

#[derive(Deserialize, Default)]
struct OltListQuery { olt_id: Option<String>, q: Option<String> }

fn parse_olt_id(raw: &Option<String>) -> Result<Option<i64>, String> {
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => v.parse::<i64>().ok().filter(|id| *id > 0)
            .map(Some).ok_or_else(|| "olt_id tidak valid".to_string()),
    }
}

/// Patokan kapasitas EPON 1:64 per PON (sama dengan Pusat Kendali).
const PON_CAPACITY: i64 = 64;

/// Skor kondisi PON 0-100, rumus yang sama dijelaskan di UI SmartOLT:
/// 70% porsi modem online + 30% porsi modem online yang sinyalnya
/// tidak lemah. Kapasitas membatasi skor: PON hampir penuh (>=90%
/// kapasitas) maks 89 dan PON penuh/lebih (>=100%) maks 74, jadi PON
/// penuh tidak pernah tampil 100/"Baik" walau semua modem online.
fn pon_health_score(total: usize, online: usize, online_weak: usize, capacity: i64) -> Option<i64> {
    if total == 0 { return None; }
    let total_f = total as f64;
    let base = (online as f64 / total_f) * 70.0
        + ((online.saturating_sub(online_weak)) as f64 / total_f) * 30.0;
    let cap = if capacity > 0 && total as i64 >= capacity {
        74.0
    } else if capacity > 0 && (total as i64) * 100 >= capacity * 90 {
        89.0
    } else {
        100.0
    };
    Some(base.min(cap).round() as i64)
}

fn pon_summary(olt: &OltRecord, onus: &[OltOnuRecord]) -> Vec<serde_json::Value> {
    let is_weak = |o: &OltOnuRecord| o.rx_power.map(|rx| rx <= olt.rx_weak_threshold).unwrap_or(false);
    (1..=4).map(|port| {
        let items: Vec<_> = onus.iter().filter(|o| o.pon_port == port).collect();
        let rxs: Vec<f64> = items.iter().filter_map(|o| o.rx_power).collect();
        let dists: Vec<i64> = items.iter().filter_map(|o| o.distance_m).collect();
        let weakest = items.iter().filter(|o| o.rx_power.is_some())
            .min_by(|a, b| a.rx_power.unwrap().partial_cmp(&b.rx_power.unwrap()).unwrap());
        let farthest = items.iter().filter(|o| o.distance_m.is_some()).max_by_key(|o| o.distance_m.unwrap());
        serde_json::json!({ "olt_id": olt.id, "olt_name": olt.name, "port": port, "total": items.len(),
            "online": items.iter().filter(|o| o.status == "online").count(),
            "offline": items.iter().filter(|o| o.status != "online").count(),
            "weak": items.iter().filter(|o| is_weak(o)).count(),
            "capacity": PON_CAPACITY,
            "capacity_percent": ((items.len() as f64 / PON_CAPACITY as f64) * 100.0).round() as i64,
            "health_score": pon_health_score(
                items.len(),
                items.iter().filter(|o| o.status == "online").count(),
                items.iter().filter(|o| o.status == "online" && is_weak(o)).count(),
                PON_CAPACITY),
            "avg_rx": if rxs.is_empty() { None } else { Some((rxs.iter().sum::<f64>() / rxs.len() as f64 * 100.0).round() / 100.0) },
            "avg_distance_m": if dists.is_empty() { None } else { Some(dists.iter().sum::<i64>() / dists.len() as i64) },
            "weakest_name": weakest.map(|o| o.name.clone()), "weakest_rx": weakest.and_then(|o| o.rx_power),
            "farthest_name": farthest.map(|o| o.name.clone()), "farthest_distance_m": farthest.and_then(|o| o.distance_m) })
    }).collect()
}

/// Representasi publik satu OLT + ringkasan ONU/PON miliknya.
fn olt_json(olt: &OltRecord, onus: &[OltOnuRecord]) -> serde_json::Value {
    let mine: Vec<OltOnuRecord> = onus.iter().filter(|o| o.olt_id == olt.id).cloned().collect();
    let cache_age_secs = crate::db::rfc3339_age_secs(&olt.last_success_at);
    serde_json::json!({
        "id": olt.id, "name": olt.name, "host": olt.host, "port": olt.port,
        "community_set": olt.community_set(), "profile": olt.profile,
        "polling_enabled": olt.polling_enabled, "poll_secs": crate::db::normalize_olt_poll_secs(olt.poll_secs),
        "rx_weak_threshold": olt.rx_weak_threshold,
        "last_poll_at": olt.last_poll_at, "last_success_at": olt.last_success_at,
        "last_error": olt.last_error, "created_at": olt.created_at, "updated_at": olt.updated_at,
        "cache_age_secs": cache_age_secs,
        "cache_stale": crate::db::olt_data_stale(cache_age_secs, olt.poll_secs),
        "polling_now": crate::olt::is_polling(olt.id),
        "total": mine.len(),
        "online": mine.iter().filter(|o| o.status == "online").count(),
        "offline": mine.iter().filter(|o| o.status != "online").count(),
        "weak": mine.iter().filter(|o| o.rx_power.map(|rx| rx <= olt.rx_weak_threshold).unwrap_or(false)).count(),
        "pon": pon_summary(olt, &mine),
    })
}

async fn list_olts(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || {
        let olts = db.list_olts()?;
        let onus = db.list_olt_onus(None)?;
        Ok::<_, anyhow::Error>(serde_json::json!({ "ok": true,
            "items": olts.iter().map(|o| olt_json(o, &onus)).collect::<Vec<_>>() }))
    }).await {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

fn default_olt_port() -> i64 { 161 }
fn default_olt_profile() -> String { "HSGQ_E04ID_50224".into() }
fn default_olt_poll_secs() -> i64 { 300 }

#[derive(Deserialize)]
struct OltReq {
    name: String,
    host: String,
    #[serde(default = "default_olt_port")] port: i64,
    #[serde(default)] community: Option<String>,
    #[serde(default = "default_olt_profile")] profile: String,
    #[serde(default)] polling_enabled: bool,
    #[serde(default = "default_olt_poll_secs")] poll_secs: i64,
    #[serde(default)] rx_weak_threshold: Option<f64>,
}

fn validate_olt_req(req: &OltReq, dashboard_weak_threshold: f64) -> Result<OltInput, String> {
    let name = req.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("Nama OLT wajib diisi (maks 80 karakter)".into());
    }
    let host = req.host.trim().to_string();
    if host.is_empty() || host.len() > 255
        || host.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\') {
        return Err("Host OLT tidak valid (IP/hostname tanpa spasi)".into());
    }
    if !(1..=65535).contains(&req.port) {
        return Err("Port SNMP harus 1-65535".into());
    }
    let community = req.community.clone().unwrap_or_default();
    if community.len() > 128 || community.chars().any(|c| c.is_control()) {
        return Err("Community SNMP tidak valid (maks 128 karakter)".into());
    }
    if !matches!(req.profile.as_str(), "HSGQ_E04ID_50224" | "generic") {
        return Err("Profil OLT harus HSGQ_E04ID_50224 atau generic".into());
    }
    // Jeda di luar 60-86400 di-clamp sama seperti di semua tempat
    // lain, bukan ditolak di sini tetapi di-clamp diam-diam di sana.
    let poll_secs = crate::db::normalize_olt_poll_secs(req.poll_secs);
    // Bawaan ambang lemah OLT baru = ambang lemah Dasbor (pengaturan
    // rx_good_threshold), supaya SmartOLT dan Dasbor selalu sama.
    let rx_weak_threshold = req.rx_weak_threshold.unwrap_or(dashboard_weak_threshold);
    if !rx_weak_threshold.is_finite() || !(-45.0..=0.0).contains(&rx_weak_threshold) {
        return Err("Ambang RX lemah harus antara -45 dan 0 dBm".into());
    }
    Ok(OltInput { name, host, port: req.port,
        community: if community.is_empty() { None } else { Some(community) },
        profile: req.profile.clone(), polling_enabled: req.polling_enabled,
        poll_secs, rx_weak_threshold })
}

fn olt_audit_detail(olt: &OltRecord) -> String {
    format!("{}:{} profil {} polling {} interval {} dtk ambang RX {} dBm",
        olt.host, olt.port, olt.profile,
        if olt.polling_enabled { "aktif" } else { "nonaktif" },
        crate::db::normalize_olt_poll_secs(olt.poll_secs), olt.rx_weak_threshold)
}

async fn create_olt(State(st): State<ApiState>, Json(req): Json<OltReq>) -> impl IntoResponse {
    let dashboard_weak = st.db.get_rx_thresholds().map(|t| t.good).unwrap_or(-24.0);
    let input = match validate_olt_req(&req, dashboard_weak) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    match st.db.create_olt(&input) {
        Ok(olt) => {
            audit(&st, "olt_create", &format!("{}:{}", olt.id, olt.name), &olt_audit_detail(&olt));
            (StatusCode::CREATED, Json(serde_json::json!({ "ok": true, "olt": olt_json(&olt, &[]) })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn update_olt(State(st): State<ApiState>, Path(id): Path<i64>, Json(req): Json<OltReq>) -> impl IntoResponse {
    let dashboard_weak = st.db.get_rx_thresholds().map(|t| t.good).unwrap_or(-24.0);
    let input = match validate_olt_req(&req, dashboard_weak) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    match st.db.update_olt(id, &input) {
        Ok(Some(olt)) => {
            audit(&st, "olt_update", &format!("{}:{}", olt.id, olt.name), &olt_audit_detail(&olt));
            match st.db.list_olt_onus(Some(id)) {
                Ok(onus) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "olt": olt_json(&olt, &onus) }))),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
            }
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "OLT tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn delete_olt(State(st): State<ApiState>, Path(id): Path<i64>) -> impl IntoResponse {
    let existing = match st.db.get_olt(id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    match st.db.delete_olt(id) {
        Ok(true) => {
            let name = existing.map(|o| o.name).unwrap_or_default();
            audit(&st, "olt_delete", &format!("{id}:{name}"), "OLT beserta cache ONU dan histori dihapus");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Ok(false) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "OLT tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn poll_olt_audited(st: &ApiState, olt_id: i64, action: &str) -> (StatusCode, Json<serde_json::Value>) {
    let olt = match st.db.get_olt(olt_id) {
        Ok(Some(o)) => o,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "OLT tidak ditemukan" }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let db = st.db.clone();
    match tokio::task::spawn_blocking(move || crate::olt::poll_olt(&db, olt_id)).await {
        Ok(Ok(count)) => {
            audit(st, action, &format!("{}:{}", olt.id, olt.name), &format!("{count} ONU terbaca"));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "count": count, "olt_id": olt.id, "olt_name": olt.name })))
        }
        Ok(Err(e)) => {
            audit(st, action, &format!("{}:{}", olt.id, olt.name), &format!("Gagal: {e}"));
            (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "ok": false, "error": e, "olt_id": olt.id, "olt_name": olt.name })))
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": "Polling OLT gagal dijalankan" }))),
    }
}

async fn poll_one_olt(State(st): State<ApiState>, Path(id): Path<i64>) -> impl IntoResponse {
    poll_olt_audited(&st, id, "olt_poll").await
}
async fn test_one_olt(State(st): State<ApiState>, Path(id): Path<i64>) -> impl IntoResponse {
    poll_olt_audited(&st, id, "olt_test").await
}

/// Refresh semua OLT berurutan; hasil per OLT selalu dikembalikan (HTTP 200)
/// agar kegagalan satu OLT tidak menyembunyikan keberhasilan OLT lain.
async fn poll_all_olts_now(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match tokio::task::spawn_blocking(move || crate::olt::poll_all_olts(&db)).await {
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
        Ok(Ok(results)) => {
            let mut total = 0usize;
            let mut items = Vec::new();
            for (olt, result) in &results {
                match result {
                    Ok(count) => {
                        total += count;
                        audit(&st, "olt_poll", &format!("{}:{}", olt.id, olt.name), &format!("{count} ONU terbaca (refresh semua)"));
                        items.push(serde_json::json!({ "olt_id": olt.id, "olt_name": olt.name, "ok": true, "count": count }));
                    }
                    Err(e) => {
                        audit(&st, "olt_poll", &format!("{}:{}", olt.id, olt.name), &format!("Gagal (refresh semua): {e}"));
                        items.push(serde_json::json!({ "olt_id": olt.id, "olt_name": olt.name, "ok": false, "error": e }));
                    }
                }
            }
            let all_ok = !results.is_empty() && results.iter().all(|(_, r)| r.is_ok());
            audit(&st, "olt_poll_all", "", &format!("{} OLT, {total} ONU terbaca", results.len()));
            (StatusCode::OK, Json(serde_json::json!({ "ok": all_ok, "count": total, "results": items,
                "error": if results.is_empty() { "Belum ada OLT. Tambah OLT dulu di menu SmartOLT.".to_string() }
                         else if all_ok { String::new() }
                         else { "Sebagian OLT gagal polling, lihat hasil per OLT.".to_string() } })))
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": "Polling OLT gagal dijalankan" }))),
    }
}

/// Route lama /api/olt/poll + /api/olt/test kini refresh semua OLT.
async fn poll_olt_now(State(st): State<ApiState>) -> impl IntoResponse {
    poll_all_olts_now(State(st)).await
}

/// Gabungan semua OLT; ?olt_id= membatasi ringkasan + daftar ONU ke satu OLT.
async fn get_olt(State(st): State<ApiState>, Query(q): Query<OltListQuery>) -> impl IntoResponse {
    let q_search = q.q.clone().unwrap_or_default();
    let filter = match parse_olt_id(&q.olt_id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    let db = st.db.clone();
    match run_blocking(move || -> anyhow::Result<Option<serde_json::Value>> {
        let all_olts = db.list_olts()?;
        let olts: Vec<OltRecord> = match filter {
            Some(id) => {
                let found: Vec<_> = all_olts.into_iter().filter(|o| o.id == id).collect();
                if found.is_empty() { return Ok(None); }
                found
            }
            None => all_olts,
        };
        let all_onus = db.list_olt_onus(filter)?;
        let search = q_search.clone();
        let tokens = crate::db::search_tokens(&search);
        let onus: Vec<OltOnuRecord> = if tokens.is_empty() {
            all_onus.clone()
        } else {
            let match_infos_all = db.olt_match_info_bulk(&all_onus)?;
            all_onus.iter().filter(|o| {
                let matched = match_infos_all.get(&(o.olt_id, o.idx.clone()));
                let mut fields = vec![
                    crate::db::search_norm_key(&o.name),
                    crate::db::search_norm_key(&o.mac),
                    crate::db::search_norm_key(&o.idx),
                    crate::db::search_norm_key(&o.olt_name),
                ];
                if let Some(m) = matched {
                    for key in ["pppoe_username", "odp_name", "id"] {
                        if let Some(v) = m.get(key).and_then(|v| v.as_str()) {
                            fields.push(crate::db::search_norm_key(v));
                        }
                    }
                }
                crate::db::search_fields_match(&fields, &tokens)
            }).cloned().collect()
        };
        let threshold_of = |olt_id: i64| olts.iter().find(|o| o.id == olt_id)
            .map(|o| o.rx_weak_threshold).unwrap_or(-24.0);
        let is_weak = |o: &OltOnuRecord| o.rx_power.map(|rx| rx <= threshold_of(o.olt_id)).unwrap_or(false);
        // Perbandingan RX modem vs OLT per ONU (kontrak rx_compare).
        let compares = db.rx_compare_bulk_onus(&onus)?;
        let match_infos = db.olt_match_info_bulk(&onus)?;
        let canonical = db.canonical_identity_snapshot()?;
        let canonical_by_onu: std::collections::HashMap<(i64, String), serde_json::Value> = canonical["items"].as_array()
            .into_iter().flatten().chain(canonical["onu_only"].as_array().into_iter().flatten())
            .filter_map(|item| Some(((item["olt_id"].as_i64()?, item["onu_idx"].as_str()?.to_string()), item.clone())))
            .collect();
        let mut items_json = Vec::new();
        for o in &onus {
            let matched = match_infos.get(&(o.olt_id, o.idx.clone()));
            items_json.push(serde_json::json!({
                "rx_compare": compares.get(&format!("{}:{}", o.olt_id, o.idx)),
                "olt_id": o.olt_id, "olt_name": o.olt_name,
                "idx": o.idx, "name": o.name, "mac": o.mac, "pon_port": o.pon_port,
                "status": o.status, "rx_power": o.rx_power, "tx_power": o.tx_power,
                "distance_m": o.distance_m, "last_seen": o.last_seen, "weak": is_weak(o),
                "weak_threshold": threshold_of(o.olt_id),
                "device_id": matched.as_ref().and_then(|m| m.get("id").cloned()).unwrap_or(serde_json::Value::Null),
                "pppoe_username": matched.as_ref().and_then(|m| m.get("pppoe_username").cloned()).unwrap_or(serde_json::Value::Null),
                "odp_name": matched.as_ref().and_then(|m| m.get("odp_name").cloned()).unwrap_or(serde_json::Value::Null),
                "odp_distance_m": matched.as_ref().and_then(|m| m.get("odp_distance_m").cloned()).unwrap_or(serde_json::Value::Null),
                "match_basis": matched.as_ref().and_then(|m| m.get("match_basis").cloned()).unwrap_or(serde_json::Value::Null),
                "ambiguous": matched.as_ref().and_then(|m| m.get("ambiguous").cloned())
                    .unwrap_or_else(|| compares.get(&format!("{}:{}", o.olt_id, o.idx))
                        .map(|c| serde_json::json!(c.ambiguous))
                        .unwrap_or(serde_json::json!(false))),
                "ambiguous_label": matched.as_ref().and_then(|m| m.get("ambiguous_label").cloned())
                    .unwrap_or_else(|| compares.get(&format!("{}:{}", o.olt_id, o.idx))
                        .map(|c| serde_json::json!(crate::db::ambiguous_label(c.ambiguous)))
                        .unwrap_or(serde_json::json!(""))),
                "needs_check": compares.get(&format!("{}:{}", o.olt_id, o.idx))
                    .map(|c| c.needs_check).unwrap_or(false),
                "needs_check_reason": compares.get(&format!("{}:{}", o.olt_id, o.idx))
                    .and_then(|c| c.needs_check_reason.clone()),
                "name_mismatch": matched.as_ref().and_then(|m| m.get("name_mismatch").cloned()).unwrap_or(serde_json::json!(false)),
                "name_warning": matched.as_ref().and_then(|m| m.get("name_warning").cloned()).unwrap_or(serde_json::json!("")),
                "mapping_status": canonical_by_onu.get(&(o.olt_id, o.idx.clone())).map(|c| c["mapping_status"].clone()).unwrap_or(serde_json::json!("unmatched")),
                "candidates": canonical_by_onu.get(&(o.olt_id, o.idx.clone())).map(|c| c["candidates"].clone()).unwrap_or(serde_json::json!([])),
                "candidate_reason": canonical_by_onu.get(&(o.olt_id, o.idx.clone())).map(|c| c["candidate_reason"].clone()).unwrap_or(serde_json::json!("")),
                "canonical": canonical_by_onu.get(&(o.olt_id, o.idx.clone())).cloned().unwrap_or(serde_json::Value::Null),
            }));
        }
        let _matched_onu_filtered = items_json.iter().filter(|i| !i["device_id"].is_null()).count();
        let acs_total = db.list_devices(None)?.len();
        let first = olts.first();
        let last_success = olts.iter().map(|o| o.last_success_at.clone()).max().unwrap_or_default();
        // Kesegaran gabungan mengikuti OLT paling lama belum berhasil
        // dibaca, supaya satu OLT segar tidak menutupi OLT lain yang basi.
        let oldest_success = olts.iter().map(|o| o.last_success_at.clone()).min().unwrap_or_default();
        let cache_age_secs = crate::db::rfc3339_age_secs(&oldest_success);
        let cache_stale = olts.is_empty() || olts.iter().any(|o| {
            crate::db::olt_data_stale(crate::db::rfc3339_age_secs(&o.last_success_at), o.poll_secs)
                || (!o.last_error.trim().is_empty()
                    && o.last_poll_at > o.last_success_at)
        });
        Ok(Some(serde_json::json!({
            "ok": true,
            "olts": olts.iter().map(|o| olt_json(o, &onus)).collect::<Vec<_>>(),
            // Medan lama dipertahankan (dari OLT pertama/terfilter) agar
            // klien lama tidak pecah; UI baru memakai "olts".
            "profile": first.map(|o| o.profile.clone()).unwrap_or_else(|| "HSGQ_E04ID_50224".into()),
            "model": "HSGQ-E04ID EPON 4 PON",
            "enabled": olts.iter().any(|o| o.polling_enabled),
            "host": first.map(|o| o.host.clone()).unwrap_or_default(),
            "port": first.map(|o| o.port.to_string()).unwrap_or_else(|| "161".into()),
            "community_set": first.map(|o| o.community_set()).unwrap_or(false),
            "poll_secs": first.map(|o| crate::db::normalize_olt_poll_secs(o.poll_secs).to_string()).unwrap_or_else(|| "300".into()),
            "last_poll_at": olts.iter().map(|o| o.last_poll_at.clone()).max().unwrap_or_default(),
            "last_error": first.map(|o| o.last_error.clone()).unwrap_or_default(),
            "last_success_at": last_success,
            "oldest_success_at": oldest_success,
            "cache_age_secs": cache_age_secs,
            "cache_stale": cache_stale,
            "weak_threshold": first.map(|o| o.rx_weak_threshold).unwrap_or(-24.0),
            "acs_total": acs_total, "matched_onu": canonical["reconciliation"]["matched_pairs"],
            "unmatched_onu": canonical["reconciliation"]["unmatched_onu"],
            "reconciliation": canonical["reconciliation"],
            "canonical_generated_at": canonical["generated_at"],
            "search": search,
            "total_all": all_onus.len(),
            "online_all": all_onus.iter().filter(|o| o.status == "online").count(),
            "total": onus.len(), "online": onus.iter().filter(|o| o.status == "online").count(),
            "offline": onus.iter().filter(|o| o.status != "online").count(),
            "weak": onus.iter().filter(|o| is_weak(o)).count(),
            "pon": olts.iter().flat_map(|o| pon_summary(o, &onus.iter().filter(|x| x.olt_id == o.id).cloned().collect::<Vec<_>>())).collect::<Vec<_>>(),
            "items": items_json,
        })))
    }).await {
        Ok(Some(v)) => (StatusCode::OK, Json(v)),
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "OLT tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

/// Detail ONU: /api/olt/{idx}?olt_id= (idx sama boleh ada di OLT berbeda;
/// tanpa olt_id hanya dijawab bila idx unik di semua OLT).
async fn get_olt_onu(State(st): State<ApiState>, Path(idx): Path<String>, Query(q): Query<OltListQuery>) -> impl IntoResponse {
    let filter = match parse_olt_id(&q.olt_id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    };
    let db = st.db.clone();
    match run_blocking(move || -> anyhow::Result<Result<serde_json::Value, (u16, String)>> {
        let matches: Vec<OltOnuRecord> = db.list_olt_onus(filter)?.into_iter().filter(|o| o.idx == idx).collect();
        let onu = match matches.len() {
            0 => return Ok(Err((404, "ONU tidak ditemukan di cache SmartOLT".into()))),
            1 => matches.into_iter().next().unwrap(),
            _ => return Ok(Err((400, "Idx ONU ada di beberapa OLT, sebutkan ?olt_id=".into()))),
        };
        let olt = db.get_olt(onu.olt_id)?;
        let threshold = olt.as_ref().map(|o| o.rx_weak_threshold).unwrap_or(-24.0);
        let matched = db.olt_device_match(&onu)?;
        let history = db.olt_history(onu.olt_id, &onu.idx, Some(100))?;
        let rx_compare = db.rx_compare_for_onu(&onu)?;
        let canonical = db.canonical_identity_snapshot()?;
        let canonical_item = canonical["items"].as_array().into_iter().flatten()
            .chain(canonical["onu_only"].as_array().into_iter().flatten())
            .find(|item| item["olt_id"].as_i64() == Some(onu.olt_id)
                && item["onu_idx"].as_str() == Some(onu.idx.as_str()))
            .cloned().unwrap_or(serde_json::Value::Null);
        Ok(Ok(serde_json::json!({ "ok": true, "onu": onu,
            "canonical": canonical_item,
            "mapping_status": canonical_item["mapping_status"],
            "candidates": canonical_item["candidates"],
            "candidate_reason": canonical_item["candidate_reason"],
            "reconciliation": canonical["reconciliation"],
            "ambiguous": rx_compare.ambiguous,
            "ambiguous_label": rx_compare.ambiguous_label,
            "needs_check": rx_compare.needs_check,
            "needs_check_reason": rx_compare.needs_check_reason,
            "rx_compare": rx_compare,
            "olt": olt.as_ref().map(|o| serde_json::json!({ "id": o.id, "name": o.name,
                "host": o.host, "port": o.port, "profile": o.profile })),
            "weak": onu.rx_power.map(|rx| rx <= threshold).unwrap_or(false),
            "weak_threshold": threshold, "device": matched, "history": history,
            "device_options": db.list_devices(None)?.iter().map(|d| serde_json::json!({
                "id": d.id, "pppoe_username": d.pppoe_username, "serial_number": d.serial_number, "model_name": d.model_name })).collect::<Vec<_>>() })))
    }).await {
        Ok(Ok(v)) => (StatusCode::OK, Json(v)),
        Ok(Err((code, msg))) => (StatusCode::from_u16(code).unwrap(), Json(serde_json::json!({ "ok": false, "error": msg }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

#[derive(Deserialize, Default)]
struct OltMapReq { olt_id: Option<i64>, device_id: Option<String> }
async fn map_olt_onu(State(st): State<ApiState>, Path(idx): Path<String>, Json(req): Json<OltMapReq>) -> impl IntoResponse {
    let Some(olt_id) = req.olt_id else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "olt_id wajib diisi" })));
    };
    let device_id = req.device_id.clone().filter(|v| !v.trim().is_empty());
    let db = st.db.clone(); let idx2 = idx.clone(); let dev2 = device_id.clone();
    match run_blocking(move || db.save_onu_device_map(olt_id, &idx2, dev2.as_deref())).await {
        Ok(true) => {
            audit(&st, if device_id.is_some() { "onu_map" } else { "onu_unmap" },
                &format!("{olt_id}:{idx}"),
                &device_id.as_deref().map(|d| format!("ONU dipetakan manual ke modem {d}")).unwrap_or_else(|| "Mapping manual ONU dilepas".into()));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Ok(false) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "ONU atau modem tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}
async fn olt_label_qr(State(st): State<ApiState>, Path(idx): Path<String>, Query(q): Query<OltListQuery>) -> impl IntoResponse {
    let filter = match parse_olt_id(&q.olt_id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))).into_response(),
    };
    let found = match st.db.list_olt_onus(filter) {
        Ok(v) => v.into_iter().filter(|o| o.idx == idx).collect::<Vec<_>>(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    };
    if found.is_empty() {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "ONU tidak ditemukan" }))).into_response();
    }
    if found.len() > 1 {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "Idx ONU ada di beberapa OLT, sebutkan ?olt_id=" }))).into_response();
    }
    let o = &found[0];
    // Label QR ONU tanpa community/password.
    let payload = format!("Gobes Net SmartOLT\nONU: {}\nSN/MAC: {}\nOLT: {}\nPON: {}\nRX: {}",
        o.name, o.mac, o.olt_name, o.pon_port,
        o.rx_power.map(|v| format!("{v:.2} dBm")).unwrap_or_else(|| "N/A".into()));
    match qrcode::QrCode::new(payload.as_bytes()) {
        Ok(code) => {
            let svg = code.render::<qrcode::render::svg::Color>().min_dimensions(240, 240).quiet_zone(true).build();
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "image/svg+xml".parse().unwrap());
            h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            (StatusCode::OK, h, svg).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Gagal membuat QR" }))).into_response(),
    }
}
#[derive(Deserialize, Default)]
struct OltExportQuery { q: Option<String>, port: Option<String>, status: Option<String>, sort: Option<String>, olt_id: Option<String> }
async fn export_olt_csv(State(st): State<ApiState>, Query(q): Query<OltExportQuery>) -> impl IntoResponse {
    let filter = match parse_olt_id(&q.olt_id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))).into_response(),
    };
    let db = st.db.clone();
    let result = run_blocking(move || -> anyhow::Result<Option<String>> {
        let olts = db.list_olts()?;
        if let Some(id) = filter {
            if !olts.iter().any(|o| o.id == id) { return Ok(None); }
        }
        let threshold_of = |olt_id: i64| olts.iter().find(|o| o.id == olt_id)
            .map(|o| o.rx_weak_threshold).unwrap_or(-24.0);
        let mut onus = db.list_olt_onus(filter)?;
        let needle = q.q.unwrap_or_default().trim().to_lowercase();
        onus.retain(|o| {
            let weak = o.rx_power.map(|rx| rx <= threshold_of(o.olt_id)).unwrap_or(false);
            true
                && q.port.as_deref().map(|p| p.is_empty() || o.pon_port.to_string() == p).unwrap_or(true)
                && match q.status.as_deref() {
                    Some("weak") => weak,
                    Some(s) if !s.is_empty() => o.status == s,
                    _ => true,
                }
        });
        sort_onus(&mut onus, q.sort.as_deref().unwrap_or("rx_asc"));
        let match_infos = db.olt_match_info_bulk(&onus)?;
        let mut out = String::from("olt_id,olt,nama,sn_mac,pon,status,rx_lemah,rx_dbm,tx_dbm,jarak_olt_m,modem_acs,pppoe,odp,jarak_odp_m,terakhir_terlihat,peringatan_nama\r\n");
        for o in &onus {
            let matched = match_infos.get(&(o.olt_id, o.idx.clone()));
            if !needle.is_empty() {
                let extra = matched.as_ref().map(|m| format!("{} {}",
                    m.get("pppoe_username").and_then(|v| v.as_str()).unwrap_or(""),
                    m.get("odp_name").and_then(|v| v.as_str()).unwrap_or(""))).unwrap_or_default();
                let hay = format!("{} {} {} pon{} {} {}", o.olt_name, o.name, o.mac, o.pon_port, o.status, extra).to_lowercase();
                if !hay.contains(&needle) { continue; }
            }
            let get = |k: &str| matched.as_ref().and_then(|m| m.get(k)).and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string()))).unwrap_or_default();
            let row = [o.olt_id.to_string(), o.olt_name.clone(), o.name.clone(), o.mac.clone(), o.pon_port.to_string(), o.status.clone(),
                if o.rx_power.map(|rx| rx <= threshold_of(o.olt_id)).unwrap_or(false) { "ya".into() } else { "tidak".into() },
                o.rx_power.map(|v| format!("{v:.2}")).unwrap_or_default(),
                o.tx_power.map(|v| format!("{v:.2}")).unwrap_or_default(),
                o.distance_m.map(|v| v.to_string()).unwrap_or_default(),
                get("id"), get("pppoe_username"), get("odp_name"), get("odp_distance_m"), o.last_seen.clone(), get("name_warning")];
            out.push_str(&row.iter().map(|v| csv_cell(v)).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
        Ok(Some(out))
    }).await;
    match result {
        Ok(Some(csv)) => {
            audit(&st, "export_olt_csv", &filter.map(|id| id.to_string()).unwrap_or_default(), "");
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "text/csv; charset=utf-8".parse().unwrap());
            h.insert(header::CONTENT_DISPOSITION, "attachment; filename=\"gobesnet-smartolt-onu.csv\"".parse().unwrap());
            (StatusCode::OK, h, csv).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "OLT tidak ditemukan" }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

fn sort_onus(onus: &mut [crate::db::OltOnuRecord], sort: &str) {
    // Nilai kosong selalu di belakang agar yang terlemah/terjauh tampil dulu.
    let opt_asc = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    };
    match sort {
        "tx_asc" => onus.sort_by(|a, b| opt_asc(a.tx_power, b.tx_power)),
        "distance_desc" => onus.sort_by(|a, b| opt_asc(b.distance_m.map(|v| v as f64), a.distance_m.map(|v| v as f64))),
        "name" => onus.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        "pon" => onus.sort_by(|a, b| a.pon_port.cmp(&b.pon_port).then(opt_asc(a.rx_power, b.rx_power))),
        _ => onus.sort_by(|a, b| opt_asc(a.rx_power, b.rx_power)),
    }
}

#[derive(Deserialize)]
struct OdpReq { #[serde(default)] odp_name: String, #[serde(default)] odp_distance_m: Option<i64> }
async fn save_device_odp(State(st): State<ApiState>, Path(id): Path<String>, Json(req): Json<OdpReq>) -> impl IntoResponse {
    match st.db.get_device(&id) {
        Ok(Some(_)) => {}
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
    if req.odp_name.trim().chars().count() > 120 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nama ODP maksimal 120 karakter" })));
    }
    if req.odp_distance_m.map(|v| !(0..=100000).contains(&v)).unwrap_or(false) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Jarak ODP harus 0-100000 meter" })));
    }
    let distance = req.odp_distance_m;
    match st.db.save_device_odp(&id, req.odp_name.trim(), distance) {
        Ok(()) => { audit(&st, "device_odp", &id, "Data ODP diperbarui"); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn get_status_history(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.status_history(&id, Some(100))).await {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "items": items }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}
async fn device_label_qr(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Modem tidak ditemukan" }))).into_response();
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    };
    // QR label tanpa password/kredensial apa pun.
    let payload = format!("Gobes Net ACS\nPPPoE: {}\nModel: {}\nSerial: {}\nSSID: {}\nID: {}",
        dev.pppoe_username, dev.model_name, dev.serial_number, dev.wlan_ssid, dev.id);
    match qrcode::QrCode::new(payload.as_bytes()) {
        Ok(code) => {
            let svg = code.render::<qrcode::render::svg::Color>()
                .min_dimensions(240, 240).quiet_zone(true).build();
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, "image/svg+xml".parse().unwrap());
            h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            (StatusCode::OK, h, svg).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Gagal membuat QR" }))).into_response(),
    }
}


async fn daily_report_csv(State(st): State<ApiState>) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.system_health()).await {
        Ok(h) => {
            let rows = [
                ("tanggal_utc", crate::db::now_rfc3339()), ("versi", env!("CARGO_PKG_VERSION").into()),
                ("total_perangkat", h.total_devices.to_string()), ("online", h.online_devices.to_string()),
                ("offline", h.offline_devices.to_string()), ("rx_kritis", h.critical_devices.to_string()),
                ("task_pending", h.pending_tasks.to_string()), ("task_berjalan", h.running_tasks.to_string()), ("task_gagal", h.failed_tasks.to_string()),
                ("fault", h.total_faults.to_string()), ("modem_baru_24h", h.new_devices_24h.to_string()),
                ("serial_duplikat", h.duplicate_serial_groups.to_string()), ("rx_memburuk_24h", h.rx_worsening_24h.to_string()),
                ("inform_terakhir", h.last_inform), ("db_byte", h.db_bytes.to_string()), ("wal_byte", h.wal_bytes.to_string()),
            ];
            let mut csv = String::from("metrik,nilai\r\n");
            for (k,v) in rows { csv.push_str(&format!("{},{}\r\n", csv_cell(k), csv_cell(&v))); }
            audit(&st, "daily_report_csv", "", "");
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, "text/csv; charset=utf-8".parse().unwrap());
            headers.insert(header::CONTENT_DISPOSITION, "attachment; filename=\"gobesnet-acs-laporan.csv\"".parse().unwrap());
            (StatusCode::OK, headers, csv).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

async fn get_device_params_page(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<ParamPageQuery>,
) -> impl IntoResponse {
    let db = st.db.clone();
    let is_admin = current_actor().1 == "admin";
    match run_blocking(move || {
        db.get_device_params_page(&id, q.q.as_deref(), q.page, q.limit)
    })
    .await
    {
        Ok(mut page) => {
            for pr in &mut page.items {
                pr.value = mask_param_value(&pr.path, &pr.value, is_admin);
            }
            (StatusCode::OK, Json(serde_json::to_value(page).unwrap()))
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

async fn delete_device_api(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match st.db.delete_device(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Perangkat tidak ditemukan" }))),
        Ok(_) => { audit(&st, "delete_device", &id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn bulk_delete_devices(
    State(st): State<ApiState>,
    Json(req): Json<BulkDeleteStrReq>,
) -> impl IntoResponse {
    let mut ids: Vec<String> = Vec::new();
    for id in &req.ids { let id = id.trim().to_string(); if !id.is_empty() && !ids.contains(&id) { ids.push(id); } }
    if ids.is_empty() || ids.len() > 1000 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Pilih 1-1000 perangkat untuk dihapus" })));
    }
    match st.db.delete_devices_bulk(&ids) {
        Ok(cnt) => { audit(&st, "bulk_delete_devices", "", &format!("{cnt}/{} perangkat", ids.len()));
            (if cnt == ids.len() { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
             Json(serde_json::json!({ "ok": cnt == ids.len(), "deleted": cnt, "requested": ids.len(),
                "error": if cnt == ids.len() { String::new() } else { format!("{} perangkat tidak ditemukan", ids.len() - cnt) } }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn list_deleted_devices(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.list_deleted_devices() {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "ok": true,
            "items": items.iter().map(|(id, at)| serde_json::json!({ "id": id, "deleted_at": at })).collect::<Vec<_>>() }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn restore_deleted_device(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.restore_deleted_device(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Perangkat terhapus tidak ditemukan" }))),
        Ok(_) => { audit(&st, "restore_deleted_device", &id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct BulkSuperUserReq {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    summon: bool,
}

fn bulk_target_valid(st: &ApiState, target: &str) -> bool {
    target == "online" || target == "all"
        || st.vendor.list_profiles().iter().any(|p| p.id == target)
}

async fn bulk_set_superuser(
    State(st): State<ApiState>,
    Json(req): Json<BulkSuperUserReq>,
) -> impl IntoResponse {
    let settings = match st.db.get_all_settings() { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let enabled = settings
        .get("bulk_superuser_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if !enabled {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Fitur Ganti SuperUser Massal masih Nonaktif. Aktifkan & simpan dulu di form."
            })),
        );
    }

    let username = if !req.username.trim().is_empty() {
        req.username.trim().to_string()
    } else {
        settings
            .get("bulk_superuser_user")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let password = if !req.password.trim().is_empty() {
        req.password.trim().to_string()
    } else {
        settings
            .get("bulk_superuser_pass")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    if username.is_empty() && password.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Isi minimal Username atau Password SuperAdmin baru terlebih dahulu."
            })),
        );
    }

    let target = if !req.target.trim().is_empty() {
        req.target.trim().to_string()
    } else {
        settings
            .get("bulk_superuser_target")
            .cloned()
            .unwrap_or_else(|| "online".to_string())
    };

    if !bulk_target_valid(&st, &target) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Target bulk tidak dikenal: {target}") })));
    }
    let all_devs = match st.db.list_devices(None) { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let mut failed = 0usize;
    let mut skipped = 0usize;
    let mut queued = 0usize;
    let mut matched_count = 0usize;
    let mut to_summon: Vec<(String, String, String)> = Vec::new();

    for d in &all_devs {
        let is_online = d.online;

        let matched = match target.as_str() {
            "all" => true,
            "online" => is_online,
            vendor => d.vendor_profile == vendor,
        };
        if !matched {
            continue;
        }
        matched_count += 1;

        let pmap = match st.db.get_device_params_map(&d.id) { Ok(v) => v, Err(_) => { failed += 1; continue; } };
        let updates = cwmp::resolve_superuser_params(&d.vendor_profile, &pmap, &username, &password);
        if updates.is_empty() {
            skipped += 1;
            continue;
        }

        if st.db.enqueue_task(&d.id, "set_params", &serde_json::json!({ "params": updates })).is_ok() {
            queued += 1;
            if req.summon && !d.connection_request_url.trim().is_empty() {
                to_summon.push((
                    d.connection_request_url.clone(),
                    d.connection_request_user.clone(),
                    d.connection_request_pass.clone(),
                ));
            }
        }
    }

    let summon_dispatched = to_summon.len();
    if !to_summon.is_empty() {
        tokio::spawn(async move {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
            let mut handles = Vec::new();
            for (url, u, p) in to_summon {
                let permit = sem.clone().acquire_owned().await;
                if let Ok(permit) = permit {
                    handles.push(tokio::spawn(async move {
                        let _p = permit;
                        let _ = cwmp::summon_device(&url, &u, &p).await;
                    }));
                }
            }
            for h in handles {
                let _ = h.await;
            }
        });
    }

    let failed_total = failed + matched_count.saturating_sub(queued + skipped + failed);
    audit(&st, "bulk_set_superuser", &target, &format!("{queued}/{matched_count} modem diantrekan, {skipped} dilewati, {failed_total} gagal"));
    (
        if failed_total == 0 { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
        Json(serde_json::json!({
            "ok": failed_total == 0,
            "failed": failed_total,
            "skipped": skipped,
            "queued": queued,
            "summon_dispatched": summon_dispatched,
            "total_devices": all_devs.len(),
            "target": target,
            "message": format!("Berhasil antrekan ganti SuperUser ke {} ONT ({} Summon berjalan di background)", queued, summon_dispatched)
        })),
    )
}

#[derive(Deserialize)]
struct BulkRegularUserReq {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    summon: bool,
}

async fn bulk_set_regular_user(
    State(st): State<ApiState>,
    Json(req): Json<BulkRegularUserReq>,
) -> impl IntoResponse {
    let settings = match st.db.get_all_settings() { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let enabled = settings
        .get("bulk_user_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if !enabled {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Fitur Ganti User Biasa Massal masih Nonaktif. Aktifkan & simpan dulu di form."
            })),
        );
    }

    let username = if !req.username.trim().is_empty() {
        req.username.trim().to_string()
    } else {
        settings
            .get("bulk_user_user")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let password = if !req.password.trim().is_empty() {
        req.password.trim().to_string()
    } else {
        settings
            .get("bulk_user_pass")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    if username.is_empty() && password.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Isi minimal Username atau Password User Biasa baru terlebih dahulu."
            })),
        );
    }

    let target = if !req.target.trim().is_empty() {
        req.target.trim().to_string()
    } else {
        settings
            .get("bulk_user_target")
            .cloned()
            .unwrap_or_else(|| "online".to_string())
    };

    if !bulk_target_valid(&st, &target) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Target bulk tidak dikenal: {target}") })));
    }
    let all_devs = match st.db.list_devices(None) { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let mut failed = 0usize;
    let mut skipped = 0usize;
    let mut queued = 0usize;
    let mut matched_count = 0usize;
    let mut to_summon: Vec<(String, String, String)> = Vec::new();

    for d in &all_devs {
        let is_online = d.online;

        let matched = match target.as_str() {
            "all" => true,
            "online" => is_online,
            vendor => d.vendor_profile == vendor,
        };
        if !matched {
            continue;
        }
        matched_count += 1;

        let pmap = match st.db.get_device_params_map(&d.id) { Ok(v) => v, Err(_) => { failed += 1; continue; } };
        let updates = cwmp::resolve_regular_user_params(&d.vendor_profile, &pmap, &username, &password);
        if updates.is_empty() {
            skipped += 1;
            continue;
        }

        if st.db.enqueue_task(&d.id, "set_params", &serde_json::json!({ "params": updates })).is_ok() {
            queued += 1;
            if req.summon && !d.connection_request_url.trim().is_empty() {
                to_summon.push((
                    d.connection_request_url.clone(),
                    d.connection_request_user.clone(),
                    d.connection_request_pass.clone(),
                ));
            }
        }
    }

    let summon_dispatched = to_summon.len();
    if !to_summon.is_empty() {
        tokio::spawn(async move {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
            let mut handles = Vec::new();
            for (url, u, p) in to_summon {
                let permit = sem.clone().acquire_owned().await;
                if let Ok(permit) = permit {
                    handles.push(tokio::spawn(async move {
                        let _p = permit;
                        let _ = cwmp::summon_device(&url, &u, &p).await;
                    }));
                }
            }
            for h in handles {
                let _ = h.await;
            }
        });
    }

    let failed_total = failed + matched_count.saturating_sub(queued + skipped + failed);
    audit(&st, "bulk_set_regular_user", &target, &format!("{queued}/{matched_count} modem diantrekan, {skipped} dilewati, {failed_total} gagal"));
    (
        if failed_total == 0 { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
        Json(serde_json::json!({
            "ok": failed_total == 0,
            "failed": failed_total,
            "skipped": skipped,
            "queued": queued,
            "summon_dispatched": summon_dispatched,
            "total_devices": all_devs.len(),
            "target": target,
            "message": format!("Berhasil antrekan ganti User Biasa ke {} ONT ({} Summon berjalan di background)", queued, summon_dispatched)
        })),
    )
}

#[derive(Deserialize)]
struct BulkWanUserReq {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    summon: bool,
}

async fn bulk_set_wan_user(
    State(st): State<ApiState>,
    Json(req): Json<BulkWanUserReq>,
) -> impl IntoResponse {
    let settings = match st.db.get_all_settings() { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let enabled = settings
        .get("bulk_wan_user_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if !enabled {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Fitur Ganti WAN Remote User Massal masih Nonaktif. Aktifkan & simpan dulu di form."
            })),
        );
    }

    let username = if !req.username.trim().is_empty() {
        req.username.trim().to_string()
    } else {
        settings
            .get("bulk_wan_user_user")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let password = if !req.password.trim().is_empty() {
        req.password.trim().to_string()
    } else {
        settings
            .get("bulk_wan_user_pass")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    if username.is_empty() && password.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Isi minimal Username atau Password WAN Remote User baru terlebih dahulu."
            })),
        );
    }

    let target = if !req.target.trim().is_empty() {
        req.target.trim().to_string()
    } else {
        settings
            .get("bulk_wan_user_target")
            .cloned()
            .unwrap_or_else(|| "online".to_string())
    };

    if !bulk_target_valid(&st, &target) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Target bulk tidak dikenal: {target}") })));
    }
    let all_devs = match st.db.list_devices(None) { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let mut failed = 0usize;
    let mut skipped = 0usize;
    let mut queued = 0usize;
    let mut matched_count = 0usize;
    let mut to_summon: Vec<(String, String, String)> = Vec::new();

    for d in &all_devs {
        let is_online = d.online;

        let matched = match target.as_str() {
            "all" => true,
            "online" => is_online,
            vendor => d.vendor_profile == vendor,
        };
        if !matched {
            continue;
        }
        matched_count += 1;

        let pmap = match st.db.get_device_params_map(&d.id) { Ok(v) => v, Err(_) => { failed += 1; continue; } };
        let updates = cwmp::resolve_wan_user_params(&d.vendor_profile, &pmap, &username, &password);
        if updates.is_empty() {
            skipped += 1;
            continue;
        }

        if st.db.enqueue_task(&d.id, "set_params", &serde_json::json!({ "params": updates })).is_ok() {
            queued += 1;
            if req.summon && !d.connection_request_url.trim().is_empty() {
                to_summon.push((
                    d.connection_request_url.clone(),
                    d.connection_request_user.clone(),
                    d.connection_request_pass.clone(),
                ));
            }
        }
    }

    let summon_dispatched = to_summon.len();
    if !to_summon.is_empty() {
        tokio::spawn(async move {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
            let mut handles = Vec::new();
            for (url, u, p) in to_summon {
                let permit = sem.clone().acquire_owned().await;
                if let Ok(permit) = permit {
                    handles.push(tokio::spawn(async move {
                        let _p = permit;
                        let _ = cwmp::summon_device(&url, &u, &p).await;
                    }));
                }
            }
            for h in handles {
                let _ = h.await;
            }
        });
    }

    let failed_total = failed + matched_count.saturating_sub(queued + skipped + failed);
    audit(&st, "bulk_set_wan_user", &target, &format!("{queued}/{matched_count} modem diantrekan, {skipped} dilewati, {failed_total} gagal"));
    (
        if failed_total == 0 { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
        Json(serde_json::json!({
            "ok": failed_total == 0,
            "failed": failed_total,
            "skipped": skipped,
            "queued": queued,
            "summon_dispatched": summon_dispatched,
            "total_devices": all_devs.len(),
            "target": target,
            "message": format!("Berhasil antrekan ganti WAN Remote User ke {} ONT ({} Summon berjalan di background)", queued, summon_dispatched)
        })),
    )
}

#[derive(Deserialize)]
struct BulkInformReq {
    interval: u32,
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    summon: bool,
}

async fn bulk_set_inform_interval(
    State(st): State<ApiState>,
    Json(req): Json<BulkInformReq>,
) -> impl IntoResponse {
    if !(30..=86400).contains(&req.interval) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Jeda laporan berkala modem harus 30-86400 detik" })));
    }
    let sec = req.interval;
    let target = if req.target.trim().is_empty() {
        "online"
    } else {
        req.target.trim()
    };
    if !matches!(target, "online" | "all") {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Target bulk inform harus online atau all" })));
    }

    let all_devs = match st.db.list_devices(None) { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let mut queued = 0usize;
    let mut matched_count = 0usize;
    let mut to_summon: Vec<(String, String, String)> = Vec::new();

    for d in &all_devs {
        let is_online = d.online;
        if target == "online" && !is_online {
            continue;
        }
        matched_count += 1;
        let prefix = if d.data_model == "TR-181" {
            "Device.ManagementServer"
        } else {
            "InternetGatewayDevice.ManagementServer"
        };
        let updates = vec![
            serde_json::json!({ "name": format!("{}.PeriodicInformEnable", prefix), "value": "true", "type": "xsd:boolean" }),
            serde_json::json!({ "name": format!("{}.PeriodicInformInterval", prefix), "value": sec.to_string(), "type": "xsd:unsignedInt" }),
        ];
        if st
            .db
            .enqueue_task(&d.id, "set_params", &serde_json::json!({ "params": updates }))
            .is_ok()
        {
            queued += 1;
            if req.summon && !d.connection_request_url.trim().is_empty() {
                to_summon.push((
                    d.connection_request_url.clone(),
                    d.connection_request_user.clone(),
                    d.connection_request_pass.clone(),
                ));
            }
        }
    }

    let summon_dispatched = to_summon.len();
    if !to_summon.is_empty() {
        tokio::spawn(async move {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
            let mut handles = Vec::new();
            for (url, u, p) in to_summon {
                if let Ok(permit) = sem.clone().acquire_owned().await {
                    handles.push(tokio::spawn(async move {
                        let _p = permit;
                        let _ = cwmp::summon_device(&url, &u, &p).await;
                    }));
                }
            }
            for h in handles {
                let _ = h.await;
            }
        });
    }

    audit(&st, "bulk_inform_interval", &target, &format!("{queued}/{matched_count} modem diantrekan interval {sec} detik"));
    (
        if matched_count == queued { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
        Json(serde_json::json!({
            "ok": matched_count == queued,
            "failed": matched_count - queued,
            "interval": sec,
            "queued": queued,
            "summon_dispatched": summon_dispatched,
            "message": format!("Interval {} detik diantrekan ke {} ONT ({} Summon di background)", sec, queued, summon_dispatched)
        })),
    )
}

#[derive(Deserialize)]
struct BulkAcsUrlReq {
    #[serde(default)]
    url: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    target: String,
    #[serde(default = "default_true")]
    summon: bool,
}

async fn bulk_set_acs_url(
    State(st): State<ApiState>,
    Json(req): Json<BulkAcsUrlReq>,
) -> impl IntoResponse {
    let settings = match st.db.get_all_settings() { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let enabled = settings
        .get("bulk_acs_url_enabled")
        .map(|v| v == "true")
        .unwrap_or(false);
    if !enabled {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Fitur Ubah URL TR-069 Massal masih Nonaktif. Aktifkan & simpan dulu di form."
            })),
        );
    }

    let url = if !req.url.trim().is_empty() {
        req.url.trim().to_string()
    } else {
        settings
            .get("bulk_acs_url")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "URL TR-069 wajib diawali http:// atau https:// (contoh: http://192.168.8.8:7547/)"
            })),
        );
    }

    let acs_user = if !req.username.trim().is_empty() {
        req.username.trim().to_string()
    } else {
        settings.get("bulk_acs_user").cloned().unwrap_or_default().trim().to_string()
    };
    let acs_pass = if !req.password.trim().is_empty() {
        req.password.trim().to_string()
    } else {
        settings.get("bulk_acs_pass").cloned().unwrap_or_default().trim().to_string()
    };
    let target = if !req.target.trim().is_empty() {
        req.target.trim().to_string()
    } else {
        settings
            .get("bulk_acs_url_target")
            .cloned()
            .unwrap_or_else(|| "online".to_string())
    };

    if !bulk_target_valid(&st, &target) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Target bulk tidak dikenal: {target}") })));
    }
    let all_devs = match st.db.list_devices(None) { Ok(v) => v, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))) };
    let failed = 0usize;
    let skipped = 0usize;
    let mut queued = 0usize;
    let mut matched_count = 0usize;
    let mut to_summon: Vec<(String, String, String)> = Vec::new();

    for d in &all_devs {
        let is_online = d.online;
        let matched = match target.as_str() {
            "all" => true,
            "online" => is_online,
            vendor => d.vendor_profile == vendor,
        };
        if !matched {
            continue;
        }
        matched_count += 1;
        let prefix = if d.data_model == "TR-181" {
            "Device.ManagementServer"
        } else {
            "InternetGatewayDevice.ManagementServer"
        };
        let mut updates = vec![
            serde_json::json!({ "name": format!("{}.URL", prefix), "value": url, "type": "xsd:string" }),
        ];
        if !acs_user.is_empty() {
            updates.push(serde_json::json!({ "name": format!("{}.Username", prefix), "value": acs_user, "type": "xsd:string" }));
        }
        if !acs_pass.is_empty() {
            updates.push(serde_json::json!({ "name": format!("{}.Password", prefix), "value": acs_pass, "type": "xsd:string" }));
        }
        if st.db.enqueue_task(&d.id, "set_params", &serde_json::json!({ "params": updates })).is_ok() {
            queued += 1;
            if req.summon && !d.connection_request_url.trim().is_empty() {
                to_summon.push((
                    d.connection_request_url.clone(),
                    d.connection_request_user.clone(),
                    d.connection_request_pass.clone(),
                ));
            }
        }
    }

    let summon_dispatched = to_summon.len();
    if !to_summon.is_empty() {
        tokio::spawn(async move {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
            let mut handles = Vec::new();
            for (u_url, u, p) in to_summon {
                if let Ok(permit) = sem.clone().acquire_owned().await {
                    handles.push(tokio::spawn(async move {
                        let _p = permit;
                        let _ = cwmp::summon_device(&u_url, &u, &p).await;
                    }));
                }
            }
            for h in handles {
                let _ = h.await;
            }
        });
    }

    let failed_total = failed + matched_count.saturating_sub(queued + skipped + failed);
    audit(&st, "bulk_set_acs_url", &target, &format!("{queued}/{matched_count} modem diantrekan, {skipped} dilewati, {failed_total} gagal"));
    (
        if failed_total == 0 { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY },
        Json(serde_json::json!({
            "ok": failed_total == 0,
            "failed": failed_total,
            "skipped": skipped,
            "url": url,
            "queued": queued,
            "summon_dispatched": summon_dispatched,
            "message": format!("URL TR-069 ({}) diantrekan ke {} ONT ({} Summon di background)", url, queued, summon_dispatched)
        })),
    )
}

async fn summon_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    match cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await
    {
        Ok(msg) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "message": msg }))),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "ok": false, "error": err })),
        ),
    }
}

async fn refresh_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let mut last_tid = String::new();
    let mut queued = 0usize;
    let mut failed = 0usize;
    let unsupported = cwmp::get_unsupported_subtrees(&st.db, &id);
    for subtree in st.vendor.refresh_subtrees_for(&dev.data_model) {
        if unsupported.contains(&subtree) {
            continue;
        }
        match st.db.enqueue_task(&id, "get_params", &serde_json::json!({ "paths": [subtree] })) {
            Ok(tid) => { last_tid = tid; queued += 1; }
            Err(_) => failed += 1,
        }
    }
    if queued == 0 {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "ok": false, "error": "Tidak ada subtree yang bisa diantrekan untuk refresh (semua tidak didukung atau gagal dibuat)" })));
    }
    let summon_res = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await;
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": failed == 0,
            "queued": queued, "failed": failed,
            "task_id": last_tid,
            "summon": summon_res.unwrap_or_else(|e| format!("Queued (summon note: {})", e))
        })),
    )
}

/// Refresh redaman ringan saat detail dibuka: hanya jalur RX
/// persis profil + summon, dedupe antrean, tanpa subtree penuh.
async fn refresh_device_rx(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => return (StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let age = crate::db::rfc3339_age_secs(&dev.rx_updated_at);
    if age.map(|a| a <= 300).unwrap_or(false) {
        return (StatusCode::OK, Json(serde_json::json!({
            "ok": true, "queued": 0, "fresh": true, "rx_age_secs": age })));
    }
    let paths = st.vendor.rx_refresh_paths(&dev.oui, &dev.manufacturer, &dev.model_name);
    if paths.is_empty() {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({
            "ok": false, "error": "Jalur redaman modem ini belum dikenal" })));
    }
    let tid = match st.db.enqueue_task(&id, "get_params",
        &serde_json::json!({ "paths": paths })) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let summon = cwmp::summon_device(
        &dev.connection_request_url, &dev.connection_request_user,
        &dev.connection_request_pass).await;
    (StatusCode::OK, Json(serde_json::json!({
        "ok": true, "queued": 1, "fresh": false, "rx_age_secs": age,
        "task_id": tid,
        "summon": summon.unwrap_or_else(|e| format!("Queued (summon note: {})", e)) })))
}

async fn reboot_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let tid = match st.db.enqueue_task(&id, "reboot", &serde_json::json!({})) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    audit(&st, "reboot", &id, &tid);
    let summon_res = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await;
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "task_id": tid,
            "summon": summon_res.unwrap_or_else(|e| format!("Queued (summon note: {})", e))
        })),
    )
}

async fn set_device_params(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<SetParamsReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    if req.params.is_empty() || req.params.len() > 200 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Parameter harus 1-200 item" })));
    }
    for p in &req.params {
        let lower = p.name.to_lowercase();
        let masked = !p.value.is_empty() && p.value.chars().all(|c| c == '•');
        if p.name.trim().is_empty() || masked
            || !(p.name.starts_with("InternetGatewayDevice.") || p.name.starts_with("Device."))
            || p.name.chars().any(|c| c.is_whitespace() || c.is_control())
            || p.value.chars().any(|c| c.is_control() && c != '\t') {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nilai masker/kosong tidak boleh dikirim ke ONT" })));
        }
        if lower.ends_with(".ssid") && (p.value.is_empty() || p.value.len() > 32) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "SSID wajib 1-32 byte" })));
        }
        if (lower.contains("keypassphrase") || lower.ends_with(".presharedkey"))
            && !(8..=63).contains(&p.value.chars().count())
        {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Password WiFi harus 8-63 karakter" })));
        }
    }
    let items: Vec<serde_json::Value> = req
        .params
        .into_iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name,
                "value": p.value,
                "type": match p.param_type.as_deref() {
                    Some(t @ ("xsd:string"|"xsd:boolean"|"xsd:int"|"xsd:unsignedInt"|"xsd:dateTime")) => t.to_string(),
                    _ => "xsd:string".to_string(),
                }
            })
        })
        .collect();
    let wifi_changed = items.iter().any(|item| {
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
        name.contains("WLANConfiguration") || name.contains("WiFi.SSID")
    });
    let tid = match st.db.enqueue_task(&id, "set_params", &serde_json::json!({ "params": items })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    if wifi_changed {
        audit(&st, "wifi_change", &id, &tid);
    }

    let summon_msg = if req.summon.unwrap_or(true) {
        cwmp::summon_device(
            &dev.connection_request_url,
            &dev.connection_request_user,
            &dev.connection_request_pass,
        )
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e))
    } else {
        "Queued".to_string()
    };

    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "task_id": tid, "summon": summon_msg })),
    )
}

async fn quick_update_wifi(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<QuickWifiReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let idx = req.wlan_index.unwrap_or(1);
    if !(1..=8).contains(&idx) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Indeks WLAN harus 1-8" })));
    }
    if let Some(ssid) = &req.ssid {
        if ssid.trim().len() > 32 {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "SSID maksimal 32 byte" })));
        }
    }
    if let Some(pass) = &req.password {
        if !pass.is_empty() && !(8..=63).contains(&pass.chars().count()) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Password WiFi harus 8-63 karakter" })));
        }
    }
    let base = if dev.data_model == "TR-181" {
        format!("Device.WiFi.SSID.{}", idx)
    } else {
        format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}", idx)
    };
    let mut updates = Vec::new();
    if let Some(en) = req.enable {
        updates.push(serde_json::json!({
            "name": format!("{}.Enable", base),
            "value": if en { "true" } else { "false" },
            "type": "xsd:boolean"
        }));
    }
    if let Some(ssid) = req.ssid {
        if !ssid.trim().is_empty() {
            updates.push(serde_json::json!({
                "name": format!("{}.SSID", base),
                "value": ssid.trim(),
                "type": "xsd:string"
            }));
        }
    }
    if let Some(sec) = req.security_mode {
        let s = sec.trim();
        if !s.is_empty() && !matches!(s, "None"|"WPA"|"11i"|"WPAand11i"|"WPA2-PSK"|"WPA/WPA2-PSK"|"WPA3-SAE"|"WPA2-WPA3-PSK") {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Security mode tidak dikenal" })));
        }
        if !s.is_empty() {
            let beacon = if s.eq_ignore_ascii_case("None") { "None" } else { s };
            updates.push(serde_json::json!({
                "name": format!("{}.BeaconType", base),
                "value": beacon,
                "type": "xsd:string"
            }));
        }
    }
    if let Some(pass) = req.password {
        if pass.len() >= 8 {
            let existing = st.db.get_device_params_map(&id).unwrap_or_default();
            let candidates = [
                format!("{}.PreSharedKey.1.KeyPassphrase", base),
                format!("{}.KeyPassphrase", base),
                format!("{}.PreSharedKey.1.PreSharedKey", base),
            ];
            let mut matched: Vec<String> = candidates
                .iter()
                .filter(|p| existing.contains_key(*p))
                .cloned()
                .collect();
            if matched.is_empty() {
                matched.push(candidates[0].clone());
            }
            for path in matched {
                updates.push(serde_json::json!({ "name": path, "value": pass, "type": "xsd:string" }));
            }
        }
    }
    if updates.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Isi SSID, Security Mode, atau Password (min 8 karakter)" })),
        );
    }
    let tid = match st.db.enqueue_task(&id, "set_params", &serde_json::json!({ "params": updates })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    // Catatan riwayat ganti WiFi (tanpa nilai SSID/kata sandi).
    audit(&st, "wifi_change", &id, &tid);
    let summon_msg = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await
    .unwrap_or_else(|e| format!("Queued ({})", e));
    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "task_id": tid, "summon": summon_msg })),
    )
}

async fn factory_reset_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })));
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let tid = match st.db.enqueue_task(&id, "factory_reset", &serde_json::json!({})) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    audit(&st, "factory_reset", &id, &tid);
    let summon = cwmp::summon_device(&dev.connection_request_url, &dev.connection_request_user, &dev.connection_request_pass)
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "task_id": tid, "summon": summon })))
}

async fn delete_device_object(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<DeleteObjReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })));
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let mut obj = req.object_name.trim().to_string();
    if obj.is_empty() || obj == "." || obj.contains("..") || !(obj.starts_with("InternetGatewayDevice.") || obj.starts_with("Device.")) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nama objek tidak valid" })));
    }
    if !obj.ends_with('.') {
        obj.push('.');
    }
    let tid = match st.db.enqueue_task(&id, "delete_object", &serde_json::json!({ "object_name": obj })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    audit(&st, "delete_object", &id, &obj);
    let summon = cwmp::summon_device(&dev.connection_request_url, &dev.connection_request_user, &dev.connection_request_pass)
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "task_id": tid, "summon": summon })))
}

async fn push_firmware_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<PushFirmwareReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })));
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let fw_url = req.url.trim();
    if !(fw_url.starts_with("http://") || fw_url.starts_with("https://")) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "URL Firmware harus http/https" })));
    }
    let fw_audit = fw_url.split('?').next().unwrap_or("").to_string();
    let payload = serde_json::json!({
        "file_type": req.file_type.unwrap_or_else(|| "1 Firmware Upgrade Image".to_string()),
        "url": req.url.trim(),
        "size": req.size.unwrap_or(0)
    });
    let tid = match st.db.enqueue_task(&id, "download", &payload) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    audit(&st, "push_firmware", &id, &fw_audit);
    let summon = cwmp::summon_device(&dev.connection_request_url, &dev.connection_request_user, &dev.connection_request_pass)
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "task_id": tid, "summon": summon })))
}

async fn full_scan_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })));
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let root = if dev.data_model == "TR-181" { "Device." } else { "InternetGatewayDevice." };
    let tid = match st.db.enqueue_task(&id, "get_params", &serde_json::json!({ "paths": [root] })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    let summon = cwmp::summon_device(&dev.connection_request_url, &dev.connection_request_user, &dev.connection_request_pass)
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "task_id": tid, "root": root, "summon": summon })))
}

async fn ping_diag_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<PingDiagReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })));
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let host = req.host.trim();
    if host.is_empty() || host.len() > 255 || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Host tujuan ping wajib diisi" })));
    }
    let count = req.count.unwrap_or(4).clamp(1, 10);
    let prefix = if dev.data_model == "TR-181" { "Device.IP.Diagnostics.IPPing" } else { "InternetGatewayDevice.IPPingDiagnostics" };
    let updates = vec![
        serde_json::json!({ "name": format!("{}.Host", prefix), "value": host, "type": "xsd:string" }),
        serde_json::json!({ "name": format!("{}.NumberOfRepetitions", prefix), "value": count.to_string(), "type": "xsd:unsignedInt" }),
        serde_json::json!({ "name": format!("{}.Timeout", prefix), "value": "2000", "type": "xsd:unsignedInt" }),
        serde_json::json!({ "name": format!("{}.DiagnosticsState", prefix), "value": "Requested", "type": "xsd:string" }),
    ];
    let tid = match st.db.enqueue_task(&id, "set_params", &serde_json::json!({ "params": updates })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };
    if let Err(e) = st.db.enqueue_task(&id, "get_params", &serde_json::json!({ "paths": [format!("{}.", prefix)] })) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Ping diantrekan tetapi task baca hasil gagal dibuat: {e}") })));
    }
    let summon = cwmp::summon_device(&dev.connection_request_url, &dev.connection_request_user, &dev.connection_request_pass)
        .await
        .unwrap_or_else(|e| format!("Queued ({})", e));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "task_id": tid, "host": host, "summon": summon })))
}

async fn add_device_tag(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<TagReq>,
) -> impl IntoResponse {
    let tag = req.tag.trim().to_string();
    if tag.is_empty() || tag.chars().count() > 64 || tag.chars().any(|c| c.is_control() || c == ',') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Tag harus 1-64 karakter tanpa koma/kontrol" })));
    }
    match st.db.get_device(&id) {
        Ok(Some(mut dev)) => {
            if !dev.tags.contains(&tag) {
                dev.tags.push(tag);
                match st.db.update_device_tags(&id, &dev.tags) {
                    Ok(0) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
                    Ok(_) => {}
                    Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
                }
            }
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "tags": dev.tags })))
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn remove_device_tag(
    State(st): State<ApiState>,
    Path((id, tag)): Path<(String, String)>,
) -> impl IntoResponse {
    match st.db.get_device(&id) {
        Ok(Some(mut dev)) => {
            if !dev.tags.iter().any(|t| t == &tag) {
                return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Tag tidak ditemukan" })));
            }
            dev.tags.retain(|t| t != &tag);
            match st.db.update_device_tags(&id, &dev.tags) {
                Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
                Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "tags": dev.tags }))),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
            }
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn list_tasks(
    State(st): State<ApiState>,
    Query(q): Query<PaginationQuery>,
) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || {
        // Tugas berjalan macet dibersihkan aman sebelum dibaca
        // (baca -> antre ulang, mengubah modem -> gagal/timeout
        // jujur), tanpa mengirim perintah ke modem.
        let cleaned = db.reset_stale_running_tasks(
            crate::db::TASK_RUNNING_STALE_SECS).unwrap_or(0);
        let generated_at = crate::db::now_rfc3339();
        let page = db.list_tasks_page(q.device_id.as_deref(), q.page, q.limit)?;
        Ok::<_, anyhow::Error>((page, generated_at, cleaned))
    }).await {
        Ok((mut page, generated_at, cleaned)) => {
            for t in &mut page.items { t.payload = redact_task_payload(&t.payload); }
            let mut value = serde_json::to_value(page).unwrap();
            if let Some(obj) = value.as_object_mut() {
                obj.insert("generated_at".into(),
                    serde_json::json!(generated_at));
                obj.insert("queue_generated_at".into(),
                    serde_json::json!(generated_at));
                obj.insert("stale_cleaned".into(),
                    serde_json::json!(cleaned));
            }
            (StatusCode::OK, Json(value))
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

async fn list_faults(
    State(st): State<ApiState>,
    Query(q): Query<PaginationQuery>,
) -> impl IntoResponse {
    let db = st.db.clone();
    match run_blocking(move || db.list_faults_page_search(q.page, q.limit, q.q.as_deref())).await {
        Ok(page) => (StatusCode::OK, Json(serde_json::to_value(page).unwrap())),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}


async fn cancel_task(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.cancel_task(&id) {
        Ok(true) => { audit(&st, "task_cancel", &id, "Perintah yang menunggu dibatalkan"); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Ok(false) => (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Hanya task pending yang bisa dibatalkan" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn retry_task(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.retry_task(&id) {
        Ok(true) => { audit(&st, "task_retry", &id, "Perintah gagal/dibatalkan diantrekan ulang"); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Ok(false) => (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Hanya task gagal/dibatalkan yang bisa dicoba lagi" }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn clear_faults(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.clear_faults() {
        Ok(deleted) => { audit(&st, "clear_faults", "", &format!("{deleted} catatan gangguan dibersihkan")); (StatusCode::OK, Json(serde_json::json!({ "ok": true, "deleted": deleted }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn telegram_backup_status(State(st): State<ApiState>) -> impl IntoResponse {
    Json(crate::telegram_backup::status_json(&st.db))
}

async fn telegram_backup_test(State(st): State<ApiState>) -> impl IntoResponse {
    match crate::telegram_backup::run_backup(&st.db, "tes").await {
        Ok(v) => {
            audit(&st, "telegram_backup_test", "", "Tes backup Telegram terkirim");
            (StatusCode::OK, Json(v))
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

const SECRET_SETTING_KEYS: &[&str] = &[
    "admin_pass", "cr_password", "nbi_auth_pass", "cwmp_auth_pass",
    "bulk_superuser_pass", "bulk_user_pass", "bulk_wan_user_pass", "bulk_acs_pass", "alarm_webhook_secret", "olt_community",
    "telegram_backup_token", "telegram_backup_chat_id",
];

async fn get_settings(State(st): State<ApiState>) -> impl IntoResponse {
    let mut settings = match st.db.get_all_settings() {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    };
    for key in SECRET_SETTING_KEYS {
        let is_set = settings.get(*key).map(|v| !v.is_empty()).unwrap_or(false);
        settings.insert(format!("{key}_set"), if is_set { "true".into() } else { "false".into() });
        settings.insert((*key).to_string(), String::new());
    }
    let tg = crate::telegram_backup::status_json(&st.db);
    settings.insert("telegram_backup_disk_free_label".into(),
        tg["disk_free_label"].as_str().unwrap_or_default().to_string());
    settings.insert("telegram_backup_status_label".into(),
        tg["status"].as_str().unwrap_or_default().to_string());
    Json(settings).into_response()
}

async fn save_settings(
    State(st): State<ApiState>,
    Json(mut items): Json<HashMap<String, String>>,
) -> impl IntoResponse {
    // Secret kosong berarti pertahankan nilai lama (GET settings tidak lagi
    // mengembalikan password). Hapus penanda *_set dari klien.
    let existing = match st.db.get_all_settings() {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    items.retain(|k, _| !k.ends_with("_set"));
    for key in SECRET_SETTING_KEYS {
        if items.get(*key).map(|v| v.is_empty()).unwrap_or(false) {
            if let Some(old) = existing.get(*key) {
                items.insert((*key).to_string(), old.clone());
            }
        }
    }
    const ALLOWED: &[&str] = &[
        "brand_name","brand_subtitle","auth_enabled","admin_user","admin_pass",
        "cwmp_auth_enabled","cwmp_auth_user","cwmp_auth_pass","nbi_auth_enabled","nbi_auth_user","nbi_auth_pass",
        "cr_username","cr_password","periodic_inform_interval","auto_refresh_enabled","auto_refresh_modules",
        "auto_cr_sync_enabled","auto_ntp_enabled","auto_ntp_server",
        "rx_optimal_threshold","rx_good_threshold","rx_alarm_threshold",
        "bulk_superuser_enabled","bulk_superuser_auto","bulk_superuser_target","bulk_superuser_user","bulk_superuser_pass",
        "bulk_user_enabled","bulk_user_auto","bulk_user_target","bulk_user_user","bulk_user_pass",
        "bulk_wan_user_enabled","bulk_wan_user_auto","bulk_wan_user_target","bulk_wan_user_user","bulk_wan_user_pass",
        "bulk_acs_url_enabled","bulk_acs_url_auto","bulk_acs_url_target","bulk_acs_url","bulk_acs_user","bulk_acs_pass",
        "alarm_webhook_enabled","alarm_webhook_url","alarm_webhook_secret","alarm_webhook_cooldown_secs","backup_auto_enabled","backup_retention_days",
        "telegram_backup_enabled","telegram_backup_time","telegram_backup_token","telegram_backup_chat_id",
        "refresh_jitter_secs","report_auto_enabled","report_retention_days",
    ];
    if let Some(bad) = items.keys().find(|k| !ALLOWED.contains(&k.as_str())) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Pengaturan tidak dikenal: {bad}") })));
    }
    for key in ["auth_enabled","cwmp_auth_enabled","nbi_auth_enabled","auto_refresh_enabled","auto_cr_sync_enabled","auto_ntp_enabled",
                "bulk_superuser_enabled","bulk_superuser_auto","bulk_user_enabled","bulk_user_auto","bulk_wan_user_enabled","bulk_wan_user_auto",
                "bulk_acs_url_enabled","bulk_acs_url_auto","alarm_webhook_enabled","backup_auto_enabled","report_auto_enabled","telegram_backup_enabled"] {
        if let Some(v) = items.get(key) {
            if v != "true" && v != "false" {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("{key} harus true/false") })));
            }
        }
    }
    for (key, lo, hi) in [("periodic_inform_interval", 30i64, 86400i64), ("backup_retention_days", 1, 90),
                          ("refresh_jitter_secs", 0, 900), ("report_retention_days", 1, 365),
                          ("alarm_webhook_cooldown_secs", 300, 86400)] {
        if let Some(v) = items.get(key) {
            match v.trim().parse::<i64>() {
                Ok(n) if (lo..=hi).contains(&n) => {}
                _ => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("{key} harus angka {lo}-{hi}") }))),
            }
        }
    }
    for key in ["rx_optimal_threshold","rx_good_threshold","rx_alarm_threshold"] {
        if let Some(v) = items.get(key) {
            if v.trim().parse::<f64>().map(|n| !n.is_finite() || !(-45.0..=0.0).contains(&n)).unwrap_or(true) {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("{key} harus -45 sampai 0 dBm") })));
            }
        }
    }
    for key in ["bulk_superuser_target","bulk_user_target","bulk_wan_user_target","bulk_acs_url_target"] {
        if let Some(v) = items.get(key) {
            if !bulk_target_valid(&st, v.trim()) {
                return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": format!("Target bulk tidak dikenal: {v}") })));
            }
        }
    }
    fn merged(items: &HashMap<String,String>, existing: &HashMap<String,String>, key: &str) -> String { items.get(key).cloned().or_else(|| existing.get(key).cloned()).unwrap_or_default() }
    let enabled = |items: &HashMap<String,String>, key: &str| merged(items, &existing, key) == "true";
    for (enable_key, user_key, pass_key, label) in [
        ("nbi_auth_enabled", "nbi_auth_user", "nbi_auth_pass", "NBI"),
        ("cwmp_auth_enabled", "cwmp_auth_user", "cwmp_auth_pass", "CWMP"),
    ] {
        if enabled(&items, enable_key) {
            let u_owned = merged(&items, &existing, user_key);
            let p_owned = merged(&items, &existing, pass_key);
            let u = u_owned.trim();
            let p = p_owned.trim();
            if u.is_empty() || p.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "ok": false,
                        "error": format!("Autentikasi {label} aktif: username dan password wajib diisi.")
                    })),
                );
            }
        }
    }


    if items.contains_key("admin_user") {
        let au = merged(&items, &existing, "admin_user");
        let au = au.trim();
        if au.len() < 3 || au.len() > 32 || !au.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.'|'_'|'-')) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Username admin 3-32 karakter: huruf, angka, titik, garis bawah, strip" })));
        }
        match st.db.panel_user(au) {
            Ok(Some(_)) => return (StatusCode::CONFLICT, Json(serde_json::json!({ "ok": false, "error": "Username admin utama bentrok dengan user panel yang sudah ada" }))),
            Ok(None) => {}
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
        }
        items.insert("admin_user".into(), au.to_string());
    }
    if items.get("admin_pass").map(|v| !v.is_empty() && v.len() < 8).unwrap_or(false) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Password admin baru minimal 8 karakter" })));
    }
    {
        let parse_rx = |k: &str, d: f64| merged(&items, &existing, k).trim().parse::<f64>().unwrap_or(d);
        let (o, g, a) = (parse_rx("rx_optimal_threshold", -20.0), parse_rx("rx_good_threshold", -24.0), parse_rx("rx_alarm_threshold", -27.0));
        if !(o > g && g > a) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Ambang RX harus optimal > baik > alarm (mis. -20 > -24 > -27)" })));
        }
    }
    if merged(&items, &existing, "alarm_webhook_enabled") == "true" && !valid_webhook_url(&merged(&items, &existing, "alarm_webhook_url")) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Alarm webhook aktif: URL http/https wajib valid." })));
    }
    if let Some(v) = items.get("telegram_backup_time") {
        match crate::telegram_backup::parse_time(v) {
            Some(t) => { items.insert("telegram_backup_time".into(), t); }
            None => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Jam backup Telegram harus format HH:MM, mis. 00:00" }))),
        }
    }
    if let Some(v) = items.get("telegram_backup_token") {
        let v = v.trim();
        if !v.is_empty() && !crate::telegram_backup::valid_token(v) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Token bot Telegram tidak valid (bentuknya angka:huruf panjang dari BotFather)" })));
        }
        items.insert("telegram_backup_token".into(), v.to_string());
    }
    if let Some(v) = items.get("telegram_backup_chat_id") {
        let v = v.trim();
        if !v.is_empty() && !crate::telegram_backup::valid_chat_id(v) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Chat ID Telegram harus angka (boleh negatif untuk grup) atau @nama" })));
        }
        items.insert("telegram_backup_chat_id".into(), v.to_string());
    }
    let previous = existing.clone();
    match st.db.save_settings(&items) {
        Ok(_) => {
            // Ambang lemah Dasbor berubah -> OLT pengikutnya ikut, agar
            // definisi lemah SmartOLT dan Dasbor tidak berpisah lagi.
            let old_good = previous.get("rx_good_threshold").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(-24.0);
            if let Ok(th) = st.db.get_rx_thresholds() {
                let _ = st.db.sync_olt_weak_threshold(old_good, th.good);
            }
            if let Ok(all) = st.db.get_all_settings() {
                let cu = all.get("cr_username").filter(|v| !v.trim().is_empty()).map(|v| v.as_str()).unwrap_or("acs");
                let cp = all.get("cr_password").filter(|v| !v.trim().is_empty()).map(|v| v.as_str()).unwrap_or("acs123");
                cwmp::set_global_cr_creds(cu, cp);

                let old_user = previous.get("admin_user").map(|v| v.as_str()).unwrap_or("admin");
                let old_pass = previous.get("admin_pass").map(|v| v.as_str()).unwrap_or("admin123");
                let new_user = all.get("admin_user").map(|v| v.as_str()).unwrap_or("admin");
                let new_pass = all.get("admin_pass").map(|v| v.as_str()).unwrap_or("admin123");
                if old_user != new_user || old_pass != new_pass {
                    // Password/username admin berubah: semua sesi lama langsung tidak berlaku.
                    st.auth_tokens.lock().unwrap().clear();
                }
            }
            audit(&st, "save_settings", "", "Pengaturan diperbarui");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
struct DeviceCrCredsReq {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    push_to_modem: bool,
}

async fn save_device_cr_creds(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<DeviceCrCredsReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let u = req.username.trim();
    let p = req.password.trim();
    match st.db.update_device_cr_creds(&id, u, p) {
        Ok(0) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Modem tidak ditemukan" }))),
        Ok(_) => {}
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
    if req.push_to_modem {
        let prefix = if dev.data_model == "TR-181" {
            "Device.ManagementServer"
        } else {
            "InternetGatewayDevice.ManagementServer"
        };
        if let Err(e) = st.db.enqueue_task(
            &id,
            "set_params",
            &serde_json::json!({
                "cr_sync": true,
                "params": [
                    { "name": format!("{}.ConnectionRequestUsername", prefix), "value": u, "type": "xsd:string" },
                    { "name": format!("{}.ConnectionRequestPassword", prefix), "value": p, "type": "xsd:string" }
                ]
            }),
        ) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Kredensial tersimpan tetapi gagal diantrekan ke modem: {e}") })));
        }
    }
    audit(&st, "device_cr_creds", &id, if req.push_to_modem { "Kredensial CR disimpan + diantrekan" } else { "Kredensial CR disimpan" });
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "message": if req.push_to_modem {
                "Kredensial Connection Request disimpan & diantrekan ke modem"
            } else {
                "Kredensial Connection Request perangkat berhasil disimpan untuk Summon"
            }
        })),
    )
}

async fn import_genieacs(
    State(st): State<ApiState>,
    Json(req): Json<ImportGenieReq>,
) -> impl IntoResponse {
    match importer::import_from_genieacs_nbi(&req.nbi_url, &st.db, &st.vendor).await {
        Ok(count) => {
            audit(&st, "import_genieacs", "", &format!("{count} perangkat diimpor"));
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "imported": count })))
        }
        // 422, bukan 502: proxy tidak mengganti pesan jujur ini
        // menjadi halaman Server error generik.
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "ok": false, "error": e })),
        ),
    }
}


async fn import_genieacs_preview(State(st): State<ApiState>, Json(req): Json<ImportGenieReq>) -> impl IntoResponse {
    match importer::preview_from_genieacs_nbi(&req.nbi_url, &st.db).await {
        Ok(v) => (StatusCode::OK, Json(v)),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "ok": false, "error": e }))),
    }
}

async fn add_wan_config(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<AddWanReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Device tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let all_params = match st.db.get_device_params_map(&id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let wcd = req.wan_conn_dev.unwrap_or(1);
    let slot = req.slot_index.unwrap_or(1);
    if !(1..=16).contains(&wcd) || !(1..=16).contains(&slot) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "WANConnectionDevice dan slot harus 1-16" })));
    }
    let slot_type = match req.slot_type.trim() {
        "WANIPConnection" => "WANIPConnection",
        "WANPPPConnection" => "WANPPPConnection",
        _ => return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "slot_type harus WANPPPConnection atau WANIPConnection" }))),
    };
    if !matches!(req.conn_mode.trim(), "IP_Routed"|"PPPoE_Routed"|"PPPoE_Bridged"|"IP_Bridged") {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "conn_mode tidak dikenal" })));
    }
    if let Some(v) = &req.vlan_id {
        let v = v.trim();
        if !v.is_empty() && v.parse::<u32>().map(|n| n > 4094).unwrap_or(true) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "VLAN ID harus angka 0-4094" })));
        }
    }
    if req.service_list.chars().any(|c| c.is_control()) || req.service_list.len() > 128
        || req.bind_interfaces.as_deref().map(|b| b.len() > 1024 || b.chars().any(|c| c.is_control())).unwrap_or(false) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Service list / bind interface tidak valid" })));
    }
    let create_new = req.create_new_object.unwrap_or(true);
    let wcd_prefix = format!("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}.", wcd);
    let wcd_exists = all_params.keys().any(|k| k.starts_with(&wcd_prefix));

    let wcd_token = if create_new && !wcd_exists {
        "{WCD}".to_string()
    } else {
        wcd.to_string()
    };
    let slot_token = if create_new {
        "{SLOT}".to_string()
    } else {
        slot.to_string()
    };
    let wcd_base = format!("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}", wcd_token);
    let base = format!("{}.{}.{}", wcd_base, slot_type, slot_token);

    let prof_id = dev.vendor_profile.as_str();
    let mut updates = Vec::new();
    let mut push_s = |name: String, val: &str, t: &str| {
        updates.push(serde_json::json!({ "name": name, "value": val, "type": t }));
    };

    // Auto-normalize ConnectionType so Bridge never sends an invalid type for WANIPConnection vs WANPPPConnection
    let raw_mode = req.conn_mode.trim();
    let conn_mode = if raw_mode.contains("Bridged") {
        if slot_type == "WANIPConnection" {
            "IP_Bridged"
        } else {
            "PPPoE_Bridged"
        }
    } else {
        raw_mode
    };
    let is_routed = conn_mode.contains("Routed");

    // Auto-detect actual vendor parameter names from device_parameters first (works on ZTE F460/F609 CT-COM, F670L, Huawei, FiberHome, CIOT!)
    let detect_leaf = |candidates: &[&str], fallback: &str| -> String {
        for cand in candidates {
            let suffix = format!(".{}", cand);
            if all_params.keys().any(|k| k.contains("WANConnectionDevice.") && k.ends_with(&suffix)) {
                return (*cand).to_string();
            }
        }
        fallback.to_string()
    };

    let svc_fallback = match prof_id {
        "huawei" => "X_HW_SERVICELIST",
        "zte" => "X_ZTE-COM_ServiceList",
        "fiberhome" => "X_FH_ServiceList",
        "ciot_xpon" => "X_CMCC_ServiceList",
        _ => "X_CT-COM_ServiceList",
    };
    let svc_param = detect_leaf(
        &[
            "X_CT-COM_ServiceList",
            "X_ZTE-COM_ServiceList",
            "X_HW_SERVICELIST",
            "X_FH_ServiceList",
            "X_CMCC_ServiceList",
        ],
        svc_fallback,
    );

    let bind_fallback = match prof_id {
        "huawei" => "X_HW_LanInterface",
        "zte" => "X_ZTE-COM_LanInterface",
        "fiberhome" => "X_FH_LanInterface",
        "ciot_xpon" => "X_CMCC_LanInterface",
        _ => "X_CT-COM_LanInterface",
    };
    let bind_param = detect_leaf(
        &[
            "X_CT-COM_LanInterface",
            "X_ZTE-COM_LanInterface",
            "X_HW_LanInterface",
            "X_FH_LanInterface",
            "X_CMCC_LanInterface",
        ],
        bind_fallback,
    );

    // Check if VLAN is configured at WANConnectionDevice.{wcd}.X_CT-COM_WANEponLinkConfig / WANGponLinkConfig (ZTE F460/F609 CT-COM!)
    let ct_link_cfg = if all_params.keys().any(|k| k.contains(".X_CT-COM_WANEponLinkConfig.VLANIDMark")) {
        Some("X_CT-COM_WANEponLinkConfig")
    } else if all_params.keys().any(|k| k.contains(".X_CT-COM_WANGponLinkConfig.VLANIDMark")) {
        Some("X_CT-COM_WANGponLinkConfig")
    } else {
        None
    };

    if let Some(ref vlan) = req.vlan_id {
        let v = vlan.trim();
        let has_vlan = !v.is_empty() && v != "0";
        if let Some(link_obj) = ct_link_cfg {
            push_s(format!("{}.{}.Enable", wcd_base, link_obj), "true", "xsd:boolean");
            if has_vlan {
                push_s(format!("{}.{}.Mode", wcd_base, link_obj), "2", "xsd:unsignedInt");
                push_s(format!("{}.{}.VLANIDMark", wcd_base, link_obj), v, "xsd:unsignedInt");
            } else {
                push_s(format!("{}.{}.Mode", wcd_base, link_obj), "0", "xsd:unsignedInt");
                push_s(format!("{}.{}.VLANIDMark", wcd_base, link_obj), "0", "xsd:unsignedInt");
            }
        } else if has_vlan {
            let vlan_param = detect_leaf(
                &["X_HW_VLAN", "X_ZTE-COM_VLANID", "X_ZTE-COM_VlanID", "X_FH_VLAN", "X_CMCC_VLANIDMark", "VLANID"],
                match prof_id {
                    "huawei" => "X_HW_VLAN",
                    "zte" => "X_ZTE-COM_VLANID",
                    "fiberhome" => "X_FH_VLAN",
                    "ciot_xpon" => "X_CMCC_VLANIDMark",
                    _ => "VLANID",
                },
            );
            if vlan_param == "X_CMCC_VLANIDMark" {
                push_s(format!("{}.X_CMCC_VLANMode", base), "1", "xsd:unsignedInt");
            }
            push_s(format!("{}.{}", base, vlan_param), v, "xsd:unsignedInt");
        }
    } else if let Some(link_obj) = ct_link_cfg {
        // Ensure EPON/GPON link config is enabled even for untagged Bridge WAN on ZTE CT-COM
        push_s(format!("{}.{}.Enable", wcd_base, link_obj), "true", "xsd:boolean");
        push_s(format!("{}.{}.Mode", wcd_base, link_obj), "0", "xsd:unsignedInt");
    }

    push_s(format!("{}.Enable", base), "true", "xsd:boolean");
    push_s(format!("{}.ConnectionType", base), conn_mode, "xsd:string");

    if is_routed {
        push_s(format!("{}.NATEnabled", base), "true", "xsd:boolean");
    }

    if !req.service_list.trim().is_empty() {
        push_s(format!("{}.{}", base, svc_param), req.service_list.trim(), "xsd:string");
    }

    // PPPoE credentials when WANPPPConnection + Routed
    if slot_type == "WANPPPConnection" && is_routed {
        if let Some(ref u) = req.pppoe_user {
            if !u.trim().is_empty() {
                push_s(format!("{}.Username", base), u.trim(), "xsd:string");
            }
        }
        if let Some(ref p) = req.pppoe_pass {
            if !p.is_empty() {
                push_s(format!("{}.Password", base), p, "xsd:string");
            }
        }
    }

    // Port Binding (LAN 1..4 / SSID 1..8, plus WAN interface itself for ZTE F670L)
    if let Some(ref binds) = req.bind_interfaces {
        let mut b_str = binds.trim().to_string();
        if !b_str.is_empty() {
            if req.is_f670l.unwrap_or(false) && !b_str.contains(&base) {
                b_str = format!("{},{}", base, b_str);
            }
            push_s(format!("{}.{}", base, bind_param), &b_str, "xsd:string");
        }
    }

    // Optional DHCP Service Enable/Disable on bound LAN/SSID (auto-detected per vendor to avoid 9005)
    if let Some(dhcp_en) = req.dhcp_enable {
        let dhcp_candidates = [
            "X_CT-COM_LanInterface-DHCPEnable",
            "X_ZTE-COM_LanInterface-DHCPEnable",
            "X_CMCC_LanInterface-DHCPEnable",
            "X_HW_DHCPEnable",
            "X_FH_DHCPEnable",
        ];
        if let Some(dhcp_leaf) = dhcp_candidates.iter().find(|cand| {
            let suffix = format!(".{}", cand);
            all_params.keys().any(|k| k.contains("WANConnectionDevice.") && k.ends_with(&suffix))
        }) {
            push_s(
                format!("{}.{}", base, dhcp_leaf),
                if dhcp_en { "true" } else { "false" },
                "xsd:boolean",
            );
        }
    }

    let tid_result = if create_new {
        if !wcd_exists {
            // Step 1: Create WANConnectionDevice.{WCD}, then auto-chain child WANIP/PPPConnection.{SLOT}, then SetParameterValues!
            st.db
                .enqueue_task(
                    &id,
                    "add_object",
                    &serde_json::json!({
                        "object_name": "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.",
                        "next_add_child": slot_type,
                        "next_set_params": updates
                    }),
                )
        } else {
            // WANConnectionDevice.{wcd} exists: create child slot, then auto-chain SetParameterValues!
            let obj_parent = format!("{}.{}.", wcd_base, slot_type);
            st.db
                .enqueue_task(
                    &id,
                    "add_object",
                    &serde_json::json!({
                        "object_name": obj_parent,
                        "next_set_params": updates
                    }),
                )
        }
    } else {
        let t = st.db.enqueue_task(&id, "set_params", &serde_json::json!({ "params": updates }));
        if t.is_ok() {
            if let Err(e) = st.db.enqueue_task(&id, "get_params", &serde_json::json!({ "paths": ["InternetGatewayDevice.WANDevice.1."] })) {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("WAN diantrekan tetapi task refresh gagal dibuat: {e}") })));
            }
        }
        t
    };
    let tid = match tid_result {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task WAN: {e}") }))),
    };
    audit(&st, "add_wan", &id, &base);

    let summon_msg = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await
    .unwrap_or_else(|e| format!("Queued ({})", e));

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "task_id": tid,
            "target_path": base,
            "params_count": updates.len(),
            "summon": summon_msg
        })),
    )
}

fn validate_port_mapping_input(req: &AddPortMappingReq) -> Result<(), &'static str> {
    if req.internal_client.trim().parse::<std::net::Ipv4Addr>().is_err() {
        return Err("IP tujuan internal harus alamat IPv4 valid");
    }
    if req.external_port == 0
        || req.external_port > 65535
        || req.internal_port == 0
        || req.internal_port > 65535
    {
        return Err("Port harus di rentang 1–65535");
    }
    if !matches!(req.protocol.trim().to_ascii_uppercase().as_str(), ""|"TCP"|"UDP"|"TCP/UDP"|"BOTH") {
        return Err("Protocol harus TCP, UDP, atau TCP/UDP");
    }
    if req.external_port_end.map(|e| e < req.external_port || e > 65535).unwrap_or(false)
        || req.internal_port_end.map(|e| e < req.internal_port || e > 65535).unwrap_or(false) {
        return Err("Port akhir rentang harus >= port awal dan <= 65535");
    }
    if !req.remote_host.trim().is_empty() && req.remote_host.trim().parse::<std::net::Ipv4Addr>().is_err() {
        return Err("Remote host harus alamat IPv4 valid atau kosong");
    }
    if req.description.chars().count() > 128 || req.description.chars().any(|c| c.is_control()) {
        return Err("Deskripsi port mapping maksimal 128 karakter");
    }
    Ok(())
}

fn build_port_mapping_updates(
    all_params: &HashMap<String, String>,
    param_prefix: &str,
    req: &AddPortMappingReq,
) -> Vec<serde_json::Value> {
    let protocol = match req.protocol.trim().to_ascii_uppercase().as_str() {
        "UDP" => "UDP",
        "TCP/UDP" | "BOTH" => "TCP/UDP",
        _ => "TCP",
    };
    let description = if req.description.trim().is_empty() {
        format!("Port-{}-{}", req.external_port, protocol)
    } else {
        req.description.trim().to_string()
    };
    let enabled = req.enabled.unwrap_or(true);
    let client_ip = req.internal_client.trim();

    let has_zte_name = all_params
        .keys()
        .any(|k| k.contains(".PortMapping.") && k.ends_with(".X_ZTE-COM_Name"));
    let has_ext_end = all_params
        .keys()
        .any(|k| k.contains(".PortMapping.") && k.ends_with(".ExternalPortEndRange"));
    let has_zte_int_end = all_params
        .keys()
        .any(|k| k.contains(".PortMapping.") && k.ends_with(".X_ZTE-COM_InternalPortEndRange"));
    let has_zte_remote_end = all_params
        .keys()
        .any(|k| k.contains(".PortMapping.") && k.ends_with(".X_ZTE-COM_RemoteHostEndRange"));

    let mut updates = vec![
        serde_json::json!({ "name": format!("{}.PortMappingEnabled", param_prefix), "value": if enabled { "true" } else { "false" }, "type": "xsd:boolean" }),
        serde_json::json!({ "name": format!("{}.PortMappingProtocol", param_prefix), "value": protocol, "type": "xsd:string" }),
        serde_json::json!({ "name": format!("{}.ExternalPort", param_prefix), "value": req.external_port.to_string(), "type": "xsd:unsignedInt" }),
        serde_json::json!({ "name": format!("{}.InternalPort", param_prefix), "value": req.internal_port.to_string(), "type": "xsd:unsignedInt" }),
        serde_json::json!({ "name": format!("{}.InternalClient", param_prefix), "value": client_ip, "type": "xsd:string" }),
        serde_json::json!({ "name": format!("{}.PortMappingDescription", param_prefix), "value": description, "type": "xsd:string" }),
    ];
    let remote_host = if req.remote_host.trim().is_empty() {
        if has_zte_name { "0.0.0.0" } else { "" }
    } else {
        req.remote_host.trim()
    };
    if !remote_host.is_empty() {
        updates.push(serde_json::json!({
            "name": format!("{}.RemoteHost", param_prefix),
            "value": remote_host,
            "type": "xsd:string"
        }));
    }
    if has_zte_remote_end {
        updates.push(serde_json::json!({
            "name": format!("{}.X_ZTE-COM_RemoteHostEndRange", param_prefix),
            "value": if remote_host.is_empty() { "0.0.0.0" } else { remote_host },
            "type": "xsd:string"
        }));
    }
    let ext_end = req.external_port_end.unwrap_or(req.external_port);
    if (has_ext_end || ext_end > req.external_port) && ext_end >= req.external_port && ext_end <= 65535 {
        updates.push(serde_json::json!({
            "name": format!("{}.ExternalPortEndRange", param_prefix),
            "value": ext_end.to_string(),
            "type": "xsd:unsignedInt"
        }));
    }
    let int_end = req.internal_port_end.unwrap_or(req.internal_port);
    if has_zte_int_end && int_end >= req.internal_port && int_end <= 65535 {
        updates.push(serde_json::json!({
            "name": format!("{}.X_ZTE-COM_InternalPortEndRange", param_prefix),
            "value": int_end.to_string(),
            "type": "xsd:unsignedInt"
        }));
    }
    if has_zte_name {
        updates.push(serde_json::json!({
            "name": format!("{}.X_ZTE-COM_Name", param_prefix),
            "value": description,
            "type": "xsd:string"
        }));
    }
    updates
}

async fn add_port_mapping(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<AddPortMappingReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Device tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    if let Err(msg) = validate_port_mapping_input(&req) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": msg })),
        );
    }

    let base = req.wan_base.trim().trim_end_matches('.').to_string();
    let valid_base = base.starts_with("InternetGatewayDevice.WANDevice.")
        && (base.contains(".WANPPPConnection.") || base.contains(".WANIPConnection."))
        && base.matches('.').count() >= 5;
    if !valid_base {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Slot WAN tujuan tidak valid" })),
        );
    }

    let mapping_base = format!("{}.PortMapping.", base);
    // {SLOT} is replaced by the instance number returned by AddObjectResponse.
    let param_prefix = format!("{}.PortMapping.{{SLOT}}", base);
    let all_params = match st.db.get_device_params_map(&id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let updates = build_port_mapping_updates(&all_params, &param_prefix, &req);

    let refresh_path = {
        let parts: Vec<&str> = base.split('.').collect();
        if parts.len() >= 3 {
            format!("{}.{}.{}.", parts[0], parts[1], parts[2])
        } else {
            "InternetGatewayDevice.WANDevice.1.".to_string()
        }
    };

    let tid = match st.db.enqueue_task(
            &id,
            "add_object",
            &serde_json::json!({
                "object_name": mapping_base,
                "next_set_params": updates,
                "refresh_path": refresh_path
            }),
        ) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };

    let summon_msg = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await
    .unwrap_or_else(|e| format!("Queued ({})", e));

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "task_id": tid,
            "target_path": param_prefix,
            "params_count": updates.len(),
            "summon": summon_msg
        })),
    )
}

async fn update_port_mapping(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(req): Json<AddPortMappingReq>,
) -> impl IntoResponse {
    let dev = match st.db.get_device(&id) {
        Ok(Some(d)) => d,
        Ok(None) => {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Device tidak ditemukan" })),
        );
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    if let Err(msg) = validate_port_mapping_input(&req) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": msg })),
        );
    }

    let object_path = req
        .object_path
        .as_deref()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_string();
    let parts: Vec<&str> = object_path.split('.').collect();
    let valid_path = object_path.starts_with("InternetGatewayDevice.WANDevice.")
        && object_path.contains(".PortMapping.")
        && parts.last().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) > 0;
    if !valid_path {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Path port mapping tidak valid" })),
        );
    }

    let all_params = match st.db.get_device_params_map(&id) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    };
    let updates = build_port_mapping_updates(&all_params, &object_path, &req);
    let tid = match st.db.enqueue_task(&id, "set_params", &serde_json::json!({ "params": updates })) { Ok(t) => t, Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Gagal membuat task: {e}") }))) };

    let summon_msg = cwmp::summon_device(
        &dev.connection_request_url,
        &dev.connection_request_user,
        &dev.connection_request_pass,
    )
    .await
    .unwrap_or_else(|e| format!("Queued ({})", e));

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "task_id": tid,
            "target_path": object_path,
            "params_count": updates.len(),
            "summon": summon_msg
        })),
    )
}

async fn serve_admin_index() -> impl IntoResponse {
    serve_asset("index.html")
}

// --- Auth & Custom Logo ---

fn extract_auth_cookie(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for p in cookie.split(';') {
        if let Some(v) = p.trim().strip_prefix("RUST_ACS_AUTH=") {
            return Some(v.to_string());
        }
    }
    None
}

async fn auth_me(State(st): State<ApiState>, headers: HeaderMap) -> impl IntoResponse {
    let s = match st.db.get_all_settings() {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "authenticated": false, "error": e.to_string() }))).into_response(),
    };
    let enabled = s.get("auth_enabled").map(|v| v != "false").unwrap_or(true);
    if !enabled {
        let main_admin = s.get("admin_user").map(|v| v.trim()).filter(|v| !v.is_empty()).unwrap_or("admin").to_string();
        return Json(serde_json::json!({ "authenticated": true, "auth_enabled": false, "user": main_admin, "display_name": "", "title": "Admin utama", "role": "admin" })).into_response();
    }
    let info = session_info(&st, &headers);
    // Nama orang + jabatan dari panel_users (admin utama tidak ada di
    // tabel itu, jadi kosong dan frontend memakai username).
    let (display_name, mut title) = info.as_ref()
        .and_then(|i| st.db.panel_user(&i.username).ok().flatten())
        .map(|u| (u.display_name, u.title))
        .unwrap_or_default();
    // Admin utama tidak ada di panel_users, tetapi jabatannya ada:
    // "Admin utama" (sama seperti barisnya di daftar Pengguna). Header
    // wajib menampilkan jabatan bila ada, jadi jangan kosongkan.
    if title.trim().is_empty() {
        let main_admin = s.get("admin_user").map(|v| v.trim()).filter(|v| !v.is_empty()).unwrap_or("admin");
        if info.as_ref().map(|i| i.username.eq_ignore_ascii_case(main_admin)).unwrap_or(false) {
            title = "Admin utama".to_string();
        }
    }
    Json(serde_json::json!({
        "authenticated": info.is_some(),
        "auth_enabled": true,
        "user": info.as_ref().map(|i| i.username.clone()).unwrap_or_default(),
        "display_name": display_name,
        "title": title,
        "role": info.as_ref().map(|i| i.role.clone()).unwrap_or_default()
    })).into_response()
}

async fn auth_login(
    State(st): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<LoginReq>,
) -> impl IntoResponse {
    let attempt_key = format!("{}|{}", peer.ip(), req.username.trim().to_lowercase());
    let now = Instant::now();

    {
        let mut limits = st.login_limits.lock().unwrap();
        limits.retain(|_, e| e.locked_until.map(|u| u > now).unwrap_or(false) || now.duration_since(e.first_failure) <= LOGIN_FAILURE_WINDOW);
        if limits.len() > 10000 && !limits.contains_key(&attempt_key) {
            return (StatusCode::TOO_MANY_REQUESTS, Json(serde_json::json!({ "ok": false, "error": "Terlalu banyak percobaan login" }))).into_response();
        }
        let entry = limits.entry(attempt_key.clone()).or_insert(LoginAttempt {
            failures: 0,
            first_failure: now,
            locked_until: None,
        });
        if let Some(until) = entry.locked_until {
            if now < until {
                let secs = until.duration_since(now).as_secs().max(1);
                let minutes = (secs + 59) / 60;
                let mut h = HeaderMap::new();
                h.insert(header::RETRY_AFTER, secs.to_string().parse().unwrap());
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    h,
                    Json(serde_json::json!({
                        "ok": false,
                        "error": format!("Terlalu banyak percobaan login. Coba lagi dalam {} menit.", minutes)
                    })),
                ).into_response();
            }
            entry.locked_until = None;
            entry.failures = 0;
            entry.first_failure = now;
        }
        if now.duration_since(entry.first_failure) > LOGIN_FAILURE_WINDOW {
            entry.failures = 0;
            entry.first_failure = now;
        }
    }

    let s = match st.db.get_all_settings() {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Database tidak terbaca: {e}") }))).into_response(),
    };
    let u = s.get("admin_user").map(|v| v.trim()).filter(|v| !v.is_empty()).unwrap_or("admin");
    let p = s.get("admin_pass").map(|v| v.as_str()).filter(|v| !v.is_empty()).unwrap_or("admin123");
    let username = req.username.trim().to_string();
    // User panel tambahan (teknisi/viewer/admin) hash aman; admin utama
    // dari Pengaturan tetap jalan seperti sebelumnya.
    let panel_user = match st.db.panel_user(&username) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Database tidak terbaca: {e}") }))).into_response(),
    };
    let (login_ok, role) = match &panel_user {
        Some(user) if !username.eq_ignore_ascii_case(u) => (
            user.enabled && matches!(user.role.as_str(), "admin"|"teknisi"|"viewer")
                && crate::db::verify_panel_password(&req.password, &user.password_hash),
            user.role.clone(),
        ),
        _ => (username.eq_ignore_ascii_case(u) && req.password == p, "admin".to_string()),
    };
    if login_ok {
        audit_actor_role(&st, &username, &role, "login", "panel", &format!("Login berhasil dari {}", peer.ip()));
        st.login_limits.lock().unwrap().remove(&attempt_key);
        let tok = uuid::Uuid::new_v4().to_string();
        st.auth_tokens.lock().unwrap().insert(tok.clone(), SessionInfo {
            username: username.clone(), role: role.clone(),
            expires: Instant::now() + Duration::from_secs(86400),
        });
        let mut h = HeaderMap::new();
        h.insert(
            header::SET_COOKIE,
            format!("RUST_ACS_AUTH={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=86400", tok)
                .parse()
                .unwrap(),
        );
        (StatusCode::OK, h, Json(serde_json::json!({ "ok": true, "role": role }))).into_response()
    } else {
        let mut locked_now = false;
        {
            let mut limits = st.login_limits.lock().unwrap();
            let entry = limits.entry(attempt_key).or_insert(LoginAttempt {
                failures: 0,
                first_failure: now,
                locked_until: None,
            });
            if now.duration_since(entry.first_failure) > LOGIN_FAILURE_WINDOW {
                entry.failures = 0;
                entry.first_failure = now;
            }
            entry.failures += 1;
            if entry.failures >= LOGIN_MAX_FAILURES {
                entry.locked_until = Some(now + LOGIN_LOCKOUT_DURATION);
                locked_now = true;
            }
        }
        audit_actor_role(&st, &username, &role, if locked_now { "login_locked" } else { "login_failed" }, "panel", &format!("Login gagal dari {}", peer.ip()));
        if locked_now {
            let mut h = HeaderMap::new();
            h.insert(
                header::RETRY_AFTER,
                LOGIN_LOCKOUT_DURATION.as_secs().to_string().parse().unwrap(),
            );
            (
                StatusCode::TOO_MANY_REQUESTS,
                h,
                Json(serde_json::json!({
                    "ok": false,
                    "error": "Terlalu banyak percobaan login yang gagal. Login dikunci sementara selama 15 menit."
                })),
            ).into_response()
        } else {
            (
                StatusCode::UNAUTHORIZED,
                HeaderMap::new(),
                Json(serde_json::json!({ "ok": false, "error": "Username atau password salah" })),
            ).into_response()
        }
    }
}

async fn auth_logout(State(st): State<ApiState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(tok) = extract_auth_cookie(&headers) {
        let removed = st.auth_tokens.lock().unwrap().remove(&tok);
        if let Some(info) = removed {
            audit_actor_role(&st, &info.username, &info.role, "logout", "panel", "Logout dari panel");
        }
    }
    let mut h = HeaderMap::new();
    h.insert(
        header::SET_COOKIE,
        "RUST_ACS_AUTH=; Path=/; HttpOnly; Max-Age=0".parse().unwrap(),
    );
    (StatusCode::OK, h, Json(serde_json::json!({ "ok": true })))
}

async fn upload_logo(_headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    if body.is_empty() || body.len() > 2 * 1024 * 1024 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Ukuran logo maksimal 2MB" })),
        );
    }
    let bytes = body.as_ref();
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Format logo tidak didukung. Gunakan PNG, JPG, atau WebP (SVG tidak diizinkan)."
            })),
        );
    };
    let fname = format!("custom-logo.{}", ext);
    let tmp = format!("{fname}.tmp-{}", uuid::Uuid::new_v4());
    // Tulis file baru dulu; logo lama hanya dihapus sesudah pengganti
    // berhasil ditulis, agar kegagalan tulis tidak menghilangkan logo.
    let written = std::fs::write(&tmp, &body).and_then(|_| std::fs::rename(&tmp, &fname));
    match written {
        Ok(_) => {
            for old in ["custom-logo.png", "custom-logo.jpg", "custom-logo.svg", "custom-logo.webp"] {
                if old != fname { let _ = std::fs::remove_file(old); }
            }
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "file": fname, "size": body.len() })))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() })))
        }
    }
}

async fn get_logo(headers: HeaderMap) -> impl IntoResponse {
    for (fname, mime) in [
        ("custom-logo.png", "image/png"),
        ("custom-logo.jpg", "image/jpeg"),
        ("custom-logo.webp", "image/webp"),
    ] {
        if let Ok(bytes) = tokio::fs::read(fname).await {
            let etag = format!("\"{:x}\"", md5::compute(&bytes));
            let not_modified = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok())
                .map(|value| value.split(',').any(|part| part.trim() == etag))
                .unwrap_or(false);
            if not_modified {
                return (
                    StatusCode::NOT_MODIFIED,
                    [
                        (header::ETAG, etag),
                        (header::CACHE_CONTROL, "no-cache".to_string()),
                    ],
                )
                    .into_response();
            }
            return (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.to_string()),
                    (header::CACHE_CONTROL, "no-cache".to_string()),
                    (header::ETAG, etag),
                ],
                bytes,
            )
                .into_response();
        }
    }
    (
        StatusCode::NOT_FOUND,
        [(header::CACHE_CONTROL, "no-store".to_string())],
    )
        .into_response()
}

async fn delete_logo() -> impl IntoResponse {
    let mut removed = 0usize;
    for old in ["custom-logo.png", "custom-logo.jpg", "custom-logo.svg", "custom-logo.webp"] {
        match std::fs::remove_file(old) {
            Ok(()) => removed += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
        }
    }
    if removed == 0 {
        (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Tidak ada logo kustom" })))
    } else {
        (StatusCode::OK, Json(serde_json::json!({ "ok": true, "deleted": removed })))
    }
}

// --- Admin UI CRUD for GenieACS Core Objects (Presets, Provisions, Virtual Parameters, Files) ---

async fn acs_list_presets(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.list_presets() {
        Ok(items) => (StatusCode::OK, Json(serde_json::to_value(items).unwrap_or_default())).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}
async fn acs_save_preset(
    State(st): State<ApiState>,
    Json(p): Json<crate::db::PresetRecord>,
) -> impl IntoResponse {
    let mut p = p;
    p.id = p.id.trim().to_string();
    if p.id.is_empty() || p.id.chars().count() > 128 {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "ID Preset wajib diisi (maks 128 karakter)" })));
    }
    if !p.events.is_object() || !p.configurations.is_array() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Preset: events harus object, configurations harus array" })));
    }
    match st.db.upsert_preset(&p) {
        Ok(_) => { audit(&st, "acs_save_preset", &p.id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn acs_delete_preset(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_preset(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Preset tidak ditemukan" }))),
        Ok(_) => { audit(&st, "acs_delete_preset", &id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn acs_list_provisions(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.list_provisions() {
        Ok(items) => (StatusCode::OK, Json(serde_json::to_value(items).unwrap_or_default())).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}
async fn acs_save_provision(
    State(st): State<ApiState>,
    Json(r): Json<crate::db::ScriptRecord>,
) -> impl IntoResponse {
    if r.id.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nama Provision wajib diisi" })));
    }
    if r.script.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Script tidak boleh kosong" })));
    }
    match st.db.upsert_provision(r.id.trim(), &r.script) {
        Ok(_) => { audit(&st, "acs_save_provision", r.id.trim(), ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn acs_delete_provision(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_provision(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Provision tidak ditemukan" }))),
        Ok(_) => { audit(&st, "acs_delete_provision", &id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn acs_list_vparams(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.list_virtual_parameters() {
        Ok(items) => (StatusCode::OK, Json(serde_json::to_value(items).unwrap_or_default())).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}
async fn acs_save_vparam(
    State(st): State<ApiState>,
    Json(r): Json<crate::db::ScriptRecord>,
) -> impl IntoResponse {
    if r.id.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Nama Virtual Parameter wajib diisi" })));
    }
    if r.script.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Script tidak boleh kosong" })));
    }
    match st.db.upsert_virtual_parameter(r.id.trim(), &r.script) {
        Ok(_) => { audit(&st, "acs_save_vparam", r.id.trim(), ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}
async fn acs_delete_vparam(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_virtual_parameter(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "Virtual Parameter tidak ditemukan" }))),
        Ok(_) => { audit(&st, "acs_delete_vparam", &id, ""); (StatusCode::OK, Json(serde_json::json!({ "ok": true }))) }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn acs_list_files(State(st): State<ApiState>) -> impl IntoResponse {
    match st.db.list_acs_files() {
        Ok(items) => (StatusCode::OK, Json(serde_json::to_value(items).unwrap_or_default())).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}
async fn acs_delete_file(State(st): State<ApiState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.db.delete_acs_file(&id) {
        Ok(0) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "ok": false, "error": "File tidak ditemukan" }))),
        Ok(_) => {
            let safe = crate::nbi::acs_file_disk_name(&id);
            match std::fs::remove_file(format!("acs_files/{}", safe)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": format!("Record terhapus tetapi file di disk gagal dihapus: {e}") }))),
            }
            audit(&st, "acs_delete_file", &id, "");
            (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn serve_static(Path(path): Path<String>) -> impl IntoResponse {
    let clean = path.trim_start_matches('/');
    if clean.is_empty() {
        return serve_asset("index.html");
    }
    if WebAssets::get(clean).is_none()
        && !clean.starts_with("api/")
        && (!clean.contains('.') || clean.starts_with("devices/"))
    {
        // SPA fallback: direct URL visits like /devices or /devices/<id> serve the app shell.
        return serve_asset("index.html");
    }
    serve_asset(clean)
}

fn serve_asset(path: &str) -> impl IntoResponse {
    match WebAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.as_ref().to_string()),
                    // Aset UI tertanam di binary: jangan biarkan browser/CDN
                    // menyajikan JS lama sesudah upgrade (fitur baru hilang,
                    // password lama tampil plaintext dari cache).
                    (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate".to_string()),
                ],
                content.data.into_owned(),
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "404 Not Found").into_response(),
    }
}

#[cfg(test)]
mod role_tests {
    use super::*;
    #[test]
    fn skor_pon_penuh_tidak_seratus() {
        // Semua online + sinyal bagus tetapi PON penuh 64/64: maks 74.
        assert_eq!(pon_health_score(64, 64, 0, 64), Some(74));
        assert_eq!(pon_health_score(70, 70, 0, 64), Some(74));
        // Hampir penuh 58/64 (90,6%): maks 89, bukan Baik/100.
        assert_eq!(pon_health_score(58, 58, 0, 64), Some(89));
        // Di bawah 90% dan semua sehat: 100 memang layak.
        assert_eq!(pon_health_score(51, 51, 0, 64), Some(100));
        // Semua offline = 0 (bukan 30 dari sinyal tak terbaca).
        assert_eq!(pon_health_score(10, 0, 0, 64), Some(0));
        // Separuh online, 2 dari 5 yang online lemah: 35 + 9 = 44.
        assert_eq!(pon_health_score(10, 5, 2, 64), Some(44));
        assert_eq!(pon_health_score(0, 0, 0, 64), None);
    }
    #[test]
    fn role_permissions() {
        use axum::http::Method;
        assert!(role_allowed("admin", &Method::POST, "/api/settings"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/devices/x/reboot"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/devices/x/wifi"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/devices/x/note"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/settings"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/devices/bulk-delete"));
        assert!(!role_allowed("teknisi", &Method::DELETE, "/api/devices/x"));
        assert!(!role_allowed("teknisi", &Method::GET, "/api/settings"));
        // Pusat Kendali boleh dibaca semua role login; penyaringan bagian
        // sensitif (audit/keamanan/cadangan) dilakukan di Db::insights.
        assert!(role_allowed("admin", &Method::GET, "/api/insights"));
        assert!(role_allowed("teknisi", &Method::GET, "/api/insights"));
        assert!(role_allowed("viewer", &Method::GET, "/api/insights"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/insights"));
        assert!(!role_allowed("viewer", &Method::POST, "/api/insights"));
        assert!(role_allowed("viewer", &Method::GET, "/api/devices"));
        assert!(role_allowed("viewer", &Method::GET, "/api/olt"));
        assert!(role_allowed("viewer", &Method::GET, "/api/olts"));
        assert!(!role_allowed("viewer", &Method::POST, "/api/olts"));
        assert!(!role_allowed("viewer", &Method::POST, "/api/olts/1/poll"));
        assert!(!role_allowed("viewer", &Method::GET, "/api/olt/export.csv"));
        assert!(role_allowed("teknisi", &Method::GET, "/api/olts"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/olts/1/poll"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/olts/1/test"));
        assert!(role_allowed("teknisi", &Method::POST, "/api/olts/poll-all"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/olts"));
        assert!(!role_allowed("teknisi", &Method::PUT, "/api/olts/1"));
        assert!(!role_allowed("teknisi", &Method::DELETE, "/api/olts/1"));
        assert!(role_allowed("admin", &Method::POST, "/api/olts"));
        assert!(role_allowed("admin", &Method::DELETE, "/api/olts/1"));
        // MikroTik: semua role login boleh lihat, hanya admin mengelola
        // dan mengunduh backup config.
        assert!(role_allowed("viewer", &Method::GET, "/api/mikrotiks"));
        assert!(role_allowed("teknisi", &Method::GET, "/api/mikrotiks"));
        assert!(!role_allowed("viewer", &Method::POST, "/api/mikrotiks"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/mikrotiks"));
        assert!(!role_allowed("teknisi", &Method::PUT, "/api/mikrotiks/1"));
        assert!(!role_allowed("teknisi", &Method::DELETE, "/api/mikrotiks/1"));
        assert!(!role_allowed("teknisi", &Method::POST, "/api/mikrotiks/1/backup"));
        assert!(!role_allowed("viewer", &Method::GET, "/api/mikrotiks/1/backups/2/download"));
        assert!(!role_allowed("teknisi", &Method::GET, "/api/mikrotiks/1/backups/2/download"));
        assert!(role_allowed("admin", &Method::GET, "/api/mikrotiks/1/backups/2/download"));
        assert!(!role_allowed("viewer", &Method::POST, "/api/devices/x/reboot"));
        assert!(!role_allowed("viewer", &Method::GET, "/api/backup.db"));
        assert!(!role_allowed("viewer", &Method::GET, "/api/faults"));
        assert!(!role_allowed("teknisi", &Method::GET, "/api/tasks"));
        assert!(redact_task_payload("bukan json password=rahasia").contains("tidak terbaca"));
        assert!(!redact_task_payload(r#"{"params":[{"name":"X.Password","value":"rahasia"}]}"#).contains("rahasia"));
        assert!(!redact_task_payload(r#"{"alarm_webhook_secret":"rahasia"}"#).contains("rahasia"));
        // Lihat password WiFi: admin dapat nilai asli, teknisi/viewer ••••••,
        // password PPPoE tetap tersamar walau admin.
        let wifi = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase";
        assert_eq!(mask_param_value(wifi, "rahasia123", true), "rahasia123");
        assert_eq!(mask_param_value(wifi, "rahasia123", false), "••••••");
        assert_eq!(mask_param_value("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", "rahasia123", true), "••••••");
        assert_eq!(mask_param_value(wifi, "", true), "");
    }

    // ---- Regresi audit live 0.3.22: snapshot basi tidak boleh
    // menahan request di belakang hitungan berat. ----

    type SwrTestCache = Arc<Mutex<Option<(Instant, String)>>>;

    fn swr_test_peek(
        cache: &SwrTestCache,
    ) -> impl Fn() -> Option<(Duration, String)> + Send + Sync + 'static {
        let cache = cache.clone();
        move || {
            cache
                .lock()
                .ok()
                .and_then(|c| c.as_ref().map(|(at, v)| (at.elapsed(), v.clone())))
        }
    }

    fn swr_test_store(cache: &SwrTestCache) -> impl Fn(String) + Send + Sync + 'static {
        let cache = cache.clone();
        move |value| {
            if let Ok(mut c) = cache.lock() {
                *c = Some((Instant::now(), value));
            }
        }
    }

    #[tokio::test]
    async fn swr_basi_segera_dengan_umur_saat_hitung_lambat() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache: SwrTestCache = Arc::new(Mutex::new(Some((
            Instant::now() - Duration::from_secs(600),
            "basi".to_string(),
        ))));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let calls = Arc::new(AtomicUsize::new(0));
        let slow_compute = |calls: Arc<AtomicUsize>| {
            move || async move {
                calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(1_500)).await;
                Ok::<String, String>("segar".to_string())
            }
        };
        let started = Instant::now();
        let outcome = swr_cached(
            lock.clone(),
            "tes",
            Duration::from_secs(10),
            Duration::ZERO,
            swr_test_peek(&cache),
            swr_test_store(&cache),
            slow_compute(calls.clone()),
        )
        .await
        .unwrap();
        // Basi dikembalikan segera (jauh di bawah lama hitung)
        // beserta umurnya, refresh jalan di latar.
        assert_eq!(outcome.value, "basi");
        assert!(outcome.age >= Duration::from_secs(600), "{:?}", outcome.age);
        assert!(outcome.refreshing);
        assert!(started.elapsed() < Duration::from_millis(500),
            "{:?}", started.elapsed());
        // Pemanggil kedua selama refresh jalan: tetap basi segera,
        // tidak memulai hitungan kedua (single-flight).
        let outcome2 = swr_cached(
            lock.clone(),
            "tes",
            Duration::from_secs(10),
            Duration::ZERO,
            swr_test_peek(&cache),
            swr_test_store(&cache),
            slow_compute(calls.clone()),
        )
        .await
        .unwrap();
        assert_eq!(outcome2.value, "basi");
        // Task latar mungkin belum sempat jalan; yang penting
        // tidak ada hitungan kedua yang dimulai.
        assert!(calls.load(Ordering::SeqCst) <= 1);
        // Refresh latar selesai: bacaan berikutnya segar.
        tokio::time::sleep(Duration::from_millis(1_800)).await;
        let outcome3 = swr_cached(
            lock,
            "tes",
            Duration::from_secs(10),
            Duration::ZERO,
            swr_test_peek(&cache),
            swr_test_store(&cache),
            slow_compute(calls.clone()),
        )
        .await
        .unwrap();
        assert_eq!(outcome3.value, "segar");
        assert!(!outcome3.refreshing);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn swr_tanpa_cache_tunggu_terbatas_lalu_pulih_dari_latar() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache: SwrTestCache = Arc::new(Mutex::new(None));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let calls = Arc::new(AtomicUsize::new(0));
        let compute = |calls: Arc<AtomicUsize>| {
            move || async move {
                calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(800)).await;
                Ok::<String, String>("pertama".to_string())
            }
        };
        let started = Instant::now();
        let err = swr_cached(
            lock.clone(),
            "tes",
            Duration::from_secs(10),
            Duration::from_millis(200),
            swr_test_peek(&cache),
            swr_test_store(&cache),
            compute(calls.clone()),
        )
        .await;
        assert!(err.is_err());
        assert!(started.elapsed() < Duration::from_millis(700),
            "{:?}", started.elapsed());
        // Refresh latar tetap selesai; panggilan berikutnya
        // membaca cache tanpa hitungan kedua.
        tokio::time::sleep(Duration::from_millis(900)).await;
        let outcome = swr_cached(
            lock,
            "tes",
            Duration::from_secs(10),
            Duration::from_secs(2),
            swr_test_peek(&cache),
            swr_test_store(&cache),
            compute(calls.clone()),
        )
        .await
        .unwrap();
        assert_eq!(outcome.value, "pertama");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn swr_bersamaan_satu_hitung_saja() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache: SwrTestCache = Arc::new(Mutex::new(None));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let calls = Arc::new(AtomicUsize::new(0));
        let one = |cache: &SwrTestCache,
                   lock: &Arc<tokio::sync::Mutex<()>>,
                   calls: &Arc<AtomicUsize>| {
            let calls = calls.clone();
            swr_cached(
                lock.clone(),
                "tes",
                Duration::from_secs(10),
                Duration::from_secs(3),
                swr_test_peek(cache),
                swr_test_store(cache),
                move || async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    Ok::<String, String>("bersama".to_string())
                },
            )
        };
        let (a, b, c, d) = tokio::join!(
            one(&cache, &lock, &calls),
            one(&cache, &lock, &calls),
            one(&cache, &lock, &calls),
            one(&cache, &lock, &calls),
        );
        for outcome in [a, b, c, d] {
            assert_eq!(outcome.unwrap().value, "bersama");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn snapshot_kanonis_disaring_per_role_jam_sama() {
        let canonical = serde_json::json!({
            "generated_at": "2026-12-24T00:05:00Z",
            "role": "admin",
            "security": [
                { "key": "https", "label": "HTTPS", "detail": "lama" },
                { "key": "lain", "label": "Lain", "detail": "rahasia" },
            ],
            "backup": { "status": "ok", "items": [1] },
            "audit": [{ "title": "x", "detail": "y" }],
            "priorities": [
                { "kind": "security", "title": "s" },
                { "kind": "backup", "title": "b" },
                { "kind": "rx", "title": "r" },
            ],
            "summary": { "priorities": 3, "pending_tasks": 2 },
        });
        let viewer = insights_for_role(&canonical, "viewer", Some(true));
        assert_eq!(viewer["generated_at"], canonical["generated_at"]);
        assert_eq!(viewer["role"], "viewer");
        assert_eq!(viewer["security"][0]["key"], "admin_only");
        assert_eq!(viewer["priorities"].as_array().unwrap().len(), 1);
        assert_eq!(viewer["summary"]["priorities"], 1);
        assert_eq!(viewer["summary"]["pending_tasks"], 2);
        let admin = insights_for_role(&canonical, "admin", Some(false));
        assert_eq!(admin["security"][0]["ok"], false);
        assert_eq!(admin["security"][1]["detail"], "rahasia");
        assert_eq!(admin["priorities"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn force_refresh_menunggu_nilai_baru_atau_jujur_belum_selesai() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache: SwrTestCache = Arc::new(Mutex::new(Some((
            Instant::now() - Duration::from_secs(600),
            "basi".to_string(),
        ))));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let calls = Arc::new(AtomicUsize::new(0));
        // Hitung lambat: force dengan tunggu pendek mengembalikan
        // nilai lama + refreshing (jujur), bukan cap baru palsu.
        let slow = |calls: Arc<AtomicUsize>| {
            move || async move {
                calls.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(900)).await;
                Ok::<String, String>("segar".to_string())
            }
        };
        let outcome = swr_force_refresh(
            lock.clone(), "tes", Duration::from_millis(200),
            swr_test_peek(&cache), swr_test_store(&cache),
            slow(calls.clone()),
        ).await.unwrap();
        assert_eq!(outcome.value, "basi");
        assert!(outcome.refreshing);
        // Force berikutnya mengantre hitungan BARU sesudah klik
        // itu (bukan cukup menunggu hitungan force pertama).
        let outcome2 = swr_force_refresh(
            lock, "tes", Duration::from_secs(3),
            swr_test_peek(&cache), swr_test_store(&cache),
            slow(calls.clone()),
        ).await.unwrap();
        assert_eq!(outcome2.value, "segar");
        assert!(!outcome2.refreshing);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn snapshot_state_force_antre_dan_error_tercatat() {
        let mut state = SnapshotState::default();
        let (seq1, spawn1) = state.claim();
        assert!(spawn1);
        // Force saat hitungan lama berjalan: sequence baru antre.
        let (seq2, spawn2) = state.claim_force();
        assert!(seq2 > seq1 && !spawn2);
        // Force lain bergabung ke antrean yang sama.
        assert_eq!(state.claim_force().0, seq2);
        state.finish(seq1, true, None, 120);
        assert_eq!(state.running_seq, Some(seq2));
        state.finish(seq2, false, Some("gagal tes".into()), 50);
        assert!(!state.refreshing());
        assert_eq!(state.last_error.as_deref(), Some("gagal tes"));
        assert_eq!(state.last_success_seq, seq1);
    }
}
