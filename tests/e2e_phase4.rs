use std::net::SocketAddr;
use std::path::Path;

use bitmap_inventory::app::{build_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use bitmap_inventory::models::{
    InventoryItem, InventoryStatus, Product, PurchaseOrder, StockCount,
};
use reqwest::Client as HttpClient;
use tokio::net::TcpListener;

struct TestServer {
    app: laravel::Application,
    base_url: String,
    dir: std::path::PathBuf,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn spawn_phase4_server() -> TestServer {
    let dir = std::env::temp_dir().join(format!("bitmap_e2e_p4_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("tempdir");
    let db_path = dir.join("test_phase4.sqlite");
    std::fs::File::create(&db_path).expect("sqlite file");
    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

    let app_key = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = build_app(manifest_dir, &db_url, app_key);
    app.scope(|| async {
        DatabaseSeeder::run().await.expect("seeder should succeed");
    })
    .await;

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

    TestServer {
        app,
        base_url: format!("http://127.0.0.1:{}", addr.port()),
        dir,
    }
}

fn extract_csrf_token(html: &str) -> String {
    let marker = r#"name="_token" value=""#;
    let start = html
        .find(marker)
        .expect("csrf_field() hidden _token not found in HTML")
        + marker.len();
    let end = html[start..].find('"').expect("closing quote");
    html[start..start + end].to_string()
}

async fn login_admin(base_url: &str) -> (HttpClient, String) {
    let client = HttpClient::builder()
        .cookie_store(true)
        .build()
        .expect("reqwest client");
    let login_html = client
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(login_html.contains("BITMAP"));
    assert!(login_html.contains("fillCreds('demo_admin')"));
    assert!(
        login_html.contains("/build/assets/app-") || login_html.contains("resources/css/app.css")
    );

    let pre_token = extract_csrf_token(&login_html);
    let dash_resp = client
        .post(format!("{base_url}/login"))
        .form(&[
            ("_token", pre_token.as_str()),
            ("username", "admin"),
            ("password", "password"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(dash_resp.status(), 200);
    let dash_html = dash_resp.text().await.unwrap();
    assert!(dash_html.contains("Operations Command Center"));
    assert!(dash_html.contains("Live Movement Ledger"));
    assert!(dash_html.contains("Field Loan Watchlist"));
    assert!(dash_html.contains("Low Stock Watchlist"));
    let csrf = extract_csrf_token(&dash_html);
    (client, csrf)
}

async fn assert_html_page(client: &HttpClient, url: &str, expected_snippets: &[&str]) {
    let resp = client.get(url).send().await.unwrap();
    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = resp.text().await.unwrap();
    assert_eq!(status, 200, "GET {url} failed with {status}: {body}");
    assert!(
        ct.contains("text/html"),
        "GET {url} returned non-HTML content-type: {ct}"
    );
    for s in expected_snippets {
        assert!(body.contains(s), "GET {url} missing expected snippet '{s}'");
    }
}

#[tokio::test]
async fn e2e_phase4_all_minijinja_views_and_vite_assets() {
    let server = spawn_phase4_server().await;
    let (client, token) = login_admin(&server.base_url).await;

    // 1. Guest reset password view
    let guest = HttpClient::builder().build().unwrap();
    assert_html_page(
        &guest,
        &format!("{}/reset-password", server.base_url),
        &["Admin-Authorized Password Reset", "1-Time Reset Code"],
    )
    .await;

    // 2. Seed a product, inventory items, PO, and stock count so every detail/form route renders real data
    let (prod_id, item_in_stock, item_on_loan, po_id, sc_id): (i64, i64, i64, i64, i64) = server
        .app
        .scope(|| async {
            let p = Product::query().first().await.unwrap().unwrap();
            let item1 = InventoryItem::query()
                .filter(InventoryItem::status.eq(InventoryStatus::InStock))
                .first()
                .await
                .unwrap()
                .unwrap();
            let item2 = InventoryItem::query()
                .filter(InventoryItem::status.eq(InventoryStatus::OnLoan))
                .first()
                .await
                .unwrap()
                .unwrap();

            // Create a Supplier, PO & StockCount
            let now = laravel::now();
            laravel::db::query!(
                "INSERT INTO suppliers (name, created_at, updated_at) VALUES ('Basler AG', {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let sup_id: i64 = laravel::db::query!("SELECT id FROM suppliers WHERE name = 'Basler AG' LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();

            laravel::db::query!(
                "INSERT INTO purchase_orders (po_number, supplier_id, status, order_date, total_amount, created_by, created_at, updated_at)
                 VALUES ('PO-VIEW-001', {sup_id}, 'draft', '2026-12-01', '100.00', 1, {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let po = PurchaseOrder::query()
                .filter(PurchaseOrder::po_number.eq("PO-VIEW-001"))
                .first()
                .await
                .unwrap()
                .unwrap();

            laravel::db::query!(
                "INSERT INTO stock_counts (count_number, location_id, status, started_by, started_at, created_at, updated_at)
                 VALUES ('CC-VIEW-001', 1, 'in_progress', 1, {now}, {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let sc = StockCount::query()
                .filter(StockCount::count_number.eq("CC-VIEW-001"))
                .first()
                .await
                .unwrap()
                .unwrap();

            (p.id, item1.id, item2.id, po.id, sc.id)
        })
        .await;

    // 3. Verify all Products views
    assert_html_page(
        &client,
        &format!("{}/products", server.base_url),
        &["Product Master Catalog", "Add Product Model"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/products/create", server.base_url),
        &["Add Product Model", "Auto-Compressed", "image_base64"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/products/{prod_id}/edit", server.base_url),
        &["Edit Product Model", "Auto-Compressed"],
    )
    .await;

    // 4. Verify all Inventory views
    assert_html_page(
        &client,
        &format!("{}/inventory", server.base_url),
        &["Inventory Assets", "Receive Hardware"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/product/{prod_id}", server.base_url),
        &["Receive Hardware"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/create", server.base_url),
        &["Receive Hardware (Stock In)"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/edit", server.base_url),
        &["Edit Hardware Asset"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/loan", server.base_url),
        &["Dispatch PoC Loan"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_on_loan}/return", server.base_url),
        &["Process Loan Return"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_on_loan}/convert", server.base_url),
        &["Convert Loan to Sale"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/sell", server.base_url),
        &["Direct Sale Dispatch"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/transfer", server.base_url),
        &["Internal Warehouse Transfer"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/reserve", server.base_url),
        &["Reserve Hardware Unit"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/rma", server.base_url),
        &["Flag RMA / Defective Hardware"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/inventory/{item_in_stock}/decommission", server.base_url),
        &["Decommission Hardware Asset"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/audit", server.base_url),
        &["Audit & Ledger Trail", "Export CSV"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/valuation", server.base_url),
        &["Inventory Valuation & COGS", "Export CSV"],
    )
    .await;

    // 5. Verify Purchase Orders & Stock Counts views
    assert_html_page(
        &client,
        &format!("{}/purchase-orders", server.base_url),
        &["Purchase Orders", "PO-VIEW-001"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/purchase-orders/create", server.base_url),
        &["Create Purchase Order", "Submit Purchase Order"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/purchase-orders/{po_id}", server.base_url),
        &["PO-VIEW-001", "Receive Shipment into Warehouse"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/stock-counts", server.base_url),
        &["Cycle Counts", "CC-VIEW-001"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/stock-counts/create", server.base_url),
        &["Start Stock Count Session"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/stock-counts/{sc_id}", server.base_url),
        &["CC-VIEW-001", "Scan Serial"],
    )
    .await;

    // 6. Verify all Settings views
    assert_html_page(
        &client,
        &format!("{}/settings/categories", server.base_url),
        &["Product Categories", "Add New Category"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/brands", server.base_url),
        &["Hardware Brands", "Add New Brand"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/locations", server.base_url),
        &["Locations & Sites", "Add Location"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/locations/create", server.base_url),
        &["Register Location / Site"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/clients", server.base_url),
        &["Client Accounts", "Add Client Account"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/clients/create", server.base_url),
        &["Register Client Account"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/suppliers", server.base_url),
        &["Equipment &amp; Hardware Suppliers", "Add New Supplier"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/users", server.base_url),
        &["User Accounts &amp; Access Control", "@admin"],
    )
    .await;
    assert_html_page(
        &client,
        &format!("{}/settings/users/create", server.base_url),
        &["Add User Account"],
    )
    .await;

    // 7. Submit a real HTML form (create a product) and verify rendered flash / catalog
    let create_resp = client
        .post(format!("{}/products", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "CAM-PHASE4-HTML"),
            ("name", "Phase 4 Rendered Camera"),
            ("brand", "Basler"),
            ("category", "Camera"),
            ("unit_price", "450.00"),
            ("min_stock_level", "2"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), 200);
    let catalog_html = create_resp.text().await.unwrap();
    assert!(catalog_html.contains("CAM-PHASE4-HTML"));
    assert!(catalog_html.contains("Phase 4 Rendered Camera"));

    // 8. Verify Dashboard Field Loan Watchlist popup modals & Extend Loan flow
    assert_html_page(
        &client,
        &format!("{}/dashboard", server.base_url),
        &[
            "openExtendModal(this)",
            "openReturnModal(this)",
            "openConvertModal(this)",
            "id=\"extend-loan-modal\"",
            "id=\"return-loan-modal\"",
            "id=\"convert-loan-modal\"",
        ],
    )
    .await;

    let extend_resp = client
        .post(format!(
            "{}/inventory/{item_on_loan}/extend",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("extend_days", "14"),
            ("notes", "Customer requested 2 more weeks"),
            ("redirect_to", "dashboard"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(extend_resp.status(), 200);
    assert!(extend_resp.url().path().ends_with("/dashboard"));
    let extended_html = extend_resp.text().await.unwrap();
    assert!(extended_html.contains("Loan extended by 14 day(s)."));
}
