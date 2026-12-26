mod api;
mod briefing;
mod cwmp;
mod db;
mod integrations;
mod mikrotik;
mod nbi;
mod olt;
mod rx_compare;
mod telegram_backup;
mod vendor;

use axum::{routing::any, Router};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args()
        .skip(1)
        .any(|a| a == "--version" || a == "-V" || a == "version")
    {
        println!("rust-acs {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rust_acs=info,tower_http=info".into()),
        )
        .init();

    let cwmp_port: u16 = std::env::var("CWMP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7547);
    let admin_port: u16 = std::env::var("ADMIN_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15100);
    let nbi_port: u16 = std::env::var("NBI_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7557);
    let db_path = std::env::var("DB_PATH").unwrap_or_else(|_| "rust-acs.db".to_string());
    let profiles_dir = std::env::var("PROFILES_DIR").ok();

    // Patokan sederhana repo rujukan: port hidup dulu. Rotasi disk,
    // backup, dan maintenance tidak boleh menahan listener panel
    // (0.3.34: rotasi 353 MB sebelum bind, curl connection refused).
    let cwmp_addr = SocketAddr::from(([0, 0, 0, 0], cwmp_port));
    let admin_addr = SocketAddr::from(([0, 0, 0, 0], admin_port));
    let nbi_addr = SocketAddr::from(([0, 0, 0, 0], nbi_port));
    let cwmp_listener = tokio::net::TcpListener::bind(cwmp_addr).await?;
    let admin_listener = tokio::net::TcpListener::bind(admin_addr).await?;
    let nbi_listener = tokio::net::TcpListener::bind(nbi_addr).await?;
    let database = db::Db::open(&db_path)?;
    match database.reset_running_tasks() {
        Ok(n) if n > 0 => info!("Reset {} orphan running task(s) to pending at startup", n),
        Ok(_) => {}
        Err(err) => tracing::warn!("Failed to reset orphan running tasks: {err}"),
    }
    let vendor_engine = vendor::VendorEngine::load(profiles_dir.as_deref(), Some(database.clone()));

    info!(
        "Loaded {} ONT vendor profiles (DB: {})",
        vendor_engine.len(),
        db_path
    );
    if let Ok(s) = database.get_all_settings() {
        let cu = s.get("cr_username").filter(|v| !v.trim().is_empty()).map(|v| v.as_str()).unwrap_or("acs");
        let cp = s.get("cr_password").filter(|v| !v.trim().is_empty()).map(|v| v.as_str()).unwrap_or("acs123");
        cwmp::set_global_cr_creds(cu, cp);
    }

    let cwmp_state = cwmp::CwmpState::new(database.clone(), vendor_engine.clone());
    let cwmp_sessions = cwmp_state.sessions.clone();
    let cwmp_app = Router::new()
        .route("/", any(cwmp::cwmp_handler))
        .route("/{*path}", any(cwmp::cwmp_handler))
        .with_state(cwmp_state);

    // Sesi WhatsApp briefing di samping DB ACS (bukan di repo); bisa
    // diarahkan ulang lewat WA_BRIEFING_DB_PATH.
    let wa_session_path = std::env::var("WA_BRIEFING_DB_PATH")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            let db = std::path::Path::new(&db_path);
            match db.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => {
                    parent.join("whatsapp-briefing.db")
                }
                _ => std::path::PathBuf::from("whatsapp-briefing.db"),
            }
        });
    let briefing_wa = briefing::WaManager::new(wa_session_path);

    let api_state = api::ApiState {
        db: database.clone(),
        vendor: vendor_engine.clone(),
        auth_tokens: Arc::new(Mutex::new(std::collections::HashMap::new())),
        login_limits: Arc::new(Mutex::new(std::collections::HashMap::new())),
        briefing_wa: briefing_wa.clone(),
        insights_cache: Arc::new(Mutex::new(std::collections::HashMap::new())),
        insights_lock: Arc::new(tokio::sync::Mutex::new(())),
        snapshot_state: Arc::new(Mutex::new(api::SnapshotState::default())),
        briefing_preview_cache: Arc::new(Mutex::new(None)),
    };
    // Snapshot panel dihitung sejak server naik dan disegarkan
    // berkala di latar: Dasbor/Pusat/TV/Cindy tidak menunggu
    // halaman pertama dibuka dan tidak basi belasan menit.
    let admin_app = api::admin_router(api_state.clone());
    let nbi_app = nbi::nbi_router(nbi::NbiState {
        db: database.clone(),
        vendor: vendor_engine.clone(),
    });

    api::ensure_insights_refresher(&api_state);
    // Rotasi disk sesudah listener terikat, ditunda 30 detik agar
    // panel/CWMP/NBI menjawab dulu; tetap ketat (update-backups
    // simpan 2, cadangan simpan 3, CSV lama dibersihkan).
    let prune_db_path = db_path.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let _ = tokio::task::spawn_blocking(move || {
            api::update::prune_acs_disk_on_startup(&prune_db_path);
        }).await;
    });

    // Keep SQLite WAL bounded under heavy CWMP write bursts (checkpoint can
    // otherwise starve while many ONTs are reporting concurrently).
    let checkpoint_db = database.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            {
                let cutoff = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) - 300;
                if let Ok(mut sessions) = cwmp_sessions.lock() {
                    sessions.retain(|_, s| s.last_seen >= cutoff);
                }
            }
            let db = checkpoint_db.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = db.reset_stale_running_tasks(300);
                let _ = db.checkpoint_wal_passive();
            })
            .await;
        }
    });


    // Alarm webhook opsional (nonaktif default): cek offline/RX kritis tiap
    // menit, cooldown per perangkat+jenis di DB agar tidak spam.
    let alarm_db = database.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let settings = alarm_db.get_all_settings().unwrap_or_default();
            { let db = alarm_db.clone();
              let _ = tokio::task::spawn_blocking(move || db.record_status_snapshot()).await; }
            if settings.get("report_auto_enabled").map(|v| v == "true").unwrap_or(false) {
                let retention = settings.get("report_retention_days").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(30);
                let db = alarm_db.clone();
                let _ = tokio::task::spawn_blocking(move || db.scheduled_report_csv(retention)).await;
            }
            // Backup lokal lama hanya bila Telegram dimatikan Imam;
            // bawaan sekarang backup ke Telegram jam 00.00 WIB.
            if settings.get("telegram_backup_enabled").map(|v| v == "false").unwrap_or(false)
                && settings.get("backup_auto_enabled").map(|v| v == "true").unwrap_or(false) {
                let retention = settings.get("backup_retention_days").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(14);
                let db = alarm_db.clone();
                let _ = tokio::task::spawn_blocking(move || db.scheduled_backup(retention)).await;
            }
            if settings.get("alarm_webhook_enabled").map(|v| v != "true").unwrap_or(true) { continue; }
            let cooldown = settings.get("alarm_webhook_cooldown_secs").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(3600).clamp(300, 86400);
            let db = alarm_db.clone();
            let candidates = tokio::task::spawn_blocking(move || db.alarm_candidates()).await.ok().and_then(|r| r.ok()).unwrap_or_default();
            for c in candidates {
                let db = alarm_db.clone();
                let (device_id, kind) = (c.device_id.clone(), c.kind.clone());
                let claimed = tokio::task::spawn_blocking(move || db.claim_alarm(&device_id, &kind, cooldown)).await.ok().and_then(|r| r.ok()).unwrap_or(false);
                if !claimed { continue; }
                let payload = serde_json::json!({
                    "app": "Gobes Net ACS", "version": env!("CARGO_PKG_VERSION"),
                    "kind": c.kind, "device_id": c.device_id, "serial": c.serial_number,
                    "model": c.model_name, "pppoe": c.pppoe_username,
                    "rx_power": c.rx_power, "last_inform": c.last_inform,
                    "olt_id": c.olt_id, "olt_name": c.olt_name,
                    "sent_at": db::now_rfc3339(),
                });
                if let Err(e) = api::send_alarm_webhook(&alarm_db, payload).await {
                    tracing::warn!("Alarm webhook gagal: {e}");
                    // Kirim gagal tidak boleh menghabiskan cooldown:
                    // lepas klaim agar dicoba lagi pada siklus berikut.
                    let db = alarm_db.clone();
                    let _ = tokio::task::spawn_blocking(move || db.release_alarm(&c.device_id, &c.kind)).await;
                }
            }
        }
    });

    // Polling SmartOLT per OLT di loop sendiri, dicek tiap 1 detik:
    // jeda 300 detik berarti polling berikutnya mulai pada detik
    // ke-300 dari awal polling sebelumnya, bukan menunggu siklus
    // alarm 60 detik + pekerjaan lain di loop itu. Berurutan antar
    // OLT agar walk SNMP tidak menumpuk di STB kecil.
    let olt_db = database.clone();
    // Loop OLT seluruhnya sinkron (query DB tiap detik + walk SNMP):
    // jalankan di thread blocking khusus, bukan worker async yang
    // juga melayani panel admin.
    std::thread::spawn(move || loop {
        let due_olts: Vec<db::OltRecord> = olt_db.list_olts().unwrap_or_default()
            .into_iter()
            .filter(|o| o.polling_enabled && db::olt_poll_due(&o.last_poll_at, o.poll_secs))
            .collect();
        for olt in due_olts {
            let (olt_id, olt_name) = (olt.id, olt.name.clone());
            match olt::poll_olt(&olt_db, olt_id) {
                Ok(count) => info!("SmartOLT {olt_name}: {count} ONU terbaca"),
                Err(e) => tracing::warn!("SmartOLT {olt_name} polling gagal: {e}"),
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    });

    // Backfill/maintenance berat sekali jalan di latar sesudah
    // listener terikat: panel menjawab dulu, backfill menyusul
    // tanpa memblokir startup (dulu di Db::open sebelum bind).
    let maintenance_db = database.clone();
    tokio::task::spawn_blocking(move || {
        maintenance_db.run_deferred_maintenance();
    });

    // MikroTik TIDAK dipolling latar (keputusan Imam 2026-12-25:
    // CPU router naik, ACS fokus modem/OLT saja). Tidak ada polling
    // berkala PPPoE/voucher/trafik/top pengguna dan tidak ada backup
    // terjadwal otomatis. Router hanya dibaca manual saat Imam
    // membuka halaman MikroTik dan menekan Muat ulang (endpoint
    // poll, jeda minimum di lapisan API, satu koneksi per router
    // lewat poll_lock). Halaman lain memakai cache terakhir
    // berlabel jam.

    // Penjadwal Briefing Harian WhatsApp teknisi: bot hanya dimulai bila
    // briefing diaktifkan (atau admin menekan hubungkan di panel).
    tokio::spawn(briefing::run_scheduler(database.clone(), briefing_wa.clone()));
    // Backup database ke Telegram admin tiap hari 00.00 WIB
    // (jam bisa diubah di Pengaturan), rotasi lokal ketat
    // sesudah terkirim terverifikasi.
    tokio::spawn(telegram_backup::run_scheduler(database.clone()));

    // Refresh RX ringan fleet beranggaran: modem online yang RX-nya
    // basi >30 menit diantrekan baca jalur RX profil saja (bukan
    // subtree penuh), maks 20 modem per menit, tanpa summon massal
    // (tugas jalan pada sesi inform berikutnya). Dedupe antrean +
    // backoff otomatis di enqueue_task mencegah spam; modem yang
    // sudah punya tugas RX auto menunggu dilewati kandidat.
    // Matikan lewat setting rx_auto_refresh_enabled=false.
    let rx_db = database.clone();
    let rx_vendor = vendor_engine.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let settings = rx_db.get_all_settings().unwrap_or_default();
            if settings.get("rx_auto_refresh_enabled")
                .map(|v| v == "false").unwrap_or(false) {
                continue;
            }
            let db = rx_db.clone();
            let vendor = rx_vendor.clone();
            // Enqueue saja membuat tugas menunggu inform berikutnya
            // (antrean 4 menunggu 0 berjalan, RX tetap basi
            // berjam-jam). Cara AliJaya/GenieACS: sesudah enqueue,
            // summon modem lewat connection request agar sesi
            // CWMP jalan sekarang. Anggaran tetap 20/menit.
            let queued = tokio::task::spawn_blocking(move || {
                let mut out = Vec::new();
                let candidates = db.rx_refresh_candidates(20).unwrap_or_default();
                for (id, oui, manufacturer, model) in candidates {
                    let paths = vendor.rx_refresh_paths(&oui, &manufacturer, &model);
                    if paths.is_empty() { continue; }
                    if db.enqueue_task(&id, "get_params", &serde_json::json!({
                        "paths": paths, "auto": true, "rx_auto": true,
                    })).is_ok() {
                        if let Ok(Some(dev)) = db.get_device(&id) {
                            out.push((dev.connection_request_url,
                                dev.connection_request_user,
                                dev.connection_request_pass));
                        }
                    }
                }
                out
            }).await.unwrap_or_default();
            for (url, user, pass) in queued {
                if !url.is_empty() {
                    let _ = cwmp::summon_device(&url, &user, &pass).await;
                }
            }
        }
    });

    info!("⚡ Gobes Net ACS (Pure Rust) v{} started!", env!("CARGO_PKG_VERSION"));
    info!("   ├─ CWMP / TR-069 Server : http://0.0.0.0:{}", cwmp_port);
    info!("   ├─ GenieACS NBI API     : http://0.0.0.0:{}", nbi_port);
    info!("   └─ Admin Dashboard UI   : http://0.0.0.0:{}", admin_port);

    tokio::try_join!(
        async { axum::serve(cwmp_listener, cwmp_app).await.map_err(anyhow::Error::from) },
        async { axum::serve(nbi_listener, nbi_app).await.map_err(anyhow::Error::from) },
        async {
            axum::serve(
                admin_listener,
                admin_app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .map_err(anyhow::Error::from)
        },
    )?;

    Ok(())
}

