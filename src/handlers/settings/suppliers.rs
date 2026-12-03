use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::Supplier;

#[laravel::input]
struct SupplierInput {
    name: String,
    #[serde(default)]
    contact_person: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    address: Option<String>,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let all = Supplier::query()
        .order_by(Supplier::name.asc())
        .get()
        .await?;

    let po_rows = db::query!(
        "SELECT supplier_id, COUNT(*) AS cnt FROM purchase_orders WHERE supplier_id IS NOT NULL GROUP BY supplier_id"
    )
    .select()
    .await?;
    let mut counts = std::collections::HashMap::new();
    for r in &po_rows {
        let sid: i64 = r.try_get("supplier_id")?;
        let cnt: i64 = r.try_get("cnt")?;
        counts.insert(sid, cnt);
    }

    let suppliers: Vec<_> = all
        .into_iter()
        .filter(|s| {
            search.is_empty()
                || s.name.to_lowercase().contains(&search)
                || s.contact_person
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || s.email
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || s.phone
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
        })
        .map(|s| {
            let po_count = counts.get(&s.id).copied().unwrap_or(0);
            serde_json::json!({
                "id": s.id,
                "name": s.name,
                "contact_person": s.contact_person,
                "email": s.email,
                "phone": s.phone,
                "address": s.address,
                "purchase_orders_count": po_count,
            })
        })
        .collect();

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "suppliers": suppliers })).into_response());
    }
    let ctx = build_view_context(&request, "settings.suppliers.index").await;
    Ok(laravel::view::view(
        "settings.suppliers.index",
        serde_json::json!({ "ctx": ctx, "suppliers": suppliers, "search": search_raw }),
    )
    .into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: SupplierInput = request.parse()?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 255 {
        return Ok(Redirect::to("/settings/suppliers")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Supplier name is required.")));
    }

    let exists = Supplier::query()
        .filter(Supplier::name.eq(&name))
        .first()
        .await?
        .is_some();
    if exists {
        return Ok(Redirect::to("/settings/suppliers")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let now = laravel::now();
    let contact_person = input
        .contact_person
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let phone = input
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let address = input
        .address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    db::query!(
        "INSERT INTO suppliers (name, contact_person, email, phone, address, created_at, updated_at)
         VALUES ({name}, {contact_person}, {email}, {phone}, {address}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/settings/suppliers").with("success", "Supplier created successfully."))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let supplier = Supplier::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(supplier).into_response());
    }
    let ctx = build_view_context(&request, "settings.suppliers.edit").await;
    Ok(laravel::view::view(
        "settings.suppliers.edit",
        serde_json::json!({ "ctx": ctx, "supplier": supplier }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let _supplier = Supplier::find_or_fail(id).await?;
    let input: SupplierInput = request.parse()?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 255 {
        return Ok(Redirect::to(format!("/settings/suppliers/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Supplier name is required.")));
    }

    let dup = db::query!("SELECT id FROM suppliers WHERE name = {name} AND id != {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup {
        return Ok(Redirect::to(format!("/settings/suppliers/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let now = laravel::now();
    let contact_person = input
        .contact_person
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let phone = input
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let address = input
        .address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    db::query!(
        "UPDATE suppliers SET name = {name}, contact_person = {contact_person}, email = {email}, phone = {phone}, address = {address}, updated_at = {now} WHERE id = {id}"
    )
    .update()
    .await?;

    Ok(Redirect::to("/settings/suppliers").with("success", "Supplier updated successfully."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let _supplier = Supplier::find_or_fail(id).await?;
    let has_pos = db::query!("SELECT id FROM purchase_orders WHERE supplier_id = {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if has_pos {
        return Ok(Redirect::to("/settings/suppliers").with(
            "error",
            "Cannot delete supplier with active Purchase Orders.",
        ));
    }

    db::query!("DELETE FROM suppliers WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/settings/suppliers").with("success", "Supplier deleted successfully."))
}
