# 02 — Authentication, RBAC & Middleware

> **Scope:** Converting `AuthController.php`, `CheckRole.php`, `config/auth.php`, `bootstrap/app.php`, CSRF protection, and HTML form verb spoofing (`@method('PUT'|'DELETE')`) to `laravel-rust`.

---

## 1. Authentication Architecture (`laravel::auth` & `laravel::hash`)

### Current PHP Behavior (`AuthController.php`, `User.php`, `config/auth.php`)
- **Identifier:** Logs in via **`username`** (NOT `email`), even though `users` has both `username` and `email`.
- **Remember Me:** Checkbox `remember` passed to `Auth::attempt(['username' => ..., 'password' => ...], $remember)`.
- **Active Account Check:** Before issuing a session, checks `if ($user && !$user->is_active)` -> redirects back with input (`username`, `remember`) and error on `username`: `'This account has been deactivated. Please contact an administrator.'`.
- **Session Fixation Protection:** Calls `$request->session()->regenerate()` on login, and `$request->session()->invalidate(); $request->session()->regenerateToken();` on logout.
- **Superadmin Password Reset Code Flow:**
  - `GET /reset-password` -> renders `auth/reset-password`.
  - `POST /reset-password` -> validates `username`, `code`, `password` (`min:6`, `confirmed`).
  - Case-insensitive comparison (`strtoupper(trim($code))`), verifies `password_reset_code_expires_at` is not past (24-hour TTL), hashes new password, clears `password_reset_code = null` and `password_reset_code_expires_at = null` (strictly single-use), redirects to `/login` with status flash.

### `laravel-rust` Implementation Plan

1. **Auth Configuration in `src/app.rs`**:
   ```rust
   Application::configure()
       .with_auth(|auth, _| {
           auth.session::<model::Users<User>>();
       })
   ```
2. **Username-Based Login Handler (`handlers/auth.rs`)**:
   - Define `#[laravel::input]` struct `LoginInput { username: String, password: String, remember: Option<bool> }`.
   - Query `User::query().filter(User::username.eq(&input.username)).first().await?`.
   - Verify `user.is_active` first; if `false`, flash `old` + `errors.username` and redirect back to `/login`.
   - Verify password via `laravel::hash::check(&input.password, &user.password).await`.
   - **Bcrypt Hash Prefix Check**: PHP `bcrypt()` / `Hash::make()` generates `$2y$12$...` hashes; verify in Phase 2 integration tests that `laravel::hash::check` accepts `$2y$` hashes seamlessly when cutting over an existing PHP database (the Rust `bcrypt` crate supports `$2y$`, `$2b$`, and `$2a$`—test explicitly!).
   - Issue authenticated session & regenerate session ID on success; redirect to intended URL or `/dashboard`.
   - **Remember-Me (`remember_token`) Support**: Verify in Phase 0 whether `laravel::auth` `0.1.x` supports persistent remember-me cookies natively against `users.remember_token`. If not yet built in, implement an encrypted long-lived remember cookie (e.g., 30 days) storing `user_id|token` verified in constant time against `users.remember_token`, rotated on login and cleared on logout/deactivation.
3. **Guest Middleware Behavior**:
   - Routes `/login` and `/reset-password` check if `Option<Authenticated<User>>` is `Some(_)`; if already logged in, redirect to `/dashboard` (matching `AuthenticationAndRoleTest::test_authenticated_user_visiting_login_redirects_to_dashboard`).
4. **Password Reset Code Flow & Brute-Force Protection**:
   - Port `reset_password_with_code` inside `laravel::db::transaction` so lookup, expiry check, `laravel::hash::make`, and clearing `password_reset_code` happen atomically (eliminating any race condition on single-use codes).
   - Compare normalized input code against stored `password_reset_code` using constant-time byte comparison (`subtle::ConstantTimeEq`).
   - Attach rate-limiting middleware (`ThrottleRequests`, e.g., `5 requests/min` per IP+username) to `POST /login` and `POST /reset-password` to protect the 8-character alphanumeric reset code against brute force.

---

## 2. Role-Based Access Control (`CheckRole` -> `RequireRole`)

### Current PHP Role Matrix (`CheckRole.php` & `routes/web.php`)
| Role | Identifier | Capabilities |
| :--- | :--- | :--- |
| **Super Admin** | `admin` | Everything, including `/settings/users/*` and reset-code generation/revocation |
| **Warehouse Manager** | `warehouse` | Stock-in, item edit, rack transfer, decommission, PO create/status/receive/auto-draft, cycle counts, catalog CRUD, categories/brands/locations/clients/suppliers CRUD |
| **Field Engineer** | `engineer` | Dashboard, read views, loan, return, convert-to-sale, direct sell, reserve/release, RMA/return-RMA, client CRUD |
| **Auditor / Viewer** | `viewer` | Read-only access to dashboard, inventory overview/product, valuation (+ CSV), audit (+ CSV), PO index/show, cycle count index/show, catalog index, settings indexes |

### Middleware Behavior Parity (`src/middleware/require_role.rs`)
Replicate every branch of `app/Http/Middleware/CheckRole.php`:
1. **Unauthenticated (`None`)**: Redirect to `/login` (with intended URL saved) for browser requests, or `401` for JSON requests.
2. **Deactivated Mid-Session (`!user.is_active`)**:
   - Log user out, invalidate session, regenerate CSRF token.
   - Redirect to `/login` with validation error key `'email'` (`"Your account has been deactivated. Please contact an administrator."`)—note `AuthenticationAndRoleTest::test_inactive_user_session_is_invalidated_by_role_middleware` explicitly asserts `assertSessionHasErrors('email')`!
