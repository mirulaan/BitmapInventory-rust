use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("categories").await? {
        tx.schema()
            .create("categories", |table| {
                table.id();
                table.string("name").unique();
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("brands").await? {
        tx.schema()
            .create("brands", |table| {
                table.id();
                table.string("name").unique();
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("locations").await? {
        tx.schema()
            .create("locations", |table| {
                table.id();
                table
                    .foreign_id("parent_id")
                    .nullable()
                    .references("locations")
                    .null_on_delete();
                table.string("name");
                table.string("type");
                table.string("branch").nullable();
                table.string("floor").nullable();
                table.timestamps();
                table.soft_deletes();
                table.index(["parent_id", "type"]);
            })
            .await?;
    }

    if !tx.schema().has_table("products").await? {
        tx.schema()
            .create("products", |table| {
                table.id();
                table.string("sku").unique();
                table.string("name");
                table.string("brand").nullable().index();
                table.string("category");
                table.decimal("unit_price", 10, 2).nullable();
                table.integer("min_stock_level").default(0);
                table.text("description").nullable();
                table.string("image_path").nullable();
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("clients").await? {
        tx.schema()
            .create("clients", |table| {
                table.id();
                table.string("company_name");
                table.string("contact_person").nullable();
                table.string("contact_no").nullable();
                table.string("email").nullable();
                table.timestamps();
            })
            .await?;
    }

    Ok(())
}
