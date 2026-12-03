use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::Brand;

#[laravel::input]
struct BrandInput {
    name: String,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search_lower = search_raw.trim().to_lowercase();

    let all = Brand::query().order_by(Brand::name.asc()).get().await?;
    let brands: Vec<_> = all
        .into_iter()
        .filter(|b| search_lower.is_empty() || b.name.to_lowercase().contains(&search_lower))
        .collect();

    let count_rows = db::query!(
        "SELECT brand, COUNT(*) AS cnt FROM products WHERE brand IS NOT NULL AND brand != '' GROUP BY brand"
    )
    .select()
    .await?;
    let mut counts = serde_json::Map::new();
    let mut count_map = HashMap::new();
    for r in &count_rows {
        let brand: String = r.try_get("brand")?;
        let cnt: i64 = r.try_get("cnt")?;
        counts.insert(brand.clone(), serde_json::json!(cnt));
        count_map.insert(brand, cnt);
    }

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "brands": brands,
            "brand_counts": counts,
        }))
        .into_response());
    }

    let items: Vec<_> = brands
        .into_iter()
        .map(|b| {
            let cnt = count_map.get(&b.name).copied().unwrap_or(0);
            serde_json::json!({ "id": b.id, "name": b.name, "products_count": cnt })
        })
        .collect();
    let ctx = build_view_context(&request, "settings.brands.index").await;
    Ok(laravel::view::view(
        "settings.brands.index",
        serde_json::json!({ "ctx": ctx, "brands": items, "search": search_raw }),
    )
    .into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: BrandInput = request.parse()?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 255 {
        return Ok(Redirect::to("/settings/brands")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Brand name is required.")));
    }

    let exists = Brand::query()
        .filter(Brand::name.eq(&name))
        .first()
        .await?
        .is_some();
    if exists {
        return Ok(Redirect::to("/settings/brands")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let now = laravel::now();
    db::query!("INSERT INTO brands (name, created_at, updated_at) VALUES ({name}, {now}, {now})")
        .insert()
        .await?;

    Ok(Redirect::to("/settings/brands").with("success", "Brand added successfully."))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let brand = Brand::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(brand).into_response());
    }
    let ctx = build_view_context(&request, "settings.brands.edit").await;
    Ok(laravel::view::view(
        "settings.brands.edit",
        serde_json::json!({ "ctx": ctx, "brand": brand }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let brand = Brand::find_or_fail(id).await?;
    let input: BrandInput = request.parse()?;
    let new_name = input.name.trim().to_string();
    if new_name.is_empty() || new_name.len() > 255 {
        return Ok(Redirect::to(format!("/settings/brands/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Brand name is required.")));
    }

    let dup = db::query!("SELECT id FROM brands WHERE name = {new_name} AND id != {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup {
        return Ok(Redirect::to(format!("/settings/brands/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let old_name = brand.name.clone();
    let now = laravel::now();
    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE brands SET name = {new_name}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;
        db::query!(
            tx,
            "UPDATE products SET brand = {new_name}, updated_at = {now} WHERE brand = {old_name}"
        )
        .update()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::to("/settings/brands").with("success", "Brand renamed successfully."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let brand = Brand::find_or_fail(id).await?;
    let brand_name = brand.name.clone();
    let in_use = db::query!("SELECT id FROM products WHERE brand = {brand_name} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if in_use {
        return Ok(Redirect::to("/settings/brands").with(
            "error",
            "Cannot delete this brand because there are products actively using it.",
        ));
    }

    db::query!("DELETE FROM brands WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/settings/brands").with("success", "Brand deleted successfully."))
}
