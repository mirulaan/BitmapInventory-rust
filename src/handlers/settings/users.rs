use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::auth::Authenticated;
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::time::{Dates, ToSpan};
use laravel::validation::InvalidInput;
use rand::Rng;

use crate::handlers::view_context::build_view_context;
use crate::models::{User, UserRole};

#[laravel::input]
struct CreateUserInput {
    name: String,
    username: String,
    email: String,
    role: String,
    password: String,
    #[serde(default)]
    is_active: Option<String>,
}

#[laravel::input]
struct UpdateUserInput {
    name: String,
    username: String,
    email: String,
    role: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    password_confirmation: Option<String>,
    #[serde(default)]
    is_active: Option<String>,
}

fn valid_role(role: &str) -> bool {
    matches!(role, "admin" | "warehouse" | "engineer" | "viewer")
}

fn valid_username(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 50
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn parse_bool_flag(val: Option<&str>, default: bool) -> bool {
    match val {
        Some("1" | "true" | "on" | "yes") => true,
        Some("0" | "false" | "off" | "no") => false,
        _ => default,
    }
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let role_filter = q.get("role").cloned().unwrap_or_default();
    let status_filter = q.get("status").cloned().unwrap_or_default();

    let all = User::query().order_by(User::name.asc()).get().await?;
    let total = all.len();
    let active = all.iter().filter(|u| u.is_active).count();
    let inactive = total - active;
    let admins = all.iter().filter(|u| u.role == UserRole::Admin).count();

    let users: Vec<_> = all
        .into_iter()
        .filter(|u| role_filter.is_empty() || u.role.as_str() == role_filter)
        .filter(|u| match status_filter.as_str() {
            "active" => u.is_active,
            "inactive" => !u.is_active,
            _ => true,
        })
        .filter(|u| {
            search.is_empty()
                || u.name.to_lowercase().contains(&search)
                || u.username
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || u.email.to_lowercase().contains(&search)
        })
        .collect();

    let stats = serde_json::json!({
        "total": total,
        "active": active,
        "inactive": inactive,
        "admins": admins,
    });
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "users": users,
            "stats": stats,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "settings.users.index").await;
    Ok(laravel::view::view(
        "settings.users.index",
        serde_json::json!({
            "ctx": ctx,
            "users": users,
            "stats": stats,
            "filters": { "search": search_raw, "role": role_filter, "status": status_filter },
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "mode": "create" })).into_response());
    }
    let ctx = build_view_context(&request, "settings.users.create").await;
    Ok(
        laravel::view::view("settings.users.create", serde_json::json!({ "ctx": ctx }))
            .into_response(),
    )
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: CreateUserInput = request.parse()?;
    let name = input.name.trim().to_string();
    let username = input.username.trim().to_lowercase();
    let email = input.email.trim().to_lowercase();
    let role = input.role.trim().to_string();

    let mut errs = InvalidInput::new();
    if name.is_empty() {
        errs.add("name", "Name is required.");
    }
    if !valid_username(&username) {
        errs.add(
            "username",
            "Username must be alphanumeric with dashes/underscores.",
        );
    }
    if email.is_empty() || !email.contains('@') {
        errs.add("email", "Valid email is required.");
    }
    if !valid_role(&role) {
        errs.add("role", "Invalid role.");
    }
    if input.password.chars().count() < 6 {
        errs.add("password", "Password must be at least 6 characters.");
    }
    if !errs.is_empty() {
        return Ok(Redirect::to("/settings/users/create")
            .with_input(&request)
            .with_errors(errs));
    }

    let dup_user = db::query!("SELECT id FROM users WHERE username = {username} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup_user {
        return Ok(Redirect::to("/settings/users/create")
            .with_input(&request)
            .with_errors(
                InvalidInput::new().with("username", "The username has already been taken."),
            ));
    }

    let dup_email = db::query!("SELECT id FROM users WHERE email = {email} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup_email {
        return Ok(Redirect::to("/settings/users/create")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("email", "The email has already been taken.")));
    }

    let hash = laravel::hash::make(&input.password).await?;
    let hash_str = hash.as_str();
    let is_active = parse_bool_flag(input.is_active.as_deref(), true);
    let now = laravel::now();

    db::query!(
        "INSERT INTO users (name, username, email, role, password, is_active, created_at, updated_at)
         VALUES ({name}, {username}, {email}, {role}, {hash_str}, {is_active}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/settings/users").with(
        "success",
        format!("User account '{username}' created successfully."),
    ))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let user = User::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(user).into_response());
    }
    let ctx = build_view_context(&request, "settings.users.edit").await;
    Ok(laravel::view::view(
        "settings.users.edit",
        serde_json::json!({ "ctx": ctx, "user": user }),
    )
    .into_response())
}

