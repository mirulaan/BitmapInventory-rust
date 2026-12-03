# 05 — Testing Strategy & Functional Parity Verification

> **Scope:** Porting all 76 PHPUnit tests across 8 Feature test suites (`tests/Feature/*.php`) and 1 Unit test (`tests/Unit/ExampleTest.php`), plus `database/factories/UserFactory.php`, to `laravel-rust` (`#[laravel::test]`, `MakesHttpRequests`, `InteractsWithDatabase`).

---

## 1. Test Infrastructure Mapping

### Current PHP Setup (`phpunit.xml`)
- Runs on **in-memory SQLite** (`DB_CONNECTION=sqlite`, `DB_DATABASE=:memory:`), `BCRYPT_ROUNDS=4` (fast test hashing), `SESSION_DRIVER=array`, `CACHE_STORE=array`, `QUEUE_CONNECTION=sync`.
- Uses `Illuminate\Foundation\Testing\RefreshDatabase` and `UserFactory` (`admin()`, `warehouse()`, `engineer()`, `viewer()`, `inactive()`).
- Total verified test count: **76 tests** (matching `README.md`).

### Target `laravel-rust` Test Harness (`tests/`)
- Feature flags: `database-sqlite` enabled in `Cargo.toml` so integration tests spin up isolated in-memory SQLite databases, run compiled Rust migrations, and tear down cleanly per test.
- Test primitives: `#[laravel::test]`, `MakesHttpRequests` (`app.get(...)`, `app.post(...)`, `app.acting_as(&user)`), `InteractsWithDatabase` (`assert_database_has`, `assert_database_count`), and storage faking (`laravel::storage::fake("public")` for `ProductCatalogTest`).
- Rust Test Factory helper (`tests/common/factories.rs`):
  - `create_user(role, is_active)` (using fast bcrypt cost `4` for test speed)
  - `create_category`, `create_brand`, `create_product`, `create_location`, `create_client`, `create_supplier`, `create_inventory_item`

---

## 2. Suite-by-Suite Porting Checklist (All 76 Tests)

### 1. `tests/Feature/ExampleTest.php` (3 tests) + `tests/Unit/ExampleTest.php` (1 test) -> `tests/smoke_test.rs`
- Root `/` redirects to `/dashboard`
- Unauthenticated `/dashboard` redirects to `/login`
- Authenticated `/dashboard` returns `200`

### 2. `tests/Feature/AuthenticationAndRoleTest.php` (18 tests) -> `tests/auth_and_role_test.rs`
- Login screen renders (`BITMAP`, `Sign In`, `Username`, `@admin`, `@warehouse`, `@engineer`, `@viewer`)
- Authenticated user visiting `/login` redirects to `/dashboard`
- Login with valid/invalid username credentials
- Inactive user blocked on login (`errors.username`) AND invalidated mid-session by `RequireRole` (`errors.email` + redirect `/login` + session cleared)
- Logout invalidates session & redirects `/login`
- 4-role RBAC enforcement across `admin`, `warehouse`, `engineer`, `viewer` (including `403` assertions for unauthorized mutations and non-admin access to `/settings/users`)
- Password reset code flow: valid code resets password, invalid/expired code rejected, single-use enforced, admin `generate-reset-code` and `revoke-reset-code`

### 3. `tests/Feature/InventoryWorkflowTest.php` (10 tests) -> `tests/inventory_workflow_test.rs`
- Inventory overview & `inventory/create` rack options
- Bulk stock-in (`serial_numbers[]`) creates items + `stock_in` transactions
- Dispatch loan, return loan, convert loan -> permanent sale, direct sale
- Audit ledger view
- Old-input retention on validation failure + category inference when category omitted

### 4. `tests/Feature/EnterpriseCapabilitiesTest.php` (11 tests) -> `tests/enterprise_capabilities_test.rs`
- Batch number (`batch_no`) & acquisition `unit_cost` persistence on stock-in
- Rack-to-rack transfer + same-location rejection error
- Reserve & release reservation lifecycle
- Send to RMA (`rma_defective`) & return from repair
- Asset decommission (`decommissioned`)
- Supplier CRUD
- PO creation, receiving (serializes units + `stock_in` txns), and `auto-draft` from low stock
- Valuation dashboard (`FIFO`, `LIFO`, `Weighted Avg`, `COGS`) & `inventory_valuation_*.csv` export
- Cycle count creation, barcode scan (`matched`, `misplaced`, `surplus_untracked`), and reconciliation (`decommissioned` shrinkage + misplaced relocation)

