# 06 — Docker, CI/CD & Production Cutover Runbook

> **Scope:** Replacing the current Nginx + PHP-FPM + Supervisord container (`Dockerfile`, `docker-compose.yml`, `docker/entrypoint.sh`) with a single-binary `laravel-rust` container, serving `/storage`, and executing a zero-surprise PostgreSQL cutover.

---

## 1. Container Architecture Comparison

### Current PHP Stack (`Dockerfile` + `docker/entrypoint.sh` + `docker-compose.yml`)
- **Stage 1 (`node:22-alpine`)**: Runs `npm run build` -> `public/build`.
- **Stage 2 (`composer:2`)**: Installs PHP vendor packages.
- **Stage 3 (`php:8.4-fpm-alpine`)**: Installs 14 PHP extensions (`gd`, `pdo_pgsql`, `pdo_sqlite`, `redis`, `opcache`, etc.), Nginx, and Supervisord; `entrypoint.sh` runs `php artisan storage:link`, `key:generate`, `migrate`, `db:seed`, `optimize`.
- **`docker-compose.yml` Services**: `app` (port `8000:80`), `queue` (`artisan queue:work`), `scheduler` (`artisan schedule:work`), `redis` (`redis:7-alpine`), connecting to external PostgreSQL (`mydb`).

### Target `laravel-rust` Single-Binary Stack
1. **Stage 1 (`node:22-alpine`)**: `npm ci && npm run build` -> produces `public/build` (identical Tailwind CSS v4 Vite bundle; copies `resources/views/**/*.html` before build so Tailwind v4 scans all MiniJinja classes).
2. **Stage 2–3 (`rust:1.86-alpine` + `cargo-chef`)**: Splits dependency recipe generation (`planner`) and `cargo chef cook --release --locked` (`builder`) so Cargo dependencies stay cached across `src/` edits, then compiles `/app/target/release/bitmap-inventory`.
3. **Stage 4 (`alpine:3.21` non-root minimal runtime)**:
   - Installs only `ca-certificates`, `curl` (for Docker healthcheck), `tzdata`, and minimal runtime libs; runs as non-root `appuser` (`uid/gid 1000`).
   - Copies `/usr/local/bin/bitmap-inventory`, `public/build`, `resources/views`, and a minimal `docker/entrypoint.sh` (using `exec` so `SIGTERM` reaches the Rust binary directly for graceful Axum/Tokio shutdown).
   - **Eliminated components:** `nginx`, `php-fpm`, `supervisord`, `composer`, `opcache.ini`, `www.conf`, `php.ini` (static assets `/build/*` and `/storage/*` are served directly by Axum with zero extra processes).

### Draft `Dockerfile` Structure (`cargo-chef` + Non-Root Runtime)
```dockerfile
# Stage 1: Frontend Vite Build (copies MiniJinja .html templates for Tailwind v4 scan)
FROM node:22-alpine AS assets-builder
WORKDIR /app
COPY package*.json ./
RUN npm ci --prefer-offline --no-audit
COPY resources ./resources
COPY vite.config.js ./
RUN npm run build

# Stage 2: Cargo Chef Base & Dependency Planner
FROM rust:1.86-alpine AS chef
RUN apk add --no-cache musl-dev pkgconfig openssl-dev \
    && cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY database ./database
RUN cargo chef prepare --recipe-path recipe.json

# Stage 3: Cached Dependency Compile + Release Binary Build
FROM chef AS rust-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY database ./database
COPY resources/views ./resources/views
RUN cargo build --release --locked

# Stage 4: Minimal Non-Root Production Runtime
FROM alpine:3.21 AS production
RUN apk add --no-cache curl ca-certificates tzdata \
    && addgroup -g 1000 appuser \
    && adduser -u 1000 -G appuser -s /bin/sh -D appuser
WORKDIR /app
COPY --from=rust-builder /app/target/release/bitmap-inventory /usr/local/bin/bitmap-inventory
COPY --from=assets-builder /app/public/build /app/public/build
COPY resources/views /app/resources/views
COPY docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh \
    && mkdir -p /app/storage/app/public/products \
    && chown -R appuser:appuser /app/storage
USER appuser
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://127.0.0.1:${PORT:-8000}/up || exit 1
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["/usr/local/bin/bitmap-inventory"]
```

---

## 2. `docker-compose.yml` & `docker-compose.dev.yml` Adjustments

### Production `docker-compose.yml`
- **`app` service**: Maps `${APP_PORT:-8000}:8000` (replacing `:80`), mounts `app_storage:/app/storage` (replacing `/var/www/html/storage`) so uploaded product photos in `storage/app/public/products/` persist across container rebuilds.
- **`redis` service**: Keep `redis:7-alpine` for session/cache backing (`SESSION_DRIVER=redis`, `CACHE_STORE=redis`), or optionally switch to PostgreSQL/cookie sessions if desired.
- **`queue` & `scheduler` services**: In the current PHP codebase, there are **no** `ShouldQueue` jobs and `routes/console.php` only contains the default `inspire` quote command. Those two containers currently run idle. Remove them from `docker-compose.yml` during cutover (or repurpose with `laravel-rust` queue/workflow worker commands only if async jobs/workflows are added later).

