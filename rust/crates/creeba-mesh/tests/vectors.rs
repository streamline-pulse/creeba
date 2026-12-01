use std::sync::Arc;

use creeba_mesh::{
    batch_by_size, bytes_to_hex, canonical_bytes, confirmation_code, decode_invite, decrypt_secret,
    encode_invite, hex_to_bytes, sign_membership, verify_membership, Ed25519, Invite, MeshMsg,
    NodeCrypto, PeerTrust, Refusal, SignedMembership, TrustAnchors, TrustResult, VerifyOptions,
};
use creeba_oplog::Op;
use serde_json::{json, Value};

const VECTORS: &str = include_str!("../../../interop/vectors.json");

fn vectors() -> Value {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    assert_eq!(vectors["contract"], "creeba wire 1");
    vectors
}

fn mesh() -> Value {
    vectors()["mesh"].clone()
}

fn secret(hex: &str) -> [u8; 32] {
    hex_to_bytes(hex).unwrap().try_into().unwrap()
}

fn anchors(value: &Value) -> TrustAnchors {
    let strings = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    };
    TrustAnchors {
        org_keys: value["orgKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap().to_string(),
                    pair[1].as_str().unwrap().to_string(),
                )
            })
            .collect(),
        super_peer_key: value["superPeerKey"].as_str().map(str::to_string),
        revoked_cert_ids: strings(&value["revokedCertIds"]).into_iter().collect(),
        revoked_node_keys: strings(&value["revokedNodeKeys"]).into_iter().collect(),
    }
}

#[test]
fn node_ids_match_the_typescript_ones() {
    for key in mesh()["keys"].as_array().unwrap() {
        assert_eq!(
            Ed25519.public_key_of(&secret(key["secretKey"].as_str().unwrap())),
            key["publicKey"]
        );
    }
}

#[test]
fn certificates_sign_byte_for_byte_like_the_typescript_ones() {
    let mesh = mesh();
    let keys = mesh["keys"].as_array().unwrap();
    for case in mesh["certificates"].as_array().unwrap() {
        let signed: SignedMembership = serde_json::from_value(case["signed"].clone()).unwrap();
        let issuer = keys
            .iter()
            .find(|k| k["publicKey"] == signed.cert.iss.as_str())
            .unwrap();
        let ours = sign_membership(
            &secret(issuer["secretKey"].as_str().unwrap()),
            signed.cert.clone(),
            &Ed25519,
        );
        assert_eq!(
            bytes_to_hex(&ours.signature),
            case["signature"],
            "{}",
            case["name"]
        );
        assert!(Ed25519.verify(
            &signed.cert.iss,
            &canonical_bytes(&signed.cert),
            &signed.signature
        ));
        assert_eq!(
            serde_json::to_value(&ours).unwrap(),
            case["signed"],
            "{}: the signed certificate serializes like the TypeScript one",
            case["name"]
        );
    }
}

#[test]
fn trust_verdicts_match_the_typescript_ones() {
    for case in mesh()["verdicts"].as_array().unwrap() {
        let signed: SignedMembership = serde_json::from_value(case["signed"].clone()).unwrap();
        let my_org_ids: Vec<String> = serde_json::from_value(case["myOrgIds"].clone()).unwrap();
        let verdict = verify_membership(
            &signed,
            &VerifyOptions {
                peer_id: case["peerId"].as_str().unwrap(),
                anchors: &anchors(&case["anchors"]),
                my_org_ids: &my_org_ids,
                now: case["now"].as_i64().unwrap(),
                verifier_is_super_peer: case["verifierIsSuperPeer"].as_bool().unwrap(),
                crypto: &Ed25519,
            },
        );
        let mut got = json!({ "ok": verdict.ok, "orgIds": verdict.org_ids });
        if verdict.ok {
            got["superPeer"] = json!(verdict.super_peer);
        }
        if let Some(reason) = verdict.reason {
            got["reason"] = serde_json::to_value(reason).unwrap();
        }
        assert_eq!(got, case["expect"], "{}", case["name"]);
    }
}

