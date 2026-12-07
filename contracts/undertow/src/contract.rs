use cosmwasm_std::{
    coins, entry_point, to_json_binary, Addr, BankMsg, Binary, Deps, DepsMut, Env, MessageInfo,
    Order, Response, StdResult, Uint128,
};
use cw_storage_plus::Bound;

use crate::error::ContractError;
use crate::me_id::query_me_id;
use crate::msg::{DealsResponse, ExecuteMsg, ExposureResponse, InstantiateMsg, QueryMsg};
use crate::state::{
    Config, Deal, DealState, Exposure, Stats, CONFIG, DEALS, DEALS_BY_DID, EXPOSURE, NEXT_ID,
    STATS,
};

const BPS_DENOMINATOR: u128 = 10_000;
const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 50;
const MAX_MEMO_LEN: usize = 128;

// ---------------------------------------------------------------- instantiate

#[entry_point]
pub fn instantiate(
    deps: DepsMut,
    _env: Env,
    info: MessageInfo,
    msg: InstantiateMsg,
) -> Result<Response, ContractError> {
    let cfg = build_config(deps.as_ref(), msg, info.sender)?;
    CONFIG.save(deps.storage, &cfg)?;
    NEXT_ID.save(deps.storage, &1)?;
    Ok(Response::new().add_attribute("action", "instantiate"))
}

fn build_config(deps: Deps, msg: InstantiateMsg, fallback_admin: Addr) -> Result<Config, ContractError> {
    let admin = match msg.admin {
        Some(a) => deps.api.addr_validate(&a)?,
        None => fallback_admin,
    };
    let cfg = Config {
        admin,
        denom: msg.denom,
        default_deposit_bps: msg.default_deposit_bps,
        min_deposit_bps: msg.min_deposit_bps,
        max_deposit_bps: msg.max_deposit_bps,
        exposure_limit: msg.exposure_limit,
        min_amount: msg.min_amount,
        accept_window_secs: msg.accept_window_secs,
        grace_secs: msg.grace_secs,
        min_maturity_secs: msg.min_maturity_secs,
        max_maturity_secs: msg.max_maturity_secs,
        min_kyc_level: msg.min_kyc_level,
    };
    let bad = |s: &str| Err(ContractError::InvalidConfig(s.to_string()));
    if cfg.denom.is_empty() {
        return bad("denom is empty");
    }
    if !(cfg.min_deposit_bps > 0
        && cfg.min_deposit_bps <= cfg.default_deposit_bps
        && cfg.default_deposit_bps <= cfg.max_deposit_bps
        && (cfg.max_deposit_bps as u128) < BPS_DENOMINATOR)
    {
        return bad("need 0 < min_deposit_bps <= default_deposit_bps <= max_deposit_bps < 10000");
    }
    if cfg.exposure_limit.is_zero() {
        return bad("exposure_limit must be positive");
    }
    if cfg.accept_window_secs == 0 {
        return bad("accept_window_secs must be positive");
    }
    if cfg.min_maturity_secs <= cfg.accept_window_secs {
        return bad("min_maturity_secs must be longer than accept_window_secs");
    }
    if cfg.max_maturity_secs < cfg.min_maturity_secs {
        return bad("max_maturity_secs must be >= min_maturity_secs");
    }
    if !(1..=5).contains(&cfg.min_kyc_level) {
        return bad("min_kyc_level must be 1..=5");
    }
    Ok(cfg)
}

// ---------------------------------------------------------------- execute

