# BitmapInventory

<p align="center">
  <strong>Enterprise Hardware Lifecycle, Vision Equipment & Asset Inventory Management System</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-Edition%202024-000000?style=for-the-badge&logo=rust&logoColor=white" alt="Rust Edition 2024" />
  <img src="https://img.shields.io/badge/laravel--rust-0.1.5-FF2D20?style=for-the-badge" alt="laravel-rust" />
  <img src="https://img.shields.io/badge/Tailwind_CSS-v4-38B2AC?style=for-the-badge&logo=tailwind-css&logoColor=white" alt="Tailwind CSS v4" />
  <img src="https://img.shields.io/badge/Docker-GHCR%20Ready-2496ED?style=for-the-badge&logo=docker&logoColor=white" alt="Docker Ready" />
  <img src="https://img.shields.io/badge/E2E_Tests-22%20Passed-brightgreen?style=for-the-badge" alt="Tests" />
</p>

---

## Overview

**BitmapInventory** is an end-to-end asset and inventory management application built in **Rust** (`laravel-rust` + Axum + MiniJinja + Tailwind CSS v4) for industrial vision systems, cameras, IPCs, networking hardware, serialized equipment, and bulk consumables.

It covers complete hardware lifecycles—from procurement and warehouse receiving to field loan dispatching, bulk in-house project issuance, client-site deployments, RMA repairs, cycle count reconciliation, and financial cost accounting.

> **User Manual**: For an operational walkthrough covering roles and workflows, see [GUIDE.md](GUIDE.md).

---

## Key Features & Functional Modules

### 1. Hardware Lifecycle & Workflow Engine
- **Serialized & Bulk Tracking (`tracking_type`)**:
  - **Serialized**: Receive and track individual units by unique serial number, batch number, and unit cost.
  - **Bulk In-House**: Stock-in consumable/quantity-based items (auto-incrementing matching location/batch stock) and issue quantities to internal projects (`bulk_out` → `in_house_used`).
- **Rack-to-Rack Transfers**: Move assets between internal warehouses, branches, floors, and specific racks.
- **Client Loan Operations & Dashboard Watchlist**: Dispatch equipment on loan with loan agreements, PIC tracking, due dates, expiring/overdue alerts, and quick popup modals directly from the **Field Loan Watchlist** to **Extend**, **Return**, or **Convert to Sale**.
- **Direct Sales & Reservations**: Sell warehouse items directly or reserve hardware for upcoming projects.
- **RMA & Decommissioning**: Track defective hardware sent for supplier RMA repair and safely decommission obsolete equipment.

### 2. Procurement & Purchase Orders
- **Purchase Order Management**: Create and track POs through `Draft` → `Approved` → `Ordered` → `Received` → `Cancelled`.
- **Auto-Draft from Low Stock**: Automatically draft POs when catalog stock falls below `min_stock_level`.
- **Receiving Workflow**: Convert ordered PO items directly into active warehouse stock.

### 3. Cycle Counts & Physical Stock Audits
- **Barcode & Serial Scanning**: Perform physical warehouse counts against registered stock.
- **Discrepancy & Reconciliation**: Automatically compute expected vs. counted variance and reconcile with audit logging.

### 4. Financial Valuation & Cost Accounting
- **Inventory Valuation Models**: Supports **FIFO**, **LIFO**, and **Weighted Average** costing methods.
- **COGS & CSV Export**: Real-time inventory valuation, COGS calculation, and UTF-8 BOM CSV exports.

### 5. Audit Trail & Ledger
- **Complete Traceability**: Logs timestamps, responsible user, transaction type (`stock_in`, `dispatch_loan`, `loan_return`, `convert_to_sale`, `direct_sale`, `bulk_out`, `transfer`, `rma`, etc.), locations, serial/quantity, and reference numbers.
- **Filtering & CSV Export**: Filter by transaction type, location, or search across products/serials/forms and export to CSV.

