use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    // Security: demo accounts must never be created by a migration — they shipped
    // with a well-known password and granted admin access. Demo users are only
    // created by the explicit, opt-in DatabaseSeeder (SEED_DATABASE=true).
    // This migration now only records the safe default: demo accounts disabled.
    let exists = db::query!(
        tx,
        "SELECT key FROM app_settings WHERE key = 'demo_accounts_enabled' LIMIT 1"
    )
    .select_one()
    .await?
    .is_some();

    if !exists {
        let now = laravel::now();
        db::query!(
            tx,
            "INSERT INTO app_settings (key, value, updated_at) VALUES ('demo_accounts_enabled', 'false', {now})"
        )
        .insert()
        .await?;
    }

    Ok(())
}
