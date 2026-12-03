use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::auth::Authenticated;
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::time::{Dates, ToSpan};
use laravel::validation::InvalidInput;
use serde::Deserialize;

use crate::handlers::view_context::build_view_context;
use crate::models::{Location, Product, PurchaseOrder, Supplier, User};

#[derive(Deserialize)]
pub struct PoItemInput {
    pub product_id: i64,
    pub quantity: i32,
    pub unit_cost: f64,
}

#[derive(Deserialize)]
pub struct StorePoBody {
    pub supplier_id: i64,
    pub order_date: String,
    #[serde(default)]
    pub expected_delivery_date: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub items: Vec<PoItemInput>,
}

#[laravel::input]
struct UpdatePoStatusInput {
    status: String,
}

#[laravel::input]
struct ReceivePoInput {
    location_id: i64,
    #[serde(default)]
    batch_no: Option<String>,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let status_filter = q.get("status").cloned().unwrap_or_default();
    let supplier_filter = q.get("supplier_id").and_then(|s| s.parse::<i64>().ok());
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();

    let rows = db::query!(
        "SELECT po.id, po.po_number, po.supplier_id, po.status,
                CAST(po.order_date AS TEXT) AS order_date_txt,
                CAST(po.expected_delivery_date AS TEXT) AS expected_delivery_txt,
                CAST(po.total_amount AS DOUBLE PRECISION) AS total_amount,
                po.notes, s.name AS supplier_name
         FROM purchase_orders po
         LEFT JOIN suppliers s ON s.id = po.supplier_id
         ORDER BY po.created_at DESC, po.id DESC"
    )
    .select()
    .await?;

    let mut draft_count = 0i64;
    let mut ordered_count = 0i64;
    let mut received_count = 0i64;
    let total_orders_count = rows.len() as i64;
    let mut orders = Vec::new();

    for r in &rows {
        let status: String = r.try_get("status")?;
        match status.as_str() {
            "draft" => draft_count += 1,
            "ordered" => ordered_count += 1,
            "received" => received_count += 1,
            _ => {}
        }

        let sid: Option<i64> = r.try_get("supplier_id")?;
        let po_num: String = r.try_get("po_number")?;
        let notes: Option<String> = r.try_get("notes")?;
        let sup_name: Option<String> = r.try_get("supplier_name")?;

        if !status_filter.is_empty() && status != status_filter {
            continue;
        }
        if let Some(want_sid) = supplier_filter
            && sid != Some(want_sid)
        {
            continue;
        }
        if !search.is_empty() {
            let hit = po_num.to_lowercase().contains(&search)
                || notes
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || sup_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search);
            if !hit {
                continue;
            }
        }

