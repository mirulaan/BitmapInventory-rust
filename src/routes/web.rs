use laravel::http::middleware::{LimitUploads, Throttle};
use laravel::rate_limit::Limit;
use laravel::routing::Router;

use crate::handlers::{
    auth, dashboard, inventory, products, purchase_orders, settings, stock_counts,
};
use crate::middleware::RequireRole;
use crate::models::UserRole;

const ROLE_ADMIN_WAREHOUSE: &[UserRole] = &[UserRole::Admin, UserRole::Warehouse];
const ROLE_FIELD_OPS: &[UserRole] = &[UserRole::Admin, UserRole::Warehouse, UserRole::Engineer];
const ROLE_ADMIN_ONLY: &[UserRole] = &[UserRole::Admin];

async fn health_up() -> &'static str {
    "OK"
}

pub fn register(route: &mut Router) {
    // Health & Root Redirect
    route.get("/up", health_up);
    route.redirect("/", "/dashboard");

    // Guest Authentication Routes
    route.get("/login", auth::show_login);
    route
        .post("/login", auth::login)
        .middleware(Throttle::new(Limit::per_minute(5)));
    route.get("/reset-password", auth::show_reset_password);
    route
        .post("/reset-password", auth::reset_password_with_code)
        .middleware(Throttle::new(Limit::per_minute(5)));

    // Authenticated Routes (all active roles)
    route.middleware(RequireRole::any()).group(|route| {
        route.post("/logout", auth::logout);
        route.get("/dashboard", dashboard::index);

        // Inventory Overview & Product Detail
        route.prefix("/inventory").group(|route| {
            route.get("/", inventory::index);
            route.get("/product/{product}", inventory::show_product);

            // Stock In, Item Edit, Transfer, Decommission (admin, warehouse)
            route
                .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
                .group(|route| {
                    route.get("/create", inventory::create);
                    route.post("/", inventory::store);
                    route.get("/{item}/edit", inventory::edit);
                    route.put("/{item}", inventory::update);
                    route.post("/{item}/update", inventory::update);

                    route.get("/{item}/transfer", inventory::transfer_form);
                    route.post("/{item}/transfer", inventory::process_transfer);

                    route.get("/{item}/decommission", inventory::decommission_form);
                    route.post("/{item}/decommission", inventory::process_decommission);
                });

            // Lifecycle & Field Operations (admin, warehouse, engineer)
            route
                .middleware(RequireRole::roles(ROLE_FIELD_OPS))
                .group(|route| {
                    route.get("/{item}/loan", inventory::loan_form);
                    route.post("/{item}/loan", inventory::process_loan);

                    route.get("/{item}/return", inventory::return_form);
                    route.post("/{item}/return", inventory::process_return);
                    route.post("/{item}/extend", inventory::process_extend);
                    route.post("/{item}/issue-bulk", inventory::process_issue_bulk);

                    route.get("/{item}/convert", inventory::convert_form);
                    route.post("/{item}/convert", inventory::process_convert);

                    route.get("/{item}/sell", inventory::sell_form);
                    route.post("/{item}/sell", inventory::process_sell);

                    route.get("/{item}/reserve", inventory::reserve_form);
                    route.post("/{item}/reserve", inventory::process_reserve);
                    route.post("/{item}/release", inventory::process_release_reservation);

                    route.get("/{item}/rma", inventory::rma_form);
                    route.post("/{item}/rma", inventory::process_rma);
                    route.get("/{item}/rma/return", inventory::return_rma_form);
                    route.post("/{item}/rma/return", inventory::process_return_rma);
                });
        });

        // Valuation & Cost Accounting
        route.get("/valuation", inventory::valuation);
        route.get("/valuation/export", inventory::export_valuation_csv);

        // Purchase Orders (static /create before /{purchaseOrder})
        route.get("/purchase-orders", purchase_orders::index);
        route
            .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
            .group(|route| {
                route.get("/purchase-orders/create", purchase_orders::create);
                route.post("/purchase-orders", purchase_orders::store);
                route.post(
                    "/purchase-orders/auto-draft",
                    purchase_orders::auto_draft_from_low_stock,
                );
                route.post(
                    "/purchase-orders/{purchaseOrder}/status",
                    purchase_orders::update_status,
                );
                route.post(
                    "/purchase-orders/{purchaseOrder}/receive",
                    purchase_orders::receive,
                );
            });
        route.get("/purchase-orders/{purchaseOrder}", purchase_orders::show);

        // Cycle Counts (static /create before /{stockCount})
        route.get("/stock-counts", stock_counts::index);
        route
            .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
            .group(|route| {
                route.get("/stock-counts/create", stock_counts::create);
                route.post("/stock-counts", stock_counts::store);
                route.post("/stock-counts/{stockCount}/scan", stock_counts::scan);
                route.post(
                    "/stock-counts/{stockCount}/reconcile",
                    stock_counts::reconcile,
                );
            });
        route.get("/stock-counts/{stockCount}", stock_counts::show);

        // Audit & Ledger Trail
        route.get("/audit", inventory::audit);
        route.get("/audit/export", inventory::export_audit_csv);

        // Product Catalog
        route.get("/products", products::index);
        route
            .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
            .group(|route| {
                route.get("/products/create", products::create);
                route
                    .post("/products", products::store)
                    .middleware(LimitUploads::megabytes(32));
                route.get("/products/{product}/edit", products::edit);
                route
                    .put("/products/{product}", products::update)
                    .middleware(LimitUploads::megabytes(32));
                route
                    .post("/products/{product}/update", products::update)
                    .middleware(LimitUploads::megabytes(32));
                route.delete("/products/{product}", products::destroy);
                route.post("/products/{product}/delete", products::destroy);
            });

        // Settings & Master Data
        route.prefix("/settings").group(|route| {
            // Settings Hub & Role Visibility Matrix (Admin only)
            route
                .middleware(RequireRole::roles(ROLE_ADMIN_ONLY))
                .group(|route| {
                    route.get("/", settings::overview::index);
                    route.post("/permissions", settings::overview::update_permissions);
                    route.post("/demo-accounts", settings::overview::toggle_demo_accounts);
                });

            // Categories
            route
                .middleware(settings::overview::RequireSettingsOption::new("categories"))
                .group(|route| {
                    route.get("/categories", settings::categories::index);
                    route
                        .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
                        .group(|route| {
                            route.post("/categories", settings::categories::store);
                            route.get("/categories/{category}/edit", settings::categories::edit);
                            route.put("/categories/{category}", settings::categories::update);
                            route.post(
                                "/categories/{category}/update",
                                settings::categories::update,
                            );
                            route.delete("/categories/{category}", settings::categories::destroy);
                            route.post(
                                "/categories/{category}/delete",
                                settings::categories::destroy,
                            );
                        });
                });

            // Brands
            route
                .middleware(settings::overview::RequireSettingsOption::new("brands"))
                .group(|route| {
                    route.get("/brands", settings::brands::index);
                    route
                        .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
                        .group(|route| {
                            route.post("/brands", settings::brands::store);
                            route.get("/brands/{brand}/edit", settings::brands::edit);
                            route.put("/brands/{brand}", settings::brands::update);
                            route.post("/brands/{brand}/update", settings::brands::update);
                            route.delete("/brands/{brand}", settings::brands::destroy);
                            route.post("/brands/{brand}/delete", settings::brands::destroy);
                        });
                });

            // Locations
            route
                .middleware(settings::overview::RequireSettingsOption::new("locations"))
                .group(|route| {
                    route.get("/locations", settings::locations::index);
                    route
                        .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
                        .group(|route| {
                            route.get("/locations/create", settings::locations::create);
                            route.post("/locations", settings::locations::store);
                            route.get("/locations/{location}/edit", settings::locations::edit);
                            route.put("/locations/{location}", settings::locations::update);
                            route.post("/locations/{location}/update", settings::locations::update);
                            route.delete("/locations/{location}", settings::locations::destroy);
                            route
                                .post("/locations/{location}/delete", settings::locations::destroy);
                        });
                });

            // Clients (admin, warehouse, engineer)
            route
                .middleware(settings::overview::RequireSettingsOption::new("clients"))
                .group(|route| {
                    route.get("/clients", settings::clients::index);
                    route
                        .middleware(RequireRole::roles(ROLE_FIELD_OPS))
                        .group(|route| {
                            route.get("/clients/create", settings::clients::create);
                            route.post("/clients", settings::clients::store);
                            route.get("/clients/{client}/edit", settings::clients::edit);
                            route.put("/clients/{client}", settings::clients::update);
                            route.post("/clients/{client}/update", settings::clients::update);
                            route.delete("/clients/{client}", settings::clients::destroy);
                            route.post("/clients/{client}/delete", settings::clients::destroy);
                        });
                });

            // Suppliers
            route
                .middleware(settings::overview::RequireSettingsOption::new("suppliers"))
                .group(|route| {
                    route.get("/suppliers", settings::suppliers::index);
                    route
                        .middleware(RequireRole::roles(ROLE_ADMIN_WAREHOUSE))
                        .group(|route| {
                            route.post("/suppliers", settings::suppliers::store);
                            route.get("/suppliers/{supplier}/edit", settings::suppliers::edit);
                            route.put("/suppliers/{supplier}", settings::suppliers::update);
                            route.post("/suppliers/{supplier}/update", settings::suppliers::update);
                            route.delete("/suppliers/{supplier}", settings::suppliers::destroy);
                            route
                                .post("/suppliers/{supplier}/delete", settings::suppliers::destroy);
                        });
                });

            // User Accounts & Password Reset Codes (Super Admin only)
            route
                .middleware(RequireRole::roles(ROLE_ADMIN_ONLY))
                .group(|route| {
                    route.get("/users", settings::users::index);
                    route.get("/users/create", settings::users::create);
                    route.post("/users", settings::users::store);
                    route.get("/users/{user}/edit", settings::users::edit);
                    route.put("/users/{user}", settings::users::update);
                    route.post("/users/{user}/update", settings::users::update);
                    route.delete("/users/{user}", settings::users::destroy);
                    route.post("/users/{user}/delete", settings::users::destroy);
                    route.post(
                        "/users/{user}/generate-reset-code",
                        settings::users::generate_reset_code,
                    );
                    route.post(
                        "/users/{user}/revoke-reset-code",
                        settings::users::revoke_reset_code,
                    );
                    route.post(
                        "/users/{user}/toggle-status",
                        settings::users::toggle_status,
                    );
                });
        });

        // Backward-compatible redirects
        route.redirect("/locations", "/settings/locations");
        route.redirect("/clients", "/settings/clients");
        route.redirect("/suppliers", "/settings/suppliers");
        route.redirect("/users", "/settings/users");
        route.redirect("/brands", "/settings/brands");
    });
}
