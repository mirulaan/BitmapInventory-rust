use std::collections::HashMap;
use std::path::PathBuf;

use axum::extract::{Path, Query};
use futures::future::join_all;
use laravel::db;
use laravel::http::{IntoResponse, Redirect, Request, Response, UploadedFile};
use laravel::validation::InvalidInput;

use crate::handlers::view_context::build_view_context;
use crate::models::{Brand, Category, Product};
use crate::services::image_media;

fn app_base_path() -> PathBuf {
    std::env::var("APP_BASE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

#[derive(serde::Deserialize, laravel::validation::Validate)]
#[validate(authenticated)]
struct ProductForm {
    sku: String,
    name: String,
    #[serde(default)]
    brand: Option<String>,
    category: String,
    #[serde(default)]
    tracking_type: Option<String>,
    #[serde(default)]
    unit_price: Option<String>,
    #[serde(default)]
    min_stock_level: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    image_base64: Option<String>,
    #[serde(default)]
    remove_image: Option<String>,
    #[serde(default)]
    image: Option<UploadedFile>,
}

pub async fn index(
    Query(q): Query<HashMap<String, String>>,
    request: Request,
) -> laravel::Result<Response> {
    let search_raw = q.get("search").cloned().unwrap_or_default();
    let search = search_raw.trim().to_lowercase();
    let cat_filter = q.get("category").cloned().unwrap_or_default();
    let brand_filter = q.get("brand").cloned().unwrap_or_default();
    let stock_alert = q.get("stock_alert").cloned().unwrap_or_default();
    let sort = q
        .get("sort")
        .cloned()
        .unwrap_or_else(|| "name_asc".to_string());

    let all_products = Product::query().get().await?;
    let count_rows = db::query!(
        "SELECT product_id, status, CAST(COALESCE(SUM(quantity), 0) AS BIGINT) AS cnt FROM inventory_items GROUP BY product_id, status"
    )
    .select()
    .await?;

    let mut counts: HashMap<i64, (i64, i64, i64, i64)> = HashMap::new();
    for r in &count_rows {
        let pid: i64 = r.try_get("product_id")?;
        let status: String = r.try_get("status")?;
        let cnt: i64 = r.try_get("cnt")?;
        let entry = counts.entry(pid).or_insert((0, 0, 0, 0));
        entry.0 += cnt;
        match status.as_str() {
            "in_stock" => entry.1 += cnt,
            "on_loan" => entry.2 += cnt,
            "sold" => entry.3 += cnt,
            _ => {}
        }
    }

    let mut filtered: Vec<_> = all_products
        .into_iter()
        .filter(|p| cat_filter.is_empty() || p.category == cat_filter)
        .filter(|p| brand_filter.is_empty() || p.brand.as_deref() == Some(brand_filter.as_str()))
        .filter(|p| {
            search.is_empty()
                || p.name.to_lowercase().contains(&search)
                || p.sku.to_lowercase().contains(&search)
                || p.brand
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&search)
        })
        .filter(|p| {
            if stock_alert == "low_stock" {
                let in_stock = counts.get(&p.id).map(|c| c.1).unwrap_or(0);
                p.min_stock_level > 0 && in_stock <= i64::from(p.min_stock_level)
            } else {
                true
            }
        })
        .collect();

    match sort.as_str() {
        "name_desc" => filtered.sort_by(|a, b| b.name.cmp(&a.name)),
        "brand_asc" => filtered.sort_by(|a, b| a.brand.cmp(&b.brand).then(a.name.cmp(&b.name))),
        "brand_desc" => filtered.sort_by(|a, b| b.brand.cmp(&a.brand).then(a.name.cmp(&b.name))),
        "price_high" => filtered.sort_by(|a, b| b.unit_price.cmp(&a.unit_price)),
        "price_low" => filtered.sort_by(|a, b| a.unit_price.cmp(&b.unit_price)),
        _ => filtered.sort_by(|a, b| a.name.cmp(&b.name)),
    }

    let base_path = app_base_path();
    let image_urls = join_all(
        filtered
            .iter()
            .map(|p| image_media::resolve_image_url(&base_path, p.image_path.as_deref())),
    )
    .await;

    let products_json: Vec<_> = filtered
        .into_iter()
        .zip(image_urls)
        .map(|(p, image_url)| {
            let (total_qty, in_stock_qty, on_loan_qty, sold_qty) =
                counts.get(&p.id).copied().unwrap_or((0, 0, 0, 0));
            serde_json::json!({
                "id": p.id,
                "sku": p.sku,
                "name": p.name,
                "brand": p.brand,
                "category": p.category,
                "tracking_type": p.tracking_type,
                "unit_price": p.unit_price,
                "min_stock_level": p.min_stock_level,
                "description": p.description,
                "image_path": p.image_path,
                "image_url": image_url,
                "total_qty": total_qty,
                "in_stock_qty": in_stock_qty,
                "on_loan_qty": on_loan_qty,
                "sold_qty": sold_qty,
            })
        })
        .collect();

    let categories = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let brands = Brand::query().order_by(Brand::name.asc()).get().await?;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "products": products_json,
            "categories": categories,
            "brands": brands,
        }))
        .into_response());
    }

    let ctx = build_view_context(&request, "products.index").await;
    Ok(laravel::view::view(
        "products.index",
        serde_json::json!({
            "ctx": ctx,
            "products": products_json,
            "categories": categories,
            "brands": brands,
            "filters": {
                "search": search_raw,
                "brand": brand_filter,
                "category": cat_filter,
                "stock_alert": stock_alert,
                "sort": sort,
            }
        }),
    )
    .into_response())
}

