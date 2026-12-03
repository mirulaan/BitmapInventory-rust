use laravel::model::{BelongsTo, HasMany, model};
use laravel::numeric::Decimal;
use laravel::time::{Timestamp, civil::Date};

use super::purchase_order_item::PurchaseOrderItem;
use super::supplier::Supplier;
use super::user::User;

#[model]
pub struct PurchaseOrder {
    pub id: i64,
    pub po_number: String,
    pub supplier_id: Option<i64>,
    pub status: String,
    pub order_date: Option<Date>,
    pub expected_delivery_date: Option<Date>,
    pub total_amount: Decimal,
    pub notes: Option<String>,
    pub created_by: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub supplier: BelongsTo<Option<Supplier>>,
    #[belongs_to(foreign_key = "created_by")]
    pub creator: BelongsTo<User>,
    #[has_many]
    pub items: HasMany<PurchaseOrderItem>,
}