3. **Unauthorized Role (`!user.has_role(allowed_roles)`)**:
   - Return HTTP `403 Forbidden` with `'Unauthorized access: You do not have the required permissions for this action.'` — render `errors/403.html` for browser requests (`Accept: text/html`) and JSON `{ "message": "..." }` when `Accept: application/json` (matching `bootstrap/app.php`'s `shouldRenderJsonWhen`).
   - Also configure global Axum/Laravel fallback handlers for `404` (`errors/404.html`) and `500` (`errors/500.html`) so browser users never see raw plain-text Axum errors.

### Route Groups Mapping (`src/routes/web.rs`)
Mirror `routes/web.php` using `laravel::auth` `Authenticated<User>` + `RequireRole` layers:
- Group 1 (`Authenticated` + active check): `/logout`, `/dashboard`, `/inventory`, `/inventory/product/{product}`, `/valuation`, `/valuation/export`, `/purchase-orders`, `/purchase-orders/{po}`, `/stock-counts`, `/stock-counts/{sc}`, `/audit`, `/audit/export`, `/products`, `/settings/{categories,brands,locations,clients,suppliers}`, and legacy redirects (`/locations`, `/clients`, `/suppliers`, `/users`, `/brands` -> `/settings/...`).
- Group 2 (`admin`, `warehouse`): `inventory/{create, store, edit, update, transfer, decommission}`, `purchase-orders/{create, store, auto-draft, status, receive}`, `stock-counts/{create, store, scan, reconcile}`, `products/{create, store, edit, update, destroy}`, `settings/{categories,brands,locations,suppliers}` mutations.
- Group 3 (`admin`, `warehouse`, `engineer`): `inventory/{item}/{loan, return, convert, sell, reserve, release, rma, return_rma}`, `settings/clients` mutations.
- Group 4 (`admin` only): `settings/users/*` CRUD + `generate-reset-code`, `revoke-reset-code`, `toggle-status`.

> [!NOTE]
> **Dead Routes Cleanup from `routes/web.php`**: In the PHP app, `GET /settings/categories/create`, `GET /settings/brands/create`, and `GET /settings/suppliers/create` are registered in `routes/web.php` (`L134`, `L144`, `L174`), but `CategoryController::create` and `BrandController::create` do not exist and `SupplierController::create` points to a non-existent `settings.suppliers.create` view (all three use inline forms on their `index` pages). Drop these 3 dead routes in `src/routes/web.rs` (or redirect them to their respective `index` pages).

> [!NOTE]
> **Route Ordering Pitfall in Axum**: In `routes/web.php`, `GET purchase-orders/create` and `GET stock-counts/create` are registered **before** `GET purchase-orders/{purchaseOrder}` and `GET stock-counts/{stockCount}` so `"create"` is not captured as `{id}`. Preserve this exact static-before-parameter ordering in `src/routes/web.rs` (even though Axum matchit prioritizes static segments, keeping explicit order guarantees clarity).

---

## 3. CSRF & HTML Form Method Override Middleware

### CSRF (`PreventRequestForgery`)
- `laravel-rust` includes `session::PreventRequestForgery` middleware validating `_token` form fields and `X-CSRF-Token` / `X-XSRF-Token` headers.
- Every MiniJinja `<form method="POST">` must render `<input type="hidden" name="_token" value="{{ csrf_token }}">` (via a `{{ csrf() }}` template helper/global).

### `_method` Form Spoofing — Avoiding Multipart Body-Buffering Hazards
15 Blade templates currently submit HTML `<form method="POST">` with `@method('PUT')` or `@method('DELETE')` (which renders `<input type="hidden" name="_method" value="PUT|DELETE">`).

> [!WARNING]
> **Do NOT buffer `multipart/form-data` bodies in a pre-routing `MethodOverride` middleware.**
> In Axum/Tower, inspecting a request body consumes the `Body` stream. Buffering a 32 MiB multipart upload (`products.update`) before `LimitUploads` and `PreventRequestForgery` (which also reads `_token`) risks OOM, stream double-reads, and broken CSRF checks. Moreover, in `resources/views/products/edit.blade.php` (`L94-L95`), `<input type="file" id="image_file_input">` has **no `name` attribute**—the browser submits compressed `image_base64` as a hidden text field, while `ProductCatalogTest` sends native HTTP `PUT` requests directly.

**Recommended Strategy (Option A — Preferred, Zero Body Buffering):**
- Keep native RESTful `PUT` and `DELETE` routes in `src/routes/web.rs` so ported HTTP tests (`app.put(...)`, `app.delete(...)`) and API clients remain 100% identical to `routes/web.php`.
- For the 15 HTML browser forms, register lightweight `POST` aliases (e.g., `POST /products/{product}/update`, `POST /products/{product}/delete`) pointing to the exact same handlers—**or** check only a safe query parameter (`?_method=PUT|DELETE`) in a tiny zero-body `MethodOverride` layer. This guarantees `LimitUploads`, `PreventRequestForgery`, and Axum extractors read the request body exactly once.

**Alternative (Option B — Bounded URL-Encoded Override Only):**
- If preserving identical `<form action>` URLs without `POST` aliases is strictly required, restrict `MethodOverride` to `Content-Type: application/x-www-form-urlencoded` with a hard `<= 64 KiB` body cap (re-injecting the buffered bytes), and either remove `enctype="multipart/form-data"` from `products/edit.html` or use `?_method=PUT` on its form action.