#[entry_point]
pub fn execute(
    deps: DepsMut,
    env: Env,
    info: MessageInfo,
    msg: ExecuteMsg,
) -> Result<Response, ContractError> {
    match msg {
        ExecuteMsg::CreateDeal { payee, amount, maturity, deposit_bps, memo_hash } => {
            create_deal(deps, env, info, payee, amount, maturity, deposit_bps, memo_hash)
        }
        ExecuteMsg::AcceptDeal { id } => accept_deal(deps, env, info, id),
        ExecuteMsg::RejectDeal { id } => reject_deal(deps, env, info, id),
        ExecuteMsg::CancelExpired { id } => cancel_expired(deps, env, info, id),
        ExecuteMsg::PayDeal { id } => pay_deal(deps, env, info, id),
        ExecuteMsg::ClaimDeposit { id } => claim_deposit(deps, env, info, id),
        ExecuteMsg::SettleDefault { id } => settle_default(deps, env, info, id),
        ExecuteMsg::UpdateConfig { config } => update_config(deps, info, config),
    }
}

/// Resolves `addr`'s ME ID and fails unless it is active, at the configured
/// KYC level, and bound to that exact address.
fn verified_did(deps: Deps, cfg: &Config, addr: &Addr, role: &str) -> Result<String, ContractError> {
    let check = query_me_id(deps, addr.as_str(), cfg.min_kyc_level);
    if check.verified {
        return Ok(check.did.unwrap_or_default());
    }
    let reason = match (&check.error, &check.did) {
        (Some(e), _) => e.clone(),
        (None, Some(_)) => format!(
            "status {}, {} (needs level {}+)",
            check.status.unwrap_or_default(),
            check.kyc_level.unwrap_or_default(),
            cfg.min_kyc_level
        ),
        (None, None) => "no ME ID".to_string(),
    };
    Err(ContractError::NotVerified { role: role.to_string(), reason })
}

/// Requires exactly one coin of `denom` with exactly `expected` amount.
fn require_exact_funds(info: &MessageInfo, denom: &str, expected: Uint128) -> Result<(), ContractError> {
    let ok = info.funds.len() == 1 && info.funds[0].denom == denom && info.funds[0].amount == expected;
    if ok {
        return Ok(());
    }
    let got = if info.funds.is_empty() {
        "nothing".to_string()
    } else {
        info.funds.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ")
    };
    Err(ContractError::WrongFunds { expected: expected.u128(), denom: denom.to_string(), got })
}

fn require_no_funds(info: &MessageInfo, denom: &str) -> Result<(), ContractError> {
    if info.funds.is_empty() {
        Ok(())
    } else {
        Err(ContractError::WrongFunds { expected: 0, denom: denom.to_string(), got: "funds attached".into() })
    }
}

fn load_deal(deps: Deps, id: u64) -> Result<Deal, ContractError> {
    DEALS.may_load(deps.storage, id)?.ok_or(ContractError::DealNotFound { id })
}

fn require_state(deal: &Deal, needed: DealState) -> Result<(), ContractError> {
    if deal.state == needed {
        Ok(())
    } else {
        Err(ContractError::WrongState {
            state: deal.state.as_str().to_string(),
            needed: needed.as_str().to_string(),
        })
    }
}

fn send(to: &Addr, amount: Uint128, denom: &str) -> BankMsg {
    BankMsg::Send { to_address: to.to_string(), amount: coins(amount.u128(), denom) }
}

fn event(action: &str, deal: &Deal) -> Response {
    Response::new()
        .add_attribute("action", action)
        .add_attribute("deal_id", deal.id.to_string())
        .add_attribute("new_state", deal.state.as_str())
}

/// ceil(amount * bps / 10000), checked.
pub fn deposit_for(amount: Uint128, bps: u16) -> Result<Uint128, ContractError> {
    let num = amount.checked_mul(Uint128::from(bps as u128))?;
    let den = Uint128::from(BPS_DENOMINATOR);
    let q = num.checked_div(den).map_err(cosmwasm_std::StdError::divide_by_zero)?;
    Ok(if num.checked_rem(den).map_err(cosmwasm_std::StdError::divide_by_zero)?.is_zero() { q } else { q + Uint128::one() })
}

