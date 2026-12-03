use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query};
use laravel::auth::Authenticated;
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::{Category, Client, InventoryItem, Location, Product, User};
use crate::services::csv_export::{stream_audit_csv, stream_valuation_csv};
use crate::services::query_helpers::{AuditFilter, query_audit_rows};
use crate::services::valuation::compute_valuation;

#[laravel::input]
struct StockInForm {
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    product_id: Option<i64>,
    #[serde(default)]
    location_id: Option<i64>,
    #[serde(default)]
    batch_no: Option<String>,
    #[serde(default)]
    unit_cost: Option<String>,
    #[serde(default)]
    quantity: Option<String>,
    #[serde(default)]
    serial_numbers: Vec<String>,
}

#[laravel::input]
struct IssueBulkInput {
    quantity: String,
    project_name: String,
    person_in_charge: String,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct UpdateItemInput {
    product_id: i64,
    location_id: i64,
    serial_number: String,
    #[serde(default)]
    extend_days: Option<i64>,
}

#[laravel::input]
struct LoanInput {
    client_id: i64,
    location_id: i64,
    person_in_charge: String,
    loan_form_no: String,
    loan_start_date: String,
    loan_end_date: String,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct ReturnInput {
    location_id: i64,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    redirect_to: Option<String>,
}

#[laravel::input]
struct ExtendLoanInput {
    extend_days: i64,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    redirect_to: Option<String>,
}

#[laravel::input]
struct ConvertInput {
    person_in_charge: String,
    po_customer: String,
    po_supplier: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    redirect_to: Option<String>,
}

#[laravel::input]
struct SellInput {
    client_id: i64,
    location_id: i64,
    person_in_charge: String,
    po_customer: String,
    po_supplier: String,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct TransferInput {
    to_location_id: i64,
    #[serde(default)]
    reference_number: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct ReserveInput {
    #[serde(default)]
    client_id: Option<i64>,
    #[serde(default)]
    project_name: Option<String>,
    person_in_charge: String,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct ReleaseInput {
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct RmaInput {
    rma_ticket_no: String,
    vendor_name: String,
    issue_description: String,
    person_in_charge: String,
    #[serde(default)]
    notes: Option<String>,
}

#[laravel::input]
struct ReturnRmaInput {
    location_id: i64,
    resolution_notes: String,
    person_in_charge: String,
}

#[laravel::input]
struct DecommissionInput {
    reason: String,
    approval_notes: String,
    person_in_charge: String,
}

fn parse_stock_in_request(request: &Request) -> laravel::Result<StockInForm> {
    request.parse::<StockInForm>()
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let brand_filter = q.get("brand").cloned().unwrap_or_default();
    let sort = q
        .get("sort")
        .cloned()
        .unwrap_or_else(|| "name_asc".to_string());

    let all_products = Product::query().get().await?;
    let count_rows = db::query!(
        "SELECT product_id, status, CAST(COALESCE(SUM(quantity), 0) AS BIGINT) AS cnt FROM inventory_items GROUP BY product_id, status"
    )
    .select()
    .await?;

    let mut counts: HashMap<i64, (i64, i64, i64, i64)> = HashMap::new();
    for r in &count_rows {
        let pid: i64 = r.try_get("product_id")?;
        let status: String = r.try_get("status")?;
        let cnt: i64 = r.try_get("cnt")?;
        let e = counts.entry(pid).or_insert((0, 0, 0, 0));
        e.0 += cnt;
        match status.as_str() {
            "in_stock" => e.1 += cnt,
            "on_loan" => e.2 += cnt,
            "sold" => e.3 += cnt,
            _ => {}
        }
    }

    let mut filtered: Vec<_> = all_products
        .into_iter()
        .filter(|p| brand_filter.is_empty() || p.brand.as_deref() == Some(brand_filter.as_str()))
        .filter(|p| {
            search.is_empty()
                || p.name.to_lowercase().contains(&search)
                || p.sku.to_lowercase().contains(&search)
                || p.brand
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
        })
        .collect();

    match sort.as_str() {
        "name_desc" => filtered.sort_by(|a, b| b.name.cmp(&a.name)),
        "brand_asc" => filtered.sort_by(|a, b| a.brand.cmp(&b.brand).then(a.name.cmp(&b.name))),
        "brand_desc" => filtered.sort_by(|a, b| b.brand.cmp(&a.brand).then(a.name.cmp(&b.name))),
        "category_asc" => {
            filtered.sort_by(|a, b| a.category.cmp(&b.category).then(a.name.cmp(&b.name)))
        }
        "category_desc" => {
            filtered.sort_by(|a, b| b.category.cmp(&a.category).then(a.name.cmp(&b.name)))
        }
        _ => filtered.sort_by(|a, b| a.name.cmp(&b.name)),
    }

    let products: Vec<_> = filtered
        .into_iter()
        .map(|p| {
            let (total_qty, in_stock_qty, on_loan_qty, sold_qty) =
                counts.get(&p.id).copied().unwrap_or((0, 0, 0, 0));
            serde_json::json!({
                "id": p.id,
                "sku": p.sku,
                "name": p.name,
                "brand": p.brand,
                "category": p.category,
                "tracking_type": p.tracking_type,
                "total_qty": total_qty,
                "in_stock_qty": in_stock_qty,
                "on_loan_qty": on_loan_qty,
                "sold_qty": sold_qty,
            })
        })
        .collect();

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "products": products })).into_response());
    }
    let ctx = build_view_context(&request, "inventory.index").await;
    Ok(laravel::view::view(
        "inventory.index",
        serde_json::json!({
            "ctx": ctx,
            "products": products,
            "filters": { "search": search_raw, "sort": sort },
        }),
    )
    .into_response())
}

pub async fn show_product(
    Path(product_id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let product = Product::find_or_fail(product_id).await?;
    let search = q
        .get("search")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let loc_filter = q.get("location_id").and_then(|s| s.parse::<i64>().ok());
    let status_filter = q.get("status").cloned().unwrap_or_default();

    let rows = db::query!(
        "WITH latest_loans AS (
            SELECT inventory_item_id, loan_form_no, person_in_charge,
                   CAST(loan_start_date AS TEXT) AS loan_start_txt,
                   CAST(loan_end_date AS TEXT) AS loan_end_txt,
                   ROW_NUMBER() OVER (PARTITION BY inventory_item_id ORDER BY id DESC) AS rn
            FROM inventory_transactions
            WHERE transaction_type = 'dispatch_loan'
        )
        SELECT ii.id, ii.serial_number, ii.batch_no, ii.quantity,
               CAST(ii.unit_cost AS DOUBLE PRECISION) AS unit_cost,
               ii.location_id, ii.client_id, ii.status,
               l.name AS location_name, c.company_name AS client_name,
               ll.loan_form_no, ll.person_in_charge, ll.loan_start_txt, ll.loan_end_txt
        FROM inventory_items ii
        LEFT JOIN locations l ON l.id = ii.location_id
        LEFT JOIN clients c ON c.id = ii.client_id
        LEFT JOIN latest_loans ll ON ll.inventory_item_id = ii.id AND ll.rn = 1
        WHERE ii.product_id = {product_id} AND ii.status != 'sold'
        ORDER BY ii.created_at DESC, ii.id DESC"
    )
    .select()
    .await?;

    let mut items = Vec::new();
    for r in &rows {
        let sn: Option<String> = r.try_get("serial_number")?;
        let lid: i64 = r.try_get("location_id")?;
        let st: String = r.try_get("status")?;

        if !search.is_empty() && !sn.as_deref().unwrap_or("").to_lowercase().contains(&search) {
            continue;
        }
        if let Some(want_lid) = loc_filter
            && lid != want_lid
        {
            continue;
        }
        if !status_filter.is_empty() && st != status_filter {
            continue;
        }
        items.push(serde_json::json!({
            "id": r.try_get::<i64>("id")?,
            "serial_number": sn,
            "batch_no": r.try_get::<Option<String>>("batch_no")?,
            "quantity": r.try_get::<i32>("quantity")?,
            "unit_cost": r.try_get::<Option<f64>>("unit_cost")?,
            "location_id": lid,
            "location_name": r.try_get::<Option<String>>("location_name")?,
            "client_id": r.try_get::<Option<i64>>("client_id")?,
            "client_name": r.try_get::<Option<String>>("client_name")?,
            "status": st,
            "loan_form_no": r.try_get::<Option<String>>("loan_form_no")?,
            "loan_end_date": r.try_get::<Option<String>>("loan_end_txt")?,
        }));
    }

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "product": product,
            "items": items,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "inventory.product").await;
    Ok(laravel::view::view(
        "inventory.product",
        serde_json::json!({
            "ctx": ctx,
            "product": product,
            "items": items,
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    let categories = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let products = Product::query().order_by(Product::name.asc()).get().await?;
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::branch.asc())
        .order_by(Location::floor.asc())
        .order_by(Location::name.asc())
        .get()
        .await?;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "categories": categories,
            "products": products,
            "locations": locations,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "inventory.create").await;
    Ok(laravel::view::view(
        "inventory.create",
        serde_json::json!({
            "ctx": ctx,
            "categories": categories,
            "products": products,
            "locations": locations,
        }),
    )
    .into_response())
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Redirect> {
    let form = parse_stock_in_request(&request)?;

    let mut errs = InvalidInput::new();
    let product_opt = match form.product_id {
        Some(id) => Product::find(id).await?,
        None => None,
    };
    let pid = if let Some(ref p) = product_opt {
        p.id
    } else {
        errs.add("product_id", "A valid product is required.");
        0
    };
    let is_bulk = product_opt.as_ref().is_some_and(Product::is_bulk);
    let product_name = product_opt
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_default();

    let lid = match form.location_id {
        Some(id)
            if Location::active()
                .filter(Location::id.eq(id))
                .first()
                .await?
                .is_some() =>
        {
            id
        }
        _ => {
            errs.add(
                "location_id",
                "A valid receiving warehouse rack is required.",
            );
            0
        }
    };

    let bulk_qty: i32 = if is_bulk {
        match form
            .quantity
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse::<i32>().ok())
        {
            Some(q) if q >= 1 => q,
            _ => {
                errs.add("quantity", "Bulk quantity must be at least 1.");
                0
            }
        }
    } else {
        0
    };

    let serials: Vec<String> = if is_bulk {
        Vec::new()
    } else {
        form.serial_numbers
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };

    if !is_bulk {
        if serials.is_empty() {
            errs.add(
                "serial_numbers",
                "You must add at least one serial number to the table.",
            );
        }

        let mut seen = HashSet::new();
        for sn in &serials {
            if !seen.insert(sn.clone()) {
                errs.add(
                    "serial_numbers",
                    "You entered the same serial number twice in the table.",
                );
                break;
            }
        }

        if errs.is_empty() {
            for sn in &serials {
                let exists =
                    db::query!("SELECT id FROM inventory_items WHERE serial_number = {sn} LIMIT 1")
                        .select_one()
                        .await?
                        .is_some();
                if exists {
                    errs.add(
                        "serial_numbers",
                        "One of the serial numbers you entered is already in the database.",
                    );
                    break;
                }
            }
        }
    }

    if !errs.is_empty() {
        return Ok(Redirect::to("/inventory/create")
            .with_input(&request)
            .with_errors(errs));
    }

    let batch_no = form
        .batch_no
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let unit_cost_val = form
        .unit_cost
        .as_deref()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    let unit_cost_str = format!("{unit_cost_val:.2}");
    let notes = match &batch_no {
        Some(b) => format!("Received into stock (Batch: {b})"),
        None => "Received into stock".to_string(),
    };
    let uid = user.id;
    let now = laravel::now();

    if is_bulk {
        db::transaction(async |tx| {
            let existing = if let Some(ref b) = batch_no {
                db::query!(
                    tx,
                    "SELECT id FROM inventory_items
                     WHERE product_id = {pid} AND location_id = {lid} AND status = 'in_stock'
                       AND serial_number IS NULL AND batch_no = {b}
                     LIMIT 1"
                )
                .select_one()
                .await?
            } else {
                db::query!(
                    tx,
                    "SELECT id FROM inventory_items
                     WHERE product_id = {pid} AND location_id = {lid} AND status = 'in_stock'
                       AND serial_number IS NULL AND batch_no IS NULL
                     LIMIT 1"
                )
                .select_one()
                .await?
            };

            let iid: i64 = if let Some(row) = existing {
                let existing_id: i64 = row.try_get("id")?;
                db::query!(
                    tx,
                    "UPDATE inventory_items
                     SET quantity = quantity + {bulk_qty}, unit_cost = {unit_cost_str}, updated_at = {now}
                     WHERE id = {existing_id}"
                )
                .update()
                .await?;
                existing_id
            } else {
                db::query!(
                    tx,
                    "INSERT INTO inventory_items (product_id, location_id, serial_number, batch_no, unit_cost, quantity, status, created_at, updated_at)
                     VALUES ({pid}, {lid}, NULL, {batch_no}, {unit_cost_str}, {bulk_qty}, 'in_stock', {now}, {now})"
                )
                .insert()
                .await?;

                db::query!(
                    tx,
                    "SELECT id FROM inventory_items
                     WHERE product_id = {pid} AND location_id = {lid} AND status = 'in_stock' AND serial_number IS NULL
                     ORDER BY id DESC LIMIT 1"
                )
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("inserted bulk item missing"))?
                .try_get("id")?
            };

            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, batch_no, unit_cost, quantity, notes, created_at, updated_at)
                 VALUES ({iid}, {uid}, 'stock_in', NULL, {lid}, NULL, 'in_stock', {batch_no}, {unit_cost_str}, {bulk_qty}, {notes}, {now}, {now})"
            )
            .insert()
            .await?;
            Ok(())
        })
        .await?;

