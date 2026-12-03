use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("inventory_items").await? {
        tx.schema()
            .create("inventory_items", |table| {
                table.id();
                table
                    .foreign_id("product_id")
                    .references("products")
                    .restrict_on_delete();
                table.string("serial_number").nullable().unique();
                table.string("batch_no").nullable();
                table.integer("quantity").default(1);
                table.decimal("unit_cost", 12, 2).nullable().default("0.00");
                table.foreign_id("location_id").references("locations");
                table
                    .foreign_id("client_id")
                    .nullable()
                    .references("clients")
                    .null_on_delete();
                table.string("status").default("in_stock");
                table.check(
                    "inventory_items_status_check",
                    laravel::db::raw!("status IN ('in_stock', 'on_loan', 'sold', 'rma_defective', 'in_transit', 'reserved', 'decommissioned')"),
                );
                table.timestamps();
                table.index(["status", "location_id"]);
            })
            .await?;
    }

    if !tx.schema().has_table("inventory_transactions").await? {
        tx.schema()
            .create("inventory_transactions", |table| {
                table.id();
                table
                    .foreign_id("inventory_item_id")
                    .references("inventory_items")
                    .cascade_on_delete();
                table.foreign_id("user_id").references("users");
                table.string("transaction_type");
                table
                    .foreign_id("from_location_id")
                    .nullable()
                    .references("locations");
                table
                    .foreign_id("to_location_id")
                    .nullable()
                    .references("locations");
                table.string("from_status").nullable();
                table.string("to_status").nullable();
                table.integer("quantity").default(1);
                table.string("batch_no").nullable();
                table.decimal("unit_cost", 12, 2).nullable().default("0.00");
                table.string("person_in_charge").nullable();
                table.string("loan_form_no").nullable();
                table.string("po_customer").nullable();
                table.string("po_supplier").nullable();
                table.date("loan_start_date").nullable();
                table.date("loan_end_date").nullable();
                table.string("reference_number").nullable();
                table.text("notes").nullable();
                table.timestamps();
            })
            .await?;
    }

    Ok(())
}
