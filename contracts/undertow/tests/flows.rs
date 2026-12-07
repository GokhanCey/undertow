//! End-to-end flows in cw-multi-test with a mocked ME ID registry that answers
//! `/metaearth.did.Query/Did` the same way ME Hub does (JSON, not found = error).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use anyhow::{bail, Result as AnyResult};
use cosmwasm_std::{
    coins, to_json_binary, Addr, Api, Binary, BlockInfo, Empty, Querier, Storage, Uint128,
};
use cw_multi_test::{App, AppBuilder, BankKeeper, Contract, ContractWrapper, Executor, Stargate};

use undertow::contract::{deposit_for, execute, instantiate, query};
use undertow::msg::{DealsResponse, ExecuteMsg, ExposureResponse, InstantiateMsg, QueryMsg};
use undertow::state::{Deal, DealState, Stats};
use undertow::ContractError;

const DENOM: &str = "umec";
const AMOUNT: u128 = 10_000_000; // 0.10 MEC
const DEPOSIT: u128 = 1_500_000; // 15%
const UNSECURED: u128 = 8_500_000;
const LIMIT: u128 = 15_000_000;
const DAY: u64 = 86_400;

#[derive(Clone)]
struct Id {
    did: String,
    status: String,
    kyc: String,
}

#[derive(Clone, Default)]
struct MeIdRegistry(Rc<RefCell<HashMap<String, Id>>>);

impl MeIdRegistry {
    fn set(&self, addr: &str, did: &str, status: &str, kyc: &str) {
        self.0.borrow_mut().insert(
            addr.to_string(),
            Id { did: did.into(), status: status.into(), kyc: kyc.into() },
        );
    }
}

