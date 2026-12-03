# 04 — Frontend: MiniJinja Templates, Vite & Tailwind CSS v4

> **Scope:** Converting all 46 `.blade.php` templates in `resources/views/` to `laravel-rust` MiniJinja `.html` templates while preserving Tailwind CSS v4 (`@tailwindcss/vite`), Vite `^8.0.0`, Tom Select `2.3.1`, mobile drawer navigation, and inline vanilla JavaScript.

---

## 1. Why MiniJinja Over Inertia (React / Vue / Svelte)

`laravel-rust` enables both `minijinja` and `inertia` by default. For BitmapInventory:
- **Zero Existing SPA Code:** `package.json` contains no React, Vue, Svelte, or Inertia packages (`@tailwindcss/vite`, `tailwindcss`, `vite`, `laravel-vite-plugin`, `concurrently`).
- **Low-Complexity Client JS:** Only 13 Blade views contain `<script>` blocks—all pure vanilla JavaScript (`document.getElementById`, `FileReader`, `<canvas>` JPEG compression, dynamic `<tr>` rows in `purchase_orders/create`, Tom Select initialization, and mobile slide-over drawer toggling).
- **1:1 HTML/CSS Preservation:** Porting `.blade.php` -> `.html` (MiniJinja) keeps 100% of existing Tailwind classes, responsive mobile breakpoints, and visual design intact with ~3–4x less effort than rewriting 46 screens into React/Vue components.

---

## 2. Shared `ViewContext` & Template Globals (`src/handlers/view_context.rs`)

