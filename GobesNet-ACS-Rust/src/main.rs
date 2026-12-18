mod api;
mod cwmp;
mod db;
mod integrations;
mod nbi;
mod vendor;

use axum::{routing::any, Router};
use std::collections::HashMap;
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

    let cwmp_state = cwmp::CwmpState {
        db: database.clone(),
        vendor: vendor_engine.clone(),
        sessions: Arc::new(Mutex::new(HashMap::new())),
    };
    let cwmp_sessions = cwmp_state.sessions.clone();
    let cwmp_app = Router::new()
        .route("/", any(cwmp::cwmp_handler))
        .route("/{*path}", any(cwmp::cwmp_handler))
        .with_state(cwmp_state);

    let api_state = api::ApiState {
        db: database.clone(),
        vendor: vendor_engine.clone(),
        auth_tokens: Arc::new(Mutex::new(std::collections::HashMap::new())),
        login_limits: Arc::new(Mutex::new(std::collections::HashMap::new())),
    };
    let admin_app = api::admin_router(api_state);
    let nbi_app = nbi::nbi_router(nbi::NbiState {
        db: database.clone(),
        vendor: vendor_engine.clone(),
    });

    let cwmp_addr = SocketAddr::from(([0, 0, 0, 0], cwmp_port));
    let admin_addr = SocketAddr::from(([0, 0, 0, 0], admin_port));
    let nbi_addr = SocketAddr::from(([0, 0, 0, 0], nbi_port));

    let cwmp_listener = tokio::net::TcpListener::bind(cwmp_addr).await?;
    let admin_listener = tokio::net::TcpListener::bind(admin_addr).await?;
    let nbi_listener = tokio::net::TcpListener::bind(nbi_addr).await?;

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
                let _ = db.checkpoint_wal();
            })
            .await;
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
