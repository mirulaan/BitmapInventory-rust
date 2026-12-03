use laravel::db;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AuditRowDto {
    pub id: i64,
    pub created_at: String,
    pub transaction_type: String,
    pub product_name: Option<String>,
    pub product_brand: Option<String>,
    pub product_sku: Option<String>,
    pub serial_number: Option<String>,
    pub quantity: i32,
    pub from_location: Option<String>,
    pub to_location: Option<String>,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub client_name: Option<String>,
    pub loan_form_no: Option<String>,
    pub po_customer: Option<String>,
    pub po_supplier: Option<String>,
    pub reference_number: Option<String>,
    pub person_in_charge: Option<String>,
    pub user_name: Option<String>,
    pub loan_start_date: Option<String>,
    pub loan_end_date: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Default)]
pub struct AuditFilter {
    pub transaction_type: Option<String>,
    pub location_id: Option<i64>,
    pub search: Option<String>,
}

fn format_loc_path(
    branch: Option<&str>,
    floor: Option<&str>,
    name: Option<&str>,
) -> Option<String> {
    let name = name?;
    let parts: Vec<&str> = [branch, floor, Some(name)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        Some(name.to_string())
    } else {
        Some(parts.join(" · "))
    }
}

/// Portable audit ledger query using explicit LEFT JOINs + case-insensitive LOWER() LIKE.
pub async fn query_audit_rows(filter: &AuditFilter) -> laravel::Result<Vec<AuditRowDto>> {
    let rows = db::query!(
        "SELECT t.id,
                CAST(t.created_at AS TEXT) AS created_at_txt,
                t.transaction_type,
                p.name AS product_name,
                p.brand AS product_brand,
                p.sku AS product_sku,
                ii.serial_number,
                t.quantity,
                fl.branch AS from_branch, fl.floor AS from_floor, fl.name AS from_name,
                tl.branch AS to_branch, tl.floor AS to_floor, tl.name AS to_name,
                t.from_status,
                t.to_status,
                c.company_name AS client_name,
                t.loan_form_no,
                t.po_customer,
                t.po_supplier,
                t.reference_number,
                t.person_in_charge,
                u.name AS user_name,
                CAST(t.loan_start_date AS TEXT) AS loan_start_txt,
                CAST(t.loan_end_date AS TEXT) AS loan_end_txt,
                t.notes,
                t.from_location_id,
                t.to_location_id
         FROM inventory_transactions t
         LEFT JOIN inventory_items ii ON ii.id = t.inventory_item_id
         LEFT JOIN products p ON p.id = ii.product_id
         LEFT JOIN locations fl ON fl.id = t.from_location_id
         LEFT JOIN locations tl ON tl.id = t.to_location_id
         LEFT JOIN clients c ON c.id = ii.client_id
         LEFT JOIN users u ON u.id = t.user_id
         ORDER BY t.created_at DESC, t.id DESC"
    )
    .select()
    .await?;

    let search_lower = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let mut out = Vec::new();
    for r in &rows {
        let tx_type: String = r.try_get("transaction_type")?;
        if let Some(ref want) = filter.transaction_type
            && !want.is_empty()
            && &tx_type != want
        {
            continue;
        }

        let from_loc_id: Option<i64> = r.try_get("from_location_id")?;
        let to_loc_id: Option<i64> = r.try_get("to_location_id")?;
        if let Some(loc_id) = filter.location_id
            && from_loc_id != Some(loc_id)
            && to_loc_id != Some(loc_id)
        {
            continue;
        }

        let from_location = format_loc_path(
            r.try_get::<Option<String>>("from_branch")?.as_deref(),
            r.try_get::<Option<String>>("from_floor")?.as_deref(),
            r.try_get::<Option<String>>("from_name")?.as_deref(),
        );
        let to_location = format_loc_path(
            r.try_get::<Option<String>>("to_branch")?.as_deref(),
            r.try_get::<Option<String>>("to_floor")?.as_deref(),
            r.try_get::<Option<String>>("to_name")?.as_deref(),
        );

        let dto = AuditRowDto {
            id: r.try_get("id")?,
            created_at: r
                .try_get::<Option<String>>("created_at_txt")?
                .unwrap_or_default(),
            transaction_type: tx_type,
            product_name: r.try_get("product_name")?,
            product_brand: r.try_get("product_brand")?,
            product_sku: r.try_get("product_sku")?,
            serial_number: r.try_get("serial_number")?,
            quantity: r.try_get("quantity")?,
            from_location,
            to_location,
            from_status: r.try_get("from_status")?,
            to_status: r.try_get("to_status")?,
            client_name: r.try_get("client_name")?,
            loan_form_no: r.try_get("loan_form_no")?,
            po_customer: r.try_get("po_customer")?,
            po_supplier: r.try_get("po_supplier")?,
            reference_number: r.try_get("reference_number")?,
            person_in_charge: r.try_get("person_in_charge")?,
            user_name: r.try_get("user_name")?,
            loan_start_date: r.try_get("loan_start_txt")?,
            loan_end_date: r.try_get("loan_end_txt")?,
            notes: r.try_get("notes")?,
        };

        if let Some(ref q) = search_lower {
            let matches = [
                dto.loan_form_no.as_deref(),
                dto.po_customer.as_deref(),
                dto.po_supplier.as_deref(),
                dto.reference_number.as_deref(),
                dto.person_in_charge.as_deref(),
                dto.notes.as_deref(),
                dto.user_name.as_deref(),
                dto.serial_number.as_deref(),
                dto.product_name.as_deref(),
                dto.product_brand.as_deref(),
                dto.product_sku.as_deref(),
                dto.from_location.as_deref(),
                dto.to_location.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(|field| field.to_lowercase().contains(q));

            if !matches {
                continue;
            }
        }

        out.push(dto);
    }

    Ok(out)
}
