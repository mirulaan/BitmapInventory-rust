use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::auth::Authenticated;
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::time::Dates;
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::{Location, StockCount, User};

#[laravel::input]
struct StoreStockCountInput {
    #[serde(default)]
    location_id: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct ScanInput {
    serial_number: String,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let status_filter = q.get("status").cloned().unwrap_or_default();
    let loc_filter = q.get("location_id").and_then(|s| s.parse::<i64>().ok());

    let rows = db::query!(
        "SELECT sc.id, sc.count_number, sc.location_id, sc.status,
                CAST(sc.started_at AS TEXT) AS started_at_txt,
                CAST(sc.completed_at AS TEXT) AS completed_at_txt,
                sc.notes, l.name AS location_name
         FROM stock_counts sc
         LEFT JOIN locations l ON l.id = sc.location_id
         ORDER BY sc.created_at DESC, sc.id DESC"
    )
    .select()
    .await?;

    let mut in_progress_count = 0i64;
    let mut completed_count = 0i64;
    let total_sessions_count = rows.len() as i64;
    let mut stock_counts = Vec::new();

    for r in &rows {
        let status: String = r.try_get("status")?;
        match status.as_str() {
            "in_progress" => in_progress_count += 1,
            "completed" => completed_count += 1,
            _ => {}
        }
        let lid: Option<i64> = r.try_get("location_id")?;
        if !status_filter.is_empty() && status != status_filter {
            continue;
        }
        if let Some(want_lid) = loc_filter
            && lid != Some(want_lid)
        {
            continue;
        }
        stock_counts.push(serde_json::json!({
            "id": r.try_get::<i64>("id")?,
            "count_number": r.try_get::<String>("count_number")?,
            "location_id": lid,
            "location_name": r.try_get::<Option<String>>("location_name")?,
            "status": status,
            "started_at": r.try_get::<Option<String>>("started_at_txt")?,
            "completed_at": r.try_get::<Option<String>>("completed_at_txt")?,
            "notes": r.try_get::<Option<String>>("notes")?,
        }));
    }

    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "stock_counts": stock_counts,
            "locations": locations,
            "in_progress_count": in_progress_count,
            "completed_count": completed_count,
            "total_sessions_count": total_sessions_count,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "stock-counts.index").await;
    Ok(laravel::view::view(
        "stock_counts.index",
        serde_json::json!({
            "ctx": ctx,
            "stock_counts": stock_counts,
            "locations": locations,
            "in_progress_count": in_progress_count,
            "completed_count": completed_count,
            "total_sessions_count": total_sessions_count,
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::branch.asc())
        .order_by(Location::floor.asc())
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "locations": locations })).into_response());
    }
    let ctx = build_view_context(&request, "stock-counts.create").await;
    Ok(laravel::view::view(
        "stock_counts.create",
        serde_json::json!({ "ctx": ctx, "locations": locations }),
    )
    .into_response())
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: StoreStockCountInput = request.parse()?;
    let location_id = match input.location_id.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => match s.parse::<i64>() {
            Ok(id) => {
                let exists = Location::active()
                    .filter(Location::id.eq(id))
                    .first()
                    .await?
                    .is_some();
                if !exists {
                    return Ok(Redirect::to("/stock-counts/create").with_errors(
                        InvalidInput::new().with("location_id", "Invalid location."),
                    ));
                }
                Some(id)
            }
            Err(_) => {
                return Ok(Redirect::to("/stock-counts/create")
                    .with_errors(InvalidInput::new().with("location_id", "Invalid location.")));
            }
        },
        _ => None,
    };

    let now = laravel::now();
    let ym = now.format("%Y%m").to_string();
    let prefix_like = format!("CC-{ym}-%");
    let uid = user.id;
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (sc_id, count_number, expected_count) = db::transaction(async |tx| {
        let count_row = db::query!(
            tx,
            "SELECT COUNT(*) AS cnt FROM stock_counts WHERE count_number LIKE {prefix_like}"
        )
        .select_one()
        .await?;
        let seq = count_row
            .and_then(|r| r.try_get::<Option<i64>>("cnt").ok().flatten())
            .unwrap_or(0)
            + 1;
        let cc_num = format!("CC-{ym}-{seq:04}");

        db::query!(
            tx,
            "INSERT INTO stock_counts (count_number, location_id, status, started_by, started_at, notes, created_at, updated_at)
             VALUES ({cc_num}, {location_id}, 'in_progress', {uid}, {now}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;

        let sc_id: i64 = db::query!(tx, "SELECT id FROM stock_counts WHERE count_number = {cc_num} LIMIT 1")
            .select_one()
            .await?
            .ok_or_else(|| laravel::Error::msg("inserted stock_count missing"))?
            .try_get("id")?;

        let expected = if let Some(lid) = location_id {
            db::query!(
                tx,
                "SELECT id, location_id, serial_number FROM inventory_items WHERE status = 'in_stock' AND location_id = {lid}"
            )
            .select()
            .await?
        } else {
            db::query!(
                tx,
                "SELECT id, location_id, serial_number FROM inventory_items WHERE status = 'in_stock'"
            )
            .select()
            .await?
        };

        for row in &expected {
            let iid: i64 = row.try_get("id")?;
            let exp_loc: i64 = row.try_get("location_id")?;
            let sn: String = row
                .try_get::<Option<String>>("serial_number")?
                .unwrap_or_default();
            db::query!(
                tx,
                "INSERT INTO stock_count_items (stock_count_id, inventory_item_id, expected_location_id, counted_location_id, scanned_serial_number, status, reconciled, scanned_at, created_at, updated_at)
                 VALUES ({sc_id}, {iid}, {exp_loc}, NULL, {sn}, 'missing', false, NULL, {now}, {now})"
            )
            .insert()
            .await?;
        }

        Ok((sc_id, cc_num, expected.len()))
    })
    .await?;

    Ok(Redirect::to(format!("/stock-counts/{sc_id}")).with(
        "success",
        format!("Stock Count session {count_number} initialized with {expected_count} expected hardware units."),
    ))
}

pub async fn show(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let sc = StockCount::query()
        .with((
            StockCount::location,
            StockCount::starter,
            StockCount::completer,
            StockCount::items,
        ))
        .filter(StockCount::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;

    let matched_count = sc.items.iter().filter(|i| i.status == "matched").count();
    let missing_count = sc.items.iter().filter(|i| i.status == "missing").count();
    let misplaced_count = sc.items.iter().filter(|i| i.status == "misplaced").count();
    let surplus_count = sc
        .items
        .iter()
        .filter(|i| i.status == "surplus_untracked")
        .count();
    let total_items = sc.items.len();

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "stock_count": sc,
            "matched_count": matched_count,
            "missing_count": missing_count,
            "misplaced_count": misplaced_count,
            "surplus_count": surplus_count,
            "total_items": total_items,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "stock-counts.show").await;
    Ok(laravel::view::view(
        "stock_counts.show",
        serde_json::json!({
            "ctx": ctx,
            "stock_count": sc,
            "matched_count": matched_count,
            "missing_count": missing_count,
            "misplaced_count": misplaced_count,
            "surplus_count": surplus_count,
            "total_items": total_items,
        }),
    )
    .into_response())
}

pub async fn scan(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let sc = StockCount::find_or_fail(id).await?;
    if sc.status != "in_progress" {
        return Ok(Redirect::to(format!("/stock-counts/{id}"))
            .with("error", "This stock count session is already closed."));
    }

    let input: ScanInput = request.parse()?;
    let serial = input.serial_number.trim().to_string();
    if serial.is_empty() {
        return Ok(Redirect::to(format!("/stock-counts/{id}"))
            .with_errors(InvalidInput::new().with("serial_number", "Serial number is required.")));
    }

    let now = laravel::now();

    if let Some(row) = db::query!(
        "SELECT id, expected_location_id FROM stock_count_items WHERE stock_count_id = {id} AND scanned_serial_number = {serial} LIMIT 1"
    )
    .select_one()
    .await?
    {
        let sci_id: i64 = row.try_get("id")?;
        let exp_loc: Option<i64> = row.try_get("expected_location_id")?;
        let counted_loc = sc.location_id.or(exp_loc);
        db::query!(
            "UPDATE stock_count_items SET status = 'matched', counted_location_id = {counted_loc}, scanned_at = {now}, updated_at = {now} WHERE id = {sci_id}"
        )
        .update()
        .await?;

        return Ok(Redirect::to(format!("/stock-counts/{id}"))
            .with("success", format!("Serial [{serial}] verified and matched.")));
    }

    if let Some(inv_row) = db::query!(
        "SELECT ii.id, ii.location_id, l.name AS location_name
         FROM inventory_items ii
         LEFT JOIN locations l ON l.id = ii.location_id
         WHERE ii.serial_number = {serial} LIMIT 1"
    )
    .select_one()
    .await?
    {
        let iid: i64 = inv_row.try_get("id")?;
        let exp_loc: i64 = inv_row.try_get("location_id")?;
        let loc_name: String = inv_row
            .try_get::<Option<String>>("location_name")?
            .unwrap_or_default();
        let counted_loc = sc.location_id;

        db::query!(
            "INSERT INTO stock_count_items (stock_count_id, inventory_item_id, expected_location_id, counted_location_id, scanned_serial_number, status, reconciled, scanned_at, created_at, updated_at)
             VALUES ({id}, {iid}, {exp_loc}, {counted_loc}, {serial}, 'misplaced', false, {now}, {now}, {now})"
        )
        .insert()
        .await?;

        return Ok(Redirect::to(format!("/stock-counts/{id}")).with(
            "warning",
            format!(
                "Misplaced Unit Detected: [{serial}] was expected at [{loc_name}] but scanned here."
            ),
        ));
    }

    let counted_loc = sc.location_id;
    db::query!(
        "INSERT INTO stock_count_items (stock_count_id, inventory_item_id, expected_location_id, counted_location_id, scanned_serial_number, status, reconciled, scanned_at, created_at, updated_at)
         VALUES ({id}, NULL, NULL, {counted_loc}, {serial}, 'surplus_untracked', false, {now}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to(format!("/stock-counts/{id}")).with(
        "error",
        format!(
            "Untracked Hardware: [{serial}] was scanned but does not exist in system database."
        ),
    ))
}

pub async fn reconcile(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
) -> laravel::Result<Redirect> {
    let now = laravel::now();
    let uid = user.id;

    let outcome = db::transaction(async |tx| {
        let sc_row = db::query!(
            tx,
            "SELECT sc.id, sc.count_number, sc.location_id, sc.status, l.name AS location_name
             FROM stock_counts sc
             LEFT JOIN locations l ON l.id = sc.location_id
             WHERE sc.id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;

        let status: String = sc_row.try_get("status")?;
        if status != "in_progress" {
            return Ok(None);
        }

        let count_number: String = sc_row.try_get("count_number")?;
        let sc_loc_id: Option<i64> = sc_row.try_get("location_id")?;
        let sc_loc_name: String = sc_row
            .try_get::<Option<String>>("location_name")?
            .unwrap_or_default();

        let items = db::query!(
            tx,
            "SELECT id, inventory_item_id, expected_location_id, status, reconciled
             FROM stock_count_items
             WHERE stock_count_id = {id}"
        )
        .select()
        .await?;

        let mut missing_written_off = 0i64;
        let mut misplaced_relocated = 0i64;

        for row in &items {
            let sci_id: i64 = row.try_get("id")?;
            let reconciled: bool = row.try_get("reconciled")?;
            if reconciled {
                continue;
            }
            let item_status: String = row.try_get("status")?;
            let inv_id: Option<i64> = row.try_get("inventory_item_id")?;
            let exp_loc: Option<i64> = row.try_get("expected_location_id")?;

            if item_status == "missing"
                && let Some(iid) = inv_id
            {
                db::query!(
                    tx,
                    "UPDATE inventory_items SET status = 'decommissioned', updated_at = {now} WHERE id = {iid}"
                )
                .update()
                .await?;
                let notes = format!(
                    "Reconciliation Shrinkage: Unit not found during Cycle Count {count_number}."
                );
                db::query!(
                    tx,
                    "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, reference_number, notes, created_at, updated_at)
                     VALUES ({iid}, {uid}, 'cycle_count_adjustment', {exp_loc}, NULL, 'in_stock', 'decommissioned', 1, {count_number}, {notes}, {now}, {now})"
                )
                .insert()
                .await?;
                db::query!(
                    tx,
                    "UPDATE stock_count_items SET reconciled = true, updated_at = {now} WHERE id = {sci_id}"
                )
                .update()
                .await?;
                missing_written_off += 1;
            } else if item_status == "misplaced"
                && let (Some(iid), Some(new_loc_id)) = (inv_id, sc_loc_id)
            {
                db::query!(
                    tx,
                    "UPDATE inventory_items SET location_id = {new_loc_id}, status = 'in_stock', updated_at = {now} WHERE id = {iid}"
                )
                .update()
                .await?;
                let notes = format!(
                    "Reconciliation Relocation: Found at {sc_loc_name} during Cycle Count {count_number}."
                );
                db::query!(
                    tx,
                    "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, reference_number, notes, created_at, updated_at)
                     VALUES ({iid}, {uid}, 'cycle_count_adjustment', {exp_loc}, {new_loc_id}, 'in_stock', 'in_stock', 1, {count_number}, {notes}, {now}, {now})"
                )
                .insert()
                .await?;
                db::query!(
                    tx,
                    "UPDATE stock_count_items SET reconciled = true, updated_at = {now} WHERE id = {sci_id}"
                )
                .update()
                .await?;
                misplaced_relocated += 1;
            } else if item_status == "matched" {
                db::query!(
                    tx,
                    "UPDATE stock_count_items SET reconciled = true, updated_at = {now} WHERE id = {sci_id}"
                )
                .update()
                .await?;
            }
        }

        db::query!(
            tx,
            "UPDATE stock_counts SET status = 'completed', completed_by = {uid}, completed_at = {now}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        Ok(Some((missing_written_off, misplaced_relocated)))
    })
    .await?;

    match outcome {
        None => Ok(Redirect::to(format!("/stock-counts/{id}"))
            .with("error", "Count session is not active.")),
        Some((missing, misplaced)) => Ok(Redirect::to(format!("/stock-counts/{id}")).with(
            "success",
            format!("Discrepancy reconciliation completed! {missing} missing items written off as shrinkage, {misplaced} misplaced items updated to active rack."),
        )),
    }
}
