//! Undertow go/no-go probe.
//!
//! Proves three things on ME Hub testnet before we build the real contract:
//! 1. A contract can call the whitelisted `/metaearth.did.Query/Did` Stargate
//!    query and decode the answer (wasmd 0.43 hands it over as JSON).
//! 2. A signed `MsgExecuteContract` with attached `umec` reaches the contract,
//!    and the contract can resolve the *sender's* ME ID.
//! 3. The contract can send funds back (bank message works).

pub mod me_id;

use cosmwasm_schema::cw_serde;
use cosmwasm_std::{
    entry_point, to_json_binary, BankMsg, Binary, Deps, DepsMut, Env, MessageInfo, Response,
    StdResult,
};

use crate::me_id::{query_me_id, MeIdCheck};

#[cw_serde]
pub struct InstantiateMsg {}

#[cw_serde]
pub enum ExecuteMsg {
    /// Resolves the sender's ME ID inside the transaction and refunds any
    /// attached funds to the sender.
    Check {},
}

#[cw_serde]
pub enum QueryMsg {
    /// Resolves any address's ME ID from inside the contract.
    WhoAmI { address: String },
}

#[entry_point]
pub fn instantiate(_: DepsMut, _: Env, _: MessageInfo, _: InstantiateMsg) -> StdResult<Response> {
    Ok(Response::new().add_attribute("action", "instantiate"))
}

#[entry_point]
pub fn execute(deps: DepsMut, _env: Env, info: MessageInfo, msg: ExecuteMsg) -> StdResult<Response> {
    match msg {
        ExecuteMsg::Check {} => {
            let check = query_me_id(deps.as_ref(), info.sender.as_str());
            let mut res = Response::new()
                .add_attribute("action", "check")
                .add_attribute("verified", check.verified.to_string())
                .add_attribute("did", check.did.clone().unwrap_or_default())
                .add_attribute("kyc_level", check.kyc_level.clone().unwrap_or_default())
                .add_attribute("status", check.status.clone().unwrap_or_default());
            if let Some(err) = &check.error {
                res = res.add_attribute("error", err);
            }
            if !info.funds.is_empty() {
                res = res.add_message(BankMsg::Send {
                    to_address: info.sender.to_string(),
                    amount: info.funds,
                });
            }
            Ok(res)
        }
    }
}

#[entry_point]
pub fn query(deps: Deps, _env: Env, msg: QueryMsg) -> StdResult<Binary> {
    match msg {
        QueryMsg::WhoAmI { address } => {
            let check: MeIdCheck = query_me_id(deps, &address);
            to_json_binary(&check)
        }
    }
}
