use std::path::Path;

use axum::http::{HeaderValue, header};
use laravel::db;
use laravel::model;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::models::User;
use crate::routes;

pub fn migrations() -> db::Migrations {
    db::migrations!("database/migrations")
}

fn build_internal(
    base_path: &Path,
    database_url: &str,
    app_key: &str,
    testing: bool,
) -> laravel::Application {
    let db_conn = if database_url.starts_with("postgres") {
        "pgsql"
    } else {
        "sqlite"
    };

    let mut builder = laravel::Application::configure();
    if testing {
        builder = builder
            .for_testing(base_path)
            .with_env("APP_ENV", "testing")
            .with_env("APP_URL", "http://127.0.0.1")
            .with_env("SESSION_DRIVER", "cookie")
            .with_migrations(migrations())
            .refresh_database();
    } else {
        let app_env = std::env::var("APP_ENV").unwrap_or_else(|_| "production".to_string());
        let app_url =
            std::env::var("APP_URL").unwrap_or_else(|_| "http://localhost:8000".to_string());
        let session_driver =
            std::env::var("SESSION_DRIVER").unwrap_or_else(|_| "cookie".to_string());
        builder = builder
            .with_env("APP_BASE_PATH", base_path.to_string_lossy().as_ref())
            .with_env("APP_ENV", &app_env)
            .with_env("APP_URL", &app_url)
            .with_env("SESSION_DRIVER", &session_driver)
            .with_migrations(migrations());
    }

    builder
        .with_env("APP_KEY", app_key)
        .with_env("DB_CONNECTION", db_conn)
        .with_env("DATABASE_URL", database_url)
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>()
                .discover(env!("CARGO_CRATE_NAME"));
        })
        .with_routing(|routing, _| {
            routing.web(routes::web::register);
        })
        .with_views(|views, _| {
            views.minijinja(|env| {
                env.add_function("route", |name: &str, id: Option<i64>| {
                    crate::handlers::view_context::named_route(name, id)
                });
                env.add_function("route_is", |current: &str, pattern: &str| {
                    crate::handlers::view_context::route_matches(current, pattern)
                });
                env.add_filter("number_format", |val: f64, decimals: Option<usize>| {
                    crate::handlers::view_context::format_number(val, decimals.unwrap_or(2))
                });
            });
        })
        .create()
}

pub fn build_app(base_path: &Path, database_url: &str, app_key: &str) -> laravel::Application {
    build_internal(base_path, database_url, app_key, true)
}

pub fn build_production_builder(
    base_path: &Path,
    database_url: &str,
    app_key: &str,
) -> laravel::foundation::ApplicationBuilder {
    let db_conn = if database_url.starts_with("postgres") {
        "pgsql"
    } else {
        "sqlite"
    };
    let app_env = std::env::var("APP_ENV").unwrap_or_else(|_| "production".to_string());
    let app_url = std::env::var("APP_URL").unwrap_or_else(|_| "http://localhost:8000".to_string());
    let session_driver = std::env::var("SESSION_DRIVER").unwrap_or_else(|_| "cookie".to_string());
    let cache_store = std::env::var("CACHE_STORE").unwrap_or_else(|_| "memory".to_string());
    let redis_url = std::env::var("REDIS_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let host = std::env::var("REDIS_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
            let port = std::env::var("REDIS_PORT").unwrap_or_else(|_| "6379".to_string());
            format!("redis://{host}:{port}")
        });
    let mut trusted_hosts: Vec<String> = Vec::new();
    if let Ok(extra) = std::env::var("TRUSTED_HOSTS") {
        let trimmed = extra.trim();
        if !trimmed.is_empty() && trimmed != "*" {
            trusted_hosts.extend(
                trimmed
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string),
            );
            if let Some(host_port) = app_url.split("://").nth(1) {
                let host = host_port
                    .split('/')
                    .next()
                    .unwrap_or("")
                    .split(':')
                    .next()
                    .unwrap_or("");
                if !host.is_empty() && !trusted_hosts.iter().any(|h| h == host) {
                    trusted_hosts.push(host.to_string());
                }
            }
            for local in ["127.0.0.1", "localhost"] {
                if !trusted_hosts.iter().any(|h| h == local) {
                    trusted_hosts.push(local.to_string());
                }
            }
        }
    }
    if trusted_hosts.is_empty() {
        trusted_hosts.push("*".to_string());
    }

    laravel::Application::configure()
        .with_env("APP_BASE_PATH", base_path.to_string_lossy().as_ref())
        .with_env("APP_ENV", &app_env)
        .with_env("APP_URL", &app_url)
        .with_env("SESSION_DRIVER", &session_driver)
        .with_env("CACHE_STORE", &cache_store)
        .with_env("REDIS_URL", &redis_url)
        .with_env("APP_KEY", app_key)
        .with_env("DB_CONNECTION", db_conn)
        .with_env("DATABASE_URL", database_url)
        .with_migrations(migrations())
        .with_middleware(move |middleware, _| {
            middleware.trust_hosts(trusted_hosts);
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>()
                .discover(env!("CARGO_CRATE_NAME"));
        })
        .with_routing(|routing, _| {
            routing.web(routes::web::register);
        })
        .with_views(|views, _| {
            views.minijinja(|env| {
                env.add_function("route", |name: &str, id: Option<i64>| {
                    crate::handlers::view_context::named_route(name, id)
                });
                env.add_function("route_is", |current: &str, pattern: &str| {
                    crate::handlers::view_context::route_matches(current, pattern)
                });
                env.add_filter("number_format", |val: f64, decimals: Option<usize>| {
                    crate::handlers::view_context::format_number(val, decimals.unwrap_or(2))
                });
            });
        })
}

pub fn build_production_app(
    base_path: &Path,
    database_url: &str,
    app_key: &str,
) -> laravel::Application {
    build_production_builder(base_path, database_url, app_key).create()
}

pub fn build_router(base_path: &Path, app: laravel::Application) -> axum::Router {
    let storage_public = base_path.join("storage/app/public");
    let storage_service = tower::ServiceBuilder::new()
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .service(ServeDir::new(storage_public));

    app.into_router()
        .nest_service("/storage", storage_service)
        .nest_service("/build", ServeDir::new(base_path.join("public/build")))
}
