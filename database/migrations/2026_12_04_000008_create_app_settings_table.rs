use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("app_settings").await? {
        tx.schema()
            .create("app_settings", |table| {
                table.string("key").primary();
                table.text("value");
                table.timestamp("updated_at").nullable();
            })
            .await?;
    }

    Ok(())
}