        return Ok(Redirect::to("/inventory").with(
            "success",
            format!("Successfully stocked in {bulk_qty} bulk units of {product_name}."),
        ));
    }

    let count = serials.len();

    db::transaction(async |tx| {
        for sn in &serials {
            db::query!(
                tx,
                "INSERT INTO inventory_items (product_id, location_id, serial_number, batch_no, unit_cost, quantity, status, created_at, updated_at)
                 VALUES ({pid}, {lid}, {sn}, {batch_no}, {unit_cost_str}, 1, 'in_stock', {now}, {now})"
            )
            .insert()
            .await?;

            let iid: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = {sn} LIMIT 1")
                .select_one()
                .await?
                .ok_or_else(|| laravel::Error::msg("inserted item missing"))?
                .try_get("id")?;

            db::query!(
                tx,
                "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, batch_no, unit_cost, quantity, notes, created_at, updated_at)
                 VALUES ({iid}, {uid}, 'stock_in', NULL, {lid}, NULL, 'in_stock', {batch_no}, {unit_cost_str}, 1, {notes}, {now}, {now})"
            )
            .insert()
            .await?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::to("/inventory").with(
        "success",
        format!("{count} new hardware items successfully added to stock."),
    ))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    let categories = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let products = Product::query().order_by(Product::name.asc()).get().await?;
    let locations = Location::active()
        .order_by(Location::r#type.asc())
        .order_by(Location::name.asc())
        .get()
        .await?;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "item": item,
            "categories": categories,
            "products": products,
            "locations": locations,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "inventory.edit").await;
    Ok(laravel::view::view(
        "inventory.edit",
        serde_json::json!({
            "ctx": ctx,
            "item": item,
            "categories": categories,
            "products": products,
            "locations": locations,
        }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: UpdateItemInput = request.parse()?;
    let sn = input.serial_number.trim().to_string();

    if sn.is_empty() {
        return Ok(Redirect::to(format!("/inventory/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("serial_number", "Serial number is required.")));
    }

    // Validate serial_number uniqueness excluding self (prevents 500 DB unique error)
    let dup = db::query!(
        "SELECT id FROM inventory_items WHERE serial_number = {sn} AND id != {id} LIMIT 1"
    )
    .select_one()
    .await?
    .is_some();
    if dup {
        return Ok(Redirect::to(format!("/inventory/{id}/edit"))
            .with_input(&request)
            .with_errors(
                InvalidInput::new().with("serial_number", "This serial number is already taken."),
            ));
    }

    let now = laravel::now();
    let pid = input.product_id;
    let lid = input.location_id;

    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE inventory_items SET product_id = {pid}, location_id = {lid}, serial_number = {sn}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        if item.status.as_str() == "on_loan"
            && let Some(days) = input.extend_days
            && days >= 1
        {
            let loan_row = db::query!(
                tx,
                "SELECT id, CAST(loan_end_date AS TEXT) AS end_txt
                 FROM inventory_transactions
                 WHERE inventory_item_id = {id} AND transaction_type = 'dispatch_loan'
                 ORDER BY id DESC LIMIT 1"
            )
            .select_one()
            .await?;

            if let Some(row) = loan_row
                && let Some(end_txt) = row.try_get::<Option<String>>("end_txt")?
                && let Ok(parsed_date) = end_txt.parse::<laravel::time::civil::Date>()
            {
                let tx_id: i64 = row.try_get("id")?;
                let new_end = parsed_date
                    .checked_add(days.days())
                    .map_err(|e| laravel::Error::msg(e.to_string()))?;
                db::query!(
                    tx,
                    "UPDATE inventory_transactions SET loan_end_date = {new_end}, updated_at = {now} WHERE id = {tx_id}"
                )
                .update()
                .await?;
            }
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::to("/inventory").with("success", "Hardware details updated successfully."))
}

pub async fn loan_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "in_stock" {
        return Ok(Redirect::to("/inventory")
            .with("error", "Only items currently in stock can be loaned out.")
            .into_response());
    }
    let clients = Client::query()
        .order_by(Client::company_name.asc())
        .get()
        .await?;
    let locations = Location::active()
        .filter(Location::r#type.eq("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(axum::Json(
            serde_json::json!({ "item": item, "clients": clients, "locations": locations }),
        )
        .into_response());
    }
    let ctx = build_view_context(&request, "inventory.loan").await;
    Ok(laravel::view::view(
        "inventory.loan",
        serde_json::json!({ "ctx": ctx, "item": item, "clients": clients, "locations": locations }),
    )
    .into_response())
}

pub async fn process_loan(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: LoanInput = request.parse()?;
    if input.loan_end_date.as_str() < input.loan_start_date.as_str() {
        return Ok(Redirect::to(format!("/inventory/{id}/loan"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "loan_end_date",
                "Loan end date must be on or after start date.",
            )));
    }

    let now = laravel::now();
    let uid = user.id;
    let cid = input.client_id;
    let lid = input.location_id;
    let pic = input.person_in_charge.trim().to_string();
    let lf = input.loan_form_no.trim().to_string();
    let start = input.loan_start_date.trim().to_string();
    let end = input.loan_end_date.trim().to_string();
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT id, location_id, quantity, status FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "in_stock" {
            return Ok(false);
        }
        let old_loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'on_loan', client_id = {cid}, location_id = {lid}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, loan_form_no, loan_start_date, loan_end_date, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'dispatch_loan', {old_loc}, {lid}, 'in_stock', 'on_loan', {qty}, {pic}, {lf}, {start}, {end}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(Redirect::to("/inventory")
            .with("error", "Only items currently in stock can be loaned out."));
    }
    Ok(Redirect::to("/inventory").with("success", "Hardware successfully dispatched on loan."))
}

pub async fn return_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "on_loan" {
        return Ok(Redirect::to("/inventory")
            .with("error", "Only items currently on loan can be returned.")
            .into_response());
    }
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(
            axum::Json(serde_json::json!({ "item": item, "locations": locations })).into_response(),
        );
    }
    let ctx = build_view_context(&request, "inventory.return").await;
    Ok(laravel::view::view(
        "inventory.return",
        serde_json::json!({ "ctx": ctx, "item": item, "locations": locations }),
    )
    .into_response())
}

pub async fn process_return(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: ReturnInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let lid = input.location_id;
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "on_loan" {
            return Ok(false);
        }
        let old_loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'in_stock', location_id = {lid}, client_id = NULL, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'loan_return', {old_loc}, {lid}, 'on_loan', 'in_stock', {qty}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    let dest = if input.redirect_to.as_deref() == Some("dashboard") {
        "/dashboard"
    } else {
        "/inventory"
    };

    if !ok {
        return Ok(
            Redirect::to(dest).with("error", "Only items currently on loan can be returned.")
        );
    }
    Ok(Redirect::to(dest).with(
        "success",
        "Hardware successfully returned and placed back into stock.",
    ))
}

pub async fn process_extend(
    Authenticated(_user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: ExtendLoanInput = request.parse()?;
    let dest = if input.redirect_to.as_deref() == Some("dashboard") {
        "/dashboard"
    } else {
        "/inventory"
    };
    if input.extend_days < 1 {
        return Ok(Redirect::to(dest).with("error", "Extension days must be at least 1 day."));
    }

    let now = laravel::now();
    let days = input.extend_days;
    let extra_note = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let new_end_opt = db::transaction(async |tx| {
        let row = db::query!(tx, "SELECT status FROM inventory_items WHERE id = {id} LIMIT 1")
            .select_one()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "on_loan" {
            return Ok(None);
        }

        let loan_row = db::query!(
            tx,
            "SELECT id, CAST(loan_end_date AS TEXT) AS end_txt, notes
             FROM inventory_transactions
             WHERE inventory_item_id = {id} AND transaction_type = 'dispatch_loan'
             ORDER BY id DESC LIMIT 1"
        )
        .select_one()
        .await?;

        let Some(lr) = loan_row else {
            return Ok(None);
        };
        let tx_id: i64 = lr.try_get("id")?;
        let base_date = lr
            .try_get::<Option<String>>("end_txt")?
            .and_then(|s| s.parse::<laravel::time::civil::Date>().ok())
            .unwrap_or_else(|| now.date());
        let new_end = base_date
            .checked_add(days.days())
            .map_err(|e| laravel::Error::msg(e.to_string()))?;

        let updated_notes = match (lr.try_get::<Option<String>>("notes")?, extra_note) {
            (Some(existing), Some(add)) if !existing.is_empty() => Some(format!("{existing} | Extended +{days}d: {add}")),
            (_, Some(add)) => Some(format!("Extended +{days}d: {add}")),
            (existing, None) => existing,
        };

        db::query!(
            tx,
            "UPDATE inventory_transactions SET loan_end_date = {new_end}, notes = {updated_notes}, updated_at = {now} WHERE id = {tx_id}"
        )
        .update()
        .await?;

        Ok(Some(new_end.to_string()))
    })
    .await?;

    match new_end_opt {
        Some(new_end) => Ok(Redirect::to(dest).with(
            "success",
            format!("Loan extended by {days} day(s). New due date: {new_end}."),
        )),
        None => {
            Ok(Redirect::to(dest).with("error", "Only items currently on loan can be extended."))
        }
    }
}

pub async fn process_issue_bulk(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: IssueBulkInput = request.parse()?;
    let row = db::query!(
        "SELECT ii.id, ii.product_id, ii.location_id, ii.quantity, ii.status, ii.batch_no,
                CAST(ii.unit_cost AS DOUBLE PRECISION) AS unit_cost, p.tracking_type
         FROM inventory_items ii
         JOIN products p ON p.id = ii.product_id
         WHERE ii.id = {id} LIMIT 1"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(404))?;

    let product_id: i64 = row.try_get("product_id")?;
    let location_id: i64 = row.try_get("location_id")?;
    let available_qty: i32 = row.try_get("quantity")?;
    let status: String = row.try_get("status")?;
    let batch_no: Option<String> = row.try_get("batch_no")?;
    let unit_cost_val: Option<f64> = row.try_get("unit_cost")?;
    let tracking_type: String = row.try_get("tracking_type")?;
    let dest = format!("/inventory/product/{product_id}");

    if tracking_type != "bulk" {
        return Ok(Redirect::to(&dest).with(
            "error",
            "Bulk issuance is only available for bulk-tracked items.",
        ));
    }
    if status != "in_stock" {
        return Ok(Redirect::to(&dest).with("error", "Only in-stock bulk items can be issued."));
    }

    let qty = match input.quantity.trim().parse::<i32>() {
        Ok(q) if q >= 1 => q,
        _ => {
            return Ok(Redirect::to(&dest).with("error", "Quantity to issue must be at least 1."));
        }
    };
    if qty > available_qty {
        return Ok(Redirect::to(&dest).with(
            "error",
            format!("Cannot issue {qty} units; only {available_qty} available in stock."),
        ));
    }

    let project_name = input.project_name.trim().to_string();
    let person_in_charge = input.person_in_charge.trim().to_string();
    if project_name.is_empty() || person_in_charge.is_empty() {
        return Ok(
            Redirect::to(&dest).with("error", "Project name and person in charge are required.")
        );
    }

    let note_txt = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let tx_notes = match note_txt {
        Some(n) => format!("Issued {qty} unit(s) to project '{project_name}'. {n}"),
        None => format!("Issued {qty} unit(s) to project '{project_name}'."),
    };
    let unit_cost_str = unit_cost_val.map(|v| format!("{v:.2}"));
    let uid = user.id;
    let now = laravel::now();

    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE inventory_items SET quantity = quantity - {qty}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, reference_number, person_in_charge, batch_no, unit_cost, quantity, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'bulk_out', {location_id}, NULL, 'in_stock', 'in_house_used', {project_name}, {person_in_charge}, {batch_no}, {unit_cost_str}, {qty}, {tx_notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::to(&dest).with(
        "success",
        format!("Successfully issued {qty} units to project '{project_name}'."),
    ))
}

pub async fn convert_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "on_loan" {
        return Ok(Redirect::to("/inventory")
            .with(
                "error",
                "Only items currently on loan can be converted to a sale.",
            )
            .into_response());
    }
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "item": item })).into_response());
    }
    let ctx = build_view_context(&request, "inventory.convert").await;
    Ok(laravel::view::view(
        "inventory.convert",
        serde_json::json!({ "ctx": ctx, "item": item }),
    )
    .into_response())
}

