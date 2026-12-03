# 00 — Laravel for Rust (`laravel-rust`) Conversion Index & Feasibility

> **Status:** Planning Blueprint (`laravel-rust` `0.1.0` Public Beta, released December 1, 2026)  
> **Source Stack:** Laravel `^13.17` / PHP `^8.3` (Docker: `php:8.4-fpm-alpine`), Tailwind CSS `^4.3.3` + Vite `^8.0.0`, PostgreSQL / SQLite  
> **Target Stack:** `laravel-rust` (`laravel/rust-framework`, `0.1.x` on `crates.io`), Tokio + Axum + SQLx + MiniJinja, Tailwind CSS v4 + Vite

---

## Document Index

| # | Document | Scope |
| :-: | :--- | :--- |
| **00** | [00-laravel-rust-conversion-index-and-feasibility.md](00-laravel-rust-conversion-index-and-feasibility.md) | Executive feasibility verdict, beta risk register, PHP-to-Rust parity matrix, target Cargo layout |
| **01** | [01-database-schema-models-and-migrations.md](01-database-schema-models-and-migrations.md) | All 22 PHP migrations -> compiled Rust migrations, 13 `#[model]` structs, `Decimal`/`Timestamp` types, `SoftDeletes` & CTE workarounds, `DatabaseSeeder` |
| **02** | [02-auth-rbac-and-middleware.md](02-auth-rbac-and-middleware.md) | `laravel::auth` session guard, username login, `is_active` enforcement, 24h reset code, `RequireRole` middleware, CSRF, `_method` override |
| **03** | [03-controllers-services-and-workflows.md](03-controllers-services-and-workflows.md) | Handler-by-handler spec for all 12 controllers, atomic `db::transaction` boundaries, `image` crate pipeline, streaming CSV exports |
| **04** | [04-frontend-minijinja-and-vite.md](04-frontend-minijinja-and-vite.md) | Converting all 46 `.blade.php` templates to MiniJinja `.html`, macros (`status_badge`, `pagination`), `ViewContext`, Tom Select, Vite Tailwind v4 |
| **05** | [05-testing-and-parity-verification.md](05-testing-and-parity-verification.md) | Porting all 76 PHPUnit tests across 8 feature suites + 1 unit suite to `#[laravel::test]` on SQLite `:memory:` |
| **06** | [06-docker-ci-and-cutover-runbook.md](06-docker-ci-and-cutover-runbook.md) | Single-binary multi-stage Rust + Vite `Dockerfile`, `docker-compose.yml` simplification, `/up` healthcheck, PgSQL cutover & rollback |

---

## 1. Feasibility Verdict

**Is it possible to convert BitmapInventory to `laravel-rust`?**  
**Yes — 100% technically feasible, and structurally well-suited**, provided the team treats this as an **idiomatic rewrite** rather than an automated code translation.

### Why BitmapInventory Is a Strong Candidate
1. **Zero PHP-Only Ecosystem Lock-In**: `composer.json` depends only on `laravel/framework: ^13.17` and `laravel/tinker: ^3.0`. There is no Livewire, Filament, Spatie PHP package suite, Cashier, Horizon, or Passport/Sanctum.
2. **Self-Contained SSR Frontend**: All 46 views in `resources/views/` are server-rendered Blade templates paired with Tailwind CSS v4 (`@tailwindcss/vite`), CDN **Tom Select 2.3.1**, and vanilla `<script>` blocks (canvas image compression, dynamic PO line items, barcode input focus, mobile drawer toggle). Converting Blade to **MiniJinja** (`.html`, enabled by default in `laravel-rust`) keeps the exact UI and UX intact without an Inertia/React/Vue SPA rewrite.
3. **Database Alignment**: `laravel-rust` uses **SQLx** with first-class `database-postgres` and `database-sqlite` feature flags—matching BitmapInventory's existing PostgreSQL production (`pgsql`) and in-memory SQLite (`phpunit.xml`) workflow.
4. **Operational Simplification**: Replaces Nginx + PHP-FPM + Supervisord + 14 PHP extensions (`gd`, `pdo_pgsql`, `redis`, `opcache`, etc.) with a **single compiled Rust binary** serving Axum/Tokio HTTP traffic directly.

