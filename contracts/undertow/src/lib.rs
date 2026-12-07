//! Undertow: verified pay-later deals on ME Network.
//!
//! A buyer proposes a deal to a seller and locks a partial MEC deposit. Both
//! must hold an active ME ID (checked on-chain through the whitelisted
//! `/metaearth.did.Query/Did` query). The buyer pays in full before maturity
//! plus grace, or the seller claims the deposit and the unpaid remainder stays
//! as defaulted debt on the buyer's ME ID. Debt limits are per ME ID, not per
//! wallet, so a fresh wallet does not reset them.

pub mod contract;
pub mod error;
pub mod me_id;
pub mod msg;
pub mod state;

pub use crate::error::ContractError;
