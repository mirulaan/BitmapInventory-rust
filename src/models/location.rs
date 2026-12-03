use laravel::db;
use laravel::model::{HasMany, model};
use laravel::time::Timestamp;

use super::inventory_item::InventoryItem;

#[model]
pub struct Location {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    #[serde(rename = "type")]
    pub r#type: String,
    pub branch: Option<String>,
    pub floor: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
    #[has_many]
    pub inventory_items: HasMany<InventoryItem>,
}

impl Location {
    /// Query only non-soft-deleted locations (`deleted_at IS NULL`).
    pub fn active() -> laravel::db::Builder<Self> {
        Self::query().filter(Self::deleted_at.is_null())
    }

    /// Soft-delete a location by setting `deleted_at = now`.
    pub async fn soft_delete(id: i64) -> laravel::Result<u64> {
        let now = laravel::now();
        let res = db::query!("UPDATE locations SET deleted_at = {now}, updated_at = {now} WHERE id = {id} AND deleted_at IS NULL")
            .update()
            .await?;
        Ok(res)
    }

    /// Format as `"Branch · Floor · Name"` or fallback to `name`.
    #[must_use]
    pub fn full_path(&self) -> String {
        let parts: Vec<&str> = [
            self.branch.as_deref(),
            self.floor.as_deref(),
            Some(self.name.as_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();

        if parts.is_empty() {
            "Warehouse Location".to_string()
        } else {
            parts.join(" · ")
        }
    }
}