fn release_open(deps: &mut DepsMut, did: &str, amount: Uint128) -> Result<(), ContractError> {
    let mut e = EXPOSURE.may_load(deps.storage, did)?.unwrap_or_default();
    e.open = e.open.checked_sub(amount)?;
    EXPOSURE.save(deps.storage, did, &e)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_deal(
    deps: DepsMut,
    env: Env,
    info: MessageInfo,
    payee: String,
    amount: Uint128,
    maturity: u64,
    deposit_bps: Option<u16>,
    memo_hash: Option<String>,
) -> Result<Response, ContractError> {
    let cfg = CONFIG.load(deps.storage)?;
    let payer = info.sender.clone();
    let payee = deps.api.addr_validate(&payee)?;
    if payee == payer {
        return Err(ContractError::SelfDeal);
    }
    if amount < cfg.min_amount {
        return Err(ContractError::AmountTooSmall { min: cfg.min_amount.u128(), denom: cfg.denom });
    }
    let bps = deposit_bps.unwrap_or(cfg.default_deposit_bps);
    if bps < cfg.min_deposit_bps || bps > cfg.max_deposit_bps {
        return Err(ContractError::DepositBpsOutOfRange { min: cfg.min_deposit_bps, max: cfg.max_deposit_bps });
    }
    let deposit = deposit_for(amount, bps)?;
    if deposit.is_zero() || deposit >= amount {
        return Err(ContractError::BadDepositSplit);
    }
    let unsecured = amount.checked_sub(deposit)?;

    let now = env.block.time.seconds();
    let min_m = now + cfg.min_maturity_secs;
    let max_m = now + cfg.max_maturity_secs;
    if maturity < min_m || maturity > max_m {
        return Err(ContractError::MaturityOutOfRange { min: min_m, max: max_m });
    }
    if let Some(m) = &memo_hash {
        if m.len() > MAX_MEMO_LEN {
            return Err(ContractError::MemoTooLong);
        }
    }
    require_exact_funds(&info, &cfg.denom, deposit)?;

    let payer_did = verified_did(deps.as_ref(), &cfg, &payer, "payer")?;
    let payee_did = verified_did(deps.as_ref(), &cfg, &payee, "payee")?;
    if payer_did == payee_did {
        return Err(ContractError::SelfDeal);
    }

    let mut exp: Exposure = EXPOSURE.may_load(deps.storage, &payer_did)?.unwrap_or_default();
    let would_be = exp.open.checked_add(exp.defaulted)?.checked_add(unsecured)?;
    if would_be > cfg.exposure_limit {
        return Err(ContractError::ExposureLimit {
            would_be: would_be.u128(),
            limit: cfg.exposure_limit.u128(),
        });
    }
    exp.open = exp.open.checked_add(unsecured)?;
    EXPOSURE.save(deps.storage, &payer_did, &exp)?;

    let id = NEXT_ID.load(deps.storage)?;
    NEXT_ID.save(deps.storage, &(id + 1))?;
    let deal = Deal {
        id,
        payer,
        payer_did: payer_did.clone(),
        payee,
        payee_did: payee_did.clone(),
        denom: cfg.denom.clone(),
        amount,
        deposit,
        unsecured,
        deposit_bps: bps,
        created_at: now,
        accept_by: now + cfg.accept_window_secs,
        maturity,
        cutoff: maturity + cfg.grace_secs,
        memo_hash,
        state: DealState::Proposed,
        paid_at: None,
        paid_on_time: None,
        closed_at: None,
    };
    DEALS.save(deps.storage, id, &deal)?;
    DEALS_BY_DID.save(deps.storage, (&payer_did, id), &())?;
    DEALS_BY_DID.save(deps.storage, (&payee_did, id), &())?;
    Ok(event("create_deal", &deal))
}

fn accept_deal(deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let cfg = CONFIG.load(deps.storage)?;
    require_no_funds(&info, &cfg.denom)?;
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Proposed)?;
    if info.sender != deal.payee {
        return Err(ContractError::Unauthorized { role: "payee".into() });
    }
    let now = env.block.time.seconds();
    if now > deal.accept_by {
        return Err(ContractError::TooLate { deadline: deal.accept_by });
    }
    if verified_did(deps.as_ref(), &cfg, &deal.payee, "payee")? != deal.payee_did {
        return Err(ContractError::IdentityChanged { role: "payee".into() });
    }
    if verified_did(deps.as_ref(), &cfg, &deal.payer, "payer")? != deal.payer_did {
        return Err(ContractError::IdentityChanged { role: "payer".into() });
    }
    deal.state = DealState::Active;
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("accept_deal", &deal))
}

