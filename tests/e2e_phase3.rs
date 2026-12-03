use std::net::SocketAddr;
use std::path::PathBuf;

use bitmap_inventory::app::{build_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use bitmap_inventory::models::{InventoryItem, Product, PurchaseOrder, StockCount, User};
use laravel::db;
use reqwest::Client as HttpClient;
use reqwest::redirect::Policy;

const TEST_APP_KEY: &str = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

struct TestServer {
    base_url: String,
    app: laravel::Application,
    _handle: tokio::task::JoinHandle<()>,
}

async fn spawn_phase3_server() -> TestServer {
    let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let app = build_app(&base_path, "sqlite::memory:", TEST_APP_KEY);
    app.boot().await.expect("app boot failed");
    app.scope(|| async {
        DatabaseSeeder::run().await.expect("seeder failed");
    })
    .await;

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .expect("bind failed");
    let addr = listener.local_addr().expect("local_addr failed");
    let router = build_router(&base_path, app.clone());
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve failed");
    });

    TestServer {
        base_url: format!("http://{addr}"),
        app,
        _handle: handle,
    }
}

fn http_client(follow_redirects: bool) -> HttpClient {
    HttpClient::builder()
        .cookie_store(true)
        .redirect(if follow_redirects {
            Policy::limited(5)
        } else {
            Policy::none()
        })
        .build()
        .expect("reqwest client")
}

fn extract_csrf_token(html: &str) -> String {
    let marker = r#"name="_token" value=""#;
    let start = html
        .find(marker)
        .expect("csrf_field() hidden _token not found in HTML")
        + marker.len();
    let end = html[start..]
        .find('"')
        .expect("closing quote for _token not found");
    html[start..start + end].to_string()
}

