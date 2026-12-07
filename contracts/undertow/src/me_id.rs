//! Reads a person's ME ID from ME Hub through the whitelisted Stargate query.
//!
//! Request: protobuf `metaearth.did.QueryDid { string address = 1; }`.
//! Response: wasmd 0.43 converts the protobuf answer to JSON before handing
//! it to the contract (`ConvertProtoToJSONMarshal`), so we decode JSON:
//! `{ "info": { "did", "address", "status", "regionId", "kycLevel", ... } }`.

use cosmwasm_schema::cw_serde;
use cosmwasm_std::{from_json, to_json_vec, Binary, ContractResult, Deps, Empty, QueryRequest, SystemResult};
use serde::Deserialize;

pub const DID_QUERY_PATH: &str = "/metaearth.did.Query/Did";

#[derive(Deserialize)]
struct QueryDidResponse {
    info: Option<DidInfo>,
}

#[derive(Deserialize)]
struct DidInfo {
    #[serde(default)]
    did: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    status: String,
    #[serde(default, rename = "kycLevel")]
    kyc_level: String,
}

/// Result of an ME ID lookup. `verified` is true only for an active DID at
/// or above the configured KYC level whose returned address matches the one asked for.
#[cw_serde]
pub struct MeIdCheck {
    pub address: String,
    pub verified: bool,
    pub did: Option<String>,
    pub status: Option<String>,
    pub kyc_level: Option<String>,
    pub error: Option<String>,
}

/// Numeric rank of a `KYC_LEVEL_*` enum name; unknown names rank 0.
pub fn kyc_rank(level: &str) -> u8 {
    match level {
        "KYC_LEVEL_ONE" => 1,
        "KYC_LEVEL_TWO" => 2,
        "KYC_LEVEL_THREE" => 3,
        "KYC_LEVEL_FOUR" => 4,
        "KYC_LEVEL_FIVE" => 5,
        _ => 0,
    }
}

/// Protobuf-encodes `QueryDid { address }` (field 1, length-delimited).
fn encode_query_did(address: &str) -> Vec<u8> {
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() + 3);
    out.push(0x0a);
    let mut len = bytes.len();
    loop {
        let mut b = (len & 0x7f) as u8;
        len >>= 7;
        if len != 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
    out.extend_from_slice(bytes);
    out
}

pub fn query_me_id(deps: Deps, address: &str, min_kyc_level: u8) -> MeIdCheck {
    let mut check = MeIdCheck {
        address: address.to_string(),
        verified: false,
        did: None,
        status: None,
        kyc_level: None,
        error: None,
    };

    let request: QueryRequest<Empty> = QueryRequest::Stargate {
        path: DID_QUERY_PATH.to_string(),
        data: Binary::from(encode_query_did(address)),
    };
    let raw = match to_json_vec(&request) {
        Ok(v) => v,
        Err(e) => {
            check.error = Some(format!("encode: {e}"));
            return check;
        }
    };

    let bin = match deps.querier.raw_query(&raw) {
        SystemResult::Ok(ContractResult::Ok(bin)) => bin,
        SystemResult::Ok(ContractResult::Err(e)) => {
            check.error = Some(format!("chain: {e}"));
            return check;
        }
        SystemResult::Err(e) => {
            check.error = Some(format!("system: {e}"));
            return check;
        }
    };

    let parsed: QueryDidResponse = match from_json(&bin) {
        Ok(p) => p,
        Err(e) => {
            check.error = Some(format!("decode: {e}"));
            return check;
        }
    };
    let Some(info) = parsed.info else {
        check.error = Some("no info in response".to_string());
        return check;
    };

    check.verified = !info.did.is_empty()
        && info.address == address
        && info.status == "DID_STATUS_ACTIVE"
        && kyc_rank(&info.kyc_level) >= min_kyc_level;
    check.did = Some(info.did);
    check.status = Some(info.status);
    check.kyc_level = Some(info.kyc_level);
    check
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_query_did_like_prost() {
        let addr = "me1ttwy9gruu8jhf53vp27wwh0ymxl0hxm7vpjmkv";
        let enc = encode_query_did(addr);
        assert_eq!(enc[0], 0x0a);
        assert_eq!(enc[1] as usize, addr.len());
        assert_eq!(&enc[2..], addr.as_bytes());
    }

    #[test]
    fn decodes_live_rest_shape() {
        // Shape copied from mainnet REST for a verified address (values shortened).
        let json = br#"{"info":{"did":"2611258592002","address":"me1x","pubkey":"k","status":"DID_STATUS_ACTIVE","regionId":"tur","kycLevel":"KYC_LEVEL_TWO","sub_account":""}}"#;
        let parsed: QueryDidResponse = from_json(json).unwrap();
        let info = parsed.info.unwrap();
        assert_eq!(info.did, "2611258592002");
        assert_eq!(kyc_rank(&info.kyc_level), 2);
        assert_eq!(info.status, "DID_STATUS_ACTIVE");
    }
}
