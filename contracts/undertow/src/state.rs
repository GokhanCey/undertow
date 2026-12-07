use cosmwasm_schema::cw_serde;
use cosmwasm_std::{Addr, Uint128};
use cw_storage_plus::{Item, Map};

#[cw_serde]
pub struct Config {
    pub admin: Addr,
    pub denom: String,
    pub default_deposit_bps: u16,
    pub min_deposit_bps: u16,
    pub max_deposit_bps: u16,
    /// Max (open + defaulted) unsecured debt per ME ID, in `denom`.
    pub exposure_limit: Uint128,
    pub min_amount: Uint128,
    pub accept_window_secs: u64,
    pub grace_secs: u64,
    pub min_maturity_secs: u64,
    pub max_maturity_secs: u64,
    /// 1..=5. Testnet ME IDs are level 1; mainnet should use 2.
    pub min_kyc_level: u8,
}

#[cw_serde]
pub enum DealState {
    Proposed,
    Active,
    Paid,
    Cancelled,
    Rejected,
    Defaulted,
    Settled,
}

impl DealState {
    pub fn as_str(&self) -> &'static str {
        match self {
            DealState::Proposed => "proposed",
            DealState::Active => "active",
            DealState::Paid => "paid",
            DealState::Cancelled => "cancelled",
            DealState::Rejected => "rejected",
            DealState::Defaulted => "defaulted",
            DealState::Settled => "settled",
        }
    }
}

#[cw_serde]
pub struct Deal {
    pub id: u64,
    pub payer: Addr,
    pub payer_did: String,
    pub payee: Addr,
    pub payee_did: String,
    pub denom: String,
    /// Full price the payer owes.
    pub amount: Uint128,
    /// Locked at creation; returned on payment, claimable by payee on default.
    pub deposit: Uint128,
    /// amount - deposit: the unsecured part counted against the payer's limit.
    pub unsecured: Uint128,
    pub deposit_bps: u16,
    pub created_at: u64,
    pub accept_by: u64,
    pub maturity: u64,
    /// maturity + grace. Pay allowed while now <= cutoff; claim when now > cutoff.
    pub cutoff: u64,
    pub memo_hash: Option<String>,
    pub state: DealState,
    pub paid_at: Option<u64>,
    pub paid_on_time: Option<bool>,
    pub closed_at: Option<u64>,
}

#[cw_serde]
#[derive(Default)]
pub struct Exposure {
    pub open: Uint128,
    pub defaulted: Uint128,
}

#[cw_serde]
#[derive(Default)]
pub struct Stats {
    pub paid_on_time: u32,
    pub paid_late: u32,
    pub defaulted: u32,
    pub settled: u32,
}

pub const CONFIG: Item<Config> = Item::new("config");
pub const NEXT_ID: Item<u64> = Item::new("next_id");
pub const DEALS: Map<u64, Deal> = Map::new("deals");
/// (did, deal_id) -> () for both payer and payee DIDs.
pub const DEALS_BY_DID: Map<(&str, u64), ()> = Map::new("deals_by_did");
pub const EXPOSURE: Map<&str, Exposure> = Map::new("exposure");
pub const STATS: Map<&str, Stats> = Map::new("stats");
