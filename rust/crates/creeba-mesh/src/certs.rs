use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::crypto::{random_hex, NodeCrypto};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MembershipCert {
    pub v: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub iss: String,
    pub node_public_key: String,
    pub user_id: String,
    pub org_ids: Vec<String>,
    pub super_peer: bool,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedMembership {
    pub cert: MembershipCert,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustAnchors {
    pub org_keys: HashMap<String, String>,
    pub super_peer_key: Option<String>,
    pub revoked_cert_ids: HashSet<String>,
    pub revoked_node_keys: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RejectionReason {
    BadSignature,
    PeerMismatch,
    Expired,
    Revoked,
    UntrustedIssuer,
    NoSharedOrg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembershipVerdict {
    pub ok: bool,
    pub org_ids: Vec<String>,
    pub reason: Option<RejectionReason>,
    /// Only the super-peer key makes a super-peer, whatever a certificate claims.
    pub super_peer: bool,
}

impl MembershipVerdict {
    fn accepted(org_ids: Vec<String>, super_peer: bool) -> Self {
        Self {
            ok: true,
            org_ids,
            reason: None,
            super_peer,
        }
    }

    fn refused(org_ids: Vec<String>, reason: RejectionReason) -> Self {
        Self {
            ok: false,
            org_ids,
            reason: Some(reason),
            super_peer: false,
        }
    }
}

pub struct VerifyOptions<'a> {
    pub peer_id: &'a str,
    pub anchors: &'a TrustAnchors,
    pub my_org_ids: &'a [String],
    pub now: i64,
    pub verifier_is_super_peer: bool,
    pub crypto: &'a dyn NodeCrypto,
}

pub fn random_cert_id() -> String {
    random_hex(16)
}

pub(crate) fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// The signed bytes: fixed field order and sorted org ids, so the same
/// certificate always signs the same, whoever built the object.
pub fn canonical_bytes(cert: &MembershipCert) -> Vec<u8> {
    let mut sorted = cert.clone();
    sorted.org_ids.sort_by(|a, b| utf16_cmp(a, b));
    serde_json::to_vec(&sorted).expect("a certificate always serializes")
}

pub fn sign_membership(
    issuer_secret_key: &[u8; 32],
    cert: MembershipCert,
    crypto: &dyn NodeCrypto,
) -> SignedMembership {
    let signature = crypto
        .sign(issuer_secret_key, &canonical_bytes(&cert))
        .to_vec();
    SignedMembership { cert, signature }
}

pub fn verify_membership_signature(
    signed: &SignedMembership,
    connecting_peer_id: &str,
    now_seconds: i64,
    crypto: &dyn NodeCrypto,
) -> Option<RejectionReason> {
    if !crypto.verify(
        &signed.cert.iss,
        &canonical_bytes(&signed.cert),
        &signed.signature,
    ) {
        return Some(RejectionReason::BadSignature);
    }
    if signed.cert.node_public_key != connecting_peer_id {
        return Some(RejectionReason::PeerMismatch);
    }
    if signed.cert.exp <= now_seconds {
        return Some(RejectionReason::Expired);
    }
    None
}

fn is_revoked(cert: &MembershipCert, anchors: &TrustAnchors) -> bool {
    cert.id
        .as_ref()
        .is_some_and(|id| anchors.revoked_cert_ids.contains(id))
        || anchors.revoked_node_keys.contains(&cert.node_public_key)
}

/// The orgs the certificate is authoritative for: every org it declares when
/// the super-peer signed it, only the issuer's own org otherwise.
pub fn verify_membership(signed: &SignedMembership, opts: &VerifyOptions<'_>) -> MembershipVerdict {
    if let Some(reason) = verify_membership_signature(signed, opts.peer_id, opts.now, opts.crypto) {
        return MembershipVerdict::refused(vec![], reason);
    }
    if is_revoked(&signed.cert, opts.anchors) {
        return MembershipVerdict::refused(vec![], RejectionReason::Revoked);
    }
    let iss = &signed.cert.iss;
    let mine: HashSet<&String> = opts.my_org_ids.iter().collect();
    if opts.anchors.super_peer_key.as_ref() == Some(iss) {
        let org_ids = signed.cert.org_ids.clone();
        if signed.cert.super_peer {
            return MembershipVerdict::accepted(org_ids, true);
        }
        let shared = opts.verifier_is_super_peer || org_ids.iter().any(|o| mine.contains(o));
        return if shared {
            MembershipVerdict::accepted(org_ids, false)
        } else {
            MembershipVerdict::refused(org_ids, RejectionReason::NoSharedOrg)
        };
    }
    let authorized: Vec<String> = signed
        .cert
        .org_ids
        .iter()
        .filter(|o| opts.anchors.org_keys.get(*o) == Some(iss))
        .cloned()
        .collect();
    if authorized.is_empty() {
        return MembershipVerdict::refused(vec![], RejectionReason::UntrustedIssuer);
    }
    if !opts.verifier_is_super_peer && !authorized.iter().any(|o| mine.contains(o)) {
        return MembershipVerdict::refused(authorized, RejectionReason::NoSharedOrg);
    }
    MembershipVerdict::accepted(authorized, false)
}
