use laravel::db;
use laravel::http::{IntoResponse, Request, Response};

use crate::handlers::view_context::build_view_context;
use crate::models::Location;
use crate::services::query_helpers::{AuditFilter, query_audit_rows};

pub async fn index(request: Request) -> laravel::Result<Response> {
    let counts = db::query!(
        "SELECT
            SUM(CASE WHEN status != 'sold' THEN 1 ELSE 0 END) AS total_hardware,
            SUM(CASE WHEN status = 'in_stock' THEN 1 ELSE 0 END) AS in_stock,
            SUM(CASE WHEN status = 'on_loan' THEN 1 ELSE 0 END) AS on_loan,
            SUM(CASE WHEN status = 'sold' THEN 1 ELSE 0 END) AS sold_count
         FROM inventory_items"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("failed to aggregate inventory counts"))?;

    let total_hardware: i64 = counts
        .try_get::<Option<i64>>("total_hardware")?
        .unwrap_or(0);
    let in_stock: i64 = counts.try_get::<Option<i64>>("in_stock")?.unwrap_or(0);
    let on_loan: i64 = counts.try_get::<Option<i64>>("on_loan")?.unwrap_or(0);
    let sold_count: i64 = counts.try_get::<Option<i64>>("sold_count")?.unwrap_or(0);

    let fleet_row = db::query!(
        "SELECT COALESCE(SUM(CAST(p.unit_price AS DOUBLE PRECISION)), 0.0) AS total_fleet_value
         FROM inventory_items ii
         JOIN products p ON p.id = ii.product_id
         WHERE ii.status != 'sold'"
    )
    .select_one()
    .await?;
    let total_fleet_value: f64 = fleet_row
        .and_then(|r| r.try_get::<Option<f64>>("total_fleet_value").ok().flatten())
        .unwrap_or(0.0);

    let stock_pct = if total_hardware > 0 {
        ((in_stock as f64 / total_hardware as f64) * 100.0).round() as i64
    } else {
        0
    };
    let loan_pct = if total_hardware > 0 {
        ((on_loan as f64 / total_hardware as f64) * 100.0).round() as i64
    } else {
        0
    };

    // Active loans with latest dispatch_loan via ROW_NUMBER() OVER (PARTITION BY ...)
    let active_loan_rows = db::query!(
        "WITH latest_loans AS (
            SELECT inventory_item_id, loan_form_no, person_in_charge, loan_start_date, loan_end_date,
                   ROW_NUMBER() OVER (PARTITION BY inventory_item_id ORDER BY id DESC) AS rn
            FROM inventory_transactions
            WHERE transaction_type = 'dispatch_loan'
        )
        SELECT ii.id, ii.serial_number, p.name AS product_name, p.sku,
               c.company_name AS client_name, l.name AS location_name,
               ll.loan_form_no, ll.person_in_charge,
               CAST(ll.loan_end_date AS TEXT) AS loan_end_txt
        FROM inventory_items ii
        JOIN products p ON p.id = ii.product_id
        LEFT JOIN clients c ON c.id = ii.client_id
        LEFT JOIN locations l ON l.id = ii.location_id
        LEFT JOIN latest_loans ll ON ll.inventory_item_id = ii.id AND ll.rn = 1
        WHERE ii.status = 'on_loan'"
    )
    .select()
    .await?;

    let today_str = laravel::now().date().to_string();
    let mut active_loans = Vec::with_capacity(active_loan_rows.len());
    let mut overdue_count = 0i64;
    let mut due_soon_count = 0i64;

    for r in &active_loan_rows {
        let end_txt: Option<String> = r.try_get("loan_end_txt")?;
        let is_overdue = end_txt.as_deref().is_some_and(|d| d < today_str.as_str());
        if is_overdue {
            overdue_count += 1;
        } else if end_txt.is_some() {
            due_soon_count += 1;
        }
        active_loans.push(serde_json::json!({
            "id": r.try_get::<i64>("id")?,
            "serial_number": r.try_get::<Option<String>>("serial_number")?,
            "product_name": r.try_get::<String>("product_name")?,
            "sku": r.try_get::<String>("sku")?,
            "client_name": r.try_get::<Option<String>>("client_name")?,
            "location_name": r.try_get::<Option<String>>("location_name")?,
            "loan_form_no": r.try_get::<Option<String>>("loan_form_no")?,
            "person_in_charge": r.try_get::<Option<String>>("person_in_charge")?,
            "loan_end_date": end_txt,
            "is_overdue": is_overdue,
        }));
    }

    let mut recent_activity = query_audit_rows(&AuditFilter::default()).await?;
    recent_activity.truncate(7);

    let low_stock_rows = db::query!(
        "SELECT p.id, p.sku, p.name, p.min_stock_level,
                SUM(CASE WHEN ii.status = 'in_stock' THEN 1 ELSE 0 END) AS in_stock_qty
         FROM products p
         LEFT JOIN inventory_items ii ON ii.product_id = p.id
         GROUP BY p.id, p.sku, p.name, p.min_stock_level"
    )
    .select()
    .await?;

    let mut low_stock_products = Vec::new();
    for r in &low_stock_rows {
        let min_lvl: i32 = r.try_get("min_stock_level")?;
        let in_stock_qty: i64 = r.try_get::<Option<i64>>("in_stock_qty")?.unwrap_or(0);
        let threshold = if min_lvl > 0 { i64::from(min_lvl) } else { 2 };
        if in_stock_qty <= threshold {
            low_stock_products.push(serde_json::json!({
                "id": r.try_get::<i64>("id")?,
                "sku": r.try_get::<String>("sku")?,
                "name": r.try_get::<String>("name")?,
                "min_stock_level": min_lvl,
                "in_stock_qty": in_stock_qty,
            }));
        }
    }
    low_stock_products.truncate(6);

    let csrf_token = request
        .session()
        .map(|s| s.token().to_string())
        .unwrap_or_default();

    let payload = serde_json::json!({
        "csrf_token": csrf_token,
        "total_hardware": total_hardware,
        "in_stock": in_stock,
        "on_loan": on_loan,
        "sold_count": sold_count,
        "total_fleet_value": total_fleet_value,
        "status_distribution": {
            "stock": stock_pct,
            "loan": loan_pct,
        },
        "active_loans": active_loans,
        "overdue_count": overdue_count,
        "due_soon_count": due_soon_count,
        "recent_activity": recent_activity,
        "low_stock_products": low_stock_products,
    });

    if request.wants_json() {
        return Ok(axum::Json(payload).into_response());
    }

    let warehouse_locations = Location::active()
        .filter(Location::r#type.ne("client_site"))
        .order_by(Location::name.asc())
        .get()
        .await?;

    let ctx = build_view_context(&request, "dashboard").await;
    Ok(laravel::view::view(
        "dashboard",
        serde_json::json!({
            "ctx": ctx,
            "total_hardware": total_hardware,
            "in_stock": in_stock,
            "on_loan": on_loan,
            "sold_count": sold_count,
            "total_fleet_value": total_fleet_value,
            "status_distribution": {
                "stock": stock_pct,
                "loan": loan_pct,
            },
            "active_loans": active_loans,
            "warehouse_locations": warehouse_locations,
            "overdue_count": overdue_count,
            "due_soon_count": due_soon_count,
            "recent_activity": recent_activity,
            "low_stock_products": low_stock_products,
        }),
    )
    .into_response())
}
