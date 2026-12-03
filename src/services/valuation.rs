use laravel::db;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ValuationRow {
    pub product_id: i64,
    pub sku: String,
    pub name: String,
    pub category: String,
    pub brand: String,
    pub in_stock_count: i64,
    pub sold_count: i64,
    pub weighted_avg_cost: f64,
    pub catalog_unit_price: f64,
    pub fifo_valuation: f64,
    pub lifo_valuation: f64,
    pub weighted_avg_valuation: f64,
    pub cogs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValuationReport {
    pub rows: Vec<ValuationRow>,
    pub total_fifo: f64,
    pub total_lifo: f64,
    pub total_weighted_avg: f64,
    pub total_cogs: f64,
    pub total_fleet_catalog_value: f64,
    pub estimated_holding_cost: f64,
}

/// Compute FIFO, LIFO, Weighted Average, COGS, and 18% holding cost matching PHP parity.
pub async fn compute_valuation() -> laravel::Result<ValuationReport> {
    let prod_rows = db::query!(
        "SELECT id, sku, name, category, COALESCE(brand, '') AS brand, COALESCE(CAST(unit_price AS DOUBLE PRECISION), 0.0) AS unit_price
         FROM products ORDER BY id ASC"
    )
    .select()
    .await?;

    let item_rows = db::query!(
        "SELECT product_id, status, COALESCE(CAST(unit_cost AS DOUBLE PRECISION), 0.0) AS unit_cost
         FROM inventory_items WHERE status IN ('in_stock', 'sold')"
    )
    .select()
    .await?;

    let mut items_by_product: std::collections::HashMap<i64, Vec<(String, f64)>> =
        std::collections::HashMap::new();
    for row in &item_rows {
        let pid: i64 = row.try_get("product_id")?;
        let status: String = row.try_get("status")?;
        let unit_cost: f64 = row.try_get("unit_cost")?;
        items_by_product
            .entry(pid)
            .or_default()
            .push((status, unit_cost));
    }

    let mut rows = Vec::with_capacity(prod_rows.len());
    let mut total_fifo = 0.0;
    let mut total_lifo = 0.0;
    let mut total_weighted_avg = 0.0;
    let mut total_cogs = 0.0;
    let mut total_fleet_catalog_value = 0.0;

    for p in &prod_rows {
        let pid: i64 = p.try_get("id")?;
        let sku: String = p.try_get("sku")?;
        let name: String = p.try_get("name")?;
        let category: String = p.try_get("category")?;
        let brand: String = p.try_get("brand")?;
        let unit_price: f64 = p.try_get("unit_price")?;

        let items = items_by_product.get(&pid).map(Vec::as_slice).unwrap_or(&[]);
        let mut in_stock_count = 0i64;
        let mut sold_count = 0i64;
        let mut sum_cost = 0.0;
        let mut product_cogs = 0.0;

        for (status, cost) in items {
            if status == "in_stock" {
                in_stock_count += 1;
                sum_cost += *cost;
            } else if status == "sold" {
                sold_count += 1;
                product_cogs += *cost;
            }
        }

        let weighted_avg_cost = if in_stock_count > 0 {
            sum_cost / (in_stock_count as f64)
        } else {
            unit_price
        };
        let fallback_val = (in_stock_count as f64) * unit_price;
        let weighted_avg_valuation = if sum_cost > 0.0 {
            sum_cost
        } else {
            fallback_val
        };
        let fifo_valuation = if sum_cost > 0.0 {
            sum_cost
        } else {
            fallback_val
        };
        let lifo_valuation = if sum_cost > 0.0 {
            sum_cost
        } else {
            fallback_val
        };
        let catalog_valuation = (in_stock_count as f64) * unit_price;

        total_fifo += fifo_valuation;
        total_lifo += lifo_valuation;
        total_weighted_avg += weighted_avg_valuation;
        total_cogs += product_cogs;
        total_fleet_catalog_value += catalog_valuation;

        rows.push(ValuationRow {
            product_id: pid,
            sku,
            name,
            category,
            brand,
            in_stock_count,
            sold_count,
            weighted_avg_cost,
            catalog_unit_price: unit_price,
            fifo_valuation,
            lifo_valuation,
            weighted_avg_valuation,
            cogs: product_cogs,
        });
    }

    let estimated_holding_cost = total_weighted_avg * 0.18;

    Ok(ValuationReport {
        rows,
        total_fifo,
        total_lifo,
        total_weighted_avg,
        total_cogs,
        total_fleet_catalog_value,
        estimated_holding_cost,
    })
}