        orders.push(serde_json::json!({
            "id": r.try_get::<i64>("id")?,
            "po_number": po_num,
            "supplier_id": sid,
            "supplier_name": sup_name,
            "status": status,
            "order_date": r.try_get::<Option<String>>("order_date_txt")?,
            "expected_delivery_date": r.try_get::<Option<String>>("expected_delivery_txt")?,
            "total_amount": r.try_get::<f64>("total_amount")?,
            "notes": notes,
        }));
    }

    let suppliers = Supplier::query()
        .order_by(Supplier::name.asc())
        .get()
        .await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "purchase_orders": orders,
            "suppliers": suppliers,
            "draft_count": draft_count,
            "ordered_count": ordered_count,
            "received_count": received_count,
            "total_orders_count": total_orders_count,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "purchase-orders.index").await;
    Ok(laravel::view::view(
        "purchase_orders.index",
        serde_json::json!({
            "ctx": ctx,
            "purchase_orders": orders,
            "suppliers": suppliers,
            "draft_count": draft_count,
            "ordered_count": ordered_count,
            "received_count": received_count,
            "total_orders_count": total_orders_count,
            "filters": { "search": search_raw, "status": status_filter },
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    let suppliers = Supplier::query()
        .order_by(Supplier::name.asc())
        .get()
        .await?;
    let products = Product::query().order_by(Product::name.asc()).get().await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "suppliers": suppliers,
            "products": products,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "purchase-orders.create").await;
    let today = laravel::now().date().to_string();
    Ok(laravel::view::view(
        "purchase_orders.create",
        serde_json::json!({
            "ctx": ctx,
            "suppliers": suppliers,
            "products": products,
            "today": today,
        }),
    )
    .into_response())
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    axum::Json(body): axum::Json<StorePoBody>,
) -> laravel::Result<Redirect> {
    if body.items.is_empty() {
        return Ok(Redirect::to("/purchase-orders/create").with_errors(
            InvalidInput::new().with("items", "At least one line item is required."),
        ));
    }

    if let Some(ref exp) = body.expected_delivery_date
        && !exp.trim().is_empty()
        && exp.as_str() < body.order_date.as_str()
    {
        return Ok(
            Redirect::to("/purchase-orders/create").with_errors(InvalidInput::new().with(
                "expected_delivery_date",
                "Expected delivery date must be on or after order date.",
            )),
        );
    }

    let sid = body.supplier_id;
    let sup_exists = db::query!("SELECT id FROM suppliers WHERE id = {sid} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if !sup_exists {
        return Ok(Redirect::to("/purchase-orders/create").with_errors(
            InvalidInput::new().with("supplier_id", "Selected supplier does not exist."),
        ));
    }

    let ym = laravel::now().format("%Y%m").to_string();
    let prefix_like = format!("PO-{ym}-%");
    let now = laravel::now();
    let total_amount: f64 = body
        .items
        .iter()
        .map(|i| f64::from(i.quantity.max(0)) * i.unit_cost.max(0.0))
        .sum();
    let total_str = format!("{total_amount:.2}");

    let (po_id, po_number) = db::transaction(async |tx| {
        let count_row = db::query!(
            tx,
            "SELECT COUNT(*) AS cnt FROM purchase_orders WHERE po_number LIKE {prefix_like}"
        )
        .select_one()
        .await?;
        let seq = count_row
            .and_then(|r| r.try_get::<Option<i64>>("cnt").ok().flatten())
            .unwrap_or(0)
            + 1;
        let po_num = format!("PO-{ym}-{seq:04}");

        let sup_id = body.supplier_id;
        let order_date = body.order_date.trim();
        let exp_date = body
            .expected_delivery_date
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let notes = body.notes.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let uid = user.id;

        db::query!(
            tx,
            "INSERT INTO purchase_orders (po_number, supplier_id, status, order_date, expected_delivery_date, total_amount, notes, created_by, created_at, updated_at)
             VALUES ({po_num}, {sup_id}, 'draft', {order_date}, {exp_date}, {total_str}, {notes}, {uid}, {now}, {now})"
        )
        .insert()
        .await?;

        let po_row = db::query!(tx, "SELECT id FROM purchase_orders WHERE po_number = {po_num} LIMIT 1")
            .select_one()
            .await?
            .ok_or_else(|| laravel::Error::msg("inserted PO missing"))?;
        let po_id: i64 = po_row.try_get("id")?;

        for item in &body.items {
            let pid = item.product_id;
            let qty = item.quantity.max(1);
            let cost = item.unit_cost.max(0.0);
            let line_total = f64::from(qty) * cost;
            let cost_str = format!("{cost:.2}");
            let line_str = format!("{line_total:.2}");

            db::query!(
                tx,
                "INSERT INTO purchase_order_items (purchase_order_id, product_id, quantity_ordered, quantity_received, unit_cost, total_cost, created_at, updated_at)
                 VALUES ({po_id}, {pid}, {qty}, 0, {cost_str}, {line_str}, {now}, {now})"
            )
            .insert()
            .await?;
        }

        Ok((po_id, po_num))
    })
    .await?;

    Ok(Redirect::to(format!("/purchase-orders/{po_id}")).with(
        "success",
        format!("Purchase Order {po_number} successfully created."),
    ))
}

pub async fn show(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let po = PurchaseOrder::query()
        .with((
            PurchaseOrder::supplier,
            PurchaseOrder::creator,
            PurchaseOrder::items,
        ))
        .filter(PurchaseOrder::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "purchase_order": po,
            "locations": locations,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "purchase-orders.show").await;
    Ok(laravel::view::view(
        "purchase_orders.show",
        serde_json::json!({
            "ctx": ctx,
            "purchase_order": po,
            "locations": locations,
        }),
    )
    .into_response())
}

pub async fn update_status(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let _po = PurchaseOrder::find_or_fail(id).await?;
    let input: UpdatePoStatusInput = request.parse()?;
    let status = input.status.trim().to_string();
    if !matches!(status.as_str(), "draft" | "ordered" | "cancelled") {
        return Ok(Redirect::to(format!("/purchase-orders/{id}"))
            .with_errors(InvalidInput::new().with("status", "Invalid PO status.")));
    }

    let now = laravel::now();
    db::query!("UPDATE purchase_orders SET status = {status}, updated_at = {now} WHERE id = {id}")
        .update()
        .await?;

    Ok(Redirect::to(format!("/purchase-orders/{id}"))
        .with("success", format!("PO status updated to {status}.")))
}

pub async fn receive(
    Authenticated(user): Authenticated<User>,
    Path(id): Path<i64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let input: ReceivePoInput = request.parse()?;
    let loc_exists = Location::active()
        .filter(Location::id.eq(input.location_id))
        .first()
        .await?
        .is_some();
    if !loc_exists {
        return Ok(Redirect::to(format!("/purchase-orders/{id}"))
            .with_errors(InvalidInput::new().with("location_id", "Invalid receiving location.")));
    }

    let now = laravel::now();
    let stamp = now.format("%y%m%d%H%M").to_string();
    let uid = user.id;
    let loc_id = input.location_id;

    let result = db::transaction(async |tx| {
        let po_row = db::query!(
            tx,
            "SELECT po.id, po.po_number, po.status, s.name AS supplier_name
             FROM purchase_orders po
             LEFT JOIN suppliers s ON s.id = po.supplier_id
             WHERE po.id = {id} LIMIT 1"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;

        let po_status: String = po_row.try_get("status")?;
        if po_status == "received" {
            return Ok(None);
        }
        let po_number: String = po_row.try_get("po_number")?;
        let supplier_name: String = po_row
            .try_get::<Option<String>>("supplier_name")?
            .unwrap_or_default();
        let batch_no = input
            .batch_no
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("LOT-{po_number}"));

        let items = db::query!(
            tx,
            "SELECT poi.id, poi.product_id, poi.quantity_ordered, poi.quantity_received,
                    CAST(poi.unit_cost AS DOUBLE PRECISION) AS unit_cost, p.sku
             FROM purchase_order_items poi
             JOIN products p ON p.id = poi.product_id
             WHERE poi.purchase_order_id = {id}"
        )
        .select()
        .await?;

        let mut total_created = 0i64;
        for row in &items {
            let poi_id: i64 = row.try_get("id")?;
            let pid: i64 = row.try_get("product_id")?;
            let ordered: i32 = row.try_get("quantity_ordered")?;
            let received: i32 = row.try_get("quantity_received")?;
            let unit_cost: f64 = row.try_get("unit_cost")?;
            let sku: String = row.try_get("sku")?;
            let remaining = ordered - received;
            if remaining <= 0 {
                continue;
            }
            let cost_str = format!("{unit_cost:.2}");
            let notes = format!("Received from Supplier: {supplier_name} under {po_number}");

            for idx in 1..=remaining {
                // Deterministic suffix avoids PHP rand(100,999) collision risk
                let sn = format!("{sku}-{stamp}-{poi_id}-{idx:03}");
                db::query!(
                    tx,
                    "INSERT INTO inventory_items (product_id, location_id, serial_number, batch_no, unit_cost, quantity, status, created_at, updated_at)
                     VALUES ({pid}, {loc_id}, {sn}, {batch_no}, {cost_str}, 1, 'in_stock', {now}, {now})"
                )
                .insert()
                .await?;

                let inv_id: i64 = db::query!(tx, "SELECT id FROM inventory_items WHERE serial_number = {sn} LIMIT 1")
                    .select_one()
                    .await?
                    .ok_or_else(|| laravel::Error::msg("inserted inventory item missing"))?
                    .try_get("id")?;

                db::query!(
                    tx,
                    "INSERT INTO inventory_transactions (inventory_item_id, user_id, transaction_type, to_location_id, to_status, quantity, batch_no, unit_cost, po_supplier, notes, created_at, updated_at)
                     VALUES ({inv_id}, {uid}, 'stock_in', {loc_id}, 'in_stock', 1, {batch_no}, {cost_str}, {po_number}, {notes}, {now}, {now})"
                )
                .insert()
                .await?;

                total_created += 1;
            }

            db::query!(
                tx,
                "UPDATE purchase_order_items SET quantity_received = {ordered}, updated_at = {now} WHERE id = {poi_id}"
            )
            .update()
            .await?;
        }

        db::query!(
            tx,
            "UPDATE purchase_orders SET status = 'received', updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;

        Ok(Some(total_created))
    })
    .await?;

    match result {
        None => Ok(Redirect::to(format!("/purchase-orders/{id}"))
            .with("error", "This purchase order has already been marked as received.")),
        Some(count) => Ok(Redirect::to(format!("/purchase-orders/{id}")).with(
            "success",
            format!("PO received! {count} hardware units were serialized and placed into warehouse stock."),
        )),
    }
}

pub async fn auto_draft_from_low_stock(
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<Redirect> {
    let prod_rows = db::query!(
        "SELECT p.id, p.min_stock_level, COALESCE(CAST(p.unit_price AS DOUBLE PRECISION), 0.0) AS unit_price,
                SUM(CASE WHEN ii.status = 'in_stock' THEN 1 ELSE 0 END) AS in_stock_qty
         FROM products p
         LEFT JOIN inventory_items ii ON ii.product_id = p.id
         GROUP BY p.id, p.min_stock_level, p.unit_price"
    )
    .select()
    .await?;

    let mut low_stock = Vec::new();
    for r in &prod_rows {
        let pid: i64 = r.try_get("id")?;
        let min_lvl: i32 = r.try_get("min_stock_level")?;
        let unit_price: f64 = r.try_get("unit_price")?;
        let in_stock_qty: i64 = r.try_get::<Option<i64>>("in_stock_qty")?.unwrap_or(0);
        // Preserve PHP filter threshold (2) vs reorder threshold (5) quirk
        let filter_threshold = if min_lvl > 0 { i64::from(min_lvl) } else { 2 };
        if in_stock_qty <= filter_threshold {
            low_stock.push((pid, min_lvl, unit_price, in_stock_qty));
        }
    }

    if low_stock.is_empty() {
        return Ok(Redirect::to("/purchase-orders").with(
            "info",
            "No products are currently at or below minimum safety stock levels.",
        ));
    }

    let Some(default_supplier) = Supplier::query().first().await? else {
        return Ok(Redirect::to("/settings/suppliers").with(
            "error",
            "Please create at least one supplier before generating Purchase Orders.",
        ));
    };

    let now = laravel::now();
    let ym = now.format("%Y%m").to_string();
    let prefix_like = format!("PO-{ym}-%");
    let order_date = now.date().to_string();
    let expected_date = now.plus(7.days()).date().to_string();
    let uid = user.id;
    let sup_id = default_supplier.id;

    let (po_id, po_number, line_count) = db::transaction(async |tx| {
        let count_row = db::query!(
            tx,
            "SELECT COUNT(*) AS cnt FROM purchase_orders WHERE po_number LIKE {prefix_like}"
        )
        .select_one()
        .await?;
        let seq = count_row
            .and_then(|r| r.try_get::<Option<i64>>("cnt").ok().flatten())
            .unwrap_or(0)
            + 1;
        let po_num = format!("PO-{ym}-{seq:04}");

        db::query!(
            tx,
            "INSERT INTO purchase_orders (po_number, supplier_id, status, order_date, expected_delivery_date, total_amount, notes, created_by, created_at, updated_at)
             VALUES ({po_num}, {sup_id}, 'draft', {order_date}, {expected_date}, '0.00', 'Automated replenishment draft generated from Low Stock Safety Level alerts.', {uid}, {now}, {now})"
        )
        .insert()
        .await?;

        let po_id: i64 = db::query!(tx, "SELECT id FROM purchase_orders WHERE po_number = {po_num} LIMIT 1")
            .select_one()
            .await?
            .ok_or_else(|| laravel::Error::msg("inserted auto-draft PO missing"))?
            .try_get("id")?;

        let mut total_amount = 0.0;
        for &(pid, min_lvl, unit_price, in_stock_qty) in &low_stock {
            let threshold = if min_lvl > 0 { i64::from(min_lvl) } else { 5 };
            let reorder_qty = std::cmp::max(5, (threshold * 2) - in_stock_qty) as i32;
            let est_cost = if unit_price > 0.0 { unit_price * 0.7 } else { 500.0 };
            let line_total = f64::from(reorder_qty) * est_cost;
            let cost_str = format!("{est_cost:.2}");
            let line_str = format!("{line_total:.2}");

            db::query!(
                tx,
                "INSERT INTO purchase_order_items (purchase_order_id, product_id, quantity_ordered, quantity_received, unit_cost, total_cost, created_at, updated_at)
                 VALUES ({po_id}, {pid}, {reorder_qty}, 0, {cost_str}, {line_str}, {now}, {now})"
            )
            .insert()
            .await?;

            total_amount += line_total;
        }

        let total_str = format!("{total_amount:.2}");
        db::query!(
            tx,
            "UPDATE purchase_orders SET total_amount = {total_str}, updated_at = {now} WHERE id = {po_id}"
        )
        .update()
        .await?;

        Ok((po_id, po_num, low_stock.len()))
    })
    .await?;

    Ok(Redirect::to(format!("/purchase-orders/{po_id}")).with(
        "success",
        format!("Draft PO {po_number} automatically generated for {line_count} low-stock models."),
    ))
}