### 6. Role-Based Access Control (RBAC)
| Role | Identifier | Key Capabilities |
| :--- | :--- | :--- |
| **Super Admin** | `admin` | Full system access, user management, and superadmin password reset codes. |
| **Warehouse Manager** | `warehouse` | Stock In, transfers, decommissioning, PO creation/receiving, stock counts, catalog management. |
| **Field Engineer** | `engineer` | Loan dispatches, loan extensions/returns, bulk project issuance, sale conversions, direct sales, reservations, RMA. |
| **Auditor / Viewer** | `viewer` | Read-only access to dashboard, inventory, valuation, reports, and audit trail. |

---

## Default Demo Credentials

When `SEED_DATABASE=true` is enabled on startup, the following demo accounts are seeded:

| Role | Username | Email | Password |
| :--- | :--- | :--- | :--- |
| **Super Admin** | `admin` | `admin@bitmap.com` | `password` |
| **Warehouse Manager** | `warehouse` | `warehouse@bitmap.com` | `password` |
| **Field Engineer** | `engineer` | `engineer@bitmap.com` | `password` |
| **Auditor / Viewer** | `viewer` | `viewer@bitmap.com` | `password` |

---

## Quick Start (Docker / Portainer Deployment)

`docker-compose.yml` uses the prebuilt multi-stage image published to GitHub Container Registry (`ghcr.io/mirulaan/bitmapinventory-rust:latest`) alongside Redis:

```bash
# 1. Clone the repository
git clone https://github.com/mirulaan/BitmapInventory-rust.git
cd BitmapInventory-rust

# 2. Copy the Docker environment configuration and set DB_HOST / DB_PASSWORD
cp .env.docker.example .env

# 3. Pull the prebuilt image and launch services
docker compose pull
docker compose up -d
```

- **Web Application**: [http://localhost:8626](http://localhost:8626)
- **Health Check**: [http://localhost:8626/up](http://localhost:8626/up)
- If `APP_KEY` is omitted, `docker/entrypoint.sh` automatically generates and persists one in `/app/storage/.app_key`.

For full Docker and Portainer deployment details, see [DOCKER.md](DOCKER.md) and [DOCKER_DEPLOYMENT_GUIDE.md](DOCKER_DEPLOYMENT_GUIDE.md).

---

## Local Development Setup (Without Docker)

### Prerequisites
- **Rust** (stable toolchain supporting Edition 2024) & **Cargo**
- **Node.js** >= 22.x & **npm**

### Step-by-Step Setup

```bash
# 1. Build Tailwind CSS v4 / Vite frontend assets
npm install
npm run build

# 2. Create a local SQLite database and run with migrations & demo seed data
mkdir -p database && touch database/local.sqlite
APP_ENV=local \
APP_KEY="base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" \
DB_CONNECTION=sqlite \
DATABASE_URL="sqlite://database/local.sqlite?mode=rwc" \
SESSION_DRIVER=cookie \
RUN_MIGRATIONS=true \
SEED_DATABASE=true \
PORT=8626 \
cargo run --release
```

---

## Running Automated Tests

All E2E test suites spin up an isolated HTTP server with an in-memory SQLite database:

```bash
# Run clippy lints
cargo clippy --all-targets -- -D warnings

# Run all 22 E2E tests across phases 1–6
cargo test --test e2e_phase1 --test e2e_phase2 --test e2e_phase3 --test e2e_phase4 --test e2e_phase5 --test e2e_phase6
```

---

## Tech Stack & Architecture

- **Backend Framework**: [laravel-rust](https://crates.io/crates/laravel-rust) (`0.1.5`) + [Axum](https://github.com/tokio-rs/axum) + [Tokio](https://tokio.rs)
- **Templating & UI**: MiniJinja templates + [Tailwind CSS v4](https://tailwindcss.com) + [Vite](https://vite.dev) + TomSelect
- **Database**: PostgreSQL (production) / SQLite (local dev & E2E tests) via SQLx migrations
- **Cache & Sessions**: Redis (production) / Cookie or Memory (local dev)
- **Containerization & CI**: Multi-stage Alpine `Dockerfile`, GitHub Actions (`Rust CI` + `Build & Push Docker Image` to `ghcr.io`)

---

## License

This project is open-sourced software licensed under the [MIT license](LICENSE).
