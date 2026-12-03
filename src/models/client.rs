use laravel::model::{HasMany, model};
use laravel::time::Timestamp;

use super::inventory_item::InventoryItem;

#[model]
pub struct Client {
    pub id: i64,
    pub company_name: String,
    pub contact_person: Option<String>,
    pub contact_no: Option<String>,
    pub email: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[has_many]
    pub inventory_items: HasMany<InventoryItem>,
}
