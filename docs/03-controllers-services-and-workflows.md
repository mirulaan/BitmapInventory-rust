# 03 — Controllers, Business Workflows & Domain Services

> **Scope:** Handler-by-handler migration plan for all 12 PHP controllers (`app/Http/Controllers/*.php`), atomic `laravel::db::transaction` boundaries, `image` crate processing, valuation math, and streaming CSV exports.

---

## 1. Controller-to-Handler Module Map

| PHP Controller | Target Rust Module | Key Complexity / Notes |
| :--- | :--- | :--- |
| `AuthController` | `src/handlers/auth.rs` | Username login, `is_active` check, 24h single-use reset code |
| `DashboardController` | `src/handlers/dashboard.rs` | Fleet KPIs, active loan overdue/14-day expiring sort, 7 recent txns, low-stock alerts |
| `InventoryWorkflowController` | `src/handlers/inventory.rs` + `services/valuation.rs` + `services/csv_export.rs` | 1,052 lines -> split into `overview`, `stock_in`, `lifecycle` (loan/return/convert/sell/transfer/reserve/rma/decommission), `audit`, `valuation` |
| `PurchaseOrderController` | `src/handlers/purchase_orders.rs` | Sequential `PO-YYYYMM-XXXX` generation, nested `items[]`, `receive` bulk serialization, `auto_draft` |
| `StockCountController` | `src/handlers/stock_counts.rs` | Sequential `CC-YYYYMM-XXXX`, manifest pre-population, barcode scan (`matched`/`misplaced`/`surplus_untracked`), `reconcile` |
| `ProductController` | `src/handlers/products.rs` + `services/image_media.rs` | Paginated catalog, low-stock subquery filter, Base64 + multipart image optimization (`1200px`, JPEG q=82), delete guard |
| `CategoryController` | `src/handlers/settings/categories.rs` | Cascading rename (`Product::where('category', old)->update(...)`), delete guard |
| `BrandController` | `src/handlers/settings/brands.rs` | Cascading rename (`Product::where('brand', old)->update(...)`), delete guard |
| `LocationController` | `src/handlers/settings/locations.rs` | Conditional `creation_mode` (`internal` vs `client_site`) validation, soft delete |
| `ClientController` | `src/handlers/settings/clients.rs` | `withCount` (`total_units_count`, `active_loans_count`), delete guard |
| `SupplierController` | `src/handlers/settings/suppliers.rs` | `withCount('purchaseOrders')`, delete guard |
| `UserController` | `src/handlers/settings/users.rs` | Admin-only user CRUD, self-delete/self-deactivate guards, 8-char reset code gen/revoke |

---

## 2. Atomic Transaction Boundaries (`laravel::db::transaction`)

In the current PHP codebase, **none** of the multi-table write operations wrap mutations in `DB::transaction()`. During the Rust conversion, wrap every multi-step mutation in `laravel::db::transaction(async |tx| { ... })` to prevent partial state on crash or constraint failure:

1. **Stock-In (`inventory::store`)**: Loop over `serial_numbers[]` -> insert `inventory_items` + insert `inventory_transactions` (`stock_in`) in one transaction.
2. **Edit & Loan Extension (`inventory::update`)**: Validate `serial_number` uniqueness excluding current `item.id` (missing in PHP `InventoryWorkflowController.php:384`, which otherwise triggers a 500 DB unique violation), then update `inventory_items` + optionally extend latest `dispatch_loan` `loan_end_date`.
3. **Lifecycle Transitions (Concurrency-Safe)**:
   - On PostgreSQL, lock the target `inventory_items` row via `SELECT ... FOR UPDATE` inside the transaction before asserting the expected `status` (preventing concurrent double-loan / double-sell races).
   - **Precondition Failure Contract**: In PHP, only `GET` form handlers checked `$item->status` (POST handlers did not). Enforcing status preconditions inside Rust POST transactions is a key integrity improvement—return a **redirect with `error` flash** (never HTTP `500`) if the status no longer matches!
   - `process_loan` (verify `status == 'in_stock'`, update item -> `on_loan`, insert `dispatch_loan` tx)
   - `process_return` (verify `status == 'on_loan'`, update item -> `in_stock`, clear `client_id`, insert `loan_return` tx)
   - `process_convert` (verify `status == 'on_loan'`, fetch latest `dispatch_loan.loan_form_no`, update item -> `sold`, insert `convert_to_sale` tx)
   - `process_sell` (verify `status == 'in_stock'`, update item -> `sold`, insert `direct_sale` tx)
   - `process_transfer` (verify `status == 'in_stock'` & `to_location_id != item.location_id`, update `location_id`, insert `transfer` tx)
   - `process_reserve` / `process_release` (atomic status flip + `reserve`/`release_reservation` tx)
   - `process_rma` / `process_return_rma` (atomic status flip + `send_rma`/`return_rma` tx)
   - `process_decommission` (atomic status flip -> `decommissioned` + `decommission` tx)
