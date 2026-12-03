use laravel::model::{BelongsTo, model};
use laravel::time::Timestamp;

use super::inventory_item::InventoryItem;
use super::location::Location;
use super::stock_count::StockCount;

#[model]
pub struct StockCountItem {
    pub id: i64,
    pub stock_count_id: i64,
    pub inventory_item_id: Option<i64>,
    pub expected_location_id: Option<i64>,
    pub counted_location_id: Option<i64>,
    pub scanned_serial_number: String,
    pub status: String,
    pub reconciled: bool,
    pub scanned_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub stock_count: BelongsTo<StockCount>,
    #[belongs_to]
    pub inventory_item: BelongsTo<Option<InventoryItem>>,
    #[belongs_to(foreign_key = "expected_location_id")]
    pub expected_location: BelongsTo<Option<Location>>,
    #[belongs_to(foreign_key = "counted_location_id")]
    pub counted_location: BelongsTo<Option<Location>>,
}
