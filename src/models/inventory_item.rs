use laravel::model::{BelongsTo, HasMany, model};
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::client::Client;
use super::inventory_transaction::InventoryTransaction;
use super::location::Location;
use super::product::Product;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, laravel::Enum)]
#[serde(rename_all = "snake_case")]
pub enum InventoryStatus {
    InStock,
    OnLoan,
    Sold,
    RmaDefective,
    InTransit,
    Reserved,
    Decommissioned,
}

impl InventoryStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InStock => "in_stock",
            Self::OnLoan => "on_loan",
            Self::Sold => "sold",
            Self::RmaDefective => "rma_defective",
            Self::InTransit => "in_transit",
            Self::Reserved => "reserved",
            Self::Decommissioned => "decommissioned",
        }
    }
}

#[model]
pub struct InventoryItem {
    pub id: i64,
    pub product_id: i64,
    pub serial_number: Option<String>,
    pub batch_no: Option<String>,
    pub quantity: i32,
    pub unit_cost: Option<Decimal>,
    pub location_id: i64,
    pub client_id: Option<i64>,
    pub status: InventoryStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub product: BelongsTo<Product>,
    #[belongs_to]
    pub location: BelongsTo<Location>,
    #[belongs_to]
    pub client: BelongsTo<Option<Client>>,
    #[has_many]
    pub transactions: HasMany<InventoryTransaction>,
}