### Local Development `docker-compose.dev.yml`
- Currently overrides `/var/www/html`, port `80`, `queue`, and `scheduler` for PHP.
- Update `docker-compose.dev.yml` to:
  1. Remove the `queue` and `scheduler` override blocks.
  2. Mount the repo at `/app` (not `/var/www/html`) with a named Cargo target cache volume (`cargo_target:/app/target`) so rebuilds stay fast.
  3. Expose `${APP_PORT:-8000}:8000` and Vite HMR `5173:5173`, running `laravel dev` (or `cargo watch` + `npm run dev`).

---

## 3. Environment Variables & Credential Hardening Checklist

> [!CAUTION]
> **Remove Hardcoded Credentials Before Cutover**: The current `docker-compose.yml` (`L18-L22`, `L56-L60`, `L88-L92`) and `.env.docker.example` (`L20-L25`) commit a literal PostgreSQL password and internal LAN IP. During migration:
> 1. Replace default fallbacks in `docker-compose.yml` with required env interpolation (`${DB_HOST:?DB_HOST is required}`, `${DB_PASSWORD:?DB_PASSWORD is required}`, `${APP_KEY:?APP_KEY is required}`).
> 2. Replace real credentials in `.env.docker.example` with safe placeholders (`DB_HOST=db.internal`, `DB_PASSWORD=CHANGE_ME`).
> 3. Rotate the PostgreSQL password prior to production cutover.

Verify compatibility of `.env` / `.env.docker.example` keys:
- `APP_NAME`, `APP_ENV`, `APP_KEY` (explicitly required in production so encrypted session/remember cookies remain valid across restarts), `APP_URL`, `PORT` (`8000`), `RUST_LOG` (`info,bitmap_inventory=info`)
- `DB_CONNECTION=pgsql`, `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME`, `DB_PASSWORD` (or `DATABASE_URL` assembled in `entrypoint.sh` for SQLx)
- `REDIS_HOST`, `REDIS_PORT`, `SESSION_DRIVER`, `CACHE_STORE`
- `RUN_MIGRATIONS=true|false`, `SEED_DATABASE=false`

---

## 4. CI/CD Pipeline (GitHub Actions)

Add `.github/workflows/ci.yml` to enforce formatting, lints, asset compilation, SQLite parity tests, and PostgreSQL integration checks on every pull request:

```yaml
name: Rust CI
on: [push, pull_request]

jobs:
  verify:
    runs-on: ubuntu-latest
    services:
      postgres:
        image: postgres:16-alpine
        env:
          POSTGRES_DB: bitmap_test
          POSTGRES_USER: postgres
          POSTGRES_PASSWORD: test_password
        ports: ["5432:5432"]
        options: >-
          --health-cmd pg_isready
          --health-interval 10s
          --health-timeout 5s
          --health-retries 5
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: "22"
          cache: npm
      - run: npm ci && npm run build
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy
      - uses: Swatinem/rust-cache@v2
      - run: cargo fmt --check
      - run: cargo clippy --all-targets -- -D warnings
      - run: cargo test --locked
      - name: PostgreSQL Integration Suite
        env:
          DATABASE_URL: postgres://postgres:test_password@127.0.0.1:5432/bitmap_test
        run: cargo test --locked --test pg_integration_test
```

---

## 5. Production PostgreSQL Cutover & Rollback Runbook

### Pre-Cutover Checks
1. **Database Backup**: Take a full `pg_dump` snapshot of production `mydb` before deploying `laravel-rust`, and dry-run the cutover on a staging clone first.
2. **Migration Table & Framework Schema Alignment**:
   - Using the Phase 0 findings, verify `laravel-rust`'s exact migration tracking table name/columns against PHP's `migrations` table and reconcile `sessions`/`cache`/`jobs` schemas if needed.
   - Run the tested idempotent baseline SQL script on staging so `laravel-rust` marks consolidated baseline migrations as applied without dropping or recreating existing domain tables.
3. **Bcrypt Password Verification**: Test logging into staging with an existing `$2y$12$...` password hash generated by PHP `Hash::make()` to confirm seamless user sign-in without password resets.
4. **Storage Volume & Security Header Parity**: Ensure existing `storage/app/public/products/*` files are accessible at `/app/storage/app/public/products/*` (owned/readable by `appuser` uid `1000`), served cleanly at `GET /storage/products/<filename>`, and returning `Content-Security-Policy: default-src 'none'; ... sandbox` + `X-Content-Type-Options: nosniff`.
5. **Redis Session Namespace**: Use a distinct Redis key prefix for `laravel-rust` (or flush only PHP session keys during maintenance) so old PHP-serialized session payloads cannot cause deserialization errors in Rust.

### Cutover Sequence
1. Tag the live PHP image (`bitmap-inventory:php-backup`) and put a brief maintenance/drain window on the PHP `app` container (or blue-green deploy on an alternate port).
2. Verify `docker/entrypoint.sh` executes the Rust binary via `exec` (so `SIGTERM` drains in-flight requests cleanly) and start the Rust `app` container with `RUN_MIGRATIONS=false` (after verifying baseline schema parity on staging).
3. Smoke-test `GET /up` (HTTP `200`), sign in as `@admin` / `@viewer`, check dashboard, product images, audit CSV streaming export, and cycle count scan.
4. Switch reverse proxy / port binding to the Rust container.

### Instant Rollback Plan
- Because the PostgreSQL schema and `storage/app/public` volume remain **100% backward-compatible**, rolling back requires only stopping the Rust container and starting the tagged PHP `bitmap-inventory:php-backup` image (users will simply re-authenticate since Rust and PHP session serialization formats differ).
