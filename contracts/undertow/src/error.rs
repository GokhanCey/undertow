use cosmwasm_std::{OverflowError, StdError};
use thiserror::Error;

#[derive(Error, Debug, PartialEq)]
pub enum ContractError {
    #[error("{0}")]
    Std(#[from] StdError),

    #[error("{0}")]
    Overflow(#[from] OverflowError),

    #[error("only the admin can do this")]
    NotAdmin,

    #[error("{role} has no verified ME ID: {reason}")]
    NotVerified { role: String, reason: String },

    #[error("{role}'s ME ID changed since the deal was created")]
    IdentityChanged { role: String },

    #[error("payer and payee must be different people")]
    SelfDeal,

    #[error("amount must be at least {min} {denom}")]
    AmountTooSmall { min: u128, denom: String },

    #[error("deposit share must be between {min} and {max} basis points")]
    DepositBpsOutOfRange { min: u16, max: u16 },

    #[error("deposit must be more than zero and less than the amount")]
    BadDepositSplit,

    #[error("maturity must be between {min} and {max} (unix seconds)")]
    MaturityOutOfRange { min: u64, max: u64 },

    #[error("send exactly {expected} {denom} with this message (got {got})")]
    WrongFunds { expected: u128, denom: String, got: String },

    #[error("this would take the payer's open and defaulted debt to {would_be}, over the limit of {limit}")]
    ExposureLimit { would_be: u128, limit: u128 },

    #[error("deal {id} not found")]
    DealNotFound { id: u64 },

    #[error("deal is {state}; this needs {needed}")]
    WrongState { state: String, needed: String },

    #[error("only the {role} of this deal can do this")]
    Unauthorized { role: String },

    #[error("too early: allowed after {after}")]
    TooEarly { after: u64 },

    #[error("too late: deadline was {deadline}")]
    TooLate { deadline: u64 },

    #[error("memo hash must be at most 128 characters")]
    MemoTooLong,

    #[error("invalid config: {0}")]
    InvalidConfig(String),
}
