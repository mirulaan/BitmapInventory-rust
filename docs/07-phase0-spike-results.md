# 07 — Phase 0 Technical Spike Results & E2E Reference

> **Status:** Passed (`8/8` E2E tests passing on `laravel-rust v0.1.5`, `rustc 1.100.1`)  
> **Spike Location:** [spikes/phase0-e2e/](../spikes/phase0-e2e/)  
> **E2E Test Suite:** [spikes/phase0-e2e/tests/e2e_phase0.rs](../spikes/phase0-e2e/tests/e2e_phase0.rs)

---

## 1. Empirically Verified `laravel-rust v0.1.5` Findings

1. **Crate Naming & Feature Flags**:
   - `laravel-rust v0.1.5` sets `[lib] name = "laravel"` directly, so `laravel = { package = "laravel-rust", version = "0.1.5", default-features = false, features = ["database-postgres", "database-sqlite", "minijinja", "redis"] }` compiles cleanly with both `database-postgres` and `database-sqlite` enabled simultaneously.
   - Note: `encryption` is built-in (not a separate feature flag); `inertia` is enabled by `default` unless `default-features = false` is set.
2. **PHP Bcrypt `$2y$12$` & Remember-Me Compatibility**:
   - `laravel::hash::check` natively verifies real PHP `password_hash(..., PASSWORD_BCRYPT, ["cost" => 12])` `$2y$12$...` hashes.
   - `laravel::auth` (`#[derive(Authenticatable)]` + `model::Users<User>` + `auth.login(&user).remember(true)`) natively populates `remember_token` and issues remember cookies.
3. **Migration Tracking Table Schema**:
   - `laravel::db::migrations!("database/migrations")` creates and reads a `migrations` table with columns `(id, migration, batch)` — **100% identical** to Laravel PHP's `migrations` table.
4. **Built-In MiniJinja, Vite, CSRF & Error Views**:
   - MiniJinja in `laravel-rust v0.1.5` already includes `vite(...)`, `csrf_field()`, `csrf_token()`, `old(name, default)` (preserving numeric `0`), `error(name)`, and `| js` (which escapes `</script>` inside inline `<script>` tags).
   - `laravel::errors` automatically renders `resources/views/errors/{403,404,500}.html` for `Accept: text/html` and JSON `{ "message": ... }` for `Accept: application/json` with zero custom error renderer boilerplate.
5. **Uploads, Rate Limiting & Route Coexistence**:
   - `laravel::http::middleware::Throttle` (note: named `Throttle`, not `ThrottleRequests`) enforces per-minute rate limits (`429 Too Many Requests`).
   - `LimitUploads::megabytes(32)` allows >2 MiB multipart uploads alongside `PreventRequestForgery` CSRF tokens.
   - `PUT /items/{id}` + `POST /items/{id}/update` aliases work cleanly without buffering multipart bodies.
   - `app.into_router().nest_service("/storage", ...)` serves static files with `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; sandbox` and `X-Content-Type-Options: nosniff`.
6. **API Differences Caught by Compiler (for Phases 1–4)**:
   - `laravel::view("name", data)` returns `View` directly (not `Result`).
   - `Redirect::with_input(&request)` takes `&Request`; `Redirect::with_errors(...)` takes `laravel::validation::InvalidInput`.
   - `db::query!` interpolates local variables directly (`{var}`) without `key = value` named arguments.

---

## 2. Saved E2E Test Suite (`spikes/phase0-e2e/tests/e2e_phase0.rs`)

All 8 tests run end-to-end over real TCP sockets (`TcpListener::bind("127.0.0.1:0")` + `reqwest` cookie jar) or a spawned OS binary process:

| Test | What It Proves E2E |
| :--- | :--- |
| `e2e_health_and_migrations_table_schema` | `GET /up` returns `200 OK` and `migrations(id, migration, batch)` table is populated |
| `e2e_php_bcrypt_username_login_remember_and_vite_minijinja` | Real `$2y$12$` PHP hash login by `username`, `remember_token` DB persistence, Vite CSS/JS tags, `old(..., 0)`, `\| js` XSS escaping, and `POST /logout` |
| `e2e_inactive_user_login_and_mid_session_deactivation` | Inactive user rejected on login (`old('username')` retained) + mid-session deactivation logs user out to `/login` |
| `e2e_csrf_enforcement_and_rate_limiting` | Missing `_token` rejected (`419`), 6th rapid login attempt returns `429 Too Many Requests` |
| `e2e_role_403_and_404_html_vs_json` | Non-admin `/admin` renders `errors/403.html` for HTML and JSON for `Accept: application/json`; unknown route renders `errors/404.html` |
| `e2e_multipart_limit_uploads_and_put_post_alias` | 3 MiB multipart upload passes `LimitUploads::megabytes(32)` + CSRF; both `PUT /items/42` and `POST /items/42/update` succeed |
| `e2e_storage_svg_xss_sandbox_headers` | `GET /storage/products/test.svg` returns sandbox CSP + `nosniff` |
| `e2e_process_sigterm_graceful_shutdown` | Spawns compiled `phase0-e2e` binary, verifies `/up`, sends `SIGTERM`, asserts exit code `0` |

### Re-Running the Saved E2E Suite
```bash
cd spikes/phase0-e2e
cargo test --locked -- --nocapture
```
