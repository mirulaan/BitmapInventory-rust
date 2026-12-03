use laravel::model::{BelongsTo, model};
use laravel::numeric::Decimal;
use laravel::time::{Timestamp, civil::Date};

use super::inventory_item::InventoryItem;
use super::location::Location;
use super::user::User;

#[model]
pub struct InventoryTransaction {
    pub id: i64,
    pub inventory_item_id: i64,
    pub user_id: i64,
    pub transaction_type: String,
    pub from_location_id: Option<i64>,
    pub to_location_id: Option<i64>,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub quantity: i32,
    pub batch_no: Option<String>,
    pub unit_cost: Option<Decimal>,
    pub person_in_charge: Option<String>,
    pub loan_form_no: Option<String>,
    pub po_customer: Option<String>,
    pub po_supplier: Option<String>,
    pub loan_start_date: Option<Date>,
    pub loan_end_date: Option<Date>,
    pub reference_number: Option<String>,
    pub notes: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub inventory_item: BelongsTo<InventoryItem>,
    #[belongs_to]
    pub user: BelongsTo<User>,
    #[belongs_to(foreign_key = "from_location_id")]
    pub from_location: BelongsTo<Option<Location>>,
    #[belongs_to(foreign_key = "to_location_id")]
    pub to_location: BelongsTo<Option<Location>>,
}
