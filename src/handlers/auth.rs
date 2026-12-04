use laravel::auth::{self, Auth};
use laravel::db;
use laravel::hash::Password;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;
use subtle::ConstantTimeEq;

use crate::handlers::settings::overview::{is_demo_accounts_enabled, is_demo_username};
use crate::models::User;

#[laravel::input]
pub struct LoginInput {
    pub username: String,
    pub password: Password,
    #[serde(default)]
    pub remember: Option<String>,
}

#[laravel::input]
pub struct ResetPasswordInput {
    pub username: String,
    pub code: String,
    pub password: Password,
    #[serde(default)]
    pub password_confirmation: Option<String>,
}

#[auth::page(login)]
pub async fn show_login(auth: Auth<User>) -> laravel::Result<Response> {
    if auth.check().await? {
        return Ok(Redirect::to("/dashboard").into_response());
    }
    let demo_enabled = is_demo_accounts_enabled().await;
    Ok(laravel::view(
        "auth.login",
        serde_json::json!({ "demo_enabled": demo_enabled }),
    )
    .into_response())
}

pub async fn login(auth: Auth<User>, request: Request) -> laravel::Result<Redirect> {
    let input: LoginInput = request.parse()?;
    let username = input.username.trim();
    if username.is_empty() || input.password.as_str().is_empty() {
        return Ok(Redirect::to("/login").with_input(&request).with_errors(
            InvalidInput::new().with("username", "Username and password are required."),
        ));
    }

    if is_demo_username(username) && !is_demo_accounts_enabled().await {
        return Ok(Redirect::to("/login").with_input(&request).with_errors(
            InvalidInput::new().with(
                "username",
                "Demo accounts are currently disabled by the administrator.",
            ),
        ));
    }

    let login_id = username.to_lowercase();
    let user = if let Some(row) = db::query!(
        "SELECT id FROM users WHERE LOWER(username) = {login_id} OR LOWER(email) = {login_id} LIMIT 1"
    )
    .select_one()
    .await?
    {
        let uid: i64 = row.try_get("id")?;
        User::find(uid).await?
    } else {
        None
    };

    if let Some(ref u) = user
        && !u.is_active
    {
        return Ok(Redirect::to("/login").with_input(&request).with_errors(
            InvalidInput::new().with(
                "username",
                "This account has been deactivated. Please contact an administrator.",
            ),
        ));
    }

    let Some(user) = user else {
        return Ok(Redirect::to("/login").with_input(&request).with_errors(
            InvalidInput::new().with("username", "These credentials do not match our records."),
        ));
    };

    if !laravel::hash::check(input.password.as_str(), user.password.as_str()).await {
        return Ok(Redirect::to("/login").with_input(&request).with_errors(
            InvalidInput::new().with("username", "These credentials do not match our records."),
        ));
    }

    let remember = matches!(input.remember.as_deref(), Some("1" | "true" | "on"));
    auth.login(&user).remember(remember).await?;

    Ok(Redirect::intended(crate::handlers::dashboard::index, ()))
}

pub async fn show_reset_password(auth: Auth<User>) -> laravel::Result<Response> {
    if auth.check().await? {
        return Ok(Redirect::to("/dashboard").into_response());
    }
    Ok(laravel::view("auth.reset-password", ()).into_response())
}

pub async fn reset_password_with_code(request: Request) -> laravel::Result<Redirect> {
    let input: ResetPasswordInput = request.parse()?;
    let username = input.username.trim().to_string();
    let input_code = input.code.trim().to_uppercase();
    let new_password = input.password.as_str().to_string();

    if username.is_empty() {
        return Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("username", "The username field is required.")));
    }
    if input_code.is_empty() {
        return Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("code", "The code field is required.")));
    }
    if new_password.chars().count() < 6 {
        return Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "password",
                "The password field must be at least 6 characters.",
            )));
    }
    if input.password_confirmation.as_deref() != Some(new_password.as_str()) {
        return Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "password",
                "The password field confirmation does not match.",
            )));
    }

    let new_hash = laravel::hash::make(&new_password).await?;
    let now = laravel::now();

    enum ResetOutcome {
        Ok,
        UserNotFound,
        Inactive,
        InvalidCode,
        Expired,
    }

    let outcome = db::transaction(async |tx| {
        let user_row = db::query!(
            tx,
            "SELECT id, is_active, password_reset_code, password_reset_code_expires_at
             FROM users WHERE username = {username} LIMIT 1"
        )
        .select_one()
        .await?;

        let Some(row) = user_row else {
            return Ok(ResetOutcome::UserNotFound);
        };

        let user_id: i64 = row.try_get("id")?;
        let is_active: bool = row.try_get("is_active")?;
        if !is_active {
            return Ok(ResetOutcome::Inactive);
        }

        let saved_code: Option<String> = row.try_get("password_reset_code")?;
        let saved_upper = saved_code.unwrap_or_default().trim().to_uppercase();
        if saved_upper.is_empty()
            || saved_upper.len() != input_code.len()
            || !bool::from(saved_upper.as_bytes().ct_eq(input_code.as_bytes()))
        {
            return Ok(ResetOutcome::InvalidCode);
        }

        let expires_at: Option<laravel::time::Timestamp> =
            row.try_get("password_reset_code_expires_at")?;
        let now_ts: laravel::time::Timestamp = now.clone().into();
        if expires_at.is_none_or(|exp| exp <= now_ts) {
            return Ok(ResetOutcome::Expired);
        }

        let hash_str = new_hash.as_str();
        db::query!(
            tx,
            "UPDATE users
             SET password = {hash_str},
                 password_reset_code = NULL,
                 password_reset_code_expires_at = NULL,
                 updated_at = {now}
             WHERE id = {user_id}"
        )
        .update()
        .await?;

        Ok(ResetOutcome::Ok)
    })
    .await?;

    match outcome {
        ResetOutcome::UserNotFound => Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("username", "No account found with this username."))),
        ResetOutcome::Inactive => Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "username",
                "This account is deactivated. Please contact an administrator.",
            ))),
        ResetOutcome::InvalidCode => Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "code",
                "Invalid reset code. Please contact superadmin to generate a new reset code.",
            ))),
        ResetOutcome::Expired => Ok(Redirect::to("/reset-password")
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "code",
                "This reset code has expired. Reset codes are valid for 24 hours. Please contact superadmin.",
            ))),
        ResetOutcome::Ok => Ok(Redirect::to("/login").with(
            "status",
            "Your password has been reset successfully. Please sign in with your new password.",
        )),
    }
}

pub async fn logout(auth: Auth<User>) -> laravel::Result<Redirect> {
    auth.logout().await?;
    Ok(Redirect::to("/login").with("status", "You have been logged out successfully."))
}
