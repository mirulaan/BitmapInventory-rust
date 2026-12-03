# 01 — Database Schema, Models, Migrations & Seeding

> **Scope:** Converting all 22 PHP migrations (`database/migrations/*.php`), 13 Eloquent models (`app/Models/*.php`), and `database/seeders/DatabaseSeeder.php` to `laravel-rust` (`#[model]`, `tx.schema()`, `laravel::db::query!`).

---

## 1. Migration Strategy: Fresh Schema vs. Existing PostgreSQL Cutover

`laravel-rust` compiles migrations written in `database/migrations/` directly into the application binary and executes them via `tx.schema()` (backed by SQLx across PostgreSQL, MySQL/MariaDB, and SQLite).

### Existing 22 PHP Migrations Inventory
1. `0001_01_01_000000_create_users_table.php` (`users`, `password_reset_tokens`, `sessions`)
2. `0001_01_01_000001_create_cache_table.php` (`cache`, `cache_locks`)
3. `0001_01_01_000002_create_jobs_table.php` (`jobs`, `job_batches`, `failed_jobs`)
4. `2026_10_07_041051_create_locations_table.php`
5. `2026_10_07_041116_create_products_table.php`
6. `2026_10_07_041127_create_clients_table.php`
7. `2026_10_07_041138_create_inventory_items_table.php`
8. `2026_10_07_041148_create_inventory_transactions_table.php`
9. `2026_10_07_102527_add_branch_and_floor_to_locations_table.php`
10. `2026_10_08_022645_create_categories_table.php` (also seeds 5 default categories)
11. `2026_10_08_043047_add_person_in_charge_to_inventory_transactions_table.php`
12. `2026_10_08_060228_add_document_numbers_to_inventory_transactions_table.php`
13. `2026_10_08_072137_add_loan_dates_to_inventory_transactions_table.php`
14. `2026_10_12_073033_add_contact_no_to_clients_table.php`
15. `2026_11_05_104006_add_image_path_to_products_table.php`
16. `2026_11_05_113000_add_brand_and_min_stock_level_to_products_table.php`
17. `2026_11_06_103000_add_role_and_is_active_to_users_table.php`
18. `2026_11_06_110000_add_username_and_reset_code_to_users_table.php` (also backfills usernames)
19. `2026_11_06_113000_create_brands_table.php` (also seeds 9 initial brands + distinct `products.brand`)
20. `2026_11_06_130000_add_batch_and_cost_and_statuses_to_inventory_items.php` (updates PgSQL `inventory_items_status_check`)
21. `2026_11_06_140000_create_procurement_tables.php` (`suppliers`, `purchase_orders`, `purchase_order_items`)
22. `2026_11_06_150000_create_cycle_count_tables.php` (`stock_counts`, `stock_count_items`)

### Recommended Consolidation Approach
- **If starting from a clean database (or SQLite tests):** Consolidate into **clean, normalized domain migrations** (`0001_framework_tables`, `0002_users_auth`, `0003_master_data`, `0004_inventory_core`, `0005_procurement`, `0006_cycle_counts`) plus framework macros (`laravel::session::tables!()`, etc., as supported by `laravel-rust` `0.1.x`).
- **If cutting over against an existing populated PostgreSQL database (staging/production `mydb`):**
  1. **Phase 0 Inspection**: Run `laravel-rust` migrations against an empty test PostgreSQL DB first and inspect the exact migration tracking table name/columns (e.g., whether it reuses `migrations` or uses `_laravel_migrations` / `_sqlx_migrations`) and framework tables (`sessions`, `cache`, `jobs`).
  2. **Explicit Baseline Script**: Never point unguarded `CREATE TABLE` migrations at an existing PHP database. Write an idempotent baseline SQL script (tested against a restored production `pg_dump`) that records the consolidated baseline migration IDs in `laravel-rust`'s tracking table and reconciles any framework-table column differences without touching domain tables (see [06-docker-ci-and-cutover-runbook.md](06-docker-ci-and-cutover-runbook.md)).
  3. **Preserve PostgreSQL `CHECK` Constraints**: In the consolidated `inventory_core` Rust migration, explicitly add the `inventory_items_status_check` constraint on PostgreSQL (`in_stock`, `on_loan`, `sold`, `rma_defective`, `in_transit`, `reserved`, `decommissioned`) via `tx.schema()` or raw driver-gated SQL so fresh PostgreSQL environments match migrated production schemas 1:1.

