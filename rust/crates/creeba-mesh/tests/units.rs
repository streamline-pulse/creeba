use creeba_mesh::{
    advance, batch_by_size, confirmation_code, decode_invite, decrypt_secret, encode_invite,
    encrypt_secret, is_encrypted_secret, is_missing_from, new_secret_key, random_cert_id,
    sign_membership, vector_from, verify_membership, Ed25519, Invite, MembershipCert, NodeCrypto,
    RejectionReason, SignedMembership, TrustAnchors, VerifyOptions, VersionVector,
};
use creeba_oplog::{Fields, Hlc, Op, OpKind};

const NOW: i64 = 1_800_000_000;

struct Key {
    secret: [u8; 32],
    public: String,
}

fn keypair() -> Key {
    let secret = Ed25519.generate_secret_key();
    Key {
        public: Ed25519.public_key_of(&secret),
        secret,
    }
}

fn issue(issuer: &Key, node: &str, edit: impl FnOnce(&mut MembershipCert)) -> SignedMembership {
    let mut cert = MembershipCert {
        v: 1,
        id: Some(random_cert_id()),
        iss: issuer.public.clone(),
        node_public_key: node.to_string(),
        user_id: "u1".into(),
        org_ids: vec!["org-a".into()],
        super_peer: false,
        iat: NOW - 60,
        exp: NOW + 3_600,
    };
    edit(&mut cert);
    sign_membership(&issuer.secret, cert, &Ed25519)
}

fn verify(
    signed: &SignedMembership,
    peer: &str,
    anchors: &TrustAnchors,
    mine: &[&str],
) -> (bool, Option<RejectionReason>) {
    let mine: Vec<String> = mine.iter().map(|s| s.to_string()).collect();
    let verdict = verify_membership(
        signed,
        &VerifyOptions {
            peer_id: peer,
            anchors,
            my_org_ids: &mine,
            now: NOW,
            verifier_is_super_peer: false,
            crypto: &Ed25519,
        },
    );
    (verdict.ok, verdict.reason)
}

fn org_anchors(org: &Key) -> TrustAnchors {
    TrustAnchors {
        org_keys: [("org-a".to_string(), org.public.clone())].into(),
        ..TrustAnchors::default()
    }
}

#[test]
fn node_ids_are_stable_hex_and_signatures_verify() {
    let key = keypair();
    assert_eq!(key.public.len(), 64);
    assert_eq!(Ed25519.public_key_of(&key.secret), key.public);
    let signature = Ed25519.sign(&key.secret, b"hello");
    assert!(Ed25519.verify(&key.public, b"hello", &signature));
    assert!(!Ed25519.verify(&key.public, b"other", &signature));
    assert!(!Ed25519.verify(&keypair().public, b"hello", &signature));
    assert!(!Ed25519.verify("not-hex", b"hello", &signature));
    assert!(!Ed25519.verify(&key.public, b"hello", &signature[..10]));
}

#[test]
fn a_certificate_without_id_and_with_unsorted_orgs_still_verifies() {
    let (org, node) = (keypair(), keypair());
    let signed = issue(&org, &node.public, |c| {
        c.id = None;
        c.org_ids = vec!["org-b".into(), "org-a".into()];
    });
    let mut reordered = signed.clone();
    reordered.cert.org_ids.reverse();
    assert!(verify(&reordered, &node.public, &org_anchors(&org), &["org-a"]).0);
    assert!(verify(&signed, &node.public, &org_anchors(&org), &["org-a"]).0);
}

#[test]
fn revocation_drops_one_certificate_or_the_whole_node() {
    let (org, node) = (keypair(), keypair());
    let first = issue(&org, &node.public, |_| {});
    let second = issue(&org, &node.public, |_| {});
    let mut anchors = org_anchors(&org);
    anchors
        .revoked_cert_ids
        .insert(first.cert.id.clone().unwrap());
    assert_eq!(
        verify(&first, &node.public, &anchors, &["org-a"]),
        (false, Some(RejectionReason::Revoked))
    );
    assert!(verify(&second, &node.public, &anchors, &["org-a"]).0);
    anchors.revoked_node_keys.insert(node.public.clone());
    let later = issue(&org, &node.public, |_| {});
    assert_eq!(
        verify(&later, &node.public, &anchors, &["org-a"]),
        (false, Some(RejectionReason::Revoked))
    );
}

#[test]
fn revocation_also_applies_to_super_peer_certificates() {
    let (super_key, node) = (keypair(), keypair());
    let signed = issue(&super_key, &node.public, |_| {});
    let mut anchors = TrustAnchors {
        super_peer_key: Some(super_key.public.clone()),
        ..TrustAnchors::default()
    };
    assert!(verify(&signed, &node.public, &anchors, &["org-a"]).0);
    anchors
        .revoked_cert_ids
        .insert(signed.cert.id.clone().unwrap());
    assert_eq!(
        verify(&signed, &node.public, &anchors, &["org-a"]).1,
        Some(RejectionReason::Revoked)
    );
}

#[test]
fn invites_round_trip_and_bad_ones_are_none() {
    let invite = Invite {
        org_id: "org-a".into(),
        org_public_key: keypair().public,
        token: "jeton-très-secret-éàü".into(),
        exp: NOW + 900,
    };
    assert_eq!(decode_invite(&encode_invite(&invite)), Some(invite));
    assert_eq!(decode_invite("n'importe quoi"), None);
    assert_eq!(decode_invite(""), None);
    let code = confirmation_code("org-key", "node-key", "token");
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    assert_ne!(confirmation_code("org-key", "autre-node", "token"), code);
    assert_ne!(
        confirmation_code("org-key", "node-key", "autre-token"),
        code
    );
}

