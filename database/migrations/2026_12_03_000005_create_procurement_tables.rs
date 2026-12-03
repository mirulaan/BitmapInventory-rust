use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("suppliers").await? {
        tx.schema()
            .create("suppliers", |table| {
                table.id();
                table.string("name");
                table.string("contact_person").nullable();
                table.string("email").nullable();
                table.string("phone").nullable();
                table.text("address").nullable();
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("purchase_orders").await? {
        tx.schema()
            .create("purchase_orders", |table| {
                table.id();
                table.string("po_number").unique();
                table
                    .foreign_id("supplier_id")
                    .nullable()
                    .references("suppliers")
                    .null_on_delete();
                table.string("status").default("draft");
                table.date("order_date").nullable();
                table.date("expected_delivery_date").nullable();
                table.decimal("total_amount", 12, 2).default("0.00");
                table.text("notes").nullable();
                table.foreign_id("created_by").references("users");
                table.timestamps();
            })
            .await?;
    }

    if !tx.schema().has_table("purchase_order_items").await? {
        tx.schema()
            .create("purchase_order_items", |table| {
                table.id();
                table
                    .foreign_id("purchase_order_id")
                    .references("purchase_orders")
                    .cascade_on_delete();
                table
                    .foreign_id("product_id")
                    .references("products")
                    .restrict_on_delete();
                table.integer("quantity_ordered");
                table.integer("quantity_received").default(0);
                table.decimal("unit_cost", 12, 2).default("0.00");
                table.decimal("total_cost", 12, 2).default("0.00");
                table.timestamps();
            })
            .await?;
    }

    Ok(())
}