> [!WARNING]
> **Notice Legacy Migration Side Effects**
> - `2026_10_07_102527_add_branch_and_floor_to_locations_table.php` ran `DB::table('locations')->delete()` in `up()`. **Do NOT port that destructive `DELETE`** into Rust baseline migrations!
> - `2026_10_08_022645_create_categories_table.php` seeded `['Camera', 'Lens', 'IPC', 'Sensor', 'Accessory']` and `2026_11_06_113000_create_brands_table.php` seeded 9 default brands (`Basler`, `Cognex`, `Advantech`, `Cisco`, `Computar`, `Hikrobot`, `Intel`, `Omron`, `Keyence`). Move reference data seeding cleanly into `DatabaseSeeder` (or an idempotent `insert_or_ignore` baseline migration if tests rely on it—note `InventoryWorkflowTest` and `EnterpriseCapabilitiesTest` call `Category::firstOrCreate(...)` themselves).

---

## 2. Final Consolidated Database Schema Reference

Every column, nullable constraint, default, foreign key, and index from the 22 PHP migrations is summarized below so Rust structs and SQL schemas match 1:1.

### `users`
- `id`: `BIGINT PK`
- `name`: `VARCHAR(255) NOT NULL`
- `username`: `VARCHAR(255) NULLABLE UNIQUE`
- `email`: `VARCHAR(255) NOT NULL UNIQUE`
- `email_verified_at`: `TIMESTAMP NULLABLE`
- `password`: `VARCHAR(255) NOT NULL`
- `role`: `VARCHAR(255) NOT NULL DEFAULT 'viewer'` (`INDEX`) — values: `admin`, `warehouse`, `engineer`, `viewer`
- `is_active`: `BOOLEAN NOT NULL DEFAULT TRUE`
- `password_reset_code`: `VARCHAR(255) NULLABLE`
- `password_reset_code_expires_at`: `TIMESTAMP NULLABLE`
- `remember_token`: `VARCHAR(100) NULLABLE`
- `created_at`, `updated_at`: `TIMESTAMP`

### `categories` & `brands`
- `categories`: `id` (`PK`), `name` (`VARCHAR UNIQUE`), `created_at`, `updated_at`
- `brands`: `id` (`PK`), `name` (`VARCHAR UNIQUE`), `created_at`, `updated_at`

### `locations`
- `id`: `BIGINT PK`
- `parent_id`: `BIGINT NULLABLE FK -> locations(id) ON DELETE SET NULL`
- `name`: `VARCHAR(255) NOT NULL`
- `type`: `VARCHAR(255) NOT NULL` (`internal`, `client_site`, etc.)
- `branch`: `VARCHAR(255) NULLABLE` (`KL`, `Penang`)
- `floor`: `VARCHAR(255) NULLABLE` (`Floor 1`..`Floor 4`)
- `created_at`, `updated_at`, `deleted_at` (`TIMESTAMP NULLABLE`, soft delete)
- Index: `(parent_id, type)`

### `products`
- `id`: `BIGINT PK`
- `sku`: `VARCHAR(255) NOT NULL UNIQUE`
- `name`: `VARCHAR(255) NOT NULL`
- `brand`: `VARCHAR(255) NULLABLE` (`INDEX`)
- `category`: `VARCHAR(255) NOT NULL`
- `unit_price`: `DECIMAL(10, 2) NULLABLE`
- `min_stock_level`: `INTEGER NOT NULL DEFAULT 0`
- `description`: `TEXT NULLABLE`
- `image_path`: `VARCHAR(255) NULLABLE`
- `created_at`, `updated_at`: `TIMESTAMP`

