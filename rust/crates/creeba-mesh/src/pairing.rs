use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::certs::SignedMembership;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    pub org_id: String,
    pub org_public_key: String,
    pub token: String,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinerProfile {
    pub user_id: String,
    pub first_name: String,
    pub last_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum PairingMsg {
    #[serde(rename = "join-request", rename_all = "camelCase")]
    JoinRequest {
        org_id: String,
        token: String,
        profile: JoinerProfile,
    },
    #[serde(rename = "join-grant")]
    JoinGrant {
        cert: SignedMembership,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secrets: Option<BTreeMap<String, String>>,
    },
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode_base64url(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let (a, b, c) = (chunk[0], chunk.get(1).copied(), chunk.get(2).copied());
        out.push(B64URL[(a >> 2) as usize] as char);
        out.push(B64URL[(((a & 3) << 4) | (b.unwrap_or(0) >> 4)) as usize] as char);
        let Some(b) = b else { break };
        out.push(B64URL[(((b & 15) << 2) | (c.unwrap_or(0) >> 6)) as usize] as char);
        let Some(c) = c else { break };
        out.push(B64URL[(c & 63) as usize] as char);
    }
    out
}

fn decode_base64url(text: &str) -> Option<Vec<u8>> {
    let mut bytes = vec![];
    let (mut acc, mut bits) = (0u32, 0u32);
    for ch in text.chars() {
        if ch == '=' {
            continue;
        }
        let value = B64URL.iter().position(|&c| c as char == ch)? as u32;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(bytes)
}

pub fn encode_invite(invite: &Invite) -> String {
    encode_base64url(&serde_json::to_vec(invite).expect("an invite always serializes"))
}

/// `None` for anything unusable: a mistyped invite must not fail the caller.
pub fn decode_invite(encoded: &str) -> Option<Invite> {
    let bytes = decode_base64url(encoded.trim())?;
    let invite: Invite = serde_json::from_slice(&bytes).ok()?;
    let complete = !invite.org_id.is_empty()
        && !invite.org_public_key.is_empty()
        && !invite.token.is_empty()
        && invite.exp != 0;
    complete.then_some(invite)
}

/// Six digits shown on both sides, a human check against pairing the wrong
/// org or peer, not a second factor. FNV-1a over UTF-16 code units, as in
/// TypeScript.
pub fn confirmation_code(org_public_key: &str, joiner_node_key: &str, token: &str) -> String {
    let input = format!("{org_public_key}:{joiner_node_key}:{token}");
    let mut hash: u32 = 2_166_136_261;
    for unit in input.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(16_777_619);
    }
    format!("{:06}", hash % 1_000_000)
}