async fn get_post_login_csrf(
    app: &laravel::Application,
    base_url: &str,
    username: &str,
) -> (HttpClient, String) {
    let client = http_client(true);
    let html = client
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let pre_token = extract_csrf_token(&html);
    let resp = client
        .post(format!("{base_url}/login"))
        .form(&[
            ("_token", pre_token.as_str()),
            ("username", username),
            ("password", "password"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    let csrf = extract_csrf_token(&body);
    let _ = app;
    (client, csrf)
}

#[tokio::test]
async fn e2e_phase3_dashboard_kpis_and_loans() {
    let server = spawn_phase3_server().await;
    let (client, _) = get_post_login_csrf(&server.app, &server.base_url, "admin").await;

    let dash: serde_json::Value = client
        .get(format!("{}/dashboard", server.base_url))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(dash["total_hardware"], 5);
    assert_eq!(dash["in_stock"], 3);
    assert_eq!(dash["on_loan"], 2);
    assert_eq!(dash["sold_count"], 1);
    assert_eq!(dash["overdue_count"], 1);
    assert!(dash["recent_activity"].as_array().unwrap().len() == 7);
    assert!(!dash["low_stock_products"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn e2e_phase3_products_crud_image_and_delete_guard() {
    let server = spawn_phase3_server().await;
    let (client, token) = get_post_login_csrf(&server.app, &server.base_url, "admin").await;

    // 1. Create product with Base64 PNG
    let b64_png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let create_resp = client
        .post(format!("{}/products", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "CAM-E2E-01"),
            ("name", "E2E Vision Camera"),
            ("brand", "Basler"),
            ("category", "Camera"),
            ("unit_price", "999.50"),
            ("min_stock_level", "3"),
            ("image_base64", b64_png),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), 200);

    let prod_id: i64 = server
        .app
        .scope(|| async {
            let p = Product::query()
                .filter(Product::sku.eq("CAM-E2E-01"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert!(p.image_path.as_deref().unwrap().starts_with("products/"));
            p.id
        })
        .await;

    // 2. Reject non-image multipart upload
    let pdf_form = reqwest::multipart::Form::new()
        .text("_token", token.clone())
        .text("sku", "CAM-BAD-PDF")
        .text("name", "Bad PDF")
        .text("category", "Camera")
        .part(
            "image",
            reqwest::multipart::Part::bytes(b"%PDF-1.4".to_vec()).file_name("manual.pdf"),
        );
    let pdf_resp = client
        .post(format!("{}/products", server.base_url))
        .multipart(pdf_form)
        .send()
        .await
        .unwrap();
    assert_eq!(pdf_resp.status(), 200);
    server
        .app
        .scope(|| async {
            assert!(
                Product::query()
                    .filter(Product::sku.eq("CAM-BAD-PDF"))
                    .first()
                    .await
                    .unwrap()
                    .is_none()
            );
        })
        .await;

    // 3. Remove image & delete product (purges image)
    client
        .post(format!("{}/products/{prod_id}/update", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "CAM-E2E-01"),
            ("name", "E2E Vision Camera Updated"),
            ("category", "Camera"),
            ("remove_image", "1"),
        ])
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            let p = Product::find(prod_id).await.unwrap().unwrap();
            assert!(p.image_path.is_none());
        })
        .await;

    client
        .delete(format!("{}/products/{prod_id}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            assert!(Product::find(prod_id).await.unwrap().is_none());
        })
        .await;

    // 4. Delete guard on seeded product with active inventory_items
    let basler_id: i64 = server
        .app
        .scope(|| async {
            Product::query()
                .filter(Product::sku.eq("CAM-BASLER-01"))
                .first()
                .await
                .unwrap()
                .unwrap()
                .id
        })
        .await;

    client
        .delete(format!("{}/products/{basler_id}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            assert!(
                Product::find(basler_id).await.unwrap().is_some(),
                "product with physical inventory must not be deleted"
            );
        })
        .await;
}

#[tokio::test]
async fn e2e_phase3_inventory_bulk_stock_in_and_full_lifecycle() {
    let server = spawn_phase3_server().await;
    let (client, token) = get_post_login_csrf(&server.app, &server.base_url, "admin").await;

    let (prod_id, rack_a, rack_b, client_id, client_site) = server
        .app
        .scope(|| async {
            let p = Product::query()
                .filter(Product::sku.eq("CAM-BASLER-01"))
                .first()
                .await
                .unwrap()
                .unwrap()
                .id;
            let ra: i64 = db::query!("SELECT id FROM locations WHERE name = 'Rack A-01'")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            let rb: i64 = db::query!("SELECT id FROM locations WHERE name = 'Rack B-02'")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            let cid: i64 = db::query!("SELECT id FROM clients LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            let cs: i64 = db::query!("SELECT id FROM locations WHERE type = 'client_site' LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            (p, ra, rb, cid, cs)
        })
        .await;

    // 1. Bulk stock-in
    client
        .post(format!("{}/inventory", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("product_id", prod_id.to_string()),
            ("location_id", rack_a.to_string()),
            ("batch_no", "LOT-E2E-01".to_string()),
            ("unit_cost", "880.00".to_string()),
            ("serial_numbers[]", "SN-E2E-100".to_string()),
            ("serial_numbers[]", "SN-E2E-101".to_string()),
        ])
        .send()
        .await
        .unwrap();

    let (item1, item2) = server
        .app
        .scope(|| async {
            let i1 = InventoryItem::query()
                .filter(InventoryItem::serial_number.eq("SN-E2E-100"))
                .first()
                .await
                .unwrap()
                .unwrap();
            let i2 = InventoryItem::query()
                .filter(InventoryItem::serial_number.eq("SN-E2E-101"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(i1.batch_no.as_deref(), Some("LOT-E2E-01"));
            (i1.id, i2.id)
        })
        .await;

    // 2. Duplicate serial rejected on inventory::update (no 500)
    let dup_edit = client
        .put(format!("{}/inventory/{item1}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("product_id", prod_id.to_string()),
            ("location_id", rack_a.to_string()),
            ("serial_number", "SN-E2E-101".to_string()),
        ])
        .send()
        .await
        .unwrap();
    assert_ne!(dup_edit.status(), 500);

    // 3. Transfer rack A -> rack B
    client
        .post(format!("{}/inventory/{item1}/transfer", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("to_location_id", rack_b.to_string()),
            ("reference_number", "TR-E2E-1".to_string()),
        ])
        .send()
        .await
        .unwrap();

    // 4. Reserve -> Release
    client
        .post(format!("{}/inventory/{item1}/reserve", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("person_in_charge", "Farid"), ("project_name", "Pilot-1")])
        .send()
        .await
        .unwrap();
    client
        .post(format!("{}/inventory/{item1}/release", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("notes", "Released")])
        .send()
        .await
        .unwrap();

    // 5. RMA -> Return RMA
    client
        .post(format!("{}/inventory/{item1}/rma", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("rma_ticket_no", "RMA-001"),
            ("vendor_name", "Basler"),
            ("issue_description", "Lens dust"),
            ("person_in_charge", "Tech"),
        ])
        .send()
        .await
        .unwrap();
    client
        .post(format!("{}/inventory/{item1}/rma/return", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("location_id", rack_a.to_string()),
            ("resolution_notes", "Cleaned".to_string()),
            ("person_in_charge", "Tech".to_string()),
        ])
        .send()
        .await
        .unwrap();

    // 6. Loan -> Return (verifies audit returns_count == 1)
    client
        .post(format!("{}/inventory/{item1}/loan", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("client_id", client_id.to_string()),
            ("location_id", client_site.to_string()),
            ("person_in_charge", "Bob".to_string()),
            ("loan_form_no", "LF-E2E-77".to_string()),
            ("loan_start_date", "2026-12-01".to_string()),
            ("loan_end_date", "2026-12-30".to_string()),
        ])
        .send()
        .await
        .unwrap();
    client
        .post(format!("{}/inventory/{item1}/return", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("location_id", rack_a.to_string())])
        .send()
        .await
        .unwrap();

    let audit_json: serde_json::Value = client
        .get(format!("{}/audit", server.base_url))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(audit_json["returns_count"], 1);

    // 7. Direct sell item2 -> verify sold, then attempt loan on sold item2 (must NOT 500 or revert)
    client
        .post(format!("{}/inventory/{item2}/sell", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("client_id", client_id.to_string()),
            ("location_id", client_site.to_string()),
            ("person_in_charge", "Sales".to_string()),
            ("po_customer", "POC-1".to_string()),
            ("po_supplier", "POS-1".to_string()),
        ])
        .send()
        .await
        .unwrap();

    let bad_loan = client
        .post(format!("{}/inventory/{item2}/loan", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("client_id", client_id.to_string()),
            ("location_id", client_site.to_string()),
            ("person_in_charge", "Bob".to_string()),
            ("loan_form_no", "LF-BAD".to_string()),
            ("loan_start_date", "2026-12-01".to_string()),
            ("loan_end_date", "2026-12-30".to_string()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(bad_loan.status(), 200);

    server
        .app
        .scope(|| async move {
            let sold = InventoryItem::find(item2).await.unwrap().unwrap();
            assert_eq!(sold.status.as_str(), "sold");
        })
        .await;
}

#[tokio::test]
async fn e2e_phase3_procurement_cycle_counts_valuation_and_csv() {
    let server = spawn_phase3_server().await;
    let (client, token) = get_post_login_csrf(&server.app, &server.base_url, "admin").await;

    // 1. Create Supplier
    client
        .post(format!("{}/settings/suppliers", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("name", "TechTron E2E"), ("email", "sales@techtron.my")])
        .send()
        .await
        .unwrap();

    let (sup_id, prod_id, rack_a) = server
        .app
        .scope(|| async {
            let s: i64 = db::query!("SELECT id FROM suppliers WHERE name = 'TechTron E2E'")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            let p = Product::query()
                .filter(Product::sku.eq("CAM-BASLER-01"))
                .first()
                .await
                .unwrap()
                .unwrap()
                .id;
            let ra: i64 = db::query!("SELECT id FROM locations WHERE name = 'Rack A-01'")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            (s, p, ra)
        })
        .await;

    // 2. Create PO + Receive
    client
        .post(format!("{}/purchase-orders", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .json(&serde_json::json!({
            "supplier_id": sup_id,
            "order_date": "2026-12-03",
            "items": [{ "product_id": prod_id, "quantity": 2, "unit_cost": 700.0 }]
        }))
        .send()
        .await
        .unwrap();

    let po_id: i64 = server
        .app
        .scope(|| async {
            PurchaseOrder::query()
                .order_by(PurchaseOrder::id.desc())
                .first()
                .await
                .unwrap()
                .unwrap()
                .id
        })
        .await;

    client
        .post(format!(
            "{}/purchase-orders/{po_id}/receive",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("location_id", rack_a.to_string()),
            ("batch_no", "LOT-PO-E2E".to_string()),
        ])
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            let po = PurchaseOrder::find(po_id).await.unwrap().unwrap();
            assert_eq!(po.status, "received");
            let cnt = InventoryItem::query()
                .filter(InventoryItem::batch_no.eq("LOT-PO-E2E"))
                .count()
                .await
                .unwrap();
            assert_eq!(cnt, 2);
        })
        .await;

    // 3. Auto-Draft PO
    client
        .post(format!("{}/purchase-orders/auto-draft", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    // 4. Cycle Count: Start -> Scan -> Reconcile
    client
        .post(format!("{}/stock-counts", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("location_id", rack_a.to_string()),
            ("notes", "E2E audit".to_string()),
        ])
        .send()
        .await
        .unwrap();

    let sc_id: i64 = server
        .app
        .scope(|| async {
            StockCount::query()
                .order_by(StockCount::id.desc())
                .first()
                .await
                .unwrap()
                .unwrap()
                .id
        })
        .await;

    client
        .post(format!("{}/stock-counts/{sc_id}/scan", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("serial_number", "SN-BAS-0001")])
        .send()
        .await
        .unwrap();

    client
        .post(format!(
            "{}/stock-counts/{sc_id}/reconcile",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            let sc = StockCount::find(sc_id).await.unwrap().unwrap();
            assert_eq!(sc.status, "completed");
        })
        .await;

    // 5. Valuation & Streaming CSV Exports
    let val: serde_json::Value = client
        .get(format!("{}/valuation", server.base_url))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(val["total_weighted_avg"].as_f64().unwrap() > 0.0);

    let val_csv = client
        .get(format!("{}/valuation/export", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(
        val_csv.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("text/csv")
    );
    let val_bytes = val_csv.bytes().await.unwrap();
    assert!(val_bytes.starts_with(b"\xEF\xBB\xBF"));

    let audit_csv = client
        .get(format!("{}/audit/export", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(
        audit_csv.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("text/csv")
    );
    let audit_bytes = audit_csv.bytes().await.unwrap();
    assert!(audit_bytes.starts_with(b"\xEF\xBB\xBF"));
}

#[tokio::test]
async fn e2e_phase3_settings_cascades_and_user_management() {
    let server = spawn_phase3_server().await;
    let (client, token) = get_post_login_csrf(&server.app, &server.base_url, "admin").await;

    // 1. Cascading Brand Rename
    let brand_id: i64 = server
        .app
        .scope(|| async {
            db::query!("SELECT id FROM brands WHERE name = 'Basler' LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap()
        })
        .await;

    client
        .put(format!("{}/settings/brands/{brand_id}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[("name", "Basler Vision")])
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async {
            let p = Product::query()
                .filter(Product::sku.eq("CAM-BASLER-01"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(p.brand.as_deref(), Some("Basler Vision"));
        })
        .await;

    // 2. Admin User CRUD + Self-deactivation guard + Reset code gen/revoke
    let admin_id: i64 = server
        .app
        .scope(|| async {
            User::query()
                .filter(User::username.eq("admin"))
                .first()
                .await
                .unwrap()
                .unwrap()
                .id
        })
        .await;

    // Attempt self-deactivation via PUT -> must remain active
    client
        .put(format!("{}/settings/users/{admin_id}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("name", "Super Administrator"),
            ("username", "admin"),
            ("email", "admin@bitmap.com"),
            ("role", "admin"),
            ("is_active", "0"),
        ])
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            assert!(User::find(admin_id).await.unwrap().unwrap().is_active);
        })
        .await;

    // Create user, generate reset code, revoke reset code, delete user
    client
        .post(format!("{}/settings/users", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("name", "Temp User"),
            ("username", "temp_e2e"),
            ("email", "temp@bitmap.com"),
            ("role", "engineer"),
            ("password", "secret123"),
            ("is_active", "1"),
        ])
        .send()
        .await
        .unwrap();

    let temp_id: i64 = server
        .app
        .scope(|| async {
            User::query()
                .filter(User::username.eq("temp_e2e"))
                .first()
                .await
                .unwrap()
                .unwrap()
                .id
        })
        .await;

    client
        .post(format!(
            "{}/settings/users/{temp_id}/generate-reset-code",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            let u = User::find(temp_id).await.unwrap().unwrap();
            assert!(u.has_active_reset_code());
        })
        .await;

    client
        .post(format!(
            "{}/settings/users/{temp_id}/revoke-reset-code",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    client
        .delete(format!("{}/settings/users/{temp_id}", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();

    server
        .app
        .scope(|| async move {
            assert!(User::find(temp_id).await.unwrap().is_none());
        })
        .await;
}
