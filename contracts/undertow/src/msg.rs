use cosmwasm_schema::{cw_serde, QueryResponses};
use cosmwasm_std::Uint128;

#[allow(unused_imports)]
use crate::me_id::MeIdCheck;
#[allow(unused_imports)] // used by the QueryResponses derive (schema only)
use crate::state::{Config, Deal, Stats};

#[cw_serde]
pub struct InstantiateMsg {
    /// Defaults to the sender.
    pub admin: Option<String>,
    pub denom: String,
    pub default_deposit_bps: u16,
    pub min_deposit_bps: u16,
    pub max_deposit_bps: u16,
    pub exposure_limit: Uint128,
    pub min_amount: Uint128,
    pub accept_window_secs: u64,
    pub grace_secs: u64,
    pub min_maturity_secs: u64,
    pub max_maturity_secs: u64,
    pub min_kyc_level: u8,
}

#[cw_serde]
pub enum ExecuteMsg {
    /// Buyer proposes a deal. Attach exactly the deposit.
    CreateDeal {
        payee: String,
        amount: Uint128,
        maturity: u64,
        deposit_bps: Option<u16>,
        memo_hash: Option<String>,
    },
    /// Seller accepts within the acceptance window.
    AcceptDeal { id: u64 },
    /// Seller declines a proposed deal; the deposit goes back to the buyer.
    RejectDeal { id: u64 },
    /// Anyone, after the acceptance window, for a deal never accepted.
    CancelExpired { id: u64 },
    /// Buyer pays the full amount (attach it) while now <= maturity + grace.
    PayDeal { id: u64 },
    /// Anyone, after maturity + grace on an unpaid active deal. Deposit goes to the seller.
    ClaimDeposit { id: u64 },
    /// Buyer pays the unsecured remainder of a defaulted deal (attach it).
    SettleDefault { id: u64 },
    /// Admin only.
    UpdateConfig { config: InstantiateMsg },
}

#[cw_serde]
#[derive(QueryResponses)]
pub enum QueryMsg {
    #[returns(Config)]
    Config {},
    #[returns(Deal)]
    Deal { id: u64 },
    #[returns(DealsResponse)]
    DealsByDid { did: String, start_after: Option<u64>, limit: Option<u32> },
    #[returns(ExposureResponse)]
    Exposure { did: String },
    #[returns(Stats)]
    Stats { did: String },
    #[returns(MeIdCheck)]
    WhoAmI { address: String },
    #[returns(DealsResponse)]
    RecentDeals { start_after: Option<u64>, limit: Option<u32> },
}

#[cw_serde]
pub struct DealsResponse {
    pub deals: Vec<Deal>,
}

#[cw_serde]
pub struct ExposureResponse {
    pub did: String,
    pub open: Uint128,
    pub defaulted: Uint128,
    pub limit: Uint128,
    pub remaining: Uint128,
}
