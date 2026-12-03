use laravel::auth::Authenticate;
use laravel::http::{IntoResponse, Middleware, Next, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::models::{User, UserRole};

/// Enforces authenticated active account status and optional role-based access control.
#[derive(Debug, Clone, Copy)]
pub struct RequireRole {
    allowed: &'static [UserRole],
}

impl RequireRole {
    /// Require only an authenticated, active user (any role).
    #[must_use]
    pub const fn any() -> Self {
        Self { allowed: &[] }
    }

    /// Require an authenticated, active user with one of `allowed` roles.
    #[must_use]
    pub const fn roles(allowed: &'static [UserRole]) -> Self {
        Self { allowed }
    }
}

impl Middleware for RequireRole {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(user) = request.user::<User>().await? else {
            return Authenticate.handle(request, next).await;
        };

        if !user.is_active {
            request.session()?.invalidate()?;
            request.session()?.regenerate_token()?;
            return Ok(Redirect::to("/login")
                .with_errors(InvalidInput::new().with(
                    "email",
                    "Your account has been deactivated. Please contact an administrator.",
                ))
                .into_response());
        }

        if !self.allowed.is_empty() && !user.has_role(self.allowed) {
            laravel::abort!(
                403,
                "Unauthorized access: You do not have the required permissions for this action."
            );
        }

        Ok(next.run(request).await)
    }
}