fn reject_deal(mut deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let cfg = CONFIG.load(deps.storage)?;
    require_no_funds(&info, &cfg.denom)?;
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Proposed)?;
    if info.sender != deal.payee {
        return Err(ContractError::Unauthorized { role: "payee".into() });
    }
    release_open(&mut deps, &deal.payer_did, deal.unsecured)?;
    deal.state = DealState::Rejected;
    deal.closed_at = Some(env.block.time.seconds());
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("reject_deal", &deal).add_message(send(&deal.payer, deal.deposit, &deal.denom)))
}

fn cancel_expired(mut deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let cfg = CONFIG.load(deps.storage)?;
    require_no_funds(&info, &cfg.denom)?;
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Proposed)?;
    let now = env.block.time.seconds();
    if now <= deal.accept_by {
        return Err(ContractError::TooEarly { after: deal.accept_by });
    }
    release_open(&mut deps, &deal.payer_did, deal.unsecured)?;
    deal.state = DealState::Cancelled;
    deal.closed_at = Some(now);
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("cancel_expired", &deal).add_message(send(&deal.payer, deal.deposit, &deal.denom)))
}

fn pay_deal(mut deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Active)?;
    if info.sender != deal.payer {
        return Err(ContractError::Unauthorized { role: "payer".into() });
    }
    let now = env.block.time.seconds();
    if now > deal.cutoff {
        return Err(ContractError::TooLate { deadline: deal.cutoff });
    }
    require_exact_funds(&info, &deal.denom, deal.amount)?;

    release_open(&mut deps, &deal.payer_did, deal.unsecured)?;
    let on_time = now <= deal.maturity;
    let mut st: Stats = STATS.may_load(deps.storage, &deal.payer_did)?.unwrap_or_default();
    if on_time {
        st.paid_on_time += 1;
    } else {
        st.paid_late += 1;
    }
    STATS.save(deps.storage, &deal.payer_did, &st)?;

    deal.state = DealState::Paid;
    deal.paid_at = Some(now);
    deal.paid_on_time = Some(on_time);
    deal.closed_at = Some(now);
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("pay_deal", &deal)
        .add_message(send(&deal.payee, deal.amount, &deal.denom))
        .add_message(send(&deal.payer, deal.deposit, &deal.denom)))
}

fn claim_deposit(deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let cfg = CONFIG.load(deps.storage)?;
    require_no_funds(&info, &cfg.denom)?;
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Active)?;
    let now = env.block.time.seconds();
    if now <= deal.cutoff {
        return Err(ContractError::TooEarly { after: deal.cutoff });
    }
    let mut e = EXPOSURE.may_load(deps.storage, &deal.payer_did)?.unwrap_or_default();
    e.open = e.open.checked_sub(deal.unsecured)?;
    e.defaulted = e.defaulted.checked_add(deal.unsecured)?;
    EXPOSURE.save(deps.storage, &deal.payer_did, &e)?;
    let mut st: Stats = STATS.may_load(deps.storage, &deal.payer_did)?.unwrap_or_default();
    st.defaulted += 1;
    STATS.save(deps.storage, &deal.payer_did, &st)?;

    deal.state = DealState::Defaulted;
    deal.closed_at = Some(now);
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("claim_deposit", &deal).add_message(send(&deal.payee, deal.deposit, &deal.denom)))
}