/// Decodes `QueryDid { string address = 1; }` (single length-delimited field).
fn decode_address(data: &[u8]) -> String {
    assert_eq!(data[0], 0x0a, "field 1, wire type 2");
    let (mut len, mut shift, mut i) = (0usize, 0, 1);
    loop {
        let b = data[i];
        len |= ((b & 0x7f) as usize) << shift;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    String::from_utf8(data[i..i + len].to_vec()).unwrap()
}

impl Stargate for MeIdRegistry {
    fn query(
        &self,
        _api: &dyn Api,
        _storage: &dyn Storage,
        _querier: &dyn Querier,
        _block: &BlockInfo,
        path: String,
        data: Binary,
    ) -> AnyResult<Binary> {
        if path != "/metaearth.did.Query/Did" {
            bail!("path not whitelisted: {path}");
        }
        let addr = decode_address(data.as_slice());
        match self.0.borrow().get(&addr) {
            None => bail!("codespace: did, code: 111"),
            Some(id) => Ok(to_json_binary(&serde_json_shape(&addr, id))?),
        }
    }
}

#[derive(serde::Serialize)]
struct Wire {
    info: WireInfo,
}
#[derive(serde::Serialize)]
struct WireInfo {
    did: String,
    address: String,
    pubkey: String,
    status: String,
    #[serde(rename = "regionId")]
    region_id: String,
    #[serde(rename = "kycLevel")]
    kyc_level: String,
    sub_account: String,
}
fn serde_json_shape(addr: &str, id: &Id) -> Wire {
    Wire {
        info: WireInfo {
            did: id.did.clone(),
            address: addr.to_string(),
            pubkey: "k".into(),
            status: id.status.clone(),
            region_id: "tur".into(),
            kyc_level: id.kyc.clone(),
            sub_account: String::new(),
        },
    }
}

fn contract() -> Box<dyn Contract<Empty>> {
    Box::new(ContractWrapper::new(execute, instantiate, query))
}

type TestApp = App<
    BankKeeper,
    cosmwasm_std::testing::MockApi,
    cosmwasm_std::testing::MockStorage,
    cw_multi_test::FailingModule<Empty, Empty, Empty>,
    cw_multi_test::WasmKeeper<Empty, Empty>,
    cw_multi_test::StakeKeeper,
    cw_multi_test::DistributionKeeper,
    cw_multi_test::IbcFailingModule,
    cw_multi_test::GovFailingModule,
    MeIdRegistry,
>;

struct T {
    app: TestApp,
    reg: MeIdRegistry,
    c: Addr,
    buyer: Addr,
    seller: Addr,
    outsider: Addr,
    buyer2: Addr,
}

fn cfg(min_kyc_level: u8) -> InstantiateMsg {
    InstantiateMsg {
        admin: None,
        denom: DENOM.into(),
        default_deposit_bps: 1500,
        min_deposit_bps: 500,
        max_deposit_bps: 5000,
        exposure_limit: Uint128::new(LIMIT),
        min_amount: Uint128::new(1_000_000),
        accept_window_secs: DAY,
        grace_secs: DAY,
        min_maturity_secs: 2 * DAY,
        max_maturity_secs: 90 * DAY,
        min_kyc_level,
    }
}

fn setup_with_level(min_kyc_level: u8) -> T {
    let reg = MeIdRegistry::default();
    let buyer = Addr::unchecked("buyer");
    let seller = Addr::unchecked("seller");
    let outsider = Addr::unchecked("outsider");
    let buyer2 = Addr::unchecked("buyer2"); // second wallet, same human (same DID)
    reg.set("buyer", "2612076184800", "DID_STATUS_ACTIVE", "KYC_LEVEL_TWO");
    reg.set("seller", "2612073414742", "DID_STATUS_ACTIVE", "KYC_LEVEL_TWO");
    reg.set("buyer2", "2612076184800", "DID_STATUS_ACTIVE", "KYC_LEVEL_TWO");

    let mut app = AppBuilder::new().with_stargate(reg.clone()).build(|router, _api, storage| {
        for a in ["buyer", "seller", "outsider", "buyer2"] {
            router
                .bank
                .init_balance(storage, &Addr::unchecked(a), coins(200_000_000, DENOM))
                .unwrap();
        }
    });
    let code = app.store_code(contract());
    let c = app
        .instantiate_contract(code, Addr::unchecked("admin"), &cfg(min_kyc_level), &[], "undertow", None)
        .unwrap();
    T { app, reg, c, buyer, seller, outsider, buyer2 }
}

fn setup() -> T {
    setup_with_level(2)
}

impl T {
    fn now(&self) -> u64 {
        self.app.block_info().time.seconds()
    }
    fn advance(&mut self, secs: u64) {
        self.app.update_block(|b| {
            b.time = b.time.plus_seconds(secs);
            b.height += secs / 5 + 1;
        });
    }
    fn bal(&self, a: &Addr) -> u128 {
        self.app.wrap().query_balance(a, DENOM).unwrap().amount.u128()
    }
    fn exec(&mut self, who: &Addr, msg: ExecuteMsg, funds: u128) -> Result<(), ContractError> {
        let f = if funds == 0 { vec![] } else { coins(funds, DENOM) };
        self.app
            .execute_contract(who.clone(), self.c.clone(), &msg, &f)
            .map(|_| ())
            .map_err(|e| e.downcast::<ContractError>().expect("contract error"))
    }
    fn create(&mut self, who: &Addr, payee: &Addr, amount: u128, deposit: u128) -> Result<u64, ContractError> {
        let maturity = self.now() + 7 * DAY;
        self.exec(
            who,
            ExecuteMsg::CreateDeal {
                payee: payee.to_string(),
                amount: Uint128::new(amount),
                maturity,
                deposit_bps: None,
                memo_hash: Some("invoice-123".into()),
            },
            deposit,
        )?;
        let r: DealsResponse = self
            .app
            .wrap()
            .query_wasm_smart(&self.c, &QueryMsg::RecentDeals { start_after: None, limit: Some(1) })
            .unwrap();
        Ok(r.deals[0].id)
    }
    fn deal(&self, id: u64) -> Deal {
        self.app.wrap().query_wasm_smart(&self.c, &QueryMsg::Deal { id }).unwrap()
    }
    fn exposure(&self, did: &str) -> ExposureResponse {
        self.app.wrap().query_wasm_smart(&self.c, &QueryMsg::Exposure { did: did.into() }).unwrap()
    }
    fn stats(&self, did: &str) -> Stats {
        self.app.wrap().query_wasm_smart(&self.c, &QueryMsg::Stats { did: did.into() }).unwrap()
    }
}

const BUYER_DID: &str = "2612076184800";

#[test]
fn deposit_rounds_up() {
    assert_eq!(deposit_for(Uint128::new(AMOUNT), 1500).unwrap().u128(), DEPOSIT);
    assert_eq!(deposit_for(Uint128::new(10_000_001), 1500).unwrap().u128(), 1_500_001);
}

#[test]
fn happy_path_create_accept_pay() {
    let mut t = setup();
    let (b0, s0) = (t.bal(&t.buyer.clone()), t.bal(&t.seller.clone()));
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());

    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    let d = t.deal(id);
    assert_eq!(d.state, DealState::Proposed);
    assert_eq!(d.deposit.u128(), DEPOSIT);
    assert_eq!(d.unsecured.u128(), UNSECURED);
    assert_eq!(t.exposure(BUYER_DID).open.u128(), UNSECURED);
    assert_eq!(t.bal(&buyer), b0 - DEPOSIT);

    t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap();
    assert_eq!(t.deal(id).state, DealState::Active);

    t.advance(3 * DAY);
    t.exec(&buyer, ExecuteMsg::PayDeal { id }, AMOUNT).unwrap();
    let d = t.deal(id);
    assert_eq!(d.state, DealState::Paid);
    assert_eq!(d.paid_on_time, Some(true));
    assert_eq!(t.bal(&buyer), b0 - AMOUNT);
    assert_eq!(t.bal(&seller), s0 + AMOUNT);
    assert_eq!(t.bal(&t.c.clone()), 0);
    let e = t.exposure(BUYER_DID);
    assert_eq!((e.open.u128(), e.defaulted.u128(), e.remaining.u128()), (0, 0, LIMIT));
    assert_eq!(t.stats(BUYER_DID).paid_on_time, 1);
}