4. **Procurement (`purchase_orders::store`, `receive`, `auto_draft`)**:
   - Wrap PO header + line items + sequence calculation in one transaction (on PostgreSQL, consider `SELECT ... FOR UPDATE` or retry on unique `po_number` collision to make `PO-YYYYMM-XXXX` concurrency-safe!).
   - Wrap `receive` (creating serialized `inventory_items` + `inventory_transactions` + updating `quantity_received` + setting PO `status = 'received'`) in one transaction. Note: replace PHP `rand(100, 999)` serial collision risk (`PurchaseOrderController.php:179`) with deterministic `-{index:03}` or uniqueness check!
5. **Cycle Counts (`stock_counts::store`, `reconcile`)**:
   - Wrap session creation + expected manifest insertion in one transaction.
   - Wrap `reconcile` (updating `missing` items -> `decommissioned` + `cycle_count_adjustment` tx, updating `misplaced` items -> `location_id` + `cycle_count_adjustment` tx, marking `reconciled = true`, closing `stock_counts`) in one transaction.
6. **Cascading Master Data Renames (`brands::update`, `categories::update`)**:
   - Wrap `brands`/`categories` name update + `products` cascade update in one transaction.

---

## 3. Media & Image Optimization Service (`src/services/image_media.rs`)

### Current PHP Behavior (`ProductController.php`)
- Accepts **either** `image_base64` (client-side canvas-compressed data URL from `create.blade.php` / `edit.blade.php`) **or** multipart `image` file (`mimes:jpeg,png,jpg,webp,svg|max:32768` — 32 MB limit).
- If `image_base64`: validates `^data:image/(jpg|jpeg|png|webp|svg|svg\+xml);base64,`, decodes base64, writes `products/prod_<uniq>.<ext>` to `Storage::disk('public')`.
- If multipart `image` (JPEG/PNG/WEBP): uses PHP GD to downscale proportionally so `max(width, height) <= 1200`, re-encodes as JPEG at quality `82`, and writes `products/prod_<uniq>.jpg` to `Storage::disk('public')`.
- On update/delete: supports `remove_image` boolean flag and deletes prior `image_path` from `public` disk when replaced or when product is deleted.

### Rust Implementation Plan
1. **Upload Size Limit**: Configure `laravel-rust` `LimitUploads` middleware >= `32 MiB` (plus generous form field limit for base64 data URLs) on `/products` routes.
2. **Multipart File Validation**: Validate MIME/magic bytes (`image::guess_format`) for raster images and XML/SVG header check for `.svg` (rejecting non-images with field error `'image'` matching `ProductCatalogTest::test_rejects_non_image_files`).
3. **Offload CPU Work to Tokio Blocking Pool**:
   ```rust
   let jpeg_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, ImageError> {
       let img = image::load_from_memory(&raw_bytes)?;
       let resized = if img.width() > 1200 || img.height() > 1200 {
           img.resize(1200, 1200, image::imageops::FilterType::Lanczos3)
       } else {
           img
       };
       let mut out = Vec::new();
       let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
       encoder.encode_image(&resized.to_rgb8())?;
       Ok(out)
   }).await??;
   ```
   *(Note: Preserve PNG/WEBP alpha compositing onto white background before `to_rgb8()` if encoding JPEG, mirroring PHP GD behavior.)*
4. **Public Disk, Serving `/storage/*` & SVG Stored-XSS Mitigation**:
   - Store under `storage/app/public/products/...` via `laravel::storage::disk("public")`.
   - Serve `/storage/*filepath` directly from the Axum router (via `tower_http::services::ServeDir` or `laravel::storage` stream handler) with `Cache-Control` headers so no Nginx symlink is required!
   - **Mandatory SVG XSS Protection**: Because `.svg` uploads are accepted (both multipart and `image_base64`), serving `/storage/*` from the same origin without sandboxing enables stored XSS if an SVG contains `<script>`. Wrap the `/storage` route with `tower_http::set_header::SetResponseHeaderLayer` setting:
     - `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; sandbox`
     - `X-Content-Type-Options: nosniff`
     *(Alternatively, sanitize SVG XML on upload or restrict product photos to raster formats if SVG is not operationally required.)*

---

