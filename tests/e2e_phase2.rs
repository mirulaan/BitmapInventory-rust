use std::net::SocketAddr;
use std::path::PathBuf;

use bitmap_inventory::app::{build_app, build_router};
use bitmap_inventory::database::seeders::DatabaseSeeder;
use bitmap_inventory::models::User;
use laravel::db;
use laravel::time::{Dates, ToSpan};
use reqwest::Client as HttpClient;
use reqwest::redirect::Policy;

const TEST_APP_KEY: &str = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

struct TestServer {
    base_url: String,
    app: laravel::Application,
    _handle: tokio::task::JoinHandle<()>,
}

async fn spawn_phase2_server() -> TestServer {
    let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let app = build_app(&base_path, "sqlite::memory:", TEST_APP_KEY);
    app.boot().await.expect("app boot failed");
    app.scope(|| async {
        DatabaseSeeder::run().await.expect("seeder failed");
    })
    .await;

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .expect("bind failed");
    let addr = listener.local_addr().expect("local_addr failed");
    let router = build_router(&base_path, app.clone());
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve failed");
    });

    TestServer {
        base_url: format!("http://{addr}"),
        app,
        _handle: handle,
    }
}

fn http_client(follow_redirects: bool) -> HttpClient {
    HttpClient::builder()
        .cookie_store(true)
        .redirect(if follow_redirects {
            Policy::limited(5)
        } else {
            Policy::none()
        })
        .build()
        .expect("reqwest client")
}

fn extract_csrf_token(body: &str) -> String {
    let marker = r#"name="_token" value=""#;
    if let Some(idx) = body.find(marker) {
        let start = idx + marker.len();
        let end = body[start..]
            .find('"')
            .expect("closing quote for _token not found");
        return body[start..start + end].to_string();
    }
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(token) = json["csrf_token"].as_str()
    {
        return token.to_string();
    }
    panic!("csrf_field() hidden _token or JSON csrf_token not found");
}