#[test]
fn identity_gates() {
    let mut t = setup();
    let (buyer, seller, outsider, buyer2) = (t.buyer.clone(), t.seller.clone(), t.outsider.clone(), t.buyer2.clone());

    // Wallet with no ME ID cannot propose or receive.
    let e = t.create(&outsider, &seller, AMOUNT, DEPOSIT).unwrap_err();
    assert!(matches!(e, ContractError::NotVerified { ref role, .. } if role == "payer"), "{e}");
    let e = t.create(&buyer, &outsider, AMOUNT, DEPOSIT).unwrap_err();
    assert!(matches!(e, ContractError::NotVerified { ref role, .. } if role == "payee"), "{e}");

    // Same human on both sides (two wallets, one ME ID) is self-dealing.
    assert_eq!(t.create(&buyer, &buyer2, AMOUNT, DEPOSIT).unwrap_err(), ContractError::SelfDeal);
    assert_eq!(t.create(&buyer, &buyer, AMOUNT, DEPOSIT).unwrap_err(), ContractError::SelfDeal);

    // Inactive or low-KYC ME ID is rejected.
    t.reg.set("seller", "2612073414742", "DID_STATUS_INACTIVE", "KYC_LEVEL_TWO");
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap_err(), ContractError::NotVerified { .. }));
    t.reg.set("seller", "2612073414742", "DID_STATUS_ACTIVE", "KYC_LEVEL_ONE");
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap_err(), ContractError::NotVerified { .. }));
}

#[test]
fn kyc_level_one_allowed_when_configured() {
    let mut t = setup_with_level(1);
    t.reg.set("buyer", BUYER_DID, "DID_STATUS_ACTIVE", "KYC_LEVEL_ONE");
    t.reg.set("seller", "2612073414742", "DID_STATUS_ACTIVE", "KYC_LEVEL_ONE");
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());
    t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
}