pub async fn create(request: Request) -> laravel::Result<Response> {
    let categories = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let brands = Brand::query().order_by(Brand::name.asc()).get().await?;
    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "categories": categories,
            "brands": brands,
        }))
        .into_response());
    }
    let ctx = build_view_context(&request, "products.create").await;
    Ok(laravel::view::view(
        "products.create",
        serde_json::json!({
            "ctx": ctx,
            "categories": categories,
            "brands": brands,
        }),
    )
    .into_response())
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let form: ProductForm = request.validate().await?;
    let sku = form.sku.trim().to_string();
    let name = form.name.trim().to_string();
    let category = form.category.trim().to_string();

    let mut errs = InvalidInput::new();
    if sku.is_empty() || sku.len() > 255 {
        errs.add("sku", "The sku field is required.");
    }
    if name.is_empty() || name.len() > 255 {
        errs.add("name", "The name field is required.");
    }
    if category.is_empty() || category.len() > 255 {
        errs.add("category", "The category field is required.");
    }
    let tracking_type = match form
        .tracking_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some("bulk") => "bulk",
        Some("serialized") | None => "serialized",
        Some(_) => {
            errs.add("tracking_type", "Tracking type must be serialized or bulk.");
            "serialized"
        }
    };
    let unit_price: Option<String> = match form
        .unit_price
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => match p.parse::<f64>() {
            Ok(v) if v >= 0.0 => Some(format!("{v:.2}")),
            _ => {
                errs.add("unit_price", "Unit price must be a non-negative number.");
                None
            }
        },
        None => None,
    };
    let min_stock: i32 = match form
        .min_stock_level
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(m) => match m.parse::<i32>() {
            Ok(v) if v >= 0 => v,
            _ => {
                errs.add(
                    "min_stock_level",
                    "Min stock level must be a non-negative integer.",
                );
                0
            }
        },
        None => 0,
    };

    if !errs.is_empty() {
        return Ok(Redirect::to("/products/create")
            .with_input(&request)
            .with_errors(errs));
    }

    let dup = db::query!("SELECT id FROM products WHERE sku = {sku} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup {
        return Ok(Redirect::to("/products/create")
            .with_input(&request)
            .with_errors(InvalidInput::new().with("sku", "The sku has already been taken.")));
    }

    let base_path = app_base_path();
    let image_path = if let Some(b64) = form
        .image_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        image_media::store_base64_image(&base_path, b64)
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?
    } else if let Some(ref uploaded) = form.image {
        let bytes = uploaded
            .bytes()
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        match image_media::store_optimized_image(&base_path, bytes).await {
            Ok(path) => Some(path),
            Err(image_media::MediaError::InvalidImage) => {
                return Ok(Redirect::to("/products/create")
                    .with_input(&request)
                    .with_errors(InvalidInput::new().with(
                        "image",
                        "The file uploaded must be a valid image (JPEG, PNG, WEBP, or SVG).",
                    )));
            }
            Err(e) => return Err(laravel::Error::msg(e.to_string())),
        }
    } else {
        None
    };

    let brand = form
        .brand
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let description = form
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let now = laravel::now();

    db::query!(
        "INSERT INTO products (sku, name, brand, category, tracking_type, unit_price, min_stock_level, description, image_path, created_at, updated_at)
         VALUES ({sku}, {name}, {brand}, {category}, {tracking_type}, {unit_price}, {min_stock}, {description}, {image_path}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Redirect::to("/products").with(
        "success",
        "New product model successfully added to catalog.",
    ))
}

pub async fn edit(Path(id): Path<i64>, request: Request) -> laravel::Result<Response> {
    let product = Product::find_or_fail(id).await?;
    let categories = Category::query()
        .order_by(Category::name.asc())
        .get()
        .await?;
    let brands = Brand::query().order_by(Brand::name.asc()).get().await?;
    let image_url =
        image_media::resolve_image_url(&app_base_path(), product.image_path.as_deref()).await;

    if request.wants_json() {
        return Ok(axum::Json(serde_json::json!({
            "product": product,
            "image_url": image_url,
            "categories": categories,
            "brands": brands,
        }))
        .into_response());
    }

    let ctx = build_view_context(&request, "products.edit").await;
    Ok(laravel::view::view(
        "products.edit",
        serde_json::json!({
            "ctx": ctx,
            "product": product,
            "image_url": image_url,
            "categories": categories,
            "brands": brands,
        }),
    )
    .into_response())
}

