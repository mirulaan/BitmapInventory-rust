use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.string("name");
            table.string("username").nullable().unique();
            table.string("email").unique();
            table.timestamp("email_verified_at").nullable();
            table.string("password");
            table.string("role").default("viewer").index();
            table.boolean("is_active").default(true);
            table.string("password_reset_code").nullable();
            table.timestamp("password_reset_code_expires_at").nullable();
            table.remember_token();
            table.timestamps();
        })
        .await
}
