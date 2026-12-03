use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column("products", "tracking_type").await? {
        db::query!(
            tx,
            "ALTER TABLE products ADD COLUMN tracking_type VARCHAR(255) NOT NULL DEFAULT 'serialized'"
        )
        .statement()
        .await?;
    }

    Ok(())
}
