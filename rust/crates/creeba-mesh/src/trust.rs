use std::sync::Arc;

use creeba_oplog::{Hlc, Op};
use indexmap::IndexMap;

use crate::certs::{
    verify_membership, RejectionReason, SignedMembership, TrustAnchors, VerifyOptions,
};
use crate::crypto::NodeCrypto;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedPeer {
    pub peer_id: String,
    pub user_id: String,
    pub org_ids: Vec<String>,
    pub super_peer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NoMembership,
    Rejected(RejectionReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustResult {
    Trusted { peer: TrustedPeer, grew: bool },
    Refused(Refusal),
}

pub type Anchors = Arc<dyn Fn() -> TrustAnchors + Send + Sync>;
pub type OrgIds = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn unix_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

pub struct PeerTrust {
    anchors: Anchors,
    my_org_ids: OrgIds,
    is_super_peer: bool,
    crypto: Arc<dyn NodeCrypto>,
    now: Clock,
    trusted: IndexMap<String, TrustedPeer>,
}

impl PeerTrust {
    pub fn new(
        anchors: Anchors,
        my_org_ids: OrgIds,
        is_super_peer: bool,
        crypto: Arc<dyn NodeCrypto>,
        now: Clock,
    ) -> Self {
        Self {
            anchors,
            my_org_ids,
            is_super_peer,
            crypto,
            now,
            trusted: IndexMap::new(),
        }
    }

    /// One valid certificate is enough: an expired or foreign one among several
    /// must not sink the others. `grew` is false for a re-announcement that
    /// brings no new org, so it does not trigger another catch-up.
    pub fn evaluate(&mut self, peer_id: &str, memberships: &[SignedMembership]) -> TrustResult {
        if memberships.is_empty() {
            return TrustResult::Refused(Refusal::NoMembership);
        }
        let anchors = (self.anchors)();
        let my_org_ids = (self.my_org_ids)();
        let now = (self.now)();
        let mut orgs: Vec<String> = vec![];
        let mut super_peer = false;
        let mut user_id = String::new();
        let mut last = RejectionReason::UntrustedIssuer;
        for signed in memberships {
            let verdict = verify_membership(
                signed,
                &VerifyOptions {
                    peer_id,
                    anchors: &anchors,
                    my_org_ids: &my_org_ids,
                    now,
                    verifier_is_super_peer: self.is_super_peer,
                    crypto: self.crypto.as_ref(),
                },
            );
            if !verdict.ok {
                last = verdict.reason.unwrap_or(last);
                continue;
            }
            for org in verdict.org_ids {
                if !orgs.contains(&org) {
                    orgs.push(org);
                }
            }
            super_peer |= verdict.super_peer;
            user_id = signed.cert.user_id.clone();
        }
        if orgs.is_empty() && !super_peer {
            // A peer trusted a moment ago whose certificates expired or were revoked is trusted no more.
            self.trusted.shift_remove(peer_id);
            return TrustResult::Refused(Refusal::Rejected(last));
        }
        let grew = self
            .trusted
            .get(peer_id)
            .is_none_or(|existing| orgs.len() > existing.org_ids.len());
        let peer = TrustedPeer {
            peer_id: peer_id.to_string(),
            user_id,
            org_ids: orgs,
            super_peer,
        };
        self.trusted.insert(peer_id.to_string(), peer.clone());
        TrustResult::Trusted { peer, grew }
    }

    pub fn peers(&self) -> Vec<TrustedPeer> {
        self.trusted.values().cloned().collect()
    }

    pub fn get(&self, peer_id: &str) -> Option<&TrustedPeer> {
        self.trusted.get(peer_id)
    }

    pub fn has(&self, peer_id: &str) -> bool {
        self.trusted.contains_key(peer_id)
    }

    pub fn forget(&mut self, peer_id: &str) -> bool {
        self.trusted.shift_remove(peer_id).is_some()
    }

    pub fn len(&self) -> usize {
        self.trusted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.trusted.is_empty()
    }
}

/// Trust says who may talk, scoping what they may hear: a super-peer relays
/// everything, a member only the ops of the orgs it is trusted for.
pub fn may_serve(op: &Op, peer: &TrustedPeer) -> bool {
    peer.super_peer
        || op
            .org_id
            .as_ref()
            .is_some_and(|org| peer.org_ids.contains(org))
}

/// An op without an org belongs to no org: only a super-peer keeps it.
pub fn may_accept(op: &Op, my_org_ids: &[String], is_super_peer: bool) -> bool {
    is_super_peer
        || op
            .org_id
            .as_ref()
            .is_some_and(|org| my_org_ids.contains(org))
}

pub type VersionVector = IndexMap<String, Hlc>;

fn is_after(a: &Hlc, b: &Hlc) -> bool {
    (a.wall, a.counter) > (b.wall, b.counter)
}

/// Kept per origin node rather than as one global cursor: an old op learned
/// late from a third node would otherwise fall under the cursor forever.
pub fn is_missing_from(op: &Op, vv: Option<&VersionVector>) -> bool {
    let Some(vv) = vv else {
        return true;
    };
    vv.get(&op.node_id)
        .is_none_or(|known| is_after(&op.hlc, known))
}

pub fn advance(vv: &mut VersionVector, op: &Op) {
    let newer = vv
        .get(&op.node_id)
        .is_none_or(|known| is_after(&op.hlc, known));
    if newer {
        vv.insert(op.node_id.clone(), op.hlc);
    }
}

pub fn vector_from<'a>(ops: impl IntoIterator<Item = &'a Op>) -> VersionVector {
    let mut vv = VersionVector::new();
    for op in ops {
        advance(&mut vv, op);
    }
    vv
}
