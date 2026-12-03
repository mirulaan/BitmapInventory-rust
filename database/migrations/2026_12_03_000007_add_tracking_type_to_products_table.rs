use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    db::query!(
        tx,
        "ALTER TABLE products ADD COLUMN tracking_type VARCHAR(255) NOT NULL DEFAULT 'serialized'"
    )
    .statement()
    .await?;

    Ok(())
}