#[test]
fn the_secret_box_round_trips_and_refuses_tampering() {
    let key = new_secret_key();
    for text in ["ascii", "", "héllo 😀"] {
        let sealed = encrypt_secret(&key, text).unwrap();
        assert!(is_encrypted_secret(&sealed));
        assert_eq!(decrypt_secret(&key, &sealed).unwrap(), text);
    }
    let sealed = encrypt_secret(&key, "secret").unwrap();
    assert_ne!(encrypt_secret(&key, "secret").unwrap(), sealed);
    assert!(decrypt_secret(&new_secret_key(), &sealed).is_err());
    let mut tampered = sealed.clone().into_bytes();
    let last = tampered.len() - 1;
    tampered[last] = if tampered[last] == b'0' { b'1' } else { b'0' };
    assert!(decrypt_secret(&key, &String::from_utf8(tampered).unwrap()).is_err());
    let nonce_tampered = format!(
        "01{}{}",
        if &sealed[2..3] == "0" { "1" } else { "0" },
        &sealed[3..]
    );
    assert!(decrypt_secret(&key, &nonce_tampered).is_err());
    assert!(decrypt_secret(&key, &format!("02{}", &sealed[2..])).is_err());
    assert!(decrypt_secret(&key, "01abcd").is_err());
    assert!(decrypt_secret(&key[..16], &sealed).is_err());
    assert!(!is_encrypted_secret("plain text"));
    assert!(!is_encrypted_secret("zz"));
}

fn op(node: &str, wall: i64, counter: i64) -> Op {
    Op {
        id: format!("{node}-{wall}-{counter}"),
        hlc: Hlc { wall, counter },
        node_id: node.into(),
        actor_id: None,
        org_id: None,
        entity: "Projects".into(),
        entity_id: "p1".into(),
        kind: OpKind::Upsert,
        fields: Fields::new(),
    }
}

#[test]
fn version_vectors_skip_nothing_and_never_go_back() {
    assert!(is_missing_from(&op("a", 100, 0), None));
    let mut vv = VersionVector::new();
    vv.insert(
        "a".into(),
        Hlc {
            wall: 100,
            counter: 3,
        },
    );
    assert!(!is_missing_from(&op("a", 50, 0), Some(&vv)));
    assert!(!is_missing_from(&op("a", 100, 3), Some(&vv)));
    assert!(is_missing_from(&op("a", 100, 4), Some(&vv)));
    assert!(is_missing_from(&op("c", 10, 0), Some(&vv)));
    advance(&mut vv, &op("a", 50, 0));
    assert_eq!(
        vv["a"],
        Hlc {
            wall: 100,
            counter: 3
        }
    );
    let rebuilt = vector_from(&[
        op("a", 10, 0),
        op("b", 900, 0),
        op("a", 40, 0),
        op("b", 20, 0),
    ]);
    assert_eq!(
        rebuilt["a"],
        Hlc {
            wall: 40,
            counter: 0
        }
    );
    assert_eq!(
        rebuilt["b"],
        Hlc {
            wall: 900,
            counter: 0
        }
    );
}

#[test]
fn batches_stay_under_the_bound_and_keep_the_order() {
    let item = |n: usize, size: usize| serde_json::json!({ "id": n, "payload": "x".repeat(size) });
    let small: Vec<_> = (0..3).map(|i| item(i, 10)).collect();
    assert_eq!(batch_by_size(&small, 1_000), vec![small.clone()]);
    let many: Vec<_> = (0..10).map(|i| item(i, 100)).collect();
    let batches = batch_by_size(&many, 350);
    assert!(batches.len() > 1);
    assert_eq!(batches.concat(), many);
    let big = item(1, 5_000);
    let batches = batch_by_size(&[item(0, 10), big.clone(), item(2, 10)], 200);
    assert!(batches.iter().any(|b| b.len() == 1 && b[0] == big));
    assert!(batch_by_size::<serde_json::Value>(&[], 100).is_empty());
}

fn trust_of(
    org: &Key,
    revoked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) -> creeba_mesh::PeerTrust {
    let org_key = org.public.clone();
    creeba_mesh::PeerTrust::new(
        std::sync::Arc::new(move || TrustAnchors {
            org_keys: [("org-a".to_string(), org_key.clone())].into(),
            revoked_node_keys: revoked.lock().unwrap().iter().cloned().collect(),
            ..Default::default()
        }),
        std::sync::Arc::new(|| vec!["org-a".to_string()]),
        false,
        std::sync::Arc::new(Ed25519),
        std::sync::Arc::new(|| NOW),
    )
}

#[test]
fn an_org_key_does_not_make_a_super_peer() {
    let org = keypair();
    let node = keypair();
    let mut trust = trust_of(&org, Default::default());
    let signed = issue(&org, &node.public, |c| c.super_peer = true);
    match trust.evaluate(&node.public, &[signed]) {
        creeba_mesh::TrustResult::Trusted { peer, .. } => assert!(!peer.super_peer),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_revoked_peer_is_trusted_no_more() {
    let org = keypair();
    let node = keypair();
    let revoked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let mut trust = trust_of(&org, revoked.clone());
    let signed = issue(&org, &node.public, |_| {});
    assert!(matches!(
        trust.evaluate(&node.public, std::slice::from_ref(&signed)),
        creeba_mesh::TrustResult::Trusted { .. }
    ));
    revoked.lock().unwrap().push(node.public.clone());
    assert!(matches!(
        trust.evaluate(&node.public, &[signed]),
        creeba_mesh::TrustResult::Refused(_)
    ));
    assert!(!trust.has(&node.public));
}