pub async fn update(
    Authenticated(actor): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let target = User::find_or_fail(id).await?;
    let input: UpdateUserInput = request.parse()?;
    let name = input.name.trim().to_string();
    let username = input.username.trim().to_lowercase();
    let email = input.email.trim().to_lowercase();
    let role = input.role.trim().to_string();
    let is_active = parse_bool_flag(input.is_active.as_deref(), target.is_active);

    if actor.id == id && !is_active {
        return Ok(Redirect::to(format!("/settings/users/{id}/edit"))
            .with("error", "You cannot deactivate your own account."));
    }

    let mut errs = InvalidInput::new();
    if name.is_empty() {
        errs.add("name", "Name is required.");
    }
    if !valid_username(&username) {
        errs.add("username", "Invalid username.");
    }
    if email.is_empty() || !email.contains('@') {
        errs.add("email", "Valid email is required.");
    }
    if !valid_role(&role) {
        errs.add("role", "Invalid role.");
    }
    if let Some(ref pwd) = input.password
        && !pwd.is_empty()
    {
        if pwd.chars().count() < 6 {
            errs.add("password", "Password must be at least 6 characters.");
        } else if let Some(ref conf) = input.password_confirmation
            && conf != pwd
        {
            errs.add("password", "Password confirmation does not match.");
        }
    }
    if !errs.is_empty() {
        return Ok(Redirect::to(format!("/settings/users/{id}/edit"))
            .with_input(&request)
            .with_errors(errs));
    }

    let dup_user =
        db::query!("SELECT id FROM users WHERE username = {username} AND id != {id} LIMIT 1")
            .select_one()
            .await?
            .is_some();
    if dup_user {
        return Ok(Redirect::to(format!("/settings/users/{id}/edit"))
            .with_input(&request)
            .with_errors(
                InvalidInput::new().with("username", "The username has already been taken."),
            ));
    }

    let dup_email = db::query!("SELECT id FROM users WHERE email = {email} AND id != {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup_email {
        return Ok(Redirect::to(format!("/settings/users/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("email", "The email has already been taken.")));
    }

    let now = laravel::now();
    if let Some(ref pwd) = input.password
        && !pwd.is_empty()
    {
        let hash = laravel::hash::make(pwd).await?;
        let hash_str = hash.as_str();
        db::query!(
            "UPDATE users SET name = {name}, username = {username}, email = {email}, role = {role}, is_active = {is_active}, password = {hash_str}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;
    } else {
        db::query!(
            "UPDATE users SET name = {name}, username = {username}, email = {email}, role = {role}, is_active = {is_active}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;
    }

    Ok(Redirect::to("/settings/users").with(
        "success",
        format!("User account '{username}' updated successfully."),
    ))
}

pub async fn destroy(
    Authenticated(actor): Authenticated<User>,
    Path(id): Path<i64>,
) -> laravel::Result<Redirect> {
    if actor.id == id {
        return Ok(
            Redirect::to("/settings/users").with("error", "You cannot delete your own account.")
        );
    }
    let user = User::find_or_fail(id).await?;
    let uname = user.username.unwrap_or(user.name);
    db::query!("DELETE FROM users WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/settings/users")
        .with("success", format!("User account '{uname}' was deleted.")))
}

pub async fn toggle_status(
    Authenticated(actor): Authenticated<User>,
    Path(id): Path<i64>,
) -> laravel::Result<Redirect> {
    if actor.id == id {
        return Ok(Redirect::to("/settings/users")
            .with("error", "You cannot deactivate your own account."));
    }
    let user = User::find_or_fail(id).await?;
    let next_active = !user.is_active;
    let now = laravel::now();
    db::query!("UPDATE users SET is_active = {next_active}, updated_at = {now} WHERE id = {id}")
        .update()
        .await?;

    let status_text = if next_active {
        "activated"
    } else {
        "deactivated"
    };
    let uname = user.username.unwrap_or(user.name);
    Ok(Redirect::to("/settings/users")
        .with("success", format!("User '{uname}' has been {status_text}.")))
}

pub async fn generate_reset_code(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let user = User::find_or_fail(id).await?;
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let code: String = {
        let mut rng = rand::rng();
        (0..8)
            .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char)
            .collect()
    };
    let expires: laravel::time::Timestamp = laravel::now().plus(24.hours()).into();
    let now = laravel::now();

    db::query!(
        "UPDATE users SET password_reset_code = {code}, password_reset_code_expires_at = {expires}, updated_at = {now} WHERE id = {id}"
    )
    .update()
    .await?;

    let uname = user.username.unwrap_or(user.name);
    Ok(Redirect::to("/settings/users").with(
        "success",
        format!(
            "Reset code generated for '{uname}': {code} (Valid for 1-time use within 24 hours)."
        ),
    ))
}

pub async fn revoke_reset_code(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let user = User::find_or_fail(id).await?;
    let now = laravel::now();
    db::query!(
        "UPDATE users SET password_reset_code = NULL, password_reset_code_expires_at = NULL, updated_at = {now} WHERE id = {id}"
    )
    .update()
    .await?;

    let uname = user.username.unwrap_or(user.name);
    Ok(Redirect::to("/settings/users").with(
        "success",
        format!("Reset code for '{uname}' has been revoked."),
    ))
}