#[test]
fn exact_funds_and_bounds() {
    let mut t = setup();
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, DEPOSIT - 1).unwrap_err(), ContractError::WrongFunds { .. }));
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, DEPOSIT + 1).unwrap_err(), ContractError::WrongFunds { .. }));
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, 0).unwrap_err(), ContractError::WrongFunds { .. }));
    assert!(matches!(t.create(&buyer, &seller, 999_999, 150_000).unwrap_err(), ContractError::AmountTooSmall { .. }));

    let maturity = t.now() + DAY; // shorter than min maturity
    let e = t
        .exec(&buyer, ExecuteMsg::CreateDeal { payee: seller.to_string(), amount: Uint128::new(AMOUNT), maturity, deposit_bps: None, memo_hash: None }, DEPOSIT)
        .unwrap_err();
    assert!(matches!(e, ContractError::MaturityOutOfRange { .. }));
    let maturity = t.now() + 7 * DAY;
    let e = t
        .exec(&buyer, ExecuteMsg::CreateDeal { payee: seller.to_string(), amount: Uint128::new(AMOUNT), maturity, deposit_bps: Some(100), memo_hash: None }, 100_000)
        .unwrap_err();
    assert!(matches!(e, ContractError::DepositBpsOutOfRange { .. }));

    // Seller-requested 30% deposit works.
    t.exec(&buyer, ExecuteMsg::CreateDeal { payee: seller.to_string(), amount: Uint128::new(AMOUNT), maturity, deposit_bps: Some(3000), memo_hash: None }, 3_000_000)
        .unwrap();

    // Pay must be the full amount.
    let id = 1;
    t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap();
    assert!(matches!(t.exec(&buyer, ExecuteMsg::PayDeal { id }, AMOUNT - 1).unwrap_err(), ContractError::WrongFunds { .. }));
}

#[test]
fn exposure_cap_is_per_human_not_per_wallet() {
    let mut t = setup();
    let (buyer, seller, buyer2) = (t.buyer.clone(), t.seller.clone(), t.buyer2.clone());
    t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap(); // 8.5M of 15M used
    let e = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap_err();
    assert_eq!(e, ContractError::ExposureLimit { would_be: 2 * UNSECURED, limit: LIMIT });
    // Second wallet of the same person hits the same cap.
    let e = t.create(&buyer2, &seller, AMOUNT, DEPOSIT).unwrap_err();
    assert_eq!(e, ContractError::ExposureLimit { would_be: 2 * UNSECURED, limit: LIMIT });
    // A smaller deal still fits: 6M amount -> 0.9M deposit, 5.1M unsecured, total 13.6M.
    t.create(&buyer2, &seller, 6_000_000, 900_000).unwrap();
    assert_eq!(t.exposure(BUYER_DID).remaining.u128(), LIMIT - UNSECURED - 5_100_000);
}

#[test]
fn default_claim_then_settle() {
    let mut t = setup();
    let (buyer, seller, outsider) = (t.buyer.clone(), t.seller.clone(), t.outsider.clone());
    let s0 = t.bal(&seller);
    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap();
    let cutoff = t.deal(id).cutoff;

    // Claim before cutoff fails.
    t.advance(7 * DAY);
    assert_eq!(t.exec(&seller, ExecuteMsg::ClaimDeposit { id }, 0).unwrap_err(), ContractError::TooEarly { after: cutoff });

    // After cutoff: pay is too late, anyone can trigger the claim, funds go to seller.
    t.advance(DAY + 1);
    assert_eq!(t.exec(&buyer, ExecuteMsg::PayDeal { id }, AMOUNT).unwrap_err(), ContractError::TooLate { deadline: cutoff });
    t.exec(&outsider, ExecuteMsg::ClaimDeposit { id }, 0).unwrap();
    assert_eq!(t.deal(id).state, DealState::Defaulted);
    assert_eq!(t.bal(&seller), s0 + DEPOSIT);
    let e = t.exposure(BUYER_DID);
    assert_eq!((e.open.u128(), e.defaulted.u128()), (0, UNSECURED));
    assert_eq!(t.stats(BUYER_DID).defaulted, 1);

    // Defaulted debt blocks a new deal that would exceed the cap.
    assert!(matches!(t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap_err(), ContractError::ExposureLimit { .. }));

    // Only the payer settles, with exactly the unsecured remainder.
    assert!(matches!(t.exec(&seller, ExecuteMsg::SettleDefault { id }, UNSECURED).unwrap_err(), ContractError::Unauthorized { .. }));
    assert!(matches!(t.exec(&buyer, ExecuteMsg::SettleDefault { id }, AMOUNT).unwrap_err(), ContractError::WrongFunds { .. }));
    t.exec(&buyer, ExecuteMsg::SettleDefault { id }, UNSECURED).unwrap();
    assert_eq!(t.deal(id).state, DealState::Settled);
    assert_eq!(t.bal(&seller), s0 + AMOUNT);
    assert_eq!(t.exposure(BUYER_DID).defaulted.u128(), 0);
    assert_eq!(t.stats(BUYER_DID).settled, 1);
    assert_eq!(t.bal(&t.c.clone()), 0);
    t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
}

