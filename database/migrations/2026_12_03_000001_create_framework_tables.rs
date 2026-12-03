use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_table("password_reset_tokens").await? {
        tx.schema()
            .create("password_reset_tokens", |table| {
                table.string("email").primary();
                table.string("token");
                table.timestamp("created_at").nullable();
            })
            .await?;
    }

    if !tx.schema().has_table("sessions").await? {
        tx.schema()
            .create("sessions", |table| {
                table.string("id").primary();
                table.foreign_id("user_id").nullable().index();
                table.string("ip_address").length(45).nullable();
                table.text("user_agent").nullable();
                table.long_text("payload");
                table.integer("last_activity").index();
            })
            .await?;
    }

    if !tx.schema().has_table("cache").await? {
        tx.schema()
            .create("cache", |table| {
                table.string("key").primary();
                table.medium_text("value");
                table.big_integer("expiration").index();
            })
            .await?;
    }

    if !tx.schema().has_table("cache_locks").await? {
        tx.schema()
            .create("cache_locks", |table| {
                table.string("key").primary();
                table.string("owner");
                table.big_integer("expiration").index();
            })
            .await?;
    }

    if !tx.schema().has_table("jobs").await? {
        tx.schema()
            .create("jobs", |table| {
                table.id();
                table.string("queue").index();
                table.long_text("payload");
                table.small_integer("attempts").unsigned();
                table.integer("reserved_at").unsigned().nullable();
                table.integer("available_at").unsigned();
                table.integer("created_at").unsigned();
            })
            .await?;
    }

    if !tx.schema().has_table("job_batches").await? {
        tx.schema()
            .create("job_batches", |table| {
                table.string("id").primary();
                table.string("name");
                table.integer("total_jobs");
                table.integer("pending_jobs");
                table.integer("failed_jobs");
                table.long_text("failed_job_ids");
                table.medium_text("options").nullable();
                table.integer("cancelled_at").nullable();
                table.integer("created_at");
                table.integer("finished_at").nullable();
            })
            .await?;
    }

    if !tx.schema().has_table("failed_jobs").await? {
        tx.schema()
            .create("failed_jobs", |table| {
                table.id();
                table.string("uuid").unique();
                table.string("connection");
                table.string("queue");
                table.long_text("payload");
                table.long_text("exception");
                table.timestamp("failed_at").use_current();
                table.index(["connection", "queue", "failed_at"]);
            })
            .await?;
    }

    Ok(())
}
