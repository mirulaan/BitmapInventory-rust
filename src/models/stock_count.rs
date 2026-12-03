use laravel::model::{BelongsTo, HasMany, model};
use laravel::time::Timestamp;

use super::location::Location;
use super::stock_count_item::StockCountItem;
use super::user::User;

#[model]
pub struct StockCount {
    pub id: i64,
    pub count_number: String,
    pub location_id: Option<i64>,
    pub status: String,
    pub started_by: i64,
    pub completed_by: Option<i64>,
    pub started_at: Timestamp,
    pub completed_at: Option<Timestamp>,
    pub notes: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub location: BelongsTo<Option<Location>>,
    #[belongs_to(foreign_key = "started_by")]
    pub starter: BelongsTo<User>,
    #[belongs_to(foreign_key = "completed_by")]
    pub completer: BelongsTo<Option<User>>,
    #[has_many]
    pub items: HasMany<StockCountItem>,
}
