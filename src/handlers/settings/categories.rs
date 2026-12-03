use std::collections::HashMap;

use axum::extract::{Path, Query};
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::Category;

#[laravel::input]
struct CategoryInput {
    name: String,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search_lower = search_raw.trim().to_lowercase();

    let all = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let categories: Vec<_> = all
        .into_iter()
        .filter(|c| search_lower.is_empty() || c.name.to_lowercase().contains(&search_lower))
        .collect();

    let count_rows = db::query!("SELECT category, COUNT(*) AS cnt FROM products GROUP BY category")
        .select()
        .await?;
    let mut counts = serde_json::Map::new();
    let mut count_map = HashMap::new();
    for r in &count_rows {
        let cat: String = r.try_get("category")?;
        let cnt: i64 = r.try_get("cnt")?;
        counts.insert(cat.clone(), serde_json::json!(cnt));
        count_map.insert(cat, cnt);
    }

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "categories": categories,
            "category_counts": counts,
        }))
        .into_response());
    }

    let items: Vec<_> = categories
        .into_iter()
        .map(|c| {
            let cnt = count_map.get(&c.name).copied().unwrap_or(0);
            serde_json::json!({ "id": c.id, "name": c.name, "products_count": cnt })
        })
        .collect();
    let ctx = build_view_context(&request, "settings.categories.index").await;
    Ok(laravel::view::view(
        "settings.categories.index",
        serde_json::json!({ "ctx": ctx, "categories": items, "search": search_raw }),
    )
    .into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let input: CategoryInput = request.parse()?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 255 {
        return Ok(Redirect::to("/settings/categories")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Category name is required.")));
    }

    let exists = Category::query()
        .filter(Category::name.eq(&name))
        .first()
        .await?
        .is_some();
    if exists {
        return Ok(Redirect::to("/settings/categories")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let now = laravel::now();
    db::query!(
        "INSERT INTO categories (name, created_at, updated_at) VALUES ({name}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/settings/categories").with("success", "Category added successfully."))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let category = Category::find_or_fail(id).await?;
    if request.wants_json() {
        return Ok(axum::Json(category).into_response());
    }
    let ctx = build_view_context(&request, "settings.categories.edit").await;
    Ok(laravel::view::view(
        "settings.categories.edit",
        serde_json::json!({ "ctx": ctx, "category": category }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let category = Category::find_or_fail(id).await?;
    let input: CategoryInput = request.parse()?;
    let new_name = input.name.trim().to_string();
    if new_name.is_empty() || new_name.len() > 255 {
        return Ok(Redirect::to(format!("/settings/categories/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "Category name is required.")));
    }

    let dup =
        db::query!("SELECT id FROM categories WHERE name = {new_name} AND id != {id} LIMIT 1")
            .select_one()
            .await?
            .is_some();
    if dup {
        return Ok(Redirect::to(format!("/settings/categories/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("name", "The name has already been taken.")));
    }

    let old_name = category.name.clone();
    let now = laravel::now();
    db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE categories SET name = {new_name}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;
        db::query!(
            tx,
            "UPDATE products SET category = {new_name}, updated_at = {now} WHERE category = {old_name}"
        )
        .update()
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::to("/settings/categories").with("success", "Category renamed successfully."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let category = Category::find_or_fail(id).await?;
    let cat_name = category.name.clone();
    let in_use = db::query!("SELECT id FROM products WHERE category = {cat_name} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if in_use {
        return Ok(Redirect::to("/settings/categories").with(
            "error",
            "Cannot delete this category because there are products actively using it.",
        ));
    }

    db::query!("DELETE FROM categories WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/settings/categories").with("success", "Category deleted."))
}
