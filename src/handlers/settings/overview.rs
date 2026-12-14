use laravel::db;
use laravel::http::{IntoResponse, Middleware, Next, Redirect, Request, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::handlers::view_context::build_view_context;
use crate::models::User;

const SETTINGS_KEY: &str = "settings_visibility";
const DEMO_KEY: &str = "demo_accounts_enabled";
pub const DEMO_USERNAMES: [&str; 4] = [
    "demo_admin",
    "demo_warehouse",
    "demo_engineer",
    "demo_viewer",
];

#[must_use]
pub fn is_demo_username(username: &str) -> bool {
    DEMO_USERNAMES.contains(&username)
}

pub async fn is_demo_accounts_enabled() -> bool {
    let row = match db::query!("SELECT value FROM app_settings WHERE key = {DEMO_KEY} LIMIT 1")
        .select_one()
        .await
    {
        Ok(Some(r)) => r,
        // Fail closed: demo accounts are only usable when explicitly enabled.
        _ => return false,
    };
    matches!(
        row.try_get::<String>("value").ok().as_deref(),
        Some("true" | "1" | "on")
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsVisibility {
    pub categories: Vec<String>,
    pub brands: Vec<String>,
    pub locations: Vec<String>,
    pub clients: Vec<String>,
    pub suppliers: Vec<String>,
}

impl Default for SettingsVisibility {
    fn default() -> Self {
        let all = vec![
            "admin".to_string(),
            "warehouse".to_string(),
            "engineer".to_string(),
            "viewer".to_string(),
        ];
        Self {
            categories: all.clone(),
            brands: all.clone(),
            locations: all.clone(),
            clients: all.clone(),
            suppliers: all,
        }
    }
}

impl SettingsVisibility {
    #[must_use]
    pub fn can_access(&self, option: &str, role: &str) -> bool {
        if role == "admin" {
            return true;
        }
        let allowed = match option {
            "categories" => &self.categories,
            "brands" => &self.brands,
            "locations" => &self.locations,
            "clients" => &self.clients,
            "suppliers" => &self.suppliers,
            _ => return false,
        };
        allowed.iter().any(|r| r == role)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsAccessView {
    pub categories: bool,
    pub brands: bool,
    pub locations: bool,
    pub clients: bool,
    pub suppliers: bool,
    pub users: bool,
    pub any_master_data: bool,
}

impl SettingsVisibility {
    #[must_use]
    pub fn for_role(&self, role: Option<&str>) -> SettingsAccessView {
        let Some(r) = role else {
            return SettingsAccessView {
                categories: false,
                brands: false,
                locations: false,
                clients: false,
                suppliers: false,
                users: false,
                any_master_data: false,
            };
        };
        let categories = self.can_access("categories", r);
        let brands = self.can_access("brands", r);
        let locations = self.can_access("locations", r);
        let clients = self.can_access("clients", r);
        let suppliers = self.can_access("suppliers", r);
        let users = r == "admin";
        let any_master_data = categories || brands || locations || clients || suppliers || users;
        SettingsAccessView {
            categories,
            brands,
            locations,
            clients,
            suppliers,
            users,
            any_master_data,
        }
    }
}

pub async fn load_settings_visibility() -> SettingsVisibility {
    let row = match db::query!("SELECT value FROM app_settings WHERE key = {SETTINGS_KEY} LIMIT 1")
        .select_one()
        .await
    {
        Ok(Some(r)) => r,
        _ => return SettingsVisibility::default(),
    };

    match row.try_get::<String>("value") {
        Ok(json_str) => serde_json::from_str(&json_str).unwrap_or_default(),
        Err(_) => SettingsVisibility::default(),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RequireSettingsOption {
    option: &'static str,
}

impl RequireSettingsOption {
    #[must_use]
    pub const fn new(option: &'static str) -> Self {
        Self { option }
    }
}

impl Middleware for RequireSettingsOption {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(user) = request.user::<User>().await? else {
            laravel::abort!(403, "Unauthorized access.");
        };

        let vis = load_settings_visibility().await;
        if !vis.can_access(self.option, user.role.as_str()) {
            laravel::abort!(
                403,
                "Unauthorized access: This settings option is hidden for your user level."
            );
        }

        Ok(next.run(request).await)
    }
}

pub async fn index(request: Request) -> laravel::Result<Response> {
    let vis = load_settings_visibility().await;
    let demo_enabled = is_demo_accounts_enabled().await;

    let counts_row = db::query!(
        "SELECT
            (SELECT COUNT(*) FROM categories) AS categories_cnt,
            (SELECT COUNT(*) FROM brands) AS brands_cnt,
            (SELECT COUNT(*) FROM locations WHERE deleted_at IS NULL) AS locations_cnt,
            (SELECT COUNT(*) FROM clients) AS clients_cnt,
            (SELECT COUNT(*) FROM suppliers) AS suppliers_cnt,
            (SELECT COUNT(*) FROM users) AS users_cnt"
    )
    .select_one()
    .await?;

    let (categories_cnt, brands_cnt, locations_cnt, clients_cnt, suppliers_cnt, users_cnt) =
        if let Some(r) = counts_row {
            (
                r.try_get::<i64>("categories_cnt").unwrap_or(0),
                r.try_get::<i64>("brands_cnt").unwrap_or(0),
                r.try_get::<i64>("locations_cnt").unwrap_or(0),
                r.try_get::<i64>("clients_cnt").unwrap_or(0),
                r.try_get::<i64>("suppliers_cnt").unwrap_or(0),
                r.try_get::<i64>("users_cnt").unwrap_or(0),
            )
        } else {
            (0, 0, 0, 0, 0, 0)
        };

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "visibility": vis,
            "demo_enabled": demo_enabled,
            "counts": {
                "categories": categories_cnt,
                "brands": brands_cnt,
                "locations": locations_cnt,
                "clients": clients_cnt,
                "suppliers": suppliers_cnt,
                "users": users_cnt,
            }
        }))
        .into_response());
    }

    let ctx = build_view_context(&request, "settings.index").await;
    Ok(laravel::view::view(
        "settings.index",
        serde_json::json!({
            "ctx": ctx,
            "visibility": vis,
            "demo_enabled": demo_enabled,
            "counts": {
                "categories": categories_cnt,
                "brands": brands_cnt,
                "locations": locations_cnt,
                "clients": clients_cnt,
                "suppliers": suppliers_cnt,
                "users": users_cnt,
            }
        }),
    )
    .into_response())
}

fn collect_roles(form: &HashMap<String, String>, prefix: &str) -> Vec<String> {
    let mut out = vec!["admin".to_string()];
    for role in ["warehouse", "engineer", "viewer"] {
        let key = format!("{prefix}_{role}");
        if form
            .get(&key)
            .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "on"))
        {
            out.push(role.to_string());
        }
    }
    out
}

