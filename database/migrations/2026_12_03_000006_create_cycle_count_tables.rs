use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("stock_counts").await? {
        tx.schema()
            .create("stock_counts", |table| {
                table.id();
                table.string("count_number").unique();
                table
                    .foreign_id("location_id")
                    .nullable()
                    .references("locations")
                    .null_on_delete();
                table.string("status").default("in_progress");
                table.foreign_id("started_by").references("users");
                table
                    .foreign_id("completed_by")
                    .nullable()
                    .references("users");
                table.timestamp("started_at");
                table.timestamp("completed_at").nullable();
                table.text("notes").nullable();
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("stock_count_items").await? {
        tx.schema()
            .create("stock_count_items", |table| {
                table.id();
                table
                    .foreign_id("stock_count_id")
                    .references("stock_counts")
                    .cascade_on_delete();
                table
                    .foreign_id("inventory_item_id")
                    .nullable()
                    .references("inventory_items")
                    .null_on_delete();
                table
                    .foreign_id("expected_location_id")
                    .nullable()
                    .references("locations")
                    .null_on_delete();
                table
                    .foreign_id("counted_location_id")
                    .nullable()
                    .references("locations")
                    .null_on_delete();
                table.string("scanned_serial_number");
                table.string("status");
                table.boolean("reconciled").default(false);
                table.timestamp("scanned_at").nullable();
                table.timestamps();
            })
            .await?;
    }

    Ok(())
}