pub async fn process_convert(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: ConvertInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let pic = input.person_in_charge.trim().to_string();
    let po_cust = input.po_customer.trim().to_string();
    let po_supp = input.po_supplier.trim().to_string();
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "on_loan" {
            return Ok(false);
        }
        let loc_id: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;

        let last_loan = db::query!(
            tx,
            "SELECT loan_form_no FROM inventory_transactions WHERE inventory_item_id = {id} AND transaction_type = 'dispatch_loan' ORDER BY id DESC LIMIT 1"
        )
        .select_one()
        .await?;
        let loan_form_no: Option<String> = last_loan.and_then(|r| r.try_get("loan_form_no").ok().flatten());

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'sold', updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, loan_form_no, po_customer, po_supplier, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'convert_to_sale', {loc_id}, {loc_id}, 'on_loan', 'sold', {qty}, {pic}, {loan_form_no}, {po_cust}, {po_supp}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    let dest = if input.redirect_to.as_deref() == Some("dashboard") {
        "/dashboard"
    } else {
        "/inventory"
    };

    if !ok {
        return Ok(Redirect::to(dest).with(
            "error",
            "Only items currently on loan can be converted to a sale.",
        ));
    }
    Ok(Redirect::to(dest).with(
        "success",
        "Hardware successfully converted to a permanent sale.",
    ))
}