#[test]
fn trust_evaluations_grow_like_the_typescript_ones() {
    let mesh = mesh();
    let now = mesh["now"].as_i64().unwrap();
    let base = mesh["verdicts"][0]["anchors"].clone();
    let mut trust = PeerTrust::new(
        Arc::new(move || anchors(&base)),
        Arc::new(|| vec!["org-a".to_string(), "org-b".to_string()]),
        false,
        Arc::new(Ed25519),
        Arc::new(move || now),
    );
    let peer = mesh["keys"][3]["publicKey"].as_str().unwrap().to_string();
    for (i, step) in mesh["evaluations"].as_array().unwrap().iter().enumerate() {
        let memberships: Vec<SignedMembership> =
            serde_json::from_value(step["memberships"].clone()).unwrap();
        let got = match trust.evaluate(&peer, &memberships) {
            TrustResult::Trusted { peer, grew } => json!({
                "ok": true,
                "peer": {
                    "peerId": peer.peer_id,
                    "userId": peer.user_id,
                    "orgIds": peer.org_ids,
                    "superPeer": peer.super_peer,
                },
                "grew": grew,
            }),
            TrustResult::Refused(Refusal::NoMembership) => {
                json!({ "ok": false, "reason": "no-membership" })
            }
            TrustResult::Refused(Refusal::Rejected(reason)) => {
                json!({ "ok": false, "reason": reason })
            }
        };
        assert_eq!(got, step["expect"], "evaluation {i}");
    }
}

#[test]
fn invites_and_codes_match_the_typescript_ones() {
    let mesh = mesh();
    for case in mesh["invites"].as_array().unwrap() {
        let invite: Invite = serde_json::from_value(case["invite"].clone()).unwrap();
        assert_eq!(encode_invite(&invite), case["encoded"]);
        assert_eq!(
            decode_invite(case["encoded"].as_str().unwrap()),
            Some(invite.clone())
        );
        assert_eq!(
            decode_invite(&format!("\n  {}  \n", case["encoded"].as_str().unwrap())),
            Some(invite)
        );
    }
    for case in mesh["badInvites"].as_array().unwrap() {
        assert!(case["expect"].is_null());
        assert_eq!(decode_invite(case["encoded"].as_str().unwrap()), None);
    }
    for case in mesh["codes"].as_array().unwrap() {
        assert_eq!(
            confirmation_code(
                case["org"].as_str().unwrap(),
                case["joiner"].as_str().unwrap(),
                case["token"].as_str().unwrap()
            ),
            case["code"]
        );
    }
}

#[test]
fn secrets_sealed_by_typescript_open_in_rust() {
    for case in vectors()["secretBox"].as_array().unwrap() {
        let key = hex_to_bytes(case["key"].as_str().unwrap()).unwrap();
        assert_eq!(
            decrypt_secret(&key, case["sealed"].as_str().unwrap()).unwrap(),
            case["plaintext"]
        );
    }
}

#[test]
fn batches_split_like_the_typescript_ones() {
    let mesh = mesh();
    let ops: Vec<Op> = serde_json::from_value(mesh["batchOps"].clone()).unwrap();
    for case in mesh["batches"].as_array().unwrap() {
        let sizes: Vec<usize> = batch_by_size(&ops, case["max"].as_u64().unwrap() as usize)
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(json!(sizes), case["sizes"], "max {}", case["max"]);
    }
}

#[test]
fn mesh_messages_have_the_typescript_wire_shape() {
    for case in mesh()["messages"].as_array().unwrap() {
        let msg: MeshMsg = serde_json::from_value(case["msg"].clone()).unwrap();
        assert_eq!(serde_json::to_string(&msg).unwrap(), case["json"]);
    }
}