### Critical Caveats & Beta Risks (`0.1.x`)
- **`laravel-rust` Beta Volatility**: Released in public beta on **December 1, 2026** (`0.1.0`), with `1.0` targeted roughly 6–8 weeks later (~January 2027). Expect breaking macro/API refinements across `0.1.x` minor releases; pin exact versions in `Cargo.lock` and isolate framework-specific types behind service modules where practical.
- **Zero Direct Code Reuse**: PHP controllers, Eloquent models, migrations, tests, and `.blade.php` templates cannot execute in Rust. Every backend module and view file must be ported manually.
- **Missing Eloquent Conveniences Requiring Explicit Rust Patterns**:
  - No silent lazy loading (`.with(...)` or explicit queries required).
  - No built-in `SoftDeletes` trait on `Location` (requires explicit `deleted_at IS NULL` scope on active queries + soft-delete update helper, while keeping historical audit lookups intact).
  - No `@method('PUT')` / `@method('DELETE')` HTML form spoofing out-of-the-box — avoid buffering 32 MiB multipart bodies in middleware; prefer `POST` route aliases or bounded URL-encoded override (see Doc `02`).
  - No PHP GD (`imagecreatefromstring` / `imagejpeg`) — replaced by the Rust `image` crate running on `tokio::task::spawn_blocking`.
  - No sync filesystem `exists()` inside pure model accessors (`Product::getImageUrlAttribute`) — resolve `image_url` asynchronously in handler/DTO hydration via `laravel::storage`.
  - No built-in Blade `$paginator->links()` HTML widget — replaced by a reusable MiniJinja pagination macro backed by `laravel::pagination::Paginator`.
  - No default branded HTML error views (`403`/`404`/`500`) — add explicit HTML error fallback handlers for browser requests alongside JSON responses.

---

## 2. Architecture Comparison

```mermaid
flowchart LR
    subgraph PHP["Current: Laravel 13 (PHP 8.4)"]
        NGX["Nginx + PHP-FPM + Supervisord"] --> ROUTER_PHP["routes/web.php"]
        ROUTER_PHP --> MW_PHP["CheckRole Middleware"]
        MW_PHP --> CTRL_PHP["12 Controllers + Eloquent ORM"]
        CTRL_PHP --> BLADE["46 Blade Views + Vite Tailwind v4"]
        CTRL_PHP --> GD["PHP GD + Storage::disk('public')"]
        CTRL_PHP --> DB_PHP["PostgreSQL / SQLite"]
    end

    subgraph RUST["Target: laravel-rust 0.1.x (Tokio + Axum + SQLx)"]
        BIN["Single Rust Binary (Axum + Tokio)"] --> ROUTER_RS["src/routes/web.rs"]
        ROUTER_RS --> MW_RS["#[http::middleware] RequireRole & ThrottleRequests"]
        MW_RS --> HANDLERS["Async Handlers + #[laravel::input]"]
        HANDLERS --> MODELS["#[model] Structs + db::query!"]
        HANDLERS --> JINJA["46 MiniJinja .html Views + Vite Tailwind v4"]
        HANDLERS --> IMG_RS["image crate (spawn_blocking) + laravel::storage"]
        MODELS --> DB_RS["SQLx Pool (PostgreSQL / SQLite)"]
    end
```

---

## 3. Master Parity & Gap Matrix