Every authenticated handler constructs a `ViewContext` (serialized via `serde::Serialize` into MiniJinja's context) so templates have uniform access to layout, auth, flash, error, and routing state:

```rust
#[derive(serde::Serialize)]
pub struct ViewContext {
    pub auth_user: Option<AuthUserView>, // id, name, username, role, role_title, initial
    pub current_route: String,           // e.g., "inventory.index", "products.create"
    pub csrf_token: String,
    pub flash: FlashMessages,            // success, error, warning, info, status
    pub errors: HashMap<String, Vec<String>>,
    pub old: HashMap<String, serde_json::Value>,
    pub current_query: String,           // Preserved query params for pagination links
}
```

### Template Helper Functions Registered on MiniJinja Environment
- `route(name, ...params)` — Generates URLs matching `src/routes/web.rs` named routes (e.g., `route('inventory.loan', item.id)`).
- `route_is(pattern)` — Wildcard route matching (`route_is('inventory.*')`) for active sidebar, bottom tab bar, and settings pill highlighting in `layouts/app.html` and `settings/_nav.html`.
- `old(field, fallback="")` — Explicit old-input lookup helper reading `ctx.old[field]` if the key is present (preserving `0` and `""` on validation retry!) and otherwise returning `fallback` (or `""` if `fallback` is `None`). Avoids MiniJinja's `| default(...)` pitfall where `default(val)` ignores `None` and `default(val, true)` clobbers `0` / `""` (e.g., `min_stock_level = 0` or `unit_price = 0`).
- `vite(entrypoints)` — Wraps `laravel::view`'s `Vite` helper to emit `<script>` and `<link>` tags for `['resources/css/app.css', 'resources/js/app.js']` (supporting both Vite HMR in dev and `public/build/manifest.json` in production).

---

## 3. Blade-to-MiniJinja Syntax Conversion Table

| Blade Construct (`resources/views/*.blade.php`) | MiniJinja Equivalent (`resources/views/*.html`) |
| :--- | :--- |
| `<x-app-layout> ... </x-app-layout>` | `{% extends "layouts/app.html" %}{% block content %} ... {% endblock %}` |
| `<x-status-badge :status="$item->status" />` | `{{ ui.status_badge(item.status) }}` (`{% import "macros/ui.html" as ui %}`) |
| `@include('settings._nav', ['title' => ...])` | `{% set nav_title = "..." %}{% include "settings/_nav.html" %}` |
| `@vite(['resources/css/app.css', 'resources/js/app.js'])` | `{{ vite(["resources/css/app.css", "resources/js/app.js"]) \| safe }}` |
| `@csrf` | `<input type="hidden" name="_token" value="{{ ctx.csrf_token }}">` |
| `@method('PUT')` / `@method('DELETE')` | `POST` alias action (e.g., `route('products.update_post', product.id)`) or `?_method=PUT` query param (see Doc `02` — avoids multipart body buffering) |
| `@auth ... @endauth` | `{% if ctx.auth_user %} ... {% endif %}` |
| `@if(Auth::user()->isAdmin())` | `{% if ctx.auth_user and ctx.auth_user.role == "admin" %}` |
| `@if(Auth::user()->hasRole('admin', 'warehouse'))` | `{% if ctx.auth_user and ctx.auth_user.role in ["admin", "warehouse"] %}` |
| `{{ old('sku', $product->sku) }}` | `{{ old("sku", product.sku) }}` (custom helper—do **not** chain `\| default(...)`) |
| `@error('sku') <p>...</p> @enderror` | `{% if ctx.errors.sku %}<p>{{ ctx.errors.sku[0] }}</p>{% endif %}` |
| `@if($errors->any()) ... @endif` | `{% if ctx.errors \| length > 0 %} ... {% endif %}` |
| `@if(session('success'))` | `{% if ctx.flash.success %}` |
| `@json($products)` (`purchase_orders/create`, `inventory/create`, `products/edit`) | `{{ products \| tojson }}` — **verify `<script>` safety**: ensure `<`, `>`, `&` (especially `</script>`) are Unicode-escaped inside inline `<script>` blocks (MiniJinja's `tojson` / custom `safe_json` filter) |
| `{{ $items->links() }}` | `{{ ui.pagination(items.meta, ctx.current_query) }}` |

---

## 4. Reusable MiniJinja Macros (`resources/views/macros/ui.html`)

### 1. `status_badge(status)`
Port `resources/views/components/status-badge.blade.php` (`in_stock`, `on_loan`, `sold`, `reserved`, `rma_defective`, `decommissioned`, `in_transit`) into a MiniJinja macro preserving exact Tailwind ring/badge classes and labels.

### 2. `pagination(meta, query_string)`
`laravel::pagination::Paginator` provides `current_page`, `last_page`, `per_page`, `total`, `from`, `to`, and `links`. Render a Tailwind v4 pagination bar matching Laravel's default Tailwind paginator (`Previous` / page numbers / `Next` + `"Showing X to Y of Z results"`) while appending preserved filter query parameters (`.appends(...)`).

---

## 5. Complete View Inventory (46 Blade Files -> MiniJinja)

| Directory | Files to Port | Special JS / Template Notes |
| :--- | :--- | :--- |
| `components/` | `app-layout.blade.php`, `status-badge.blade.php` | -> `layouts/app.html` (desktop sidebar, mobile off-canvas drawer, mobile bottom bar, Tom Select CDN + init script, `toggleMobileNav`; note hardcoded `"PostgreSQL Live"` badge at `L410` can optionally reflect active DB driver) & `macros/ui.html` |
| `errors/` *(new)* | *(Laravel default error views)* | Add `errors/403.html`, `errors/404.html`, `errors/500.html` extending a minimal Tailwind shell so browser error responses match Laravel UX instead of plain-text Axum responses |
| `auth/` | `login.blade.php`, `reset-password.blade.php` | Demo quick-fill script on `login.blade.php` (`@admin`, `@warehouse`, `@engineer`, `@viewer`) |
| `dashboard.blade.php` | 1 file | Overdue/expiring badges, low-stock alerts, activity feed |
| `inventory/` | `index`, `product`, `create`, `edit`, `loan`, `return`, `convert`, `sell`, `transfer`, `reserve`, `rma`, `return_rma`, `decommission`, `audit`, `valuation` (15 files) | `create.html` has category/product filtering JS + Tom Select; `edit.html` has loan extension JS; `loan.html` has date helper JS; `audit.html` has filter/export JS |
| `products/` | `index`, `create`, `edit` (3 files) | `create.html` & `edit.html` retain canvas auto-compression (`maxDim = 1200`, JPEG `0.82`, `image_base64` hidden field, `Auto-Compressed` badge verified by `ProductCatalogTest`) |
| `purchase_orders/` | `index`, `create`, `show` (3 files) | `create.html` uses `{{ products \| tojson }}` for dynamic line-item table |
| `stock_counts/` | `index`, `create`, `show` (3 files) | `show.html` uses `autofocus` barcode input + `confirm(...)` reconciliation dialog |
| `clients/` | `index`, `create`, `edit` (3 files) | Standard CRUD + search + pagination |
| `locations/` | `index`, `create`, `edit` (3 files) | `create.html` & `edit.html` toggle internal (`branch`, `floor`, `rack_name`) vs `client_site` fields via JS |
| `settings/` | `_nav`, `brands/{index,edit}`, `categories/{index,edit}`, `suppliers/{index,edit}`, `users/{index,create,edit}` (10 files) | Note: `suppliers`, `brands`, and `categories` use inline creation on `index` (no standalone `create.blade.php` exists in PHP); `users/index.html` includes reset-code copy/modal JS |
| `welcome.blade.php` | 1 file | Optional/unused fallback view (`/` redirects to `/dashboard`) |

---

## 6. Vite & Asset Pipeline Notes

- Keep `package.json` (`@tailwindcss/vite: ^4.3.3`, `tailwindcss: ^4.3.3`, `vite: ^8.0.0`, `laravel-vite-plugin: ^3.1`) and `resources/css/app.css` (`@import 'tailwindcss';`).
- **Phase 0 Manifest Compatibility Check**: Confirm that `laravel-rust`'s `Vite` helper reads `public/hot` (dev HMR) and `public/build/manifest.json` (production) in the exact structure emitted by `laravel-vite-plugin` `^3.1`.
- **Important Check for `vite.config.js` & Docker Stage 1:**
  - Update `refresh: ['resources/views/**']` in `vite.config.js` so Vite HMR triggers on `.html` edits (not only `.blade.php`).
  - Because Tailwind CSS v4 scans workspace templates at build time, ensure the `Dockerfile` frontend build stage (`assets-builder`) copies all `resources/views/**/*.html` files **before** running `npm run build` so no Tailwind utility classes are purged in production.