fn settle_default(deps: DepsMut, env: Env, info: MessageInfo, id: u64) -> Result<Response, ContractError> {
    let mut deal = load_deal(deps.as_ref(), id)?;
    require_state(&deal, DealState::Defaulted)?;
    if info.sender != deal.payer {
        return Err(ContractError::Unauthorized { role: "payer".into() });
    }
    require_exact_funds(&info, &deal.denom, deal.unsecured)?;
    let mut e = EXPOSURE.may_load(deps.storage, &deal.payer_did)?.unwrap_or_default();
    e.defaulted = e.defaulted.checked_sub(deal.unsecured)?;
    EXPOSURE.save(deps.storage, &deal.payer_did, &e)?;
    let mut st: Stats = STATS.may_load(deps.storage, &deal.payer_did)?.unwrap_or_default();
    st.settled += 1;
    STATS.save(deps.storage, &deal.payer_did, &st)?;

    deal.state = DealState::Settled;
    deal.closed_at = Some(env.block.time.seconds());
    DEALS.save(deps.storage, id, &deal)?;
    Ok(event("settle_default", &deal).add_message(send(&deal.payee, deal.unsecured, &deal.denom)))
}

fn update_config(deps: DepsMut, info: MessageInfo, msg: InstantiateMsg) -> Result<Response, ContractError> {
    let old = CONFIG.load(deps.storage)?;
    if info.sender != old.admin {
        return Err(ContractError::NotAdmin);
    }
    require_no_funds(&info, &old.denom)?;
    let cfg = build_config(deps.as_ref(), msg, old.admin)?;
    CONFIG.save(deps.storage, &cfg)?;
    Ok(Response::new().add_attribute("action", "update_config"))
}

// ---------------------------------------------------------------- query

#[entry_point]
pub fn query(deps: Deps, _env: Env, msg: QueryMsg) -> StdResult<Binary> {
    match msg {
        QueryMsg::Config {} => to_json_binary(&CONFIG.load(deps.storage)?),
        QueryMsg::Deal { id } => to_json_binary(&DEALS.load(deps.storage, id)?),
        QueryMsg::DealsByDid { did, start_after, limit } => {
            let limit = limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT) as usize;
            let ids: Vec<u64> = DEALS_BY_DID
                .prefix(&did)
                .keys(deps.storage, None, start_after.map(Bound::exclusive), Order::Descending)
                .take(limit)
                .collect::<StdResult<_>>()?;
            let deals = ids
                .into_iter()
                .map(|id| DEALS.load(deps.storage, id))
                .collect::<StdResult<Vec<_>>>()?;
            to_json_binary(&DealsResponse { deals })
        }
        QueryMsg::RecentDeals { start_after, limit } => {
            let limit = limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT) as usize;
            let deals = DEALS
                .range(deps.storage, None, start_after.map(Bound::exclusive), Order::Descending)
                .take(limit)
                .map(|r| r.map(|(_, d)| d))
                .collect::<StdResult<Vec<_>>>()?;
            to_json_binary(&DealsResponse { deals })
        }
        QueryMsg::Exposure { did } => {
            let cfg = CONFIG.load(deps.storage)?;
            let e = EXPOSURE.may_load(deps.storage, &did)?.unwrap_or_default();
            let used = e.open + e.defaulted;
            to_json_binary(&ExposureResponse {
                did,
                open: e.open,
                defaulted: e.defaulted,
                limit: cfg.exposure_limit,
                remaining: cfg.exposure_limit.saturating_sub(used),
            })
        }
        QueryMsg::Stats { did } => {
            to_json_binary(&STATS.may_load(deps.storage, &did)?.unwrap_or_default())
        }
        QueryMsg::WhoAmI { address } => {
            let cfg = CONFIG.load(deps.storage)?;
            to_json_binary(&query_me_id(deps, &address, cfg.min_kyc_level))
        }
    }
}
