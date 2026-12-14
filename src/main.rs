use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use bitmap_inventory::app::{build_production_app, build_production_builder, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;

/// Generates a random one-time APP_KEY when none is configured. Never fall back to a
/// known key: session cookies are encrypted with it, so a committed default would let
/// anyone forge sessions. The tradeoff is that sessions do not survive a restart;
/// production deployments must set APP_KEY explicitly (the Docker entrypoint does).
fn generate_ephemeral_app_key() -> String {
    use base64::Engine as _;
    use rand::Rng as _;

    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    eprintln!(
        "warning: APP_KEY is not set; generated a random key for this process only. \
         Sessions will not survive restarts. Set APP_KEY in production."
    );
    format!(
        "base64:{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn main() -> ExitCode {
    let base_path = std::env::var("APP_BASE_PATH")
        .map(PathBuf::from)
        .or_else(|_| std::env::current_dir())
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")));

    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://database/database.sqlite?mode=rwc".to_string());
    let app_key = std::env::var("APP_KEY")
        .ok()
        .filter(|k| !k.is_empty())
        .unwrap_or_else(generate_ephemeral_app_key);

    if std::env::args().len() > 1 {
        return build_production_builder(&base_path, &db_url, &app_key).run();
    }

    if std::env::var("RUN_MIGRATIONS").as_deref() == Ok("true") {
        let exe = std::env::current_exe().expect("current_exe");
        let status = std::process::Command::new(exe)
            .args(["migrate", "--force", "--no-interaction"])
            .status()
            .expect("failed to execute migrate");
        if !status.success() {
            return ExitCode::FAILURE;
        }
    }

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(async move {
            let port: u16 = std::env::var("PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(8000);

            let app = build_production_app(&base_path, &db_url, &app_key);
            app.boot().await.expect("application boot failed");

            if std::env::var("SEED_DATABASE").as_deref() == Ok("true") {
                app.scope(|| async {
                    DatabaseSeeder::run()
                        .await
                        .expect("database seeding failed");
                })
                .await;
            }

            let addr = SocketAddr::from(([0, 0, 0, 0], port));
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .expect("failed to bind TCP port");
            let local_addr = listener.local_addr().expect("failed to read local_addr");
            println!("BitmapInventory listening on http://{local_addr}");

            let router = build_router(&base_path, app);
            axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown_signal())
            .await
            .expect("HTTP server failed");
        });

    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