### 5. `tests/Feature/ProductCatalogTest.php` (19 tests) -> `tests/product_catalog_test.rs`
- Catalog index, create form (`unit_price`, `brand` dropdown)
- Create product without image, with valid multipart image, and with large (>2MB, up to 32MB) image
- `Auto-Compressed` indicator present in HTML
- Non-image upload rejected with `'image'` validation error
- Base64 image upload on create & update
- Updating image replaces & deletes old file; `remove_image=1` deletes file; deleting product purges image
- Delete blocked when physical `inventory_items` exist
- `brand` + `min_stock_level` CRUD, filtering, sorting
- Image URL resolution when file exists vs missing

### 6. `tests/Feature/AuditLedgerTest.php` (4 tests) -> `tests/audit_ledger_test.rs`
- Audit page metrics & logs
- Filter by `transaction_type`
- Cross-relation search (product model, brand, `loan_form_no`)
- Streaming CSV export (`Content-Type: text/csv`, UTF-8 BOM, headers, filtered rows)

### 7. `tests/Feature/SettingsManagementTest.php` (6 tests) -> `tests/settings_management_test.rs`
- Settings pages under `/settings/*`
- Legacy redirects (`/locations`, `/clients`, `/suppliers`, `/users`, `/brands` -> `/settings/...`)
- Brand create & cascading rename on `products`
- Category create & cascading rename on `products`
- Internal rack (`KL`/`Penang`, `Floor 1`..`4`) & `client_site` creation
- Client create, update, search

### 8. `tests/Feature/MobileResponsivenessTest.php` (4 tests) -> `tests/mobile_responsiveness_test.rs`
- Viewport `<meta>` tag present
- Mobile hamburger button & off-canvas drawer (`#mobile-nav-drawer`) rendered
- Mobile bottom navigation bar rendered
- `toggleMobileNav` JS present

---

## 3. Additional Hardening & Parity Regression Tests (Beyond Original 76)

Add targeted tests covering the Phase 0 spike assumptions and the security/integrity fixes introduced during conversion:

1. **PHP Bcrypt Cutover Parity**: `laravel::hash::check` verifies a literal `$2y$12$...` hash generated by PHP `Hash::make()`.
2. **Remember-Me & Rate Limiting**: Persistent `remember` login survives session rotation/expiry and clears on logout; repeated failed `/login` and `/reset-password` attempts return `429 Too Many Requests`.
3. **Atomic Lifecycle Preconditions**: Posting `process_loan`, `process_sell`, or `process_transfer` on an item not `in_stock` returns a redirect with `error` flash (never HTTP `500`) and leaves DB state unchanged.
4. **Serial Uniqueness on Edit & Self-Deactivation Guard**:
   - `PUT /inventory/{item}` with another item's `serial_number` returns a validation error (not `500`).
   - `PUT /settings/users/{admin}` with `is_active=0` by the logged-in admin is rejected.
5. **Audit Returns KPI Fix**: Returning a loaned item (`loan_return`) increments the Returns counter on `/audit`.
6. **SVG Stored-XSS Sandbox Headers**: `GET /storage/products/<file>.svg` returns `Content-Security-Policy: default-src 'none'; ... sandbox` and `X-Content-Type-Options: nosniff`.
7. **Branded HTML Error Responses**: Unauthorized `GET /settings/users` with `Accept: text/html` returns `403` HTML (`errors/403.html`), while `Accept: application/json` returns `403` JSON.

---

## 4. Verification Gates Before Cutover

```bash
# 1. Build frontend assets (Tailwind CSS v4 + Vite)
npm ci && npm run build

# 2. Static checks & lints
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# 3. Full automated parity + hardening suite (80+ tests on SQLite :memory:)
cargo test --locked

# 4. PostgreSQL integration test suite (CI service container or staging PgSQL)
# Validates PgSQL CHECK constraints, DECIMAL decoding, ILIKE, and FOR UPDATE row locks
DATABASE_URL=postgres://... cargo test --locked --test pg_integration_test
```