pub async fn sell_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "in_stock" {
        return Ok(Redirect::to("/inventory")
            .with(
                "error",
                "Only items currently in stock can be sold directly.",
            )
            .into_response());
    }
    let clients = Client::query()
        .order_by(Client::company_name.asc())
        .get()
        .await?;
    let locations = Location::active()
        .filter(Location::r#type.eq("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(axum::Json(
            serde_json::json!({ "item": item, "clients": clients, "locations": locations }),
        )
        .into_response());
    }
    let ctx = build_view_context(&request, "inventory.sell").await;
    Ok(laravel::view::view(
        "inventory.sell",
        serde_json::json!({ "ctx": ctx, "item": item, "clients": clients, "locations": locations }),
    )
    .into_response())
}

pub async fn process_sell(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: SellInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let cid = input.client_id;
    let lid = input.location_id;
    let pic = input.person_in_charge.trim().to_string();
    let po_cust = input.po_customer.trim().to_string();
    let po_supp = input.po_supplier.trim().to_string();
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "in_stock" {
            return Ok(false);
        }
        let old_loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'sold', client_id = {cid}, location_id = {lid}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, person_in_charge, po_customer, po_supplier, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'direct_sale', {old_loc}, {lid}, 'in_stock', 'sold', {qty}, {pic}, {po_cust}, {po_supp}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(Redirect::to("/inventory").with(
            "error",
            "Only items currently in stock can be sold directly.",
        ));
    }
    Ok(Redirect::to("/inventory").with(
        "success",
        "Hardware successfully sold and dispatched to client.",
    ))
}

