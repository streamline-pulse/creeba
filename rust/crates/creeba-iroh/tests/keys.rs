use creeba_iroh::{generate_secret_key, public_key_of, sign, verify};
use creeba_mesh::{
    sign_membership, verify_membership, Ed25519, MembershipCert, NodeCrypto, SignedMembership,
    TrustAnchors, VerifyOptions,
};

const NOW: i64 = 1_800_000_000;

#[test]
fn iroh_and_the_mesh_derive_the_same_node_id() {
    let secret = generate_secret_key();
    assert_eq!(public_key_of(&secret), Ed25519.public_key_of(&secret));
    let mesh_secret = Ed25519.generate_secret_key();
    assert_eq!(
        public_key_of(&mesh_secret),
        Ed25519.public_key_of(&mesh_secret)
    );
}

#[test]
fn signatures_verify_both_ways() {
    let secret = generate_secret_key();
    let id = public_key_of(&secret);
    assert!(Ed25519.verify(&id, b"bonjour", &sign(&secret, b"bonjour")));
    assert!(verify(&id, b"bonjour", &Ed25519.sign(&secret, b"bonjour")));
}

fn check(signed: &SignedMembership, org: &str) -> bool {
    let anchors = TrustAnchors {
        org_keys: [("org-a".to_string(), org.to_string())].into(),
        ..TrustAnchors::default()
    };
    verify_membership(
        signed,
        &VerifyOptions {
            peer_id: &signed.cert.node_public_key,
            anchors: &anchors,
            my_org_ids: &["org-a".to_string()],
            now: NOW,
            verifier_is_super_peer: false,
            crypto: &Ed25519,
        },
    )
    .ok
}

#[test]
fn a_certificate_signed_with_an_iroh_key_passes_the_mesh_and_back() {
    let org = generate_secret_key();
    let node = generate_secret_key();
    let cert = MembershipCert {
        v: 1,
        id: Some("c1".into()),
        iss: public_key_of(&org),
        node_public_key: public_key_of(&node),
        user_id: "u".into(),
        org_ids: vec!["org-a".into()],
        super_peer: false,
        iat: NOW - 60,
        exp: NOW + 60,
    };
    let by_iroh = SignedMembership {
        signature: sign(&org, &creeba_mesh::canonical_bytes(&cert)).to_vec(),
        cert: cert.clone(),
    };
    assert!(check(&by_iroh, &public_key_of(&org)));
    let by_mesh = sign_membership(&org, cert, &Ed25519);
    let signature: [u8; 64] = by_mesh.signature.clone().try_into().unwrap();
    assert!(verify(
        &by_mesh.cert.iss,
        &creeba_mesh::canonical_bytes(&by_mesh.cert),
        &signature
    ));
    assert_eq!(by_iroh.signature, by_mesh.signature);
}
