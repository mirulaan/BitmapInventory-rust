use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::model;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, laravel::Enum)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    Warehouse,
    Engineer,
    Viewer,
}

impl UserRole {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Warehouse => "warehouse",
            Self::Engineer => "engineer",
            Self::Viewer => "viewer",
        }
    }

    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Admin => "Super Admin",
            Self::Warehouse => "Warehouse Manager",
            Self::Engineer => "Field Engineer",
            Self::Viewer => "Auditor / Viewer",
        }
    }
}

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub username: Option<String>,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    pub role: UserRole,
    pub is_active: bool,
    pub password_reset_code: Option<String>,
    pub password_reset_code_expires_at: Option<Timestamp>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl User {
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == UserRole::Admin
    }

    #[must_use]
    pub fn is_warehouse(&self) -> bool {
        self.role == UserRole::Warehouse
    }

    #[must_use]
    pub fn is_engineer(&self) -> bool {
        self.role == UserRole::Engineer
    }

    #[must_use]
    pub fn is_viewer(&self) -> bool {
        self.role == UserRole::Viewer
    }

    #[must_use]
    pub fn has_role(&self, allowed: &[UserRole]) -> bool {
        allowed.contains(&self.role)
    }

    #[must_use]
    pub fn role_title(&self) -> &'static str {
        self.role.title()
    }

    #[must_use]
    pub fn role_badge_color(&self) -> &'static str {
        match self.role {
            UserRole::Admin => "bg-purple-50 text-purple-700 border-purple-200/80",
            UserRole::Warehouse => "bg-blue-50 text-blue-700 border-blue-200/80",
            UserRole::Engineer => "bg-amber-50 text-amber-700 border-amber-200/80",
            UserRole::Viewer => "bg-slate-100 text-slate-600 border-slate-200",
        }
    }

    #[must_use]
    pub fn has_active_reset_code(&self) -> bool {
        self.password_reset_code
            .as_deref()
            .is_some_and(|c| !c.is_empty())
            && self
                .password_reset_code_expires_at
                .is_some_and(|exp| exp > laravel::now().into())
    }
}