### `clients`
- `id`: `BIGINT PK`
- `company_name`: `VARCHAR(255) NOT NULL`
- `contact_person`: `VARCHAR(255) NULLABLE`
- `contact_no`: `VARCHAR(255) NULLABLE`
- `email`: `VARCHAR(255) NULLABLE`
- `created_at`, `updated_at`: `TIMESTAMP`

### `inventory_items`
- `id`: `BIGINT PK`
- `product_id`: `BIGINT NOT NULL FK -> products(id) ON DELETE RESTRICT`
- `serial_number`: `VARCHAR(255) NULLABLE UNIQUE`
- `batch_no`: `VARCHAR(255) NULLABLE`
- `quantity`: `INTEGER NOT NULL DEFAULT 1`
- `unit_cost`: `DECIMAL(12, 2) NULLABLE DEFAULT 0.00`
- `location_id`: `BIGINT NOT NULL FK -> locations(id)`
- `client_id`: `BIGINT NULLABLE FK -> clients(id) ON DELETE SET NULL`
- `status`: `VARCHAR(255) NOT NULL DEFAULT 'in_stock'` — enum/check: `in_stock`, `on_loan`, `sold`, `rma_defective`, `in_transit`, `reserved`, `decommissioned`
- `created_at`, `updated_at`: `TIMESTAMP`
- Index: `(status, location_id)`

### `inventory_transactions`
- `id`: `BIGINT PK`
- `inventory_item_id`: `BIGINT NOT NULL FK -> inventory_items(id) ON DELETE CASCADE`
- `user_id`: `BIGINT NOT NULL FK -> users(id)`
- `transaction_type`: `VARCHAR(255) NOT NULL` (`stock_in`, `dispatch_loan`, `loan_return`, `convert_to_sale`, `direct_sale`, `transfer`, `reserve`, `release_reservation`, `send_rma`, `return_rma`, `decommission`, `cycle_count_adjustment`)
- `from_location_id`: `BIGINT NULLABLE FK -> locations(id)`
- `to_location_id`: `BIGINT NULLABLE FK -> locations(id)`
- `from_status`: `VARCHAR(255) NULLABLE`
- `to_status`: `VARCHAR(255) NULLABLE`
- `quantity`: `INTEGER NOT NULL DEFAULT 1`
- `batch_no`: `VARCHAR(255) NULLABLE`
- `unit_cost`: `DECIMAL(12, 2) NULLABLE DEFAULT 0.00`
- `person_in_charge`: `VARCHAR(255) NULLABLE`
- `loan_form_no`: `VARCHAR(255) NULLABLE`
- `po_customer`: `VARCHAR(255) NULLABLE`
- `po_supplier`: `VARCHAR(255) NULLABLE`
- `loan_start_date`: `DATE NULLABLE`
- `loan_end_date`: `DATE NULLABLE`
- `reference_number`: `VARCHAR(255) NULLABLE`
- `notes`: `TEXT NULLABLE`
- `created_at`, `updated_at`: `TIMESTAMP`

### `suppliers`, `purchase_orders`, `purchase_order_items`
- `suppliers`: `id`, `name`, `contact_person`, `email`, `phone`, `address`, `created_at`, `updated_at`
- `purchase_orders`: `id`, `po_number` (`UNIQUE`), `supplier_id` (`NULLABLE FK -> suppliers ON DELETE SET NULL`), `status` (`DEFAULT 'draft'`), `order_date` (`DATE NULLABLE`), `expected_delivery_date` (`DATE NULLABLE`), `total_amount` (`DECIMAL(12,2) DEFAULT 0.00`), `notes`, `created_by` (`FK -> users`), `created_at`, `updated_at`
- `purchase_order_items`: `id`, `purchase_order_id` (`FK -> purchase_orders ON DELETE CASCADE`), `product_id` (`FK -> products ON DELETE RESTRICT`), `quantity_ordered` (`INTEGER`), `quantity_received` (`INTEGER DEFAULT 0`), `unit_cost` (`DECIMAL(12,2) DEFAULT 0.00`), `total_cost` (`DECIMAL(12,2) DEFAULT 0.00`), `created_at`, `updated_at`

