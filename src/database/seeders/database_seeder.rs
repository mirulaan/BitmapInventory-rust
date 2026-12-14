use laravel::db;
use laravel::time::{Dates, ToSpan};

pub struct DatabaseSeeder;

impl DatabaseSeeder {
    /// Portable database seeder (PostgreSQL & SQLite) running atomically in one transaction.
    pub async fn run() -> laravel::Result<()> {
        let password_hash = laravel::hash::make("password").await?;
        let now = laravel::now();
        let pwd = password_hash.as_str();

        db::transaction(async |tx| {
            // 1. Delete in reverse FK dependency order (no PgSQL-only SET CONSTRAINTS ALL DEFERRED)
            db::query!(tx, "DELETE FROM stock_count_items").delete().await?;
            db::query!(tx, "DELETE FROM stock_counts").delete().await?;
            db::query!(tx, "DELETE FROM purchase_order_items").delete().await?;
            db::query!(tx, "DELETE FROM purchase_orders").delete().await?;
            db::query!(tx, "DELETE FROM inventory_transactions").delete().await?;
            db::query!(tx, "DELETE FROM inventory_items").delete().await?;
            db::query!(tx, "DELETE FROM products").delete().await?;
            db::query!(tx, "DELETE FROM brands").delete().await?;
            db::query!(tx, "DELETE FROM categories").delete().await?;
            db::query!(tx, "DELETE FROM clients").delete().await?;
            db::query!(tx, "DELETE FROM locations").delete().await?;
            db::query!(tx, "DELETE FROM suppliers").delete().await?;
            db::query!(tx, "DELETE FROM users").delete().await?;

            // 2. Seed system users and demo accounts across 4 roles
            let users = [
                ("Super Administrator", "admin", "admin@bitmap.com", "admin"),
                ("Warehouse Manager", "warehouse", "warehouse@bitmap.com", "warehouse"),
                ("Field Engineer", "engineer", "engineer@bitmap.com", "engineer"),
                ("Auditor / Viewer", "viewer", "viewer@bitmap.com", "viewer"),
                ("System Admin", "admin_legacy", "admin@example.com", "admin"),
                ("Demo Admin", "demo_admin", "demo_admin@bitmap.com", "admin"),
                ("Demo Warehouse", "demo_warehouse", "demo_warehouse@bitmap.com", "warehouse"),
                ("Demo Engineer", "demo_engineer", "demo_engineer@bitmap.com", "engineer"),
                ("Demo Viewer", "demo_viewer", "demo_viewer@bitmap.com", "viewer"),
            ];
            for (name, username, email, role) in users {
                db::query!(
                    tx,
                    "INSERT INTO users (name, username, email, password, role, is_active, created_at, updated_at)
                     VALUES ({name}, {username}, {email}, {pwd}, {role}, true, {now}, {now})"
                )
                .insert()
                .await?;
            }

            let admin_row = db::query!(tx, "SELECT id FROM users WHERE username = 'admin' LIMIT 1")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("seeded admin user missing"))?;
            let admin_id: i64 = admin_row.try_get("id")?;

            // Demo accounts exist in this seeded dataset, so enable them explicitly
            // (the app fails closed and hides them unless this setting is 'true').
            let setting_exists = db::query!(
                tx,
                "SELECT key FROM app_settings WHERE key = 'demo_accounts_enabled' LIMIT 1"
            )
            .select_one()
            .await?
            .is_some();
            if setting_exists {
                db::query!(
                    tx,
                    "UPDATE app_settings SET value = 'true', updated_at = {now} WHERE key = 'demo_accounts_enabled'"
                )
                .update()
                .await?;
            } else {
                db::query!(
                    tx,
                    "INSERT INTO app_settings (key, value, updated_at) VALUES ('demo_accounts_enabled', 'true', {now})"
                )
                .insert()
                .await?;
            }

            // 3. Categories & Brands
            for cat in ["Camera", "IPC", "Network Switch"] {
                db::query!(
                    tx,
                    "INSERT INTO categories (name, created_at, updated_at) VALUES ({cat}, {now}, {now})"
                )
                .insert()
                .await?;
            }

            for brand in ["Basler", "Cognex", "Advantech", "Cisco", "Computar", "Hikrobot"] {
                db::query!(
                    tx,
                    "INSERT INTO brands (name, created_at, updated_at) VALUES ({brand}, {now}, {now})"
                )
                .insert()
                .await?;
            }

            // 4. Products
            let products = [
                ("CAM-BASLER-01", "Basler ace 2", "Basler", "Camera", "1200.00"),
                ("CAM-COGNEX-05", "Cognex In-Sight 8000", "Cognex", "Camera", "3500.00"),
                ("IPC-ADVAN-01", "Advantech UNO-2484G", "Advantech", "IPC", "2100.00"),
                ("NET-CISCO-01", "Cisco Catalyst 1000", "Cisco", "Network Switch", "450.00"),
            ];
            for (sku, name, brand, category, price) in products {
                db::query!(
                    tx,
                    "INSERT INTO products (sku, name, brand, category, unit_price, min_stock_level, created_at, updated_at)
                     VALUES ({sku}, {name}, {brand}, {category}, {price}, 0, {now}, {now})"
                )
                .insert()
                .await?;
            }

            let p_basler: i64 = db::query!(tx, "SELECT id FROM products WHERE sku = 'CAM-BASLER-01'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing CAM-BASLER-01"))?
                .try_get("id")?;
            let p_cognex: i64 = db::query!(tx, "SELECT id FROM products WHERE sku = 'CAM-COGNEX-05'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing CAM-COGNEX-05"))?
                .try_get("id")?;
            let p_ipc: i64 = db::query!(tx, "SELECT id FROM products WHERE sku = 'IPC-ADVAN-01'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing IPC-ADVAN-01"))?
                .try_get("id")?;
            let p_cisco: i64 = db::query!(tx, "SELECT id FROM products WHERE sku = 'NET-CISCO-01'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing NET-CISCO-01"))?
                .try_get("id")?;

            // 5. Locations (aligned with LocationController validation: KL/Penang, Floor 1..4)
            let internal_locs = [
                ("Rack A-01", "internal", Some("KL"), Some("Floor 1")),
                ("Rack B-02", "internal", Some("KL"), Some("Floor 1")),
                ("Main Receiving Bay", "internal", Some("KL"), Some("Floor 1")),
                ("Factory Line A", "client_site", None, None),
                ("Quality Control Lab", "client_site", None, None),
            ];
            for (name, ltype, branch, floor) in internal_locs {
                db::query!(
                    tx,
                    "INSERT INTO locations (name, type, branch, floor, created_at, updated_at)
                     VALUES ({name}, {ltype}, {branch}, {floor}, {now}, {now})"
                )
                .insert()
                .await?;
            }

            let hq_loc: i64 = db::query!(tx, "SELECT id FROM locations WHERE name = 'Rack A-01'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing Rack A-01"))?
                .try_get("id")?;
            let site_a: i64 = db::query!(tx, "SELECT id FROM locations WHERE name = 'Factory Line A'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing Factory Line A"))?
                .try_get("id")?;
            let site_b: i64 = db::query!(tx, "SELECT id FROM locations WHERE name = 'Quality Control Lab'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing Quality Control Lab"))?
                .try_get("id")?;

            // 6. Clients
            db::query!(
                tx,
                "INSERT INTO clients (company_name, contact_person, email, created_at, updated_at)
                 VALUES ('TechCorp Manufacturing', 'Jane Doe', 'jane@techcorp.com', {now}, {now})"
            )
            .insert()
            .await?;
            db::query!(
                tx,
                "INSERT INTO clients (company_name, contact_person, email, created_at, updated_at)
                 VALUES ('Global Vision Systems', 'John Smith', 'john@globalvision.com', {now}, {now})"
            )
            .insert()
            .await?;

            let client_a: i64 = db::query!(tx, "SELECT id FROM clients WHERE company_name = 'TechCorp Manufacturing'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing TechCorp"))?
                .try_get("id")?;
            let client_b: i64 = db::query!(tx, "SELECT id FROM clients WHERE company_name = 'Global Vision Systems'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing Global Vision"))?
                .try_get("id")?;

            // 7. Scenario 1: 3 In-Stock Basler cameras
            let t_30d_ago = now.minus(30.days());
            for i in 1..=3 {
                let sn = format!("SN-BAS-{i:04}");
                db::query!(
                    tx,
                    "INSERT INTO inventory_items (product_id, serial_number, quantity, location_id, status, created_at, updated_at)
                     VALUES ({p_basler}, {sn}, 1, {hq_loc}, 'in_stock', {now}, {now})"
                )
                .insert()
                .await?;
                let item_id: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = {sn}")
                    .select_one()
                    .await?
                    .ok_or_else(|| laravel::Error::msg("missing item"))?
                    .try_get("id")?;
                db::query!(
                    tx,
                    "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, to_location_id, to_status, quantity, reference_number, created_at, updated_at)
                     VALUES ({item_id}, {admin_id}, 'stock_in', {hq_loc}, 'in_stock', 1, 'PO-RCV-001', {t_30d_ago}, {t_30d_ago})"
                )
                .insert()
                .await?;
            }

            // 8. Scenario 2: On Loan expiring in 5 days
            let t_60d_ago = now.minus(60.days());
            let loan_start_5 = t_60d_ago.date();
            let loan_end_5 = now.plus(5.days()).date();
            db::query!(
                tx,
                "INSERT INTO inventory_items (product_id, serial_number, quantity, location_id, client_id, status, created_at, updated_at)
                 VALUES ({p_cognex}, 'SN-COG-9912', 1, {site_a}, {client_a}, 'on_loan', {now}, {now})"
            )
            .insert()
            .await?;
            let loan_item_id: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = 'SN-COG-9912'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing SN-COG-9912"))?
                .try_get("id")?;
            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, to_location_id, to_status, quantity, created_at, updated_at)
                 VALUES ({loan_item_id}, {admin_id}, 'stock_in', {hq_loc}, 'in_stock', 1, {t_60d_ago}, {t_60d_ago})"
            )
            .insert()
            .await?;
            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, loan_form_no, loan_start_date, loan_end_date, created_at, updated_at)
                 VALUES ({loan_item_id}, {admin_id}, 'dispatch_loan', {hq_loc}, {site_a}, 'in_stock', 'on_loan', 1, 'Ali Bin Ahmad', 'LF-2026-881', {loan_start_5}, {loan_end_5}, {t_60d_ago}, {t_60d_ago})"
            )
            .insert()
            .await?;

            // 9. Scenario 3: Overdue loan by 10 days
            let t_180d_ago = now.minus(180.days());
            let loan_start_od = t_180d_ago.date();
            let loan_end_od = now.minus(10.days()).date();
            db::query!(
                tx,
                "INSERT INTO inventory_items (product_id, serial_number, quantity, location_id, client_id, status, created_at, updated_at)
                 VALUES ({p_ipc}, 'SN-IPC-4411', 1, {site_b}, {client_b}, 'on_loan', {now}, {now})"
            )
            .insert()
            .await?;
            let overdue_id: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = 'SN-IPC-4411'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing SN-IPC-4411"))?
                .try_get("id")?;
            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, loan_form_no, loan_start_date, loan_end_date, created_at, updated_at)
                 VALUES ({overdue_id}, {admin_id}, 'dispatch_loan', {hq_loc}, {site_b}, 'in_stock', 'on_loan', 1, 'Sarah Connor', 'LF-2026-102', {loan_start_od}, {loan_end_od}, {t_180d_ago}, {t_180d_ago})"
            )
            .insert()
            .await?;

            // 10. Scenario 4: Converted to sale
            let t_120d_ago = now.minus(120.days());
            db::query!(
                tx,
                "INSERT INTO inventory_items (product_id, serial_number, quantity, location_id, client_id, status, created_at, updated_at)
                 VALUES ({p_cisco}, 'SN-NET-5555', 1, {site_a}, {client_a}, 'sold', {now}, {now})"
            )
            .insert()
            .await?;
            let sold_id: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = 'SN-NET-5555'")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("missing SN-NET-5555"))?
                .try_get("id")?;
            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, loan_form_no, created_at, updated_at)
                 VALUES ({sold_id}, {admin_id}, 'dispatch_loan', {hq_loc}, {site_a}, 'in_stock', 'on_loan', 1, 'LF-2026-050', {t_120d_ago}, {t_120d_ago})"
            )
            .insert()
            .await?;
            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, loan_form_no, po_customer, po_supplier, created_at, updated_at)
                 VALUES ({sold_id}, {admin_id}, 'convert_to_sale', {site_a}, {site_a}, 'on_loan', 'sold', 1, 'Jane Doe', 'LF-2026-050', 'POC-2026-991', 'POS-2026-441', {now}, {now})"
            )
            .insert()
            .await?;

            Ok(())
        })
        .await
    }
}
