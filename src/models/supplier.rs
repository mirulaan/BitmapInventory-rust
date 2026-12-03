use laravel::model::{HasMany, model};
use laravel::time::Timestamp;

use super::purchase_order::PurchaseOrder;

#[model]
pub struct Supplier {
    pub id: i64,
    pub name: String,
    pub contact_person: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[has_many]
    pub purchase_orders: HasMany<PurchaseOrder>,
}
