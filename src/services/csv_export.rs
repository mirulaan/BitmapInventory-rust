use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use futures::stream;
use laravel::time::Dates;

use super::query_helpers::AuditRowDto;
use super::valuation::ValuationReport;

fn title_case_event(s: &str) -> String {
    s.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().to_string() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Stream filtered Audit Ledger rows as RFC-4180 CSV with UTF-8 BOM.
pub fn stream_audit_csv(rows: Vec<AuditRowDto>) -> Response {
    let timestamp = laravel::now().format("%Y%m%d_%H%M%S").to_string();
    let filename = format!("audit_ledger_{timestamp}.csv");

    let header_chunk = {
        let mut buf = Vec::with_capacity(512);
        buf.extend_from_slice(b"\xEF\xBB\xBF");
        let mut wtr = csv::Writer::from_writer(buf);
        let _ = wtr.write_record([
            "Log ID",
            "Timestamp",
            "Event Type",
            "Product Model",
            "Brand",
            "SKU",
            "Serial Number",
            "Quantity",
            "From Location",
            "To Location",
            "Status Transition",
            "Client Account",
            "Loan Form No",
            "Customer PO",
            "Supplier PO",
            "Reference No",
            "Person in Charge",
            "Operator / User",
            "Loan Start Date",
            "Loan End Date",
            "Notes / Remarks",
        ]);
        wtr.into_inner().unwrap_or_default()
    };

    let row_stream = stream::iter(
        std::iter::once(Ok::<Vec<u8>, std::io::Error>(header_chunk)).chain(rows.into_iter().map(
            |log| {
                let mut wtr = csv::WriterBuilder::new()
                    .has_headers(false)
                    .from_writer(Vec::new());
                let status_change = if log.from_status.is_some() || log.to_status.is_some() {
                    format!(
                        "{} -> {}",
                        log.from_status.as_deref().unwrap_or(""),
                        log.to_status.as_deref().unwrap_or("")
                    )
                } else {
                    "N/A".to_string()
                };
                let _ = wtr.write_record([
                    log.id.to_string(),
                    log.created_at,
                    title_case_event(&log.transaction_type),
                    log.product_name.unwrap_or_else(|| "N/A".to_string()),
                    log.product_brand.unwrap_or_else(|| "N/A".to_string()),
                    log.product_sku.unwrap_or_else(|| "N/A".to_string()),
                    log.serial_number.unwrap_or_else(|| "Bulk".to_string()),
                    log.quantity.to_string(),
                    log.from_location.unwrap_or_else(|| "N/A".to_string()),
                    log.to_location.unwrap_or_else(|| "N/A".to_string()),
                    status_change,
                    log.client_name.unwrap_or_else(|| "N/A".to_string()),
                    log.loan_form_no.unwrap_or_default(),
                    log.po_customer.unwrap_or_default(),
                    log.po_supplier.unwrap_or_default(),
                    log.reference_number.unwrap_or_default(),
                    log.person_in_charge.unwrap_or_default(),
                    log.user_name.unwrap_or_else(|| "System".to_string()),
                    log.loan_start_date.unwrap_or_default(),
                    log.loan_end_date.unwrap_or_default(),
                    log.notes.unwrap_or_default(),
                ]);
                Ok(wtr.into_inner().unwrap_or_default())
            },
        )),
    );

    let mut resp = Response::new(Body::from_stream(row_stream));
    *resp.status_mut() = StatusCode::OK;
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, val);
    }
    resp
}

/// Stream Valuation Report as RFC-4180 CSV with UTF-8 BOM.
pub fn stream_valuation_csv(report: ValuationReport) -> Response {
    let timestamp = laravel::now().format("%Y%m%d_%H%M%S").to_string();
    let filename = format!("inventory_valuation_{timestamp}.csv");

    let mut buf = Vec::with_capacity(2048);
    buf.extend_from_slice(b"\xEF\xBB\xBF");
    {
        let mut wtr = csv::Writer::from_writer(&mut buf);
        let _ = wtr.write_record([
            "SKU",
            "Product Name",
            "Category",
            "Brand",
            "In Stock Qty",
            "Catalog Unit Price",
            "Avg Acquisition Unit Cost",
            "FIFO Valuation",
            "LIFO Valuation",
            "Weighted Avg Valuation",
            "Units Sold",
            "COGS (Sold Inventory Cost)",
        ]);
        for r in &report.rows {
            let avg_cost = if r.in_stock_count > 0 {
                r.weighted_avg_cost
            } else {
                0.0
            };
            let _ = wtr.write_record([
                r.sku.clone(),
                r.name.clone(),
                r.category.clone(),
                r.brand.clone(),
                r.in_stock_count.to_string(),
                format!("{:.2}", r.catalog_unit_price),
                format!("{avg_cost:.2}"),
                format!("{:.2}", r.fifo_valuation),
                format!("{:.2}", r.lifo_valuation),
                format!("{:.2}", r.weighted_avg_valuation),
                r.sold_count.to_string(),
                format!("{:.2}", r.cogs),
            ]);
        }
        let _ = wtr.flush();
    }

    let mut resp = Response::new(Body::from(buf));
    *resp.status_mut() = StatusCode::OK;
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, val);
    }
    resp
}