| Layer | Current PHP (`BitmapInventory`) | Target `laravel-rust` Equivalent | Adaptation Strategy |
| :--- | :--- | :--- | :--- |
| **Bootstrap** | `bootstrap/app.php`, `config/*.php` | `src/main.rs` + `src/app.rs` (`Application::configure()`) | Fluent builder wiring routing, auth, middleware, database, storage |
| **Routing** | `routes/web.php` (196 lines) | `src/routes/web.rs` (`Router`) | Preserve exact URLs, prefixes (`/inventory`, `/settings`), and redirects; drop 3 dead `GET .../create` routes (`categories`, `brands`, `suppliers`); add `POST` aliases or bounded `_method` override |
| **Auth** | `AuthController` (username login, `is_active`, 24h reset code, `remember`) | `laravel::auth` (`Authenticated<User>`) + `laravel::hash` | Custom login handler verifies `is_active`, `$2y$` bcrypt hash, and `remember_token`; add `ThrottleRequests` + constant-time reset-code check |
| **RBAC** | `CheckRole.php` (`admin`, `warehouse`, `engineer`, `viewer`) | `#[laravel::http::middleware]` (`require_role`) | Active-check invalidates deactivated sessions + redirects to `/login`; role check returns branded HTML `403` (or JSON `403`) |
| **ORM** | 13 Eloquent models | `#[model]`, `#[belongs_to]`, `#[has_many]` | Explicit `with(...)`; SQLx CTE/joins for `currentLoan()`, `client()`, `withCount`, `whereHas`; async DTO resolution for `product.image_url` |
| **Transactions** | Missing in PHP controllers | `laravel::db::transaction(async \|tx\| { ... })` | Wrap all multi-write workflows + PgSQL `FOR UPDATE` locking on status transitions |
| **Validation** | `$request->validate([...])` | `#[laravel::input]` + custom validators | Implement `after_or_equal`, `required_if`, `unique:table,col,except_id`, nested line-items, and missing `inventory::update` serial uniqueness |
| **Views** | 46 `.blade.php` files | MiniJinja `.html` (`minijinja` feature) | `layouts/app.html` + `macros/ui.html` (`status_badge`, `pagination`) + `old()` helper + `errors/{403,404,500}.html` + `ViewContext` |
| **Media** | `ProductController` (Base64 + GD resize `1200px` q=82) | `image` + `base64` crates + `laravel::storage` | Run CPU image resize on `tokio::task::spawn_blocking`; serve `/storage/*` with `CSP: default-src 'none'; sandbox` + `nosniff` to mitigate SVG XSS |
| **CSV** | `exportAuditCsv()`, `exportValuationCsv()` | `csv` crate + SQLx row streaming (`Body::from_stream`) | True row-by-row streaming with UTF-8 BOM (`\xEF\xBB\xBF`) and RFC-4180 escaping |
| **Migrations** | 22 PHP migrations + `DatabaseSeeder` | Compiled Rust migrations (`tx.schema()`) + Rust seeder | Remove PgSQL-only `SET CONSTRAINTS ALL DEFERRED` and hardcoded `ilike`; include PgSQL `status` `CHECK` constraint; baseline existing PgSQL DB explicitly |
| **Tests** | 76 PHPUnit tests (`tests/Feature/*`) | `#[laravel::test]` + `MakesHttpRequests` + `InteractsWithDatabase` | In-memory SQLite parity suite + PostgreSQL CI smoke/integration tests |
| **Docker & CI** | Nginx + PHP-FPM + Supervisord + Redis | `node:22-alpine` + `cargo-chef` Rust -> non-root `alpine` binary | Single binary container, `SIGTERM` graceful shutdown, remove hardcoded DB password, update `docker-compose.dev.yml`, add GitHub Actions CI |

---

## 4. Target Cargo & Directory Structure

### `Cargo.toml` (Baseline Dependencies)
```toml
[package]
name = "bitmap-inventory"
version = "0.1.0"
edition = "2024"

[dependencies]
# Verify in Phase 0 whether `laravel-rust` sets `[lib] name = "laravel"` directly
# or requires `laravel = { package = "laravel-rust", ... }` for `use laravel::*` imports.
laravel = { package = "laravel-rust", version = "0.1", features = [
    "database-postgres",
    "database-sqlite",
    "minijinja",
    "redis",
    "encryption",
] }
tokio = { version = "1", features = ["full"] }
futures = "0.3"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tower-http = { version = "0.6", features = ["fs", "set-header"] }
tracing = "0.1"
image = { version = "0.25", default-features = false, features = ["jpeg", "png", "webp"] }
base64 = "0.22"
csv = "1.3"
rand = "0.9"
subtle = "2.6"
```