pub async fn transfer_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "in_stock" {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id))
                .with(
                    "error",
                    "Only in-stock hardware can be transferred between warehouse racks.",
                )
                .into_response(),
        );
    }
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .filter(Location::id.ne(item.location_id))
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(
            axum::Json(serde_json::json!({ "item": item, "locations": locations })).into_response(),
        );
    }
    let ctx = build_view_context(&request, "inventory.transfer").await;
    Ok(laravel::view::view(
        "inventory.transfer",
        serde_json::json!({ "ctx": ctx, "item": item, "locations": locations }),
    )
    .into_response())
}

pub async fn process_transfer(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: TransferInput = request.parse()?;
    if input.to_location_id == item.location_id {
        return Ok(Redirect::to(format!("/inventory/{id}/transfer"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with(
                "to_location_id",
                "Destination rack must be different from current rack.",
            )));
    }

    let now = laravel::now();
    let uid = user.id;
    let new_loc = input.to_location_id;
    let ref_no = input
        .reference_number
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Relocated internally between warehouse racks.");

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "in_stock" {
            return Ok(false);
        }
        let old_loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET location_id = {new_loc}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, reference_number, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'transfer', {old_loc}, {new_loc}, {status}, {status}, {qty}, {batch_no}, {unit_cost}, {ref_no}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
                "error",
                "Only in-stock hardware can be transferred between warehouse racks.",
            ),
        );
    }
    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
            "success",
            "Hardware unit successfully transferred to new location.",
        ),
    )
}