async fn login_as(client: &HttpClient, base_url: &str, username: &str, password: &str) {
    let html = client
        .get(format!("{base_url}/login"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token = extract_csrf_token(&html);
    let resp = client
        .post(format!("{base_url}/login"))
        .form(&[
            ("_token", token.as_str()),
            ("username", username),
            ("password", password),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(
        resp.url().path().ends_with("/dashboard"),
        "expected redirect to /dashboard for {username}, got {}",
        resp.url()
    );
}

#[tokio::test]
async fn e2e_phase2_login_screen_and_authenticated_redirect() {
    let server = spawn_phase2_server().await;
    let client = http_client(false);

    let resp = client
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let html = resp.text().await.unwrap();
    assert_eq!(status, 200, "GET /login failed with {status}: {html}");
    assert!(html.contains("Bitmap Inventory"));
    assert!(html.contains("Sign In"));
    assert!(html.contains("Username"));
    assert!(html.contains("@demo_admin"));
    assert!(html.contains("@demo_warehouse"));
    assert!(html.contains("@demo_engineer"));
    assert!(html.contains("@demo_viewer"));

    // Log in with redirect-following client, then check guest routes redirect to /dashboard
    let authed_client = http_client(true);
    login_as(&authed_client, &server.base_url, "admin", "password").await;

    let login_while_authed = authed_client
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(login_while_authed.url().path().ends_with("/dashboard"));

    let reset_while_authed = authed_client
        .get(format!("{}/reset-password", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(reset_while_authed.url().path().ends_with("/dashboard"));
}

#[tokio::test]
async fn e2e_phase2_username_login_remember_invalid_and_logout() {
    let server = spawn_phase2_server().await;
    let client = http_client(true);

    // 1. Invalid password retains old('username') and shows error
    let login_html = client
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token = extract_csrf_token(&login_html);
    let bad_resp = client
        .post(format!("{}/login", server.base_url))
        .form(&[
            ("_token", token.as_str()),
            ("username", "admin"),
            ("password", "wrong-password"),
        ])
        .send()
        .await
        .unwrap();
    assert!(bad_resp.url().path().ends_with("/login"));
    let bad_html = bad_resp.text().await.unwrap();
    assert!(bad_html.contains("These credentials do not match our records."));
    assert!(bad_html.contains(r#"value="admin""#));

    // 2. Valid login with remember=1
    let token2 = extract_csrf_token(&bad_html);
    let ok_resp = client
        .post(format!("{}/login", server.base_url))
        .form(&[
            ("_token", token2.as_str()),
            ("username", "admin"),
            ("password", "password"),
            ("remember", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert!(ok_resp.url().path().ends_with("/dashboard"));

    server
        .app
        .scope(|| async {
            let admin = User::query()
                .filter(User::username.eq("admin"))
                .first()
                .await
                .unwrap()
                .unwrap();
            assert!(admin.remember_token.is_some());
        })
        .await;

    // 3. Logout invalidates session (use post-login CSRF token from /dashboard)
    let dash_html = ok_resp.text().await.unwrap();
    let dash_token = extract_csrf_token(&dash_html);
    let logout_resp = client
        .post(format!("{}/logout", server.base_url))
        .form(&[("_token", dash_token.as_str())])
        .send()
        .await
        .unwrap();
    assert!(logout_resp.url().path().ends_with("/login"));
    let logout_html = logout_resp.text().await.unwrap();
    assert!(logout_html.contains("You have been logged out successfully."));

    let after_logout = client
        .get(format!("{}/dashboard", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(after_logout.url().path().ends_with("/login"));
}

#[tokio::test]
async fn e2e_phase2_inactive_user_blocked_and_mid_session_invalidated() {
    let server = spawn_phase2_server().await;

    // Deactivate engineer in DB
    server
        .app
        .scope(|| async {
            db::query!("UPDATE users SET is_active = false WHERE username = 'engineer'")
                .update()
                .await
                .unwrap();
        })
        .await;

    let client = http_client(true);
    let html = client
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token = extract_csrf_token(&html);

    let blocked = client
        .post(format!("{}/login", server.base_url))
        .form(&[
            ("_token", token.as_str()),
            ("username", "engineer"),
            ("password", "password"),
        ])
        .send()
        .await
        .unwrap();
    assert!(blocked.url().path().ends_with("/login"));
    assert!(
        blocked
            .text()
            .await
            .unwrap()
            .contains("This account has been deactivated.")
    );

    // Active viewer logs in, then deactivated mid-session
    login_as(&client, &server.base_url, "viewer", "password").await;
    server
        .app
        .scope(|| async {
            db::query!("UPDATE users SET is_active = false WHERE username = 'viewer'")
                .update()
                .await
                .unwrap();
        })
        .await;

    let kicked = client
        .get(format!("{}/dashboard", server.base_url))
        .send()
        .await
        .unwrap();
    assert!(kicked.url().path().ends_with("/login"));
    assert!(
        kicked
            .text()
            .await
            .unwrap()
            .contains("Your account has been deactivated.")
    );
}

#[tokio::test]
async fn e2e_phase2_reset_password_code_case_insensitive_expiry_and_single_use() {
    let server = spawn_phase2_server().await;

    // Set active reset code on viewer
    server
        .app
        .scope(|| async {
            let expires: laravel::time::Timestamp = laravel::now().plus(24.hours()).into();
            db::query!(
                "UPDATE users SET password_reset_code = 'RESET123', password_reset_code_expires_at = {expires} WHERE username = 'viewer'"
            )
            .update()
            .await
            .unwrap();
        })
        .await;

    let client = http_client(true);
    let reset_html = client
        .get(format!("{}/reset-password", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token = extract_csrf_token(&reset_html);

    // 1. Valid case-insensitive reset succeeds
    let ok = client
        .post(format!("{}/reset-password", server.base_url))
        .form(&[
            ("_token", token.as_str()),
            ("username", "viewer"),
            ("code", "reset123"),
            ("password", "new-secret-pass"),
            ("password_confirmation", "new-secret-pass"),
        ])
        .send()
        .await
        .unwrap();
    assert!(ok.url().path().ends_with("/login"));
    assert!(
        ok.text()
            .await
            .unwrap()
            .contains("Your password has been reset successfully.")
    );

    // 2. Single-use check: reusing RESET123 fails
    let reset_html2 = client
        .get(format!("{}/reset-password", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token2 = extract_csrf_token(&reset_html2);
    let reuse = client
        .post(format!("{}/reset-password", server.base_url))
        .form(&[
            ("_token", token2.as_str()),
            ("username", "viewer"),
            ("code", "RESET123"),
            ("password", "another-pass"),
            ("password_confirmation", "another-pass"),
        ])
        .send()
        .await
        .unwrap();
    assert!(reuse.url().path().ends_with("/reset-password"));
    assert!(reuse.text().await.unwrap().contains("Invalid reset code."));

    // 3. Can log in with new password
    login_as(&client, &server.base_url, "viewer", "new-secret-pass").await;

    // 4. Expired code rejected
    server
        .app
        .scope(|| async {
            let expired: laravel::time::Timestamp = laravel::now().minus(10.minutes()).into();
            db::query!(
                "UPDATE users SET password_reset_code = 'EXPIRED1', password_reset_code_expires_at = {expired} WHERE username = 'engineer'"
            )
            .update()
            .await
            .unwrap();
        })
        .await;

    let anon = http_client(true);
    let r_html = anon
        .get(format!("{}/reset-password", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let r_token = extract_csrf_token(&r_html);
    let exp_resp = anon
        .post(format!("{}/reset-password", server.base_url))
        .form(&[
            ("_token", r_token.as_str()),
            ("username", "engineer"),
            ("code", "EXPIRED1"),
            ("password", "new-secret-pass"),
            ("password_confirmation", "new-secret-pass"),
        ])
        .send()
        .await
        .unwrap();
    assert!(exp_resp.url().path().ends_with("/reset-password"));
    assert!(
        exp_resp
            .text()
            .await
            .unwrap()
            .contains("This reset code has expired.")
    );
}

#[tokio::test]
async fn e2e_phase2_rbac_matrix_across_all_4_roles_and_error_formats() {
    let server = spawn_phase2_server().await;

    // 1. Unauthenticated redirects to /login
    let guest = http_client(false);
    for path in [
        "/dashboard",
        "/inventory",
        "/products",
        "/audit",
        "/settings/categories",
        "/settings/locations",
        "/settings/clients",
        "/settings/users",
    ] {
        let r = guest
            .get(format!("{}{path}", server.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 302, "expected 302 for guest {path}");
        assert!(r.headers()["location"].to_str().unwrap().contains("/login"));
    }

    // 2. Admin: full access
    let admin = http_client(true);
    login_as(&admin, &server.base_url, "admin", "password").await;
    for path in [
        "/dashboard",
        "/inventory/create",
        "/products/create",
        "/settings/locations/create",
        "/settings/clients/create",
        "/audit",
        "/settings/users",
    ] {
        assert_eq!(
            admin
                .get(format!("{}{path}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            200,
            "admin should access {path}"
        );
    }

    // 3. Warehouse: operations allowed, /settings/users 403 (HTML & JSON)
    let warehouse = http_client(true);
    login_as(&warehouse, &server.base_url, "warehouse", "password").await;
    for path in [
        "/inventory/create",
        "/products/create",
        "/settings/locations/create",
        "/settings/clients/create",
    ] {
        assert_eq!(
            warehouse
                .get(format!("{}{path}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }
    let wh_users_html = warehouse
        .get(format!("{}/settings/users", server.base_url))
        .header("Accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(wh_users_html.status(), 403);
    assert!(
        wh_users_html
            .text()
            .await
            .unwrap()
            .contains("<h1>403 Forbidden</h1>")
    );

    let wh_users_json = warehouse
        .get(format!("{}/settings/users", server.base_url))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(wh_users_json.status(), 403);
    let json_val: serde_json::Value = wh_users_json.json().await.unwrap();
    assert!(
        json_val["message"]
            .as_str()
            .unwrap()
            .contains("Unauthorized")
    );

    // 4. Engineer: field ops + clients allowed; stock-in/products/locations/users 403
    let engineer = http_client(true);
    login_as(&engineer, &server.base_url, "engineer", "password").await;
    for allowed in [
        "/inventory",
        "/products",
        "/settings/clients/create",
        "/inventory/1/loan",
    ] {
        assert_eq!(
            engineer
                .get(format!("{}{allowed}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }
    for denied in [
        "/inventory/create",
        "/products/create",
        "/settings/locations/create",
        "/settings/users",
    ] {
        assert_eq!(
            engineer
                .get(format!("{}{denied}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }

    // 5. Viewer: read-only allowed, all mutations 403
    let viewer = http_client(true);
    login_as(&viewer, &server.base_url, "viewer", "password").await;
    for allowed in [
        "/dashboard",
        "/inventory",
        "/products",
        "/audit",
        "/settings/categories",
        "/settings/locations",
        "/settings/clients",
    ] {
        assert_eq!(
            viewer
                .get(format!("{}{allowed}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }
    for denied in [
        "/inventory/create",
        "/products/create",
        "/settings/locations/create",
        "/settings/clients/create",
        "/settings/users",
    ] {
        assert_eq!(
            viewer
                .get(format!("{}{denied}", server.base_url))
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }
}

#[tokio::test]
async fn e2e_phase2_legacy_redirects_and_rate_limiting() {
    let server = spawn_phase2_server().await;
    let client = http_client(true);
    login_as(&client, &server.base_url, "admin", "password").await;

    // Legacy redirects
    for (old_path, expected_suffix) in [
        ("/locations", "/settings/locations"),
        ("/clients", "/settings/clients"),
        ("/suppliers", "/settings/suppliers"),
        ("/users", "/settings/users"),
        ("/brands", "/settings/brands"),
    ] {
        let r = client
            .get(format!("{}{old_path}", server.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.url().path().ends_with(expected_suffix));
    }

    // Rate limiting on POST /login (5/min)
    let anon = http_client(false);
    let html = anon
        .get(format!("{}/login", server.base_url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let token = extract_csrf_token(&html);

    // login_as() above already consumed 1 of the 5/min IP quota; 4 more succeed, 5th (6th total) returns 429
    for _ in 0..4 {
        let r = anon
            .post(format!("{}/login", server.base_url))
            .form(&[
                ("_token", token.as_str()),
                ("username", "admin"),
                ("password", "wrong"),
            ])
            .send()
            .await
            .unwrap();
        assert_ne!(r.status(), 429);
    }
    let sixth = anon
        .post(format!("{}/login", server.base_url))
        .form(&[
            ("_token", token.as_str()),
            ("username", "admin"),
            ("password", "wrong"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(sixth.status(), 429);
}
