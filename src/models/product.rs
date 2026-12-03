use laravel::model::{HasMany, model};
use laravel::numeric::Decimal;
use laravel::time::Timestamp;

use super::inventory_item::InventoryItem;

#[model]
pub struct Product {
    pub id: i64,
    pub sku: String,
    pub name: String,
    pub brand: Option<String>,
    pub category: String,
    pub tracking_type: String,
    pub unit_price: Option<Decimal>,
    pub min_stock_level: i32,
    pub description: Option<String>,
    pub image_path: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[has_many]
    pub inventory_items: HasMany<InventoryItem>,
}

impl Product {
    #[must_use]
    pub fn is_bulk(&self) -> bool {
        self.tracking_type == "bulk"
    }

    #[must_use]
    pub fn is_low_stock(&self, in_stock_qty: i64) -> bool {
        self.min_stock_level > 0 && in_stock_qty <= i64::from(self.min_stock_level)
    }
}