pub async fn reserve_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "in_stock" {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id))
                .with(
                    "error",
                    "Only in-stock hardware can be placed on reservation.",
                )
                .into_response(),
        );
    }
    let clients = Client::query()
        .order_by(Client::company_name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(
            axum::Json(serde_json::json!({ "item": item, "clients": clients })).into_response(),
        );
    }
    let ctx = build_view_context(&request, "inventory.reserve").await;
    Ok(laravel::view::view(
        "inventory.reserve",
        serde_json::json!({ "ctx": ctx, "item": item, "clients": clients }),
    )
    .into_response())
}

pub async fn process_reserve(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: ReserveInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let cid = input.client_id;
    let pic = input.person_in_charge.trim().to_string();
    let proj = input
        .project_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Reserved for client staging or project.");

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "in_stock" {
            return Ok(false);
        }
        let loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'reserved', client_id = {cid}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, person_in_charge, reference_number, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'reserve', {loc}, {loc}, 'in_stock', 'reserved', {qty}, {batch_no}, {unit_cost}, {pic}, {proj}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
                "error",
                "Only in-stock hardware can be placed on reservation.",
            ),
        );
    }
    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id))
            .with("success", "Hardware successfully marked as Reserved."),
    )
}

pub async fn process_release_reservation(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: ReleaseInput = request.parse().unwrap_or(ReleaseInput { notes: None });
    let now = laravel::now();
    let uid = user.id;
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Reservation cancelled; returned to active stock.");

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "reserved" {
            return Ok(false);
        }
        let loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'in_stock', client_id = NULL, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'release_reservation', {loc}, {loc}, 'reserved', 'in_stock', {qty}, {batch_no}, {unit_cost}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id))
                .with("error", "Item is not currently reserved."),
        );
    }
    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
            "success",
            "Reservation released. Hardware is back in stock.",
        ),
    )
}