### Target Repository Layout
```text
BitmapInventory-rust/
├── Cargo.toml
├── Cargo.lock
├── package.json                  # Preserved (Tailwind CSS v4 + Vite 8)
├── vite.config.js                # Preserved (resources/css/app.css, resources/js/app.js)
├── .env.example
├── Dockerfile                    # Multi-stage Vite + Cargo release + Alpine runtime
├── docker-compose.yml            # App + Redis (+ optional workers) -> external PgSQL
├── src/
│   ├── main.rs                   # Calls app::configure().run()
│   ├── app.rs                    # Application::configure() builder
│   ├── routes/
│   │   ├── mod.rs
│   │   └── web.rs                # All web routes, auth/role groups, legacy redirects, /up
│   ├── middleware/
│   │   ├── mod.rs
│   │   ├── require_role.rs       # Active-account check + 4-role RBAC enforcement
│   │   └── method_override.rs    # Optional: zero-body ?_method= or <=64KiB URL-encoded override (if not using POST aliases)
│   ├── models/                   # 13 #[model] structs + enums + query helpers
│   ├── handlers/                 # Async handlers replacing 12 PHP controllers
│   │   └── view_context.rs       # Shared auth/route/flash/errors/old/csrf_token builder
│   └── services/
│       ├── mod.rs
│       ├── csv_export.rs         # Audit & Valuation UTF-8 BOM CSV generators
│       ├── image_media.rs        # Base64 & multipart image resize/optimization
│       └── valuation.rs          # FIFO / LIFO / Weighted Avg / COGS calculations
├── database/
│   ├── migrations/               # Compiled-in Rust tx.schema() migrations
│   └── seeders/
│       └── database_seeder.rs    # 4 role users + demo inventory lifecycle scenarios
├── resources/
│   ├── css/app.css               # Tailwind CSS v4 entry
│   ├── js/app.js
│   └── views/                    # MiniJinja .html templates (layouts, macros, pages)
└── tests/                        # #[laravel::test] integration suites (8 modules)
```

### Coexistence & Branching Strategy
Because `resources/views/`, `database/migrations/`, `Dockerfile`, and `docker-compose.yml` overlap directly with the live PHP application, execute the rewrite on a dedicated long-lived branch (e.g., `rust-rewrite`) while keeping `main` cleanly deployable as the Laravel PHP baseline (tagged `php-backup` prior to cutover). Keep `package.json`, `resources/css/app.css`, and `resources/js/app.js` synchronized if frontend styling changes on `main`.

---

## 5. Recommended Execution Phases

0. **Phase 0 — 1–2 Day Technical Spike (Go/No-Go Gate)**: Before writing domain code, stand up a minimal throwaway/skeleton `laravel-rust` app and empirically verify 6 beta (`0.1.0`) assumptions:
   - Exact `Cargo.toml` crate import name (`laravel` vs `laravel-rust`) and simultaneous `database-postgres` + `database-sqlite` compilation.
   - `laravel::hash::check` accepts a real PHP `$2y$12$...` bcrypt hash generated by Laravel 13.
   - `laravel::auth` session guard supports `username` lookup, `remember_token` persistence, and mid-session invalidation.
   - `laravel-rust`'s exact migration tracking table name/schema and `sessions`/`cache` table schemas against an existing Laravel 13 PostgreSQL dump.
   - MiniJinja + `laravel-vite-plugin` manifest resolution (`public/build/manifest.json` and `public/hot`) and `#[laravel::input]` / `LimitUploads` + `PreventRequestForgery` interaction.
   - Custom HTML error responses (`403`/`404`/`500`) and `SIGTERM` graceful shutdown behavior.
1. **Phase 1 — Foundation & Schema (`01`)**: Initialize `Cargo.toml`, `src/main.rs`, `src/app.rs`, compiled Rust migrations (matching existing PostgreSQL schema + `CHECK` constraints), 13 `#[model]` structs, and portable `DatabaseSeeder`.
2. **Phase 2 — Security & Routing (`02`)**: Implement `laravel::auth` session guard, username login + remember-me + rate-limited 24h reset code flow, `RequireRole` middleware, safe form-verb handling (`POST` aliases or bounded `_method` override), custom HTML error handlers, and all routes in `src/routes/web.rs`.
3. **Phase 3 — Handlers, Media & Domain Services (`03`)**: Port all 12 controllers with `laravel::db::transaction` atomicity + PgSQL `FOR UPDATE` locking, `image` crate processing + SVG CSP sandbox, and streaming SQLx CSV exports.
4. **Phase 4 — MiniJinja Views & Vite (`04`)**: Convert all 46 `.blade.php` views into MiniJinja `.html` templates (plus `errors/{403,404,500}.html` and custom `old()` helper) while keeping Vite + Tailwind v4 + Tom Select intact.
5. **Phase 5 — Automated Test Parity (`05`)**: Port all 76 feature/unit tests to `#[laravel::test]` on SQLite `:memory:`, add regression tests for newly hardened paths, and run PostgreSQL integration tests in CI.
6. **Phase 6 — Containerization, CI/CD & Cutover (`06`)**: Switch `Dockerfile` (`cargo-chef` + non-root runtime), `docker-compose.yml` (removing hardcoded credentials), and `docker-compose.dev.yml`, add GitHub Actions CI, validate `/up` and `/storage`, and execute PostgreSQL cutover.