#[test]
fn late_payment_inside_grace_counts_as_late() {
    let mut t = setup();
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());
    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap();
    t.advance(7 * DAY + 60);
    t.exec(&buyer, ExecuteMsg::PayDeal { id }, AMOUNT).unwrap();
    assert_eq!(t.deal(id).paid_on_time, Some(false));
    let s = t.stats(BUYER_DID);
    assert_eq!((s.paid_on_time, s.paid_late), (0, 1));
}

#[test]
fn accept_window_cancel_and_reject() {
    let mut t = setup();
    let (buyer, seller, outsider) = (t.buyer.clone(), t.seller.clone(), t.outsider.clone());
    let b0 = t.bal(&buyer);

    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    assert!(matches!(t.exec(&buyer, ExecuteMsg::AcceptDeal { id }, 0).unwrap_err(), ContractError::Unauthorized { .. }));
    assert!(matches!(t.exec(&outsider, ExecuteMsg::CancelExpired { id }, 0).unwrap_err(), ContractError::TooEarly { .. }));
    t.advance(DAY + 1);
    assert!(matches!(t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap_err(), ContractError::TooLate { .. }));
    t.exec(&outsider, ExecuteMsg::CancelExpired { id }, 0).unwrap();
    assert_eq!(t.deal(id).state, DealState::Cancelled);
    assert_eq!(t.bal(&buyer), b0);
    assert_eq!(t.exposure(BUYER_DID).open.u128(), 0);

    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    assert!(matches!(t.exec(&outsider, ExecuteMsg::RejectDeal { id }, 0).unwrap_err(), ContractError::Unauthorized { .. }));
    t.exec(&seller, ExecuteMsg::RejectDeal { id }, 0).unwrap();
    assert_eq!(t.deal(id).state, DealState::Rejected);
    assert_eq!(t.bal(&buyer), b0);
    assert!(matches!(t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap_err(), ContractError::WrongState { .. }));
}

#[test]
fn identity_rechecked_on_accept_but_not_needed_to_settle() {
    let mut t = setup();
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());
    let id = t.create(&buyer, &seller, AMOUNT, DEPOSIT).unwrap();
    t.reg.set("buyer", BUYER_DID, "DID_STATUS_INACTIVE", "KYC_LEVEL_TWO");
    assert!(matches!(t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap_err(), ContractError::NotVerified { .. }));
    t.reg.set("buyer", BUYER_DID, "DID_STATUS_ACTIVE", "KYC_LEVEL_TWO");
    t.exec(&seller, ExecuteMsg::AcceptDeal { id }, 0).unwrap();

    // ME ID outage after acceptance must not trap the money.
    t.reg.0.borrow_mut().clear();
    t.exec(&buyer, ExecuteMsg::PayDeal { id }, AMOUNT).unwrap();
    assert_eq!(t.deal(id).state, DealState::Paid);
}

#[test]
fn deals_by_did_lists_both_sides() {
    let mut t = setup();
    let (buyer, seller) = (t.buyer.clone(), t.seller.clone());
    t.create(&buyer, &seller, 2_000_000, 300_000).unwrap();
    t.create(&buyer, &seller, 3_000_000, 450_000).unwrap();
    for did in [BUYER_DID, "2612073414742"] {
        let r: DealsResponse = t
            .app
            .wrap()
            .query_wasm_smart(&t.c, &QueryMsg::DealsByDid { did: did.into(), start_after: None, limit: None })
            .unwrap();
        assert_eq!(r.deals.iter().map(|d| d.id).collect::<Vec<_>>(), vec![2, 1]);
    }
}

#[test]
fn only_admin_updates_config() {
    let mut t = setup();
    let buyer = t.buyer.clone();
    let msg = ExecuteMsg::UpdateConfig { config: cfg(1) };
    assert_eq!(t.exec(&buyer, msg.clone(), 0).unwrap_err(), ContractError::NotAdmin);
    t.exec(&Addr::unchecked("admin"), msg, 0).unwrap();
}