pub async fn rma_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "item": item })).into_response());
    }
    let ctx = build_view_context(&request, "inventory.rma").await;
    Ok(laravel::view::view(
        "inventory.rma",
        serde_json::json!({ "ctx": ctx, "item": item }),
    )
    .into_response())
}

pub async fn process_rma(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: RmaInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let ticket = input.rma_ticket_no.trim().to_string();
    let pic = input.person_in_charge.trim().to_string();
    let extra = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| format!(" | Notes: {n}"))
        .unwrap_or_default();
    let notes = format!(
        "RMA Ticket: {ticket} | Vendor: {} | Defect: {}{extra}",
        input.vendor_name.trim(),
        input.issue_description.trim()
    );

    db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let old_status: String = row.try_get("status")?;
        let loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'rma_defective', updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, person_in_charge, reference_number, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'send_rma', {loc}, NULL, {old_status}, 'rma_defective', {qty}, {batch_no}, {unit_cost}, {pic}, {ticket}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
            "success",
            "Hardware unit logged under RMA / Defective repair.",
        ),
    )
}

pub async fn return_rma_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if item.status.as_str() != "rma_defective" {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id))
                .with("error", "Item is not currently under RMA.")
                .into_response(),
        );
    }
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(
            axum::Json(serde_json::json!({ "item": item, "locations": locations })).into_response(),
        );
    }
    let ctx = build_view_context(&request, "inventory.return_rma").await;
    Ok(laravel::view::view(
        "inventory.return_rma",
        serde_json::json!({ "ctx": ctx, "item": item, "locations": locations }),
    )
    .into_response())
}

pub async fn process_return_rma(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: ReturnRmaInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let lid = input.location_id;
    let pic = input.person_in_charge.trim().to_string();
    let notes = format!("Returned from repair: {}", input.resolution_notes.trim());

    let ok = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let status: String = row.try_get("status")?;
        if status != "rma_defective" {
            return Ok(false);
        }
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'in_stock', location_id = {lid}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, person_in_charge, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'return_rma', NULL, {lid}, 'rma_defective', 'in_stock', {qty}, {batch_no}, {unit_cost}, {pic}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(true)
    })
    .await?;

    if !ok {
        return Ok(
            Redirect::to(format!("/inventory/product/{}", item.product_id))
                .with("error", "Item is not currently under RMA."),
        );
    }
    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
            "success",
            "Repaired hardware received back into warehouse stock.",
        ),
    )
}

pub async fn decommission_form(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let item = InventoryItem::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "item": item })).into_response());
    }
    let ctx = build_view_context(&request, "inventory.decommission").await;
    Ok(laravel::view::view(
        "inventory.decommission",
        serde_json::json!({ "ctx": ctx, "item": item }),
    )
    .into_response())
}