### `stock_counts`, `stock_count_items`
- `stock_counts`: `id`, `count_number` (`UNIQUE`), `location_id` (`NULLABLE FK -> locations ON DELETE SET NULL`), `status` (`DEFAULT 'in_progress'`), `started_by` (`FK -> users`), `completed_by` (`NULLABLE FK -> users`), `started_at` (`TIMESTAMP`), `completed_at` (`TIMESTAMP NULLABLE`), `notes`, `created_at`, `updated_at`
- `stock_count_items`: `id`, `stock_count_id` (`FK -> stock_counts ON DELETE CASCADE`), `inventory_item_id` (`NULLABLE FK -> inventory_items ON DELETE SET NULL`), `expected_location_id` (`NULLABLE FK -> locations ON DELETE SET NULL`), `counted_location_id` (`NULLABLE FK -> locations ON DELETE SET NULL`), `scanned_serial_number`, `status` (`matched`, `missing`, `misplaced`, `surplus_untracked`), `reconciled` (`BOOLEAN DEFAULT FALSE`), `scanned_at` (`TIMESTAMP NULLABLE`), `created_at`, `updated_at`

---

## 3. Rust `#[model]` Struct Mapping & ORM Gaps

In `laravel-rust`, models use `#[model]`, `#[belongs_to]`, and `#[has_many]` attribute macros, `laravel::numeric::Decimal`, `laravel::time::{NaiveDate, Timestamp}`, and fieldless `Serialize`/`Deserialize` enums.

### Domain Enums (Recommended)
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    Warehouse,
    Engineer,
    Viewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InventoryStatus {
    InStock,
    OnLoan,
    Sold,
    RmaDefective,
    InTransit,
    Reserved,
    Decommissioned,
}
```
*(Verify during Phase 1 whether `#[model]` macro maps enum fields directly via SQLx/Serde or prefers `String` column fields with typed Rust accessor methods like `pub fn status_enum(&self) -> InventoryStatus`. If `0.1.x` only accepts `String` for SQLite/PgSQL `VARCHAR` parity, keep `pub status: String` and expose typed helper enums so SQLx runtime type decoding never breaks.)*

### Specific Eloquent-to-Rust Pattern Replacements