pub async fn update_permissions(request: Request) -> laravel::Result<Redirect> {
    let form: HashMap<String, String> = request.parse().unwrap_or_default();
    let vis = SettingsVisibility {
        categories: collect_roles(&form, "categories"),
        brands: collect_roles(&form, "brands"),
        locations: collect_roles(&form, "locations"),
        clients: collect_roles(&form, "clients"),
        suppliers: collect_roles(&form, "suppliers"),
    };

    let json_val = serde_json::to_string(&vis).map_err(|e| laravel::Error::msg(e.to_string()))?;
    let now = laravel::now();

    let exists = db::query!("SELECT key FROM app_settings WHERE key = {SETTINGS_KEY} LIMIT 1")
        .select_one()
        .await?
        .is_some();

    if exists {
        db::query!(
            "UPDATE app_settings SET value = {json_val}, updated_at = {now} WHERE key = {SETTINGS_KEY}"
        )
        .update()
        .await?;
    } else {
        db::query!(
            "INSERT INTO app_settings (key, value, updated_at) VALUES ({SETTINGS_KEY}, {json_val}, {now})"
        )
        .insert()
        .await?;
    }

    Ok(Redirect::to("/settings").with(
        "success",
        "Settings visibility permissions updated successfully.",
    ))
}

pub async fn toggle_demo_accounts(_request: Request) -> laravel::Result<Redirect> {
    let next_enabled = !is_demo_accounts_enabled().await;
    let val = if next_enabled { "true" } else { "false" };
    let now = laravel::now();

    let exists = db::query!("SELECT key FROM app_settings WHERE key = {DEMO_KEY} LIMIT 1")
        .select_one()
        .await?
        .is_some();

    if exists {
        db::query!(
            "UPDATE app_settings SET value = {val}, updated_at = {now} WHERE key = {DEMO_KEY}"
        )
        .update()
        .await?;
    } else {
        db::query!(
            "INSERT INTO app_settings (key, value, updated_at) VALUES ({DEMO_KEY}, {val}, {now})"
        )
        .insert()
        .await?;
    }

    db::query!(
        "UPDATE users SET is_active = {next_enabled}, updated_at = {now}
         WHERE username IN ('demo_admin', 'demo_warehouse', 'demo_engineer', 'demo_viewer')"
    )
    .update()
    .await?;

    let msg = if next_enabled {
        "Demo accounts enabled and visible on the login page."
    } else {
        "Demo accounts disabled and hidden from the login page."
    };
    Ok(Redirect::to("/settings").with("success", msg))
}
