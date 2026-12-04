use std::net::SocketAddr;
use std::path::Path;

use bitmap_inventory::app::{build_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use bitmap_inventory::models::{InventoryItem, InventoryStatus, Product, User};
use reqwest::Client as HttpClient;
use reqwest::redirect::Policy;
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

async fn spawn_phase5_server() -> TestServer {
    let dir = std::env::temp_dir().join(format!("bitmap_e2e_p5_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("tempdir");
    let db_path = dir.join("test_phase5.sqlite");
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

fn http_client(follow_redirects: bool) -> HttpClient {
    HttpClient::builder()
        .cookie_store(true)
        .redirect(if follow_redirects {
            Policy::limited(10)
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
    let end = html[start..].find('"').expect("closing quote");
    html[start..start + end].to_string()
}

async fn login_as(base_url: &str, username: &str, follow_redirects: bool) -> (HttpClient, String) {
    let client = http_client(true);
    let login_html = client
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let pre_token = extract_csrf_token(&login_html);
    let dash_html = client
        .post(format!("{base_url}/login"))
        .form(&[
            ("_token", pre_token.as_str()),
            ("username", username),
            ("password", "password"),
        ])
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let csrf = extract_csrf_token(&dash_html);
    if follow_redirects {
        return (client, csrf);
    }
    // Re-use cookies on a non-redirecting client? Easier: create a second non-redirecting login
    let no_redir = http_client(false);
    let lhtml = no_redir
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let pt = extract_csrf_token(&lhtml);
    let resp = no_redir
        .post(format!("{base_url}/login"))
        .form(&[
            ("_token", pt.as_str()),
            ("username", username),
            ("password", "password"),
        ])
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_redirection());
    // Follow /dashboard once on no_redir to get new CSRF
    let dhtml = no_redir
        .get(format!("{base_url}/dashboard"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let new_csrf = extract_csrf_token(&dhtml);
    (no_redir, new_csrf)
}

#[tokio::test]
async fn e2e_phase5_mobile_responsiveness_and_smoke_redirects() {
    let server = spawn_phase5_server().await;

    // 1. Root "/" -> "/dashboard", unauthenticated "/dashboard" -> "/login"
    let guest = http_client(false);
    let r1 = guest
        .get(format!("{}/", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(r1.status().is_redirection());
    assert!(
        r1.headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("/dashboard")
    );

    let r2 = guest
        .get(format!("{}/dashboard", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(r2.status().is_redirection());
    assert!(
        r2.headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("/login")
    );

    // 2. Mobile Responsiveness Parity (4/4 MobileResponsivenessTest assertions)
    let (client, _) = login_as(&server.base_url, "admin", true).await;
    let dash = client
        .get(format!("{}/dashboard", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert!(dash.contains(r#"name="viewport""#));
    assert!(dash.contains("width=device-width"));
    assert!(dash.contains(r#"aria-label="Open mobile navigation menu""#));
    assert!(dash.contains(r#"id="mobile-nav-drawer""#));
    assert!(dash.contains(r#"aria-label="Mobile Quick Navigation""#));
    assert!(dash.contains("function toggleMobileNav(open)"));
}

#[tokio::test]
async fn e2e_phase5_audit_filtering_cross_relation_and_csv_bom() {
    let server = spawn_phase5_server().await;
    let (client, token) = login_as(&server.base_url, "admin", true).await;

    // Create a second loan so we have distinct transaction_type + loan_form_no rows
    let (item_id, client_id, site_id): (i64, i64, i64) = server
        .app
        .scope(|| async {
            let item = InventoryItem::query()
                .filter(InventoryItem::status.eq(InventoryStatus::InStock))
                .first()
                .await
                .unwrap()
                .unwrap();
            let cid: i64 = laravel::db::query!("SELECT id FROM clients LIMIT 1")
                .select_one()
                .await
                .unwrap()
                .unwrap()
                .try_get("id")
                .unwrap();
            let lid: i64 =
                laravel::db::query!("SELECT id FROM locations WHERE type = 'client_site' LIMIT 1")
                    .select_one()
                    .await
                    .unwrap()
                    .unwrap()
                    .try_get("id")
                    .unwrap();
            (item.id, cid, lid)
        })
        .await;

    client
        .post(format!("{}/inventory/{item_id}/loan", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("client_id", client_id.to_string()),
            ("location_id", site_id.to_string()),
            ("person_in_charge", "Zainal".to_string()),
            ("loan_form_no", "LF-PHASE5-999".to_string()),
            ("loan_start_date", "2026-12-01".to_string()),
            ("loan_end_date", "2026-12-20".to_string()),
        ])
        .send()
        .await
        .unwrap();

    // Filter by transaction_type & cross-relation search (loan_form_no)
    let json: serde_json::Value = client
        .get(format!(
            "{}/audit?transaction_type=dispatch_loan&search=LF-PHASE5-999",
            server.base_url
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let txns = json["transactions"].as_array().unwrap();
    assert_eq!(txns.len(), 1);
    assert_eq!(txns[0]["loan_form_no"], "LF-PHASE5-999");

    // Streaming CSV export with UTF-8 BOM + filtered row
    let csv_resp = client
        .get(format!(
            "{}/audit/export?transaction_type=dispatch_loan&search=LF-PHASE5-999",
            server.base_url
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(csv_resp.status(), 200);
    let ct = csv_resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(ct.contains("text/csv"));
    let csv_text = csv_resp.text().await.unwrap();
    assert!(
        csv_text.starts_with('\u{feff}'),
        "CSV must begin with UTF-8 BOM"
    );
    assert!(csv_text.contains("LF-PHASE5-999"));
}

#[tokio::test]
async fn e2e_phase5_product_filters_sorting_svg_csp_and_duplicates() {
    let server = spawn_phase5_server().await;
    let (client, token) = login_as(&server.base_url, "admin", true).await;

    // 1. Upload an SVG product icon & verify CSP sandbox headers on /storage/products/*.svg
    let svg_b64 = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxNiIgaGVpZ2h0PSIxNiI+PHJlY3Qgd2lkdGg9IjE2IiBoZWlnaHQ9IjE2IiBmaWxsPSJyZWQiLz48L3N2Zz4=";
    let create_resp = client
        .post(format!("{}/products", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "SVG-TEST-01"),
            ("name", "Alpha SVG Sensor"),
            ("brand", "Basler"),
            ("category", "Camera"),
            ("unit_price", "123.45"),
            ("min_stock_level", "5"),
            ("image_base64", svg_b64),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(create_resp.status(), 200);

    let (prod_id, img_path): (i64, String) = server
        .app
        .scope(|| async {
            let p = Product::query()
                .filter(Product::sku.eq("SVG-TEST-01"))
                .first()
                .await
                .unwrap()
                .unwrap();
            (p.id, p.image_path.unwrap())
        })
        .await;
    assert!(img_path.ends_with(".svg"));

    // Verify CSP sandbox & nosniff headers on /storage/{img_path}
    let svg_resp = client
        .get(format!("{}/storage/{img_path}", server.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(svg_resp.status(), 200);
    let csp = svg_resp
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("sandbox"));
    assert_eq!(
        svg_resp
            .headers()
            .get("x-content-type-options")
            .unwrap()
            .to_str()
            .unwrap(),
        "nosniff"
    );

    // 2. Duplicate SKU rejected on create
    client
        .post(format!("{}/products", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "SVG-TEST-01"),
            ("name", "Duplicate SKU"),
            ("category", "Camera"),
        ])
        .send()
        .await
        .unwrap();
    let count_dup: u64 = server
        .app
        .scope(|| async {
            Product::query()
                .filter(Product::sku.eq("SVG-TEST-01"))
                .count()
                .await
                .unwrap()
        })
        .await;
    assert_eq!(count_dup, 1);

    // 3. Filtering & Sorting (price_high, low_stock)
    let filtered: serde_json::Value = client
        .get(format!(
            "{}/products?category=Camera&stock_alert=low_stock&sort=price_high",
            server.base_url
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!filtered["products"].as_array().unwrap().is_empty());

    // 4. Clean up test SVG file via product delete
    client
        .post(format!("{}/products/{prod_id}/delete", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();
}

#[tokio::test]
async fn e2e_phase5_hardening_bcrypt_serial_uniqueness_self_deactivation_and_errors() {
    let server = spawn_phase5_server().await;

    // 1. PHP $2y$12$ bcrypt cutover parity
    let php_hash = "$2y$10$92IXUNpkjO0rOQ5byMi.Ye4oKoEa3Ro9llC/.og/at2.uheWG/igi"; // "password" from Laravel UserFactory
    assert!(laravel::hash::check("password", php_hash).await);
    assert!(!laravel::hash::check("wrong", php_hash).await);

    // 2. Serial uniqueness on inventory edit & atomic lifecycle guard
    let (admin_client, token) = login_as(&server.base_url, "admin", false).await;
    let (item1, item2, sn2, admin_id): (i64, i64, String, i64) = server
        .app
        .scope(|| async {
            let items = InventoryItem::query().get().await.unwrap();
            let a = &items[0];
            let b = &items[1];
            let admin = User::query()
                .filter(User::username.eq("admin"))
                .first()
                .await
                .unwrap()
                .unwrap();
            (
                a.id,
                b.id,
                b.serial_number
                    .clone()
                    .unwrap_or_else(|| "SN-FALLBACK".to_string()),
                admin.id,
            )
        })
        .await;

    let dup_edit = admin_client
        .post(format!("{}/inventory/{item1}/update", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("product_id", "1"),
            ("location_id", "1"),
            ("serial_number", sn2.as_str()),
        ])
        .send()
        .await
        .unwrap();
    assert!(dup_edit.status().is_redirection());

    let unchanged_sn = server
        .app
        .scope(|| async move {
            InventoryItem::find(item1)
                .await
                .unwrap()
                .unwrap()
                .serial_number
        })
        .await;
    assert_ne!(unchanged_sn.as_deref(), Some(sn2.as_str()));
    let _ = item2;

    // 3. Self-deactivation guard (admin cannot deactivate own account)
    let self_toggle = admin_client
        .post(format!(
            "{}/settings/users/{admin_id}/toggle-status",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .send()
        .await
        .unwrap();
    assert!(self_toggle.status().is_redirection());
    let still_active = server
        .app
        .scope(|| async move { User::find(admin_id).await.unwrap().unwrap().is_active })
        .await;
    assert!(still_active);

    // 3b. Updating own admin password via edit form (without is_active) must succeed & preserve is_active
    let self_pwd_update = admin_client
        .post(format!(
            "{}/settings/users/{admin_id}/update",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("name", "Super Administrator"),
            ("username", "admin"),
            ("email", "admin@bitmap.com"),
            ("role", "admin"),
            ("password", "newpass123"),
            ("password_confirmation", "newpass123"),
        ])
        .send()
        .await
        .unwrap();
    assert!(self_pwd_update.status().is_redirection());
    let (still_active_after, pwd_ok) = server
        .app
        .scope(|| async move {
            let u = User::find(admin_id).await.unwrap().unwrap();
            (
                u.is_active,
                laravel::hash::check("newpass123", u.password.as_str()).await,
            )
        })
        .await;
    assert!(still_active_after);
    assert!(pwd_ok);

    // 4. Branded HTML 403 vs JSON 403 for viewer on /settings/users
    let (viewer_client, _) = login_as(&server.base_url, "viewer", true).await;
    let html_403 = viewer_client
        .get(format!("{}/settings/users", server.base_url))
        .header("Accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(html_403.status(), 403);
    let body_403 = html_403.text().await.unwrap();
    assert!(
        body_403.contains("403")
            || body_403.contains("Forbidden")
            || body_403.contains("Access Denied")
    );

    let json_403 = viewer_client
        .get(format!("{}/settings/users", server.base_url))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(json_403.status(), 403);
}

#[tokio::test]
async fn e2e_phase5_bulk_tracking_stock_in_and_issue_bulk() {
    let server = spawn_phase5_server().await;
    let (client, token) = login_as(&server.base_url, "admin", false).await;

    // 1. Create bulk-tracked product
    let create_prod = client
        .post(format!("{}/products", server.base_url))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("sku", "CBL-CAT6-BULK"),
            ("name", "Cat6 Patch Cable 2m"),
            ("brand", "Basler"),
            ("category", "Cable"),
            ("tracking_type", "bulk"),
            ("unit_price", "12.50"),
            ("min_stock_level", "5"),
        ])
        .send()
        .await
        .unwrap();
    assert!(create_prod.status().is_redirection());

    let (prod_id, loc_id): (i64, i64) = server
        .app
        .scope(|| async {
            let p = Product::query()
                .filter(Product::sku.eq("CBL-CAT6-BULK"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert!(p.is_bulk());
            let lid: i64 = laravel::db::query!(
                "SELECT id FROM locations WHERE type != 'client_site' AND deleted_at IS NULL LIMIT 1"
            )
            .select_one()
            .await
            .unwrap()
            .unwrap()
            .try_get("id")
            .unwrap();
            (p.id, lid)
        })
        .await;

    // 2. Bulk stock-in 10 units, then stock-in 5 more in same batch -> increments existing row to 15
    for qty in ["10", "5"] {
        let resp = client
            .post(format!("{}/inventory", server.base_url))
            .header("X-CSRF-Token", token.as_str())
            .form(&[
                ("product_id", prod_id.to_string()),
                ("location_id", loc_id.to_string()),
                ("quantity", qty.to_string()),
                ("batch_no", "LOT-BULK-01".to_string()),
                ("unit_cost", "10.00".to_string()),
            ])
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_redirection());
    }

    let (item_id, qty_after_in): (i64, i32) = server
        .app
        .scope(|| async move {
            let item = InventoryItem::query()
                .filter(InventoryItem::product_id.eq(prod_id))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert!(item.serial_number.is_none());
            (item.id, item.quantity)
        })
        .await;
    assert_eq!(qty_after_in, 15);

    // 3. Over-issuance (requesting 20 when 15 available) should be rejected & quantity stay 15
    let over_issue = client
        .post(format!(
            "{}/inventory/{item_id}/issue-bulk",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("quantity", "20"),
            ("project_name", "Penang Line 4"),
            ("person_in_charge", "Hafiz"),
        ])
        .send()
        .await
        .unwrap();
    assert!(over_issue.status().is_redirection());

    let qty_still_15 = server
        .app
        .scope(|| async move {
            InventoryItem::find(item_id)
                .await
                .unwrap()
                .unwrap()
                .quantity
        })
        .await;
    assert_eq!(qty_still_15, 15);

    // 4. Valid bulk issuance of 4 units -> quantity becomes 11 + bulk_out audit row with to_status='in_house_used'
    let ok_issue = client
        .post(format!(
            "{}/inventory/{item_id}/issue-bulk",
            server.base_url
        ))
        .header("X-CSRF-Token", token.as_str())
        .form(&[
            ("quantity", "4"),
            ("project_name", "Penang Line 4"),
            ("person_in_charge", "Hafiz"),
            ("notes", "Rack wiring"),
        ])
        .send()
        .await
        .unwrap();
    assert!(ok_issue.status().is_redirection());

    let (qty_after_out, to_status, ref_num): (i32, String, String) = server
        .app
        .scope(|| async move {
            let q = InventoryItem::find(item_id)
                .await
                .unwrap()
                .unwrap()
                .quantity;
            let tx = laravel::db::query!(
                "SELECT to_status, reference_number FROM inventory_transactions
                 WHERE inventory_item_id = {item_id} AND transaction_type = 'bulk_out'
                 ORDER BY id DESC LIMIT 1"
            )
            .select_one()
            .await
            .unwrap()
            .unwrap();
            (
                q,
                tx.try_get("to_status").unwrap(),
                tx.try_get("reference_number").unwrap(),
            )
        })
        .await;
    assert_eq!(qty_after_out, 11);
    assert_eq!(to_status, "in_house_used");
    assert_eq!(ref_num, "Penang Line 4");

    // 5. Verify /audit shows bulk_out + project name
    let audit_json: serde_json::Value = client
        .get(format!(
            "{}/audit?transaction_type=bulk_out",
            server.base_url
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let txns = audit_json["transactions"].as_array().unwrap();
    assert_eq!(txns.len(), 1);
    assert_eq!(txns[0]["reference_number"], "Penang Line 4");
}

#[tokio::test]
async fn e2e_phase5_admin_settings_hub_and_role_visibility() {
    let server = spawn_phase5_server().await;
    let (admin_client, admin_token) = login_as(&server.base_url, "admin", true).await;
    let (wh_client, wh_token) = login_as(&server.base_url, "warehouse", true).await;
    let (eng_client, _) = login_as(&server.base_url, "engineer", true).await;
    let (viewer_client, _) = login_as(&server.base_url, "viewer", true).await;

    // 1. Only admin can view /settings
    let admin_settings = admin_client
        .get(format!("{}/settings", server.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(admin_settings.status(), 200);
    let admin_html = admin_settings.text().await.unwrap();
    assert!(
        admin_html.contains("Settings &amp; Master Data")
            || admin_html.contains("Settings & Master Data")
    );
    assert!(admin_html.contains("User Level Visibility Control"));

    for client in [&wh_client, &eng_client, &viewer_client] {
        let resp = client
            .get(format!("{}/settings", server.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 403);
    }

    // 2. Non-admin cannot update visibility permissions
    let non_admin_post = wh_client
        .post(format!("{}/settings/permissions", server.base_url))
        .header("X-CSRF-Token", wh_token.as_str())
        .form(&[("categories_warehouse", "1")])
        .send()
        .await
        .unwrap();
    assert_eq!(non_admin_post.status(), 403);

    // 3. Admin restricts locations to warehouse only (hiding from engineer and viewer)
    let save_resp = admin_client
        .post(format!("{}/settings/permissions", server.base_url))
        .header("X-CSRF-Token", admin_token.as_str())
        .form(&[
            ("categories_warehouse", "1"),
            ("brands_warehouse", "1"),
            ("locations_warehouse", "1"),
            ("clients_warehouse", "1"),
            ("clients_engineer", "1"),
            ("suppliers_warehouse", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(save_resp.status(), 200);

    // 4. Engineer & viewer are now blocked from /settings/locations and don't see it in sidebar
    for client in [&eng_client, &viewer_client] {
        let loc_resp = client
            .get(format!("{}/settings/locations", server.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(loc_resp.status(), 403);

        let dash_html = client
            .get(format!("{}/dashboard", server.base_url))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!dash_html.contains("/settings/locations"));
        assert!(!dash_html.contains("href=\"/settings\""));
    }

    // 5. Warehouse & admin can still access /settings/locations
    assert_eq!(
        wh_client
            .get(format!("{}/settings/locations", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        admin_client
            .get(format!("{}/settings/locations", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}

#[tokio::test]
async fn e2e_phase5_demo_accounts_login_and_settings_toggle() {
    let server = spawn_phase5_server().await;
    let (admin_client, admin_token) = login_as(&server.base_url, "admin", true).await;

    // 1. Demo accounts shown on /login by default and demo_admin can log in
    let anon = reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let login_page = anon
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(login_page.contains("demo_admin"));
    assert!(login_page.contains("demo_warehouse"));
    assert!(login_page.contains("demo_engineer"));
    assert!(login_page.contains("demo_viewer"));

    let (demo_client, _) = login_as(&server.base_url, "demo_admin", true).await;
    assert_eq!(
        demo_client
            .get(format!("{}/dashboard", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    // 2. Disable demo accounts via /settings/demo-accounts
    let disable_resp = admin_client
        .post(format!("{}/settings/demo-accounts", server.base_url))
        .header("X-CSRF-Token", admin_token.as_str())
        .send()
        .await
        .unwrap();
    assert_eq!(disable_resp.status(), 200);

    let login_page_disabled = anon
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!login_page_disabled.contains("@demo_admin"));

    // 3. Demo login attempt is rejected while disabled
    let login_tok = extract_csrf_token(&login_page_disabled);
    let blocked_login = anon
        .post(format!("{}/login", server.base_url))
        .header("X-CSRF-Token", login_tok)
        .form(&[("username", "demo_admin"), ("password", "password")])
        .send()
        .await
        .unwrap();
    assert!(blocked_login.status().is_redirection());
    assert_eq!(
        blocked_login
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap(),
        "/login"
    );

    // 4. Re-enable demo accounts
    let enable_resp = admin_client
        .post(format!("{}/settings/demo-accounts", server.base_url))
        .header("X-CSRF-Token", admin_token.as_str())
        .send()
        .await
        .unwrap();
    assert_eq!(enable_resp.status(), 200);

    let (demo_client_again, _) = login_as(&server.base_url, "demo_admin", true).await;
    assert_eq!(
        demo_client_again
            .get(format!("{}/dashboard", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}