pub async fn update(Path(id): Path<i64>, request: Request) -> laravel::Result<Redirect> {
    let product = Product::find_or_fail(id).await?;
    let form: ProductForm = request.validate().await?;
    let sku = form.sku.trim().to_string();
    let name = form.name.trim().to_string();
    let category = form.category.trim().to_string();

    let mut errs = InvalidInput::new();
    if sku.is_empty() || sku.len() > 255 {
        errs.add("sku", "The sku field is required.");
    }
    if name.is_empty() || name.len() > 255 {
        errs.add("name", "The name field is required.");
    }
    if category.is_empty() || category.len() > 255 {
        errs.add("category", "The category field is required.");
    }
    let tracking_type = match form
        .tracking_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some("bulk") => "bulk",
        Some("serialized") => "serialized",
        None => product.tracking_type.as_str(),
        Some(_) => {
            errs.add("tracking_type", "Tracking type must be serialized or bulk.");
            "serialized"
        }
    };
    let unit_price: Option<String> = match form
        .unit_price
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => match p.parse::<f64>() {
            Ok(v) if v >= 0.0 => Some(format!("{v:.2}")),
            _ => {
                errs.add("unit_price", "Unit price must be a non-negative number.");
                None
            }
        },
        None => None,
    };
    let min_stock: i32 = match form
        .min_stock_level
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(m) => match m.parse::<i32>() {
            Ok(v) if v >= 0 => v,
            _ => {
                errs.add(
                    "min_stock_level",
                    "Min stock level must be a non-negative integer.",
                );
                0
            }
        },
        None => 0,
    };

    if !errs.is_empty() {
        return Ok(Redirect::to(format!("/products/{id}/edit"))
            .with_input(&request)
            .with_errors(errs));
    }

    let dup = db::query!("SELECT id FROM products WHERE sku = {sku} AND id != {id} LIMIT 1")
        .select_one()
        .await?
        .is_some();
    if dup {
        return Ok(Redirect::to(format!("/products/{id}/edit"))
            .with_input(&request)
            .with_errors(InvalidInput::new().with("sku", "The sku has already been taken.")));
    }

    let base_path = app_base_path();
    let mut image_path = product.image_path.clone();

    if matches!(form.remove_image.as_deref(), Some("1" | "true" | "on")) {
        if let Some(ref old) = image_path {
            image_media::delete_public_file(&base_path, old).await;
        }
        image_path = None;
    }

    if let Some(b64) = form
        .image_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(ref old) = image_path {
            image_media::delete_public_file(&base_path, old).await;
        }
        image_path = image_media::store_base64_image(&base_path, b64)
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
    } else if let Some(ref uploaded) = form.image {
        let bytes = uploaded
            .bytes()
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let new_path = match image_media::store_optimized_image(&base_path, bytes).await {
            Ok(p) => p,
            Err(image_media::MediaError::InvalidImage) => {
                return Ok(Redirect::to(format!("/products/{id}/edit"))
                    .with_input(&request)
                    .with_errors(InvalidInput::new().with(
                        "image",
                        "The file uploaded must be a valid image (JPEG, PNG, WEBP, or SVG).",
                    )));
            }
            Err(e) => return Err(laravel::Error::msg(e.to_string())),
        };
        if let Some(ref old) = image_path {
            image_media::delete_public_file(&base_path, old).await;
        }
        image_path = Some(new_path);
    }

    let brand = form
        .brand
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let description = form
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let now = laravel::now();

    db::query!(
        "UPDATE products
         SET sku = {sku}, name = {name}, brand = {brand}, category = {category}, tracking_type = {tracking_type},
             unit_price = {unit_price}, min_stock_level = {min_stock}, description = {description},
             image_path = {image_path}, updated_at = {now}
         WHERE id = {id}"
    )
    .update()
    .await?;

    Ok(Redirect::to("/products").with("success", "Product catalog updated successfully."))
}

pub async fn destroy(Path(id): Path<i64>) -> laravel::Result<Redirect> {
    let product = Product::find_or_fail(id).await?;
    let has_inventory =
        db::query!("SELECT id FROM inventory_items WHERE product_id = {id} LIMIT 1")
            .select_one()
            .await?
            .is_some();

    if has_inventory {
        return Ok(Redirect::to("/products").with(
            "error",
            "Cannot delete this product because it has physical hardware registered in the inventory. Delete or reassign the hardware first.",
        ));
    }

    if let Some(ref img) = product.image_path {
        image_media::delete_public_file(&app_base_path(), img).await;
    }

    db::query!("DELETE FROM products WHERE id = {id}")
        .delete()
        .await?;

    Ok(Redirect::to("/products").with("success", "Product model deleted successfully."))
}