## 4. Valuation Accounting & CSV Streaming (`src/services/`)

### Valuation Service (`src/services/valuation.rs`)
- Port exact calculations from `InventoryWorkflowController::valuation()` (`L914-987`):
  - `weighted_avg_unit_cost`: `sum(in_stock.unit_cost) / in_stock_count` (fallback to `product.unit_price`).
  - `weighted_avg_valuation`: `sum_cost > 0 ? sum_cost : in_stock_count * unit_price`.
  - `fifo_valuation`, `lifo_valuation`, `cogs` (`sum(sold.unit_cost)`), `estimated_holding_cost` (`total_weighted_avg * 0.18`).
- **Audit Note for Stakeholders:** In the PHP implementation (`L941-950` and `L1028-1029`), because all `in_stock` items of a product are summed together, `fifo_valuation` and `lifo_valuation` produce the same total when `unit_cost > 0` across all units. Preserve exact PHP numeric parity during initial conversion, and document true FIFO/LIFO layer-depletion accounting as a separate future enhancement if finance requests it.

### CSV Streaming (`src/services/csv_export.rs`)
- **Audit Ledger Export (`GET /audit/export`)**: Reuses the exact filtered query builder (`build_audit_query`) and streams all 21 columns (`Log ID` through `Notes / Remarks`) with UTF-8 BOM (`\xEF\xBB\xBF`), filename `audit_ledger_YYYYMMDD_HHMMSS.csv`, `Content-Type: text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="..."`.
  - **True Row-by-Row Streaming**: Unlike PHP's `InventoryWorkflowController.php:216` (which buffers the entire result set via `->get()` before streaming), stream rows directly from SQLx (`fetch(...)`) into an Axum `Body::from_stream` chunked CSV writer so large audit histories maintain constant `O(1)` memory.
- **Valuation Export (`GET /valuation/export`)**: Streams all 12 columns (`SKU` through `COGS (Sold Inventory Cost)`) with UTF-8 BOM and `2`-decimal formatting (`{:.2}`), filename `inventory_valuation_YYYYMMDD_HHMMSS.csv`.
- Use the `csv` crate (`csv::Writer::from_writer(...)`) rather than manual string concatenation so quotes, commas, and newlines in `notes` are RFC-4180 escaped safely.

---

## 5. Portability Fixes & Existing PHP Quirks to Resolve Explicitly

1. **Fix Hardcoded `ilike` in `showProduct`**: `InventoryWorkflowController.php:86` uses `'ilike'` unconditionally (while `index()` checks driver `pgsql`). Replace **all** case-insensitive searches across `inventory`, `products`, `audit`, `brands`, `categories`, `clients`, `locations`, `suppliers`, `purchase_orders`, and `users` with a unified helper generating `LOWER(col) LIKE LOWER($n)` (or `ILIKE` when `pgsql` driver is active) so SQLite tests and PostgreSQL prod stay 100% consistent.
2. **Fix Audit Returns Counter Bug (`InventoryWorkflowController.php:194`)**: PHP's `audit()` counts `transaction_type = 'return_loan'`, whereas `processReturn()` (`L507`) records `'loan_return'`—causing the Returns KPI card on `/audit` to always read `0`. Standardize on `'loan_return'` in Rust and add a regression assertion in `tests/audit_ledger_test.rs`.
3. **Add Self-Deactivation Guard on `users::update`**: `UserController.php:115` allows an admin to accidentally deactivate themselves via `PUT /settings/users/{user}` (only `toggleStatus` checks `Auth::id() === $user->id`). Enforce the self-deactivation guard in both `users::update` and `users::toggle_status`.
4. **Preserve `autoDraftFromLowStock` Threshold Quirk (`PurchaseOrderController.php:229-261`)**: When `min_stock_level == 0`, PHP filters low-stock products using fallback threshold `2`, then computes `reorderQty = max(5, (threshold * 2) - in_stock_qty)` using fallback threshold `5`. Document and preserve this exact behavior during parity conversion (or get explicit product sign-off before unifying the fallback threshold).
5. **Drop Dead `create` Handlers**: `CategoryController`, `BrandController`, and `SupplierController` use inline creation forms on `index` (and `SupplierController::create` points to a missing view). Do not port dead `create` handlers.
6. **Auto-Inference of Category on `inventory::store`**: `InventoryWorkflowTest::test_inventory_create_infers_category_from_product_when_category_was_not_explicitly_sent` verifies `inventory.create` / `inventory.store` UX behavior when `category` is omitted—preserve this behavior in `handlers/inventory.rs` and the MiniJinja template.
