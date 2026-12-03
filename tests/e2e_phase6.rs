use std::net::SocketAddr;
use std::path::Path;

use bitmap_inventory::app::{build_production_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use reqwest::Client as HttpClient;
use tokio::net::TcpListener;

#[tokio::test]
async fn e2e_phase6_production_app_vite_build_serving_and_persistence() {
    let dir = std::env::temp_dir().join(format!("bitmap_e2e_p6_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("tempdir");
    let db_path = dir.join("prod_check.sqlite");
    std::fs::File::create(&db_path).expect("sqlite file");
    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

    let app_key = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Run real binary `migrate --force --no-interaction`, then boot + seed
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_bitmap-inventory"))
        .args(["migrate", "--force", "--no-interaction"])
        .env("APP_BASE_PATH", manifest_dir)
        .env("APP_ENV", "production")
        .env("APP_KEY", app_key)
        .env("DB_CONNECTION", "sqlite")
        .env("DATABASE_URL", &db_url)
        .env("SESSION_DRIVER", "cookie")
        .status()
        .expect("run migrate binary");
    assert!(status.success(), "bitmap-inventory migrate failed");

    {
        let app = build_production_app(manifest_dir, &db_url, app_key);
        app.boot().await.expect("first boot");
        app.scope(|| async {
            DatabaseSeeder::run().await.expect("seed");
        })
        .await;
    }

    // 2. Second boot: verify build_production_app does NOT wipe existing data
    let app = build_production_app(manifest_dir, &db_url, app_key);
    app.boot().await.expect("second boot");

    let router = build_router(manifest_dir, app.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr: SocketAddr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve");
    });

    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let client = HttpClient::builder().cookie_store(true).build().unwrap();

    // Verify /up healthcheck
    let up = client.get(format!("{base_url}/up")).send().await.unwrap();
    assert_eq!(up.status(), 200);
    assert_eq!(up.text().await.unwrap(), "OK");

    // Verify /login renders and references a built /build/assets/*.css file that returns 200
    let login_html = client
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let marker = "/build/assets/";
    let idx = login_html
        .find(marker)
        .expect("compiled Vite CSS link in /login");
    let end = login_html[idx..].find('"').unwrap();
    let css_path = &login_html[idx..idx + end];

    let css_resp = client
        .get(format!("{base_url}{css_path}"))
        .send()
        .await
        .unwrap();
    assert_eq!(css_resp.status(), 200);
    assert!(css_resp.text().await.unwrap().len() > 1000);

    // Verify seeded admin user survived second boot (not wiped by refresh_database)
    let admin_exists: bool = app
        .scope(|| async {
            laravel::db::query!("SELECT id FROM users WHERE username = 'admin' LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .is_some()
        })
        .await;
    assert!(admin_exists);

    let _ = std::fs::remove_dir_all(&dir);
}
