use laravel::http::Request;
use serde::Serialize;

use crate::handlers::settings::overview::{SettingsAccessView, load_settings_visibility};
use crate::models::User;

#[derive(Debug, Clone, Serialize)]
pub struct AuthUserView {
    pub id: i64,
    pub name: String,
    pub username: String,
    pub role: String,
    pub role_title: String,
    pub initial: String,
    pub is_admin: bool,
    pub can_warehouse: bool,
    pub can_field_ops: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlashMessages {
    pub success: Option<String>,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub info: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewContext {
    pub auth_user: Option<AuthUserView>,
    pub current_route: String,
    pub current_query: String,
    pub csrf_token: String,
    pub flash: FlashMessages,
    pub db_driver: String,
    pub settings_access: SettingsAccessView,
}

pub async fn build_view_context(request: &Request, current_route: &str) -> ViewContext {
    let auth_user = if let Some(user) = request.user::<User>().await.ok().flatten() {
        let role = user.role.as_str().to_string();
        let role_title = match role.as_str() {
            "admin" => "Admin",
            "warehouse" => "Warehouse",
            "engineer" => "Engineer",
            "viewer" => "Viewer",
            _ => role.as_str(),
        }
        .to_string();
        let initial = user
            .name
            .chars()
            .next()
            .unwrap_or('U')
            .to_uppercase()
            .to_string();

        Some(AuthUserView {
            id: user.id,
            name: user.name,
            username: user.username.unwrap_or_default(),
            is_admin: role == "admin",
            can_warehouse: matches!(role.as_str(), "admin" | "warehouse"),
            can_field_ops: matches!(role.as_str(), "admin" | "warehouse" | "engineer"),
            role,
            role_title,
            initial,
        })
    } else {
        None
    };

    let (csrf_token, flash) = match request.session() {
        Ok(session) => (
            session.token(),
            FlashMessages {
                success: session.get::<String>("success"),
                error: session.get::<String>("error"),
                warning: session.get::<String>("warning"),
                info: session.get::<String>("info"),
                status: session.get::<String>("status"),
            },
        ),
        Err(_) => (
            String::new(),
            FlashMessages {
                success: None,
                error: None,
                warning: None,
                info: None,
                status: None,
            },
        ),
    };

    let current_query = request.uri().query().unwrap_or_default().to_string();
    let db_driver = match std::env::var("DB_CONNECTION").as_deref() {
        Ok("pgsql") | Ok("postgres") => "PostgreSQL Live".to_string(),
        _ => "SQLite Live".to_string(),
    };

    let vis = load_settings_visibility().await;
    let settings_access = vis.for_role(auth_user.as_ref().map(|u| u.role.as_str()));

    ViewContext {
        auth_user,
        current_route: current_route.to_string(),
        current_query,
        csrf_token,
        flash,
        db_driver,
        settings_access,
    }
}

pub fn route_matches(current_route: &str, pattern: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        current_route.starts_with(prefix)
    } else {
        current_route == pattern
    }
}

pub fn format_number(val: f64, decimals: usize) -> String {
    let fixed = format!("{val:.decimals$}");
    let (int_part, frac_part) = match fixed.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (fixed.as_str(), None),
    };
    let (sign, digits) = if let Some(rest) = int_part.strip_prefix('-') {
        ("-", rest)
    } else {
        ("", int_part)
    };
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    let grouped: String = out.chars().rev().collect();
    match frac_part {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

pub fn named_route(name: &str, id: Option<i64>) -> String {
    let id = id.unwrap_or(0);
    match name {
        "health.up" => "/up".to_string(),
        "login" => "/login".to_string(),
        "login.post" => "/login".to_string(),
        "password.reset.form" => "/reset-password".to_string(),
        "password.reset.submit" => "/reset-password".to_string(),
        "logout" => "/logout".to_string(),
        "dashboard" => "/dashboard".to_string(),
        "inventory.index" => "/inventory".to_string(),
        "inventory.product" => format!("/inventory/product/{id}"),
        "inventory.create" => "/inventory/create".to_string(),
        "inventory.store" => "/inventory".to_string(),
        "inventory.edit" => format!("/inventory/{id}/edit"),
        "inventory.update" => format!("/inventory/{id}"),
        "inventory.update_post" => format!("/inventory/{id}/update"),
        "inventory.transfer" => format!("/inventory/{id}/transfer"),
        "inventory.transfer.post" => format!("/inventory/{id}/transfer"),
        "inventory.decommission" => format!("/inventory/{id}/decommission"),
        "inventory.decommission.post" => format!("/inventory/{id}/decommission"),
        "inventory.loan" => format!("/inventory/{id}/loan"),
        "inventory.loan.post" => format!("/inventory/{id}/loan"),
        "inventory.return" => format!("/inventory/{id}/return"),
        "inventory.return.post" => format!("/inventory/{id}/return"),
        "inventory.extend.post" => format!("/inventory/{id}/extend"),
        "inventory.issue_bulk" => format!("/inventory/{id}/issue-bulk"),
        "inventory.convert" => format!("/inventory/{id}/convert"),
        "inventory.convert.post" => format!("/inventory/{id}/convert"),
        "inventory.sell" => format!("/inventory/{id}/sell"),
        "inventory.sell.post" => format!("/inventory/{id}/sell"),
        "inventory.reserve" => format!("/inventory/{id}/reserve"),
        "inventory.reserve.post" => format!("/inventory/{id}/reserve"),
        "inventory.release" => format!("/inventory/{id}/release"),
        "inventory.rma" => format!("/inventory/{id}/rma"),
        "inventory.rma.post" => format!("/inventory/{id}/rma"),
        "inventory.return_rma" => format!("/inventory/{id}/rma/return"),
        "inventory.return_rma.post" => format!("/inventory/{id}/rma/return"),
        "valuation.index" => "/valuation".to_string(),
        "valuation.export" => "/valuation/export".to_string(),
        "audit.index" => "/audit".to_string(),
        "audit.export" => "/audit/export".to_string(),
        "purchase-orders.index" => "/purchase-orders".to_string(),
        "purchase-orders.create" => "/purchase-orders/create".to_string(),
        "purchase-orders.store" => "/purchase-orders".to_string(),
        "purchase-orders.auto-draft" => "/purchase-orders/auto-draft".to_string(),
        "purchase-orders.status" => format!("/purchase-orders/{id}/status"),
        "purchase-orders.receive" => format!("/purchase-orders/{id}/receive"),
        "purchase-orders.show" => format!("/purchase-orders/{id}"),
        "stock-counts.index" => "/stock-counts".to_string(),
        "stock-counts.create" => "/stock-counts/create".to_string(),
        "stock-counts.store" => "/stock-counts".to_string(),
        "stock-counts.scan" => format!("/stock-counts/{id}/scan"),
        "stock-counts.reconcile" => format!("/stock-counts/{id}/reconcile"),
        "stock-counts.show" => format!("/stock-counts/{id}"),
        "products.index" => "/products".to_string(),
        "products.create" => "/products/create".to_string(),
        "products.store" => "/products".to_string(),
        "products.edit" => format!("/products/{id}/edit"),
        "products.update" => format!("/products/{id}"),
        "products.update_post" => format!("/products/{id}/update"),
        "products.destroy" => format!("/products/{id}"),
        "products.destroy_post" => format!("/products/{id}/delete"),
        "settings.index" => "/settings".to_string(),
        "settings.permissions.update" => "/settings/permissions".to_string(),
        "settings.demo_accounts.toggle" => "/settings/demo-accounts".to_string(),
        "settings.categories.index" => "/settings/categories".to_string(),
        "settings.categories.store" => "/settings/categories".to_string(),
        "settings.categories.edit" => format!("/settings/categories/{id}/edit"),
        "settings.categories.update_post" => format!("/settings/categories/{id}/update"),
        "settings.categories.destroy_post" => format!("/settings/categories/{id}/delete"),
        "settings.brands.index" => "/settings/brands".to_string(),
        "settings.brands.store" => "/settings/brands".to_string(),
        "settings.brands.edit" => format!("/settings/brands/{id}/edit"),
        "settings.brands.update_post" => format!("/settings/brands/{id}/update"),
        "settings.brands.destroy_post" => format!("/settings/brands/{id}/delete"),
        "settings.locations.index" => "/settings/locations".to_string(),
        "settings.locations.create" => "/settings/locations/create".to_string(),
        "settings.locations.store" => "/settings/locations".to_string(),
        "settings.locations.edit" => format!("/settings/locations/{id}/edit"),
        "settings.locations.update_post" => format!("/settings/locations/{id}/update"),
        "settings.locations.destroy_post" => format!("/settings/locations/{id}/delete"),
        "settings.clients.index" => "/settings/clients".to_string(),
        "settings.clients.create" => "/settings/clients/create".to_string(),
        "settings.clients.store" => "/settings/clients".to_string(),
        "settings.clients.edit" => format!("/settings/clients/{id}/edit"),
        "settings.clients.update_post" => format!("/settings/clients/{id}/update"),
        "settings.clients.destroy_post" => format!("/settings/clients/{id}/delete"),
        "settings.suppliers.index" => "/settings/suppliers".to_string(),
        "settings.suppliers.store" => "/settings/suppliers".to_string(),
        "settings.suppliers.edit" => format!("/settings/suppliers/{id}/edit"),
        "settings.suppliers.update_post" => format!("/settings/suppliers/{id}/update"),
        "settings.suppliers.destroy_post" => format!("/settings/suppliers/{id}/delete"),
        "settings.users.index" => "/settings/users".to_string(),
        "settings.users.create" => "/settings/users/create".to_string(),
        "settings.users.store" => "/settings/users".to_string(),
        "settings.users.edit" => format!("/settings/users/{id}/edit"),
        "settings.users.update_post" => format!("/settings/users/{id}/update"),
        "settings.users.destroy_post" => format!("/settings/users/{id}/delete"),
        "settings.users.generate-reset-code" => format!("/settings/users/{id}/generate-reset-code"),
        "settings.users.revoke-reset-code" => format!("/settings/users/{id}/revoke-reset-code"),
        "settings.users.toggle-status" => format!("/settings/users/{id}/toggle-status"),
        _ => format!("/{name}"),
    }
}
