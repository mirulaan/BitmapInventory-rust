use std::net::SocketAddr;
use std::path::PathBuf;

use bitmap_inventory::app::{build_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use bitmap_inventory::models::{
    Brand, Category, Client, InventoryItem, InventoryStatus, InventoryTransaction, Location,
    Product, PurchaseOrder, PurchaseOrderItem, StockCount, StockCountItem, Supplier, User,
    UserRole,
};
use laravel::db;
use reqwest::Client as HttpClient;

const TEST_APP_KEY: &str = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

struct TestServer {
    base_url: String,
    app: laravel::Application,
    _handle: tokio::task::JoinHandle<()>,
}

async fn spawn_phase1_server() -> TestServer {
    let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let app = build_app(&base_path, "sqlite::memory:", TEST_APP_KEY);
    app.boot().await.expect("app boot failed");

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

#[tokio::test]
async fn e2e_phase1_server_health_and_all_tables_migrated() {
    let server = spawn_phase1_server().await;
    let client = HttpClient::new();

    let resp = client
        .get(format!("{}/up", server.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), "OK");

    server
        .app
        .scope(|| async {
            let expected_tables = [
                "migrations",
                "password_reset_tokens",
                "sessions",
                "cache",
                "cache_locks",
                "jobs",
                "job_batches",
                "failed_jobs",
                "users",
                "categories",
                "brands",
                "locations",
                "products",
                "clients",
                "inventory_items",
                "inventory_transactions",
                "suppliers",
                "purchase_orders",
                "purchase_order_items",
                "stock_counts",
                "stock_count_items",
            ];

            for table in expected_tables {
                let row = db::query!(
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = {table}"
                )
                .select_one()
                .await
                .unwrap();
                assert!(row.is_some(), "expected migrated table `{table}` to exist");
            }
        })
        .await;
}

#[tokio::test]
async fn e2e_phase1_database_seeder_and_idempotency() {
    let server = spawn_phase1_server().await;
    let client = HttpClient::new();
    assert_eq!(
        client
            .get(format!("{}/up", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    server
        .app
        .scope(|| async {
            // Run twice to prove idempotency without PgSQL-only SET CONSTRAINTS ALL DEFERRED
            DatabaseSeeder::run().await.expect("first seed failed");
            DatabaseSeeder::run().await.expect("second seed failed");

            let users = User::query().get().await.unwrap();
            assert_eq!(users.len(), 9);
            let admin = users
                .iter()
                .find(|u| u.username.as_deref() == Some("admin"))
                .expect("admin user missing");
            assert_eq!(admin.role, UserRole::Admin);
            assert!(admin.is_admin());
            assert!(laravel::hash::check("password", admin.password.as_str()).await);

            assert_eq!(Category::query().count().await.unwrap(), 3);
            assert_eq!(Brand::query().count().await.unwrap(), 6);
            assert_eq!(Product::query().count().await.unwrap(), 4);
            assert_eq!(Location::active().count().await.unwrap(), 5);
            assert_eq!(Client::query().count().await.unwrap(), 2);
            assert_eq!(InventoryItem::query().count().await.unwrap(), 6);
            assert_eq!(InventoryTransaction::query().count().await.unwrap(), 8);

            // Verify Decimal & Date decoding on seeded models
            let basler = Product::query()
                .filter(Product::sku.eq("CAM-BASLER-01"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                basler.unit_price.unwrap(),
                "1200.00".parse::<laravel::numeric::Decimal>().unwrap()
            );

            let loan_tx = InventoryTransaction::query()
                .filter(InventoryTransaction::loan_form_no.eq("LF-2026-881"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert!(loan_tx.loan_start_date.is_some());
            assert!(loan_tx.loan_end_date.is_some());
        })
        .await;
}

#[tokio::test]
async fn e2e_phase1_all_13_models_and_check_constraint() {
    let server = spawn_phase1_server().await;
    let client = HttpClient::new();
    assert_eq!(
        client
            .get(format!("{}/up", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    server
        .app
        .scope(|| async {
            DatabaseSeeder::run().await.unwrap();

            let admin = User::query()
                .filter(User::username.eq("admin"))
                .first()
                .await
                .unwrap()
                .unwrap();
            let product = Product::query().first().await.unwrap().unwrap();
            let location = Location::active().first().await.unwrap().unwrap();
            let now = laravel::now();

            // Create Supplier -> PurchaseOrder -> PurchaseOrderItem
            db::query!(
                "INSERT INTO suppliers (name, contact_person, email, created_at, updated_at)
                 VALUES ('OptoSensor Global', 'Alice', 'alice@opto.com', {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let supplier = Supplier::query().first().await.unwrap().unwrap();

            let sup_id = supplier.id;
            let adm_id = admin.id;
            db::query!(
                "INSERT INTO purchase_orders (po_number, supplier_id, status, total_amount, created_by, created_at, updated_at)
                 VALUES ('PO-202612-0001', {sup_id}, 'draft', '500.00', {adm_id}, {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let po = PurchaseOrder::query()
                .with(PurchaseOrder::supplier)
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(po.supplier.as_ref().unwrap().name, "OptoSensor Global");

            let po_id = po.id;
            let prod_id = product.id;
            db::query!(
                "INSERT INTO purchase_order_items (purchase_order_id, product_id, quantity_ordered, quantity_received, unit_cost, total_cost, created_at, updated_at)
                 VALUES ({po_id}, {prod_id}, 2, 0, '250.00', '500.00', {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            assert_eq!(PurchaseOrderItem::query().count().await.unwrap(), 1);

            // Create StockCount -> StockCountItem
            let loc_id = location.id;
            db::query!(
                "INSERT INTO stock_counts (count_number, location_id, status, started_by, started_at, created_at, updated_at)
                 VALUES ('CC-202612-0001', {loc_id}, 'in_progress', {adm_id}, {now}, {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            let sc = StockCount::query().first().await.unwrap().unwrap();
            let sc_id = sc.id;
            db::query!(
                "INSERT INTO stock_count_items (stock_count_id, scanned_serial_number, status, reconciled, created_at, updated_at)
                 VALUES ({sc_id}, 'SN-BAS-0001', 'matched', true, {now}, {now})"
            )
            .insert()
            .await
            .unwrap();
            assert_eq!(StockCountItem::query().count().await.unwrap(), 1);

            // Eager load InventoryItem relations
            let item = InventoryItem::query()
                .with((InventoryItem::product, InventoryItem::location))
                .filter(InventoryItem::serial_number.eq("SN-BAS-0001"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(item.status, InventoryStatus::InStock);
            assert_eq!(item.product.sku, "CAM-BASLER-01");

            // Verify CHECK constraint rejects invalid status
            let invalid = db::query!(
                "INSERT INTO inventory_items (product_id, serial_number, quantity, location_id, status, created_at, updated_at)
                 VALUES ({prod_id}, 'SN-INVALID-999', 1, {loc_id}, 'bogus_status', {now}, {now})"
            )
            .insert()
            .await;
            assert!(
                invalid.is_err(),
                "inventory_items_status_check must reject invalid status"
            );
        })
        .await;
}

#[tokio::test]
async fn e2e_phase1_location_soft_delete_and_full_path() {
    let server = spawn_phase1_server().await;
    let client = HttpClient::new();
    assert_eq!(
        client
            .get(format!("{}/up", server.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    server
        .app
        .scope(|| async {
            DatabaseSeeder::run().await.unwrap();

            let rack_b = Location::active()
                .filter(Location::name.eq("Rack B-02"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert_eq!(rack_b.full_path(), "KL · Floor 1 · Rack B-02");

            // Soft-delete Rack B-02
            let affected = Location::soft_delete(rack_b.id).await.unwrap();
            assert_eq!(affected, 1);

            // Excluded from Location::active(), still present in raw Location::query() for audit history
            assert!(
                Location::active()
                    .filter(Location::id.eq(rack_b.id))
                    .first()
                    .await
                    .unwrap()
                    .is_none()
            );
            let raw = Location::find(rack_b.id).await.unwrap().unwrap();
            assert!(raw.deleted_at.is_some());
        })
        .await;
}
