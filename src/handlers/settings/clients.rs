use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::Client;

#[laravel::input]
struct ClientInput {
    company_name: String,
    #[serde(default)]
    contact_person: Option<String>,
    #[serde(default)]
    contact_no: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let all = Client::query()
        .order_by(Client::company_name.asc())
        .get()
        .await?;

    let count_rows = db::query!(
        "SELECT client_id,
                COUNT(*) AS total_units_count,
                SUM(CASE WHEN status = 'on_loan' THEN 1 ELSE 0 END) AS active_loans_count
         FROM inventory_items
         WHERE client_id IS NOT NULL
         GROUP BY client_id"
    )
    .select()
    .await?;
    let mut counts = std::collections::HashMap::new();
    for r in &count_rows {
        let cid: i64 = r.try_get("client_id")?;
        let total: i64 = r.try_get("total_units_count")?;
        let loans: i64 = r.try_get("active_loans_count")?;
        counts.insert(cid, (total, loans));
    }

    let clients: Vec<_> = all
        .into_iter()
        .filter(|c| {
            search.is_empty()
                || c.company_name.to_lowercase().contains(&search)
                || c.contact_person
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || c.contact_no
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || c.email
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
        })
        .map(|c| {
            let (total_units_count, active_loans_count) =
                counts.get(&c.id).copied().unwrap_or((0, 0));
            serde_json::json!({
                "id": c.id,
                "company_name": c.company_name,
                "contact_person": c.contact_person,
                "contact_no": c.contact_no,
                "email": c.email,
                "total_units_count": total_units_count,
                "active_loans_count": active_loans_count,
            })
        })
        .collect();

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "clients": clients })).into_response());
    }
    let ctx = build_view_context(&request, "settings.clients.index").await;
    Ok(laravel::view::view(
        "clients.index",
        serde_json::json!({ "ctx": ctx, "clients": clients, "search": search_raw }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "mode": "create" })).into_response());
    }
    let ctx = build_view_context(&request, "settings.clients.create").await;
    Ok(laravel::view::view("clients.create", serde_json::json!({ "ctx": ctx })).into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: ClientInput = request.parse()?;
    let company = input.company_name.trim().to_string();
    if company.is_empty() || company.len() > 255 {
        return Ok(Redirect::to("/settings/clients/create")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("company_name", "Company name is required.")));
    }

    let now = laravel::now();
    let contact_person = input
        .contact_person
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let contact_no = input
        .contact_no
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    db::query!(
        "INSERT INTO clients (company_name, contact_person, contact_no, email, created_at, updated_at)
         VALUES ({company}, {contact_person}, {contact_no}, {email}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/settings/clients").with("success", "Client created successfully."))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let client = Client::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(client).into_response());
    }
    let ctx = build_view_context(&request, "settings.clients.edit").await;
    Ok(laravel::view::view(
        "clients.edit",
        serde_json::json!({ "ctx": ctx, "client": client }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let _client = Client::find_or_fail(id).await?;
    let input: ClientInput = request.parse()?;
    let company = input.company_name.trim().to_string();
    if company.is_empty() || company.len() > 255 {
        return Ok(Redirect::to(format!("/settings/clients/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("company_name", "Company name is required.")));
    }

    let now = laravel::now();
    let contact_person = input
        .contact_person
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let contact_no = input
        .contact_no
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    db::query!(
        "UPDATE clients SET company_name = {company}, contact_person = {contact_person}, contact_no = {contact_no}, email = {email}, updated_at = {now} WHERE id = {id}"
    )
    .update()
    .await?;

    Ok(Redirect::to("/settings/clients").with("success", "Client updated successfully."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let _client = Client::find_or_fail(id).await?;
    let in_use = db::query!("SELECT id FROM inventory_items WHERE client_id = {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if in_use {
        return Ok(Redirect::to("/settings/clients").with(
            "error",
            "Cannot delete this client because hardware inventory units are actively assigned or loaned to them.",
        ));
    }

    db::query!("DELETE FROM clients WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/settings/clients").with("success", "Client deleted successfully."))
}
