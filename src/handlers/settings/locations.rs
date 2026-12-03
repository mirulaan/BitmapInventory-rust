use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::Location;

#[laravel::input]
struct LocationInput {
    creation_mode: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    floor: Option<String>,
    #[serde(default)]
    rack_name: Option<String>,
    #[serde(default)]
    client_site_name: Option<String>,
}

fn validate_location_input(
    input: &LocationInput,
) -> Result<(String, Option<String>, Option<String>, String), InvalidInput> {
    let mut errors = InvalidInput::new();
    match input.creation_mode.as_str() {
        "internal" => {
            let branch = input.branch.as_deref().unwrap_or("").trim();
            if !matches!(branch, "KL" | "Penang") {
                errors.add("branch", "Branch must be KL or Penang.");
            }
            let floor = input.floor.as_deref().unwrap_or("").trim();
            if !matches!(floor, "Floor 1" | "Floor 2" | "Floor 3" | "Floor 4") {
                errors.add(
                    "floor",
                    "Floor must be Floor 1, Floor 2, Floor 3, or Floor 4.",
                );
            }
            let rack = input.rack_name.as_deref().unwrap_or("").trim();
            if rack.is_empty() || rack.len() > 255 {
                errors.add("rack_name", "Rack name is required.");
            }
            if !errors.is_empty() {
                return Err(errors);
            }
            Ok((
                "internal".to_string(),
                Some(branch.to_string()),
                Some(floor.to_string()),
                rack.to_string(),
            ))
        }
        "client_site" => {
            let site = input.client_site_name.as_deref().unwrap_or("").trim();
            if site.is_empty() || site.len() > 255 {
                errors.add("client_site_name", "Client site name is required.");
                return Err(errors);
            }
            Ok(("client_site".to_string(), None, None, site.to_string()))
        }
        _ => {
            errors.add("creation_mode", "Invalid creation mode.");
            Err(errors)
        }
    }
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let filter_type = q.get("type").cloned().unwrap_or_default();
    let filter_branch = q.get("branch").cloned().unwrap_or_default();

    let all = Location::active()
        .order_by(Location::r#type.asc())
        .order_by(Location::branch.asc())
        .order_by(Location::floor.asc())
        .order_by(Location::name.asc())
        .get()
        .await?;

    let count_rows = db::query!(
        "SELECT location_id, COUNT(*) AS cnt FROM inventory_items WHERE status != 'sold' GROUP BY location_id"
    )
    .select()
    .await?;
    let mut counts = std::collections::HashMap::new();
    for r in &count_rows {
        let lid: i64 = r.try_get("location_id")?;
        let cnt: i64 = r.try_get("cnt")?;
        counts.insert(lid, cnt);
    }

    let locations: Vec<_> = all
        .into_iter()
        .filter(|l| filter_type.is_empty() || l.r#type == filter_type)
        .filter(|l| filter_branch.is_empty() || l.branch.as_deref() == Some(filter_branch.as_str()))
        .filter(|l| {
            search.is_empty()
                || l.name.to_lowercase().contains(&search)
                || l.branch
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
                || l.floor
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
        })
        .map(|l| {
            let active_units_count = counts.get(&l.id).copied().unwrap_or(0);
            serde_json::json!({
                "id": l.id,
                "name": l.name,
                "type": l.r#type,
                "branch": l.branch,
                "floor": l.floor,
                "full_path": l.full_path(),
                "active_units_count": active_units_count,
                "active_items_count": active_units_count,
            })
        })
        .collect();

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "locations": locations })).into_response());
    }
    let ctx = build_view_context(&request, "settings.locations.index").await;
    Ok(laravel::view::view(
        "locations.index",
        serde_json::json!({
            "ctx": ctx,
            "locations": locations,
            "filters": { "search": search_raw, "type": filter_type, "branch": filter_branch },
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({ "mode": "create" })).into_response());
    }
    let ctx = build_view_context(&request, "settings.locations.create").await;
    Ok(laravel::view::view("locations.create", serde_json::json!({ "ctx": ctx })).into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: LocationInput = request.parse()?;
    let (ltype, branch, floor, name) = match validate_location_input(&input) {
        Ok(v) => v,
        Err(errs) => {
            return Ok(Redirect::to("/settings/locations/create")
                .with_input(&request)
                .with_errors(errs));
        }
    };

    let now = laravel::now();
    db::query!(
        "INSERT INTO locations (type, branch, floor, name, created_at, updated_at)
         VALUES ({ltype}, {branch}, {floor}, {name}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/settings/locations").with("success", "Location successfully created."))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let location = Location::active()
        .filter(Location::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    if request.wants_json() {
        return Ok(axum::Json(location).into_response());
    }
    let ctx = build_view_context(&request, "settings.locations.edit").await;
    Ok(laravel::view::view(
        "locations.edit",
        serde_json::json!({ "ctx": ctx, "location": location }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let _location = Location::active()
        .filter(Location::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;

    let input: LocationInput = request.parse()?;
    let (ltype, branch, floor, name) = match validate_location_input(&input) {
        Ok(v) => v,
        Err(errs) => {
            return Ok(Redirect::to(format!("/settings/locations/{id}/edit"))
                .with_input(&request)
                .with_errors(errs));
        }
    };

    let now = laravel::now();
    db::query!(
        "UPDATE locations SET type = {ltype}, branch = {branch}, floor = {floor}, name = {name}, updated_at = {now} WHERE id = {id}"
    )
    .update()
    .await?;

    Ok(Redirect::to("/settings/locations").with("success", "Location successfully updated."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let _location = Location::active()
        .filter(Location::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;

    let has_items = db::query!("SELECT id FROM inventory_items WHERE location_id = {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if has_items {
        return Ok(Redirect::to("/settings/locations").with(
            "error",
            "Cannot delete! This location currently holds active inventory.",
        ));
    }

    Location::soft_delete(id).await?;
    Ok(Redirect::to("/settings/locations").with("success", "Location successfully removed."))
}