pub async fn process_decommission(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let item = InventoryItem::find_or_fail(id).await?;
    let input: DecommissionInput = request.parse()?;
    let now = laravel::now();
    let uid = user.id;
    let reason = input.reason.trim().to_string();
    let pic = input.person_in_charge.trim().to_string();
    let notes = format!("Decommissioned/Scrapped: {}", input.approval_notes.trim());

    db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT location_id, quantity, status, batch_no, CAST(unit_cost AS TEXT) AS unit_cost_txt FROM inventory_items WHERE id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
        let old_status: String = row.try_get("status")?;
        let loc: i64 = row.try_get("location_id")?;
        let qty: i32 = row.try_get("quantity")?;
        let batch_no: Option<String> = row.try_get("batch_no")?;
        let unit_cost: Option<String> = row.try_get("unit_cost_txt")?;

        db::query!(
            tx,
            "UPDATE inventory_items SET status = 'decommissioned', updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        db::query!(
            tx,
            "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, from_location_id, to_location_id, from_status, to_status, quantity, batch_no, unit_cost, person_in_charge, reference_number, notes, created_at, updated_at)
             VALUES ({id}, {uid}, 'decommission', {loc}, NULL, {old_status}, 'decommissioned', {qty}, {batch_no}, {unit_cost}, {pic}, {reason}, {notes}, {now}, {now})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await?;

    Ok(
        Redirect::to(format!("/inventory/product/{}", item.product_id)).with(
            "success",
            "Hardware unit decommissioned and permanently removed from active stock.",
        ),
    )
}

pub async fn audit(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let filter = AuditFilter {
        transaction_type: q.get("transaction_type").filter(|s| !s.is_empty()).cloned(),
        location_id: q.get("location_id").and_then(|s| s.parse::<i64>().ok()),
        search: q.get("search").filter(|s| !s.is_empty()).cloned(),
    };
    let transactions = query_audit_rows(&filter).await?;

    // Fixed PHP bug: count 'loan_return' (not 'return_loan')
    let kpis = db::query!(
        "SELECT
            COUNT(*) AS total_transactions,
            SUM(CASE WHEN transaction_type = 'stock_in' THEN 1 ELSE 0 END) AS stock_in_count,
            SUM(CASE WHEN transaction_type = 'dispatch_loan' THEN 1 ELSE 0 END) AS loan_out_count,
            SUM(CASE WHEN transaction_type = 'loan_return' THEN 1 ELSE 0 END) AS returns_count,
            SUM(CASE WHEN transaction_type IN ('convert_to_sale', 'direct_sale') THEN 1 ELSE 0 END) AS sales_count
         FROM inventory_transactions"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("failed to aggregate audit KPIs"))?;

    let total_transactions = kpis
        .try_get::<Option<i64>>("total_transactions")?
        .unwrap_or(0);
    let stock_in_count = kpis.try_get::<Option<i64>>("stock_in_count")?.unwrap_or(0);
    let loan_out_count = kpis.try_get::<Option<i64>>("loan_out_count")?.unwrap_or(0);
    let returns_count = kpis.try_get::<Option<i64>>("returns_count")?.unwrap_or(0);
    let sales_count = kpis.try_get::<Option<i64>>("sales_count")?.unwrap_or(0);

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "transactions": transactions,
            "total_transactions": total_transactions,
            "stock_in_count": stock_in_count,
            "loan_out_count": loan_out_count,
            "returns_count": returns_count,
            "sales_count": sales_count,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "audit.index").await;
    Ok(laravel::view::view(
        "inventory.audit",
        serde_json::json!({
            "ctx": ctx,
            "transactions": transactions,
            "total_transactions": total_transactions,
            "stock_in_count": stock_in_count,
            "loan_out_count": loan_out_count,
            "returns_count": returns_count,
            "sales_count": sales_count,
        }),
    )
    .into_response())
}

pub async fn export_audit_csv(
    Query(q): Query<HashMap<String, String>>,
) -> laravel::Result<Response> {
    let filter = AuditFilter {
        transaction_type: q.get("transaction_type").filter(|s| !s.is_empty()).cloned(),
        location_id: q.get("location_id").and_then(|s| s.parse::<i64>().ok()),
        search: q.get("search").filter(|s| !s.is_empty()).cloned(),
    };
    let rows = query_audit_rows(&filter).await?;
    Ok(stream_audit_csv(rows).into_response())
}

pub async fn valuation(request: Request) -> laravel::Result<Response> {
    let report = compute_valuation().await?;
    if request.wants_json() {
        return Ok(axum::Json(report).into_response());
    }
    let ctx = build_view_context(&request, "valuation.index").await;
    Ok(laravel::view::view(
        "inventory.valuation",
        serde_json::json!({ "ctx": ctx, "report": report }),
    )
    .into_response())
}

pub async fn export_valuation_csv() -> laravel::Result<Response> {
    let report = compute_valuation().await?;
    Ok(stream_valuation_csv(report).into_response())
}
