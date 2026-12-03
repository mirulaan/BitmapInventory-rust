use laravel::model::{BelongsTo, model};
use laravel::numeric::Decimal;
use laravel::time::Timestamp;

use super::product::Product;
use super::purchase_order::PurchaseOrder;

#[model]
pub struct PurchaseOrderItem {
    pub id: i64,
    pub purchase_order_id: i64,
    pub product_id: i64,
    pub quantity_ordered: i32,
    pub quantity_received: i32,
    pub unit_cost: Decimal,
    pub total_cost: Decimal,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub purchase_order: BelongsTo<PurchaseOrder>,
    #[belongs_to]
    pub product: BelongsTo<Product>,
}