| Eloquent Feature Used in PHP | Where Used | `laravel-rust` Implementation Pattern |
| :--- | :--- | :--- |
| **`SoftDeletes` (`deleted_at`)** | `Location` (`app/Models/Location.php`) | Add `pub deleted_at: Option<Timestamp>` on `Location`. Add `Location::active()` (`deleted_at IS NULL`) for **active lists, dropdowns, and write-path `exists:locations,id` validators**, and `Location::soft_delete(&tx, id)` setting `deleted_at = Timestamp::now()`. **Audit Nuance:** Decide explicitly for historical `inventory_transactions` (`from_location_id` / `to_location_id`) whether to join without `deleted_at IS NULL` (recommended so past movements still display location names instead of `N/A`) or match Eloquent's default omission. |
| **`hasOne(...)->where('transaction_type', 'dispatch_loan')->latestOfMany()`** | `InventoryItem::currentLoan()` (`DashboardController`, `InventoryWorkflowController::showProduct`, `edit`) | Replace with a batch SQLx query (`db::query!`) using `ROW_NUMBER() OVER (PARTITION BY inventory_item_id ORDER BY id DESC) = 1` filtered by `transaction_type = 'dispatch_loan'`. Portable across PostgreSQL and SQLite with zero N+1 queries! |
| **`hasOneThrough(Client, InventoryItem)`** | `InventoryTransaction::client()` (`InventoryWorkflowController::audit`, `DashboardController`) | Replace with explicit `LEFT JOIN inventory_items ON ... LEFT JOIN clients ON ...` in audit & dashboard read DTO queries, or eager-load `item` -> `client` in two `IN (...)` batch queries. |
| **`withCount` with closures** | `ProductController::index`, `InventoryWorkflowController::index`, `ClientController::index`, `PurchaseOrderController::autoDraftFromLowStock` | Execute grouped `SELECT product_id, status, COUNT(*) ... GROUP BY product_id, status` via `db::query!` and hydrate a `ProductWithCounts` view DTO struct. |
| **Nested `orWhereHas`** | `InventoryWorkflowController::buildAuditQuery`, `PurchaseOrderController::index` | Write explicit `LEFT JOIN` + `LOWER(...) LIKE LOWER($1)` SQLx query (or dynamic query builder) inside a dedicated query module. |
| **Pure Accessors (`getFullPathAttribute`, `getRoleTitleAttribute`, `getRoleBadgeColorAttribute`)** | `Location`, `User` | Implement as pure sync Rust `impl` methods on model structs / view DTOs (`location.full_path()`, `user.role_title()`, `user.role_badge_color()`). |
| **Storage-Backed Accessor (`getImageUrlAttribute`)** | `Product` (`app/Models/Product.php:49-62`) | **Cannot be a pure sync model method**: `ProductCatalogTest` asserts `image_url` returns `null` when the file is missing on disk (`Storage::disk('public')->exists(...)`). Resolve asynchronously via `laravel::storage::disk("public").exists(&clean_path).await` when hydrating `ProductViewDto` (using `futures::future::join_all` on paginated lists to avoid sequential stat latency). |

---

## 4. Portable `DatabaseSeeder`

The current PHP seeder (`database/seeders/DatabaseSeeder.php`) contains PostgreSQL-only syntax:
```php
DB::statement('SET CONSTRAINTS ALL DEFERRED');
InventoryTransaction::truncate();
...
```
In Rust, rewrite `database/seeders/database_seeder.rs` inside `laravel::db::transaction`:
1. Delete child tables before parent tables in reverse FK dependency order (`stock_count_items` -> `stock_counts` -> `purchase_order_items` -> `purchase_orders` -> `inventory_transactions` -> `inventory_items` -> `products` -> `brands` -> `categories` -> `clients` -> `locations` -> `suppliers` -> `users`) so it works identically on **PostgreSQL** and **SQLite** without `SET CONSTRAINTS ALL DEFERRED`.
2. Hash demo passwords (`"password"`) asynchronously via `laravel::hash::make("password").await?`.
3. Seed the exact 5 user accounts (`admin`, `warehouse`, `engineer`, `viewer`, `admin_legacy`), 3 categories (`Camera`, `IPC`, `Network Switch`), 6 brands, 4 products, 5 locations, 2 clients, and all 4 lifecycle scenarios (3 `in_stock` Basler cameras, 1 `on_loan` expiring in 5 days, 1 `on_loan` overdue by 10 days, 1 `sold` converted switch).
4. **Fix Seeder/Validator Mismatch**: `DatabaseSeeder.php:114-116` currently seeds internal locations with `branch: "HQ Warehouse"` and `floor: "Ground"`, whereas `LocationController` strictly validates `branch ∈ {KL, Penang}` and `floor ∈ {Floor 1..Floor 4}`—meaning seeded locations fail validation if edited in the UI. Align seeded internal locations to valid `KL` / `Floor 1` values (or expand `LocationController`'s allowed lists if `HQ Warehouse` / `Ground` are required operationally).
