use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    // On a fresh DB (e.g. before DatabaseSeeder runs), skip so DatabaseSeeder inserts
    // primary accounts first; on an existing DB with users, add missing demo accounts.
    let has_any_user = db::query!(tx, "SELECT id FROM users LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if !has_any_user {
        return Ok(());
    }

    let password_hash = laravel::hash::make("password").await?;
    let pwd = password_hash.as_str();
    let now = laravel::now();

    let demo_users = [
        ("Demo Admin", "demo_admin", "demo_admin@bitmap.com", "admin"),
        (
            "Demo Warehouse",
            "demo_warehouse",
            "demo_warehouse@bitmap.com",
            "warehouse",
        ),
        (
            "Demo Engineer",
            "demo_engineer",
            "demo_engineer@bitmap.com",
            "engineer",
        ),
        (
            "Demo Viewer",
            "demo_viewer",
            "demo_viewer@bitmap.com",
            "viewer",
        ),
    ];

    for (name, username, email, role) in demo_users {
        let exists = db::query!(tx, "SELECT id FROM users WHERE username = {username} LIMIT 1")
            .select_one()
            .await?
            .is_some();
        if !exists {
            db::query!(
                tx,
                "INSERT INTO users (name, username, email, password, role, is_active, created_at, updated_at)
                 VALUES ({name}, {username}, {email}, {pwd}, {role}, true, {now}, {now})"
            )
            .insert()
            .await?;
        }
    }

    Ok(())
}