#[cfg(test)]
mod version_consistency_tests {
    #[test]
    fn versi_ui_sama_dengan_cargo() {
        let v = env!("CARGO_PKG_VERSION");
        assert!(include_str!("../web/index.html").contains(&format!("v{v}")), "footer/login tertinggal");
        assert!(include_str!("../web/js/core/api.js").contains(&format!("APP_VERSION = '{v}'")), "APP_VERSION/TV tertinggal");
    }

    #[test]
    fn listener_hidup_sebelum_rotasi_dan_maintenance() {
        let main = include_str!("main.rs");
        let bind = main.find("TcpListener::bind(admin_addr)").unwrap();
        let prune = main.find("prune_acs_disk_on_startup(&prune_db_path)").unwrap();
        let insights = main.find("ensure_insights_refresher(&api_state)").unwrap();
        assert!(bind < prune && bind < insights);
        assert!(!main.contains(concat!("prune_acs_disk_on_startup(&db", "_path)")));
    }

    #[test]
    fn tidak_ada_polling_mikrotik_latar() {
        // Imam 2026-12-25: CPU MikroTik naik, ACS fokus modem/OLT.
        // MikroTik hanya dibaca manual dari halaman MikroTik.
        let main = include_str!("main.rs");
        assert!(!main.contains(concat!("mikrotik::", "poll_all")), "polling latar MikroTik hidup lagi");
        assert!(!include_str!("mikrotik.rs").contains("pub fn poll_all"),
            "poll_all MikroTik ada lagi");
        assert!(!include_str!("api/cindy.rs").contains("mikrotik::poll_one"),
            "Cindy membaca MikroTik lagi");
    }
}
