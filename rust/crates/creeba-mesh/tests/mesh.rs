use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use creeba_core::{CreebaSync, Identity, Map, MemoryNetwork, Peer, Value};
use creeba_mesh::{
    sign_membership, Ed25519, MembershipCert, MeshJournal, MeshMsg, MeshOptions, MeshPeerSync,
    MeshSync, NodeCrypto, SignedMembership, TrustAnchors, MEMBERSHIPS_KEY,
};
use creeba_oplog::{
    Fields, Hlc, MemoryOpStore, MemoryProjection, Op, OpKind, OpLog, OpLogDeps, OpStore,
    RecordInput, StoreError,
};
use serde_json::{json, Value as Json};

const NOW: i64 = 1_800_000_000;
static SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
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

fn cert(issuer: &Key, node: &str, user: &str, orgs: &[&str], super_peer: bool) -> SignedMembership {
    sign_membership(
        &issuer.secret,
        MembershipCert {
            v: 1,
            id: None,
            iss: issuer.public.clone(),
            node_public_key: node.to_string(),
            user_id: user.to_string(),
            org_ids: orgs.iter().map(|o| o.to_string()).collect(),
            super_peer,
            iat: NOW - 60,
            exp: NOW + 3_600,
        },
        &Ed25519,
    )
}

fn anchors(orgs: &[(&str, &Key)], super_peer: Option<&Key>) -> Arc<Mutex<TrustAnchors>> {
    Arc::new(Mutex::new(TrustAnchors {
        org_keys: orgs
            .iter()
            .map(|(o, k)| (o.to_string(), k.public.clone()))
            .collect(),
        super_peer_key: super_peer.map(|k| k.public.clone()),
        ..TrustAnchors::default()
    }))
}

type Blocked = Arc<dyn Fn(&Op, &MemoryProjection) -> bool + Send + Sync>;

struct Journal {
    oplog: Arc<OpLog<MemoryOpStore>>,
    projection: Arc<MemoryProjection>,
    blocked: Option<Blocked>,
}

#[async_trait]
impl MeshJournal for Journal {
    async fn list(&self, since: Option<Hlc>) -> Result<Vec<Op>, StoreError> {
        self.oplog.store().list(since).await
    }

    async fn apply(&self, op: &Op) -> Result<bool, StoreError> {
        if self
            .blocked
            .as_ref()
            .is_some_and(|b| b(op, &self.projection))
        {
            return Err("missing dependency".into());
        }
        self.oplog.apply_remote(op, self.projection.as_ref()).await
    }
}

struct Counting {
    sync: CreebaSync,
    ops: AtomicUsize,
}

impl MeshPeerSync for Counting {
    fn send(&self, peer: &str, msg: &MeshMsg) {
        if let MeshMsg::Ops { ops } = msg {
            self.ops.fetch_add(ops.len(), Ordering::SeqCst);
        }
        MeshPeerSync::send(&self.sync, peer, msg);
    }

    fn peers(&self) -> Vec<Peer> {
        self.sync.peers()
    }

    fn set_identity(&self, identity: Identity) {
        self.sync.set_identity(identity);
    }
}

#[derive(Default, Clone)]
struct Opts {
    super_peer: bool,
    orgs: Vec<String>,
    blocked: Option<Blocked>,
    clock: Option<i64>,
}

fn member(orgs: &[&str]) -> Opts {
    Opts {
        orgs: orgs.iter().map(|o| o.to_string()).collect(),
        ..Opts::default()
    }
}

struct Node {
    key: Key,
    oplog: Arc<OpLog<MemoryOpStore>>,
    projection: Arc<MemoryProjection>,
    sync: CreebaSync,
    mesh: MeshSync,
    counting: Arc<Counting>,
}

impl Node {
    fn sent(&self) -> usize {
        self.counting.ops.load(Ordering::SeqCst)
    }

    fn row(&self, id: &str) -> Option<Json> {
        self.projection
            .row("Projects", id)
            .map(|f| serde_json::to_value(f).unwrap())
    }

    fn rows(&self) -> Json {
        serde_json::to_value(self.projection.rows("Projects")).unwrap()
    }

    fn count(&self) -> usize {
        self.projection.rows("Projects").len()
    }

    async fn write(&self, id: &str, fields: Json, org: &str) {
        let mut input = RecordInput::upsert(
            "Projects",
            id,
            serde_json::from_value::<Fields>(fields).unwrap(),
        );
        input.org_id = Some(org.to_string());
        self.oplog.record(input).await.unwrap();
    }
}

fn memberships_metadata(memberships: &[SignedMembership]) -> Map {
    let mut metadata = Map::new();
    metadata.insert(
        MEMBERSHIPS_KEY.into(),
        Value::from_serialize(&memberships).unwrap(),
    );
    metadata
}

async fn node(
    net: &MemoryNetwork,
    key: &Key,
    memberships: Vec<SignedMembership>,
    anchors: Arc<Mutex<TrustAnchors>>,
    opts: Opts,
) -> Node {
    let projection = Arc::new(MemoryProjection::default());
    let mesh_slot: Arc<OnceLock<MeshSync>> = Arc::new(OnceLock::new());
    let (local, slot) = (projection.clone(), mesh_slot.clone());
    let clock = Arc::new(AtomicI64::new(opts.clock.unwrap_or(0)));
    let fixed = opts.clock.is_some();
    let oplog = Arc::new(OpLog::new(
        MemoryOpStore::default(),
        key.public.clone(),
        OpLogDeps {
            new_id: Box::new(|| format!("op-{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1)),
            now: Box::new(move || {
                if fixed {
                    clock.load(Ordering::SeqCst)
                } else {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_millis() as i64
                }
            }),
            on_local_op: Some(Box::new(move |op: &Op| {
                match op.kind {
                    OpKind::Delete => local.remove_now(&op.entity, &op.entity_id),
                    OpKind::Upsert => local.upsert_now(&op.entity, &op.entity_id, &op.fields),
                }
                if let Some(mesh) = slot.get() {
                    mesh.on_local_op(op);
                }
            })),
        },
    ));
    oplog.init().await.unwrap();
    let user = memberships
        .first()
        .map(|m| m.cert.user_id.clone())
        .unwrap_or_else(|| key.public.clone());
    let sync = CreebaSync::new(
        Arc::new(net.transport(key.public.clone())),
        Identity::new(user).with_metadata(memberships_metadata(&memberships)),
        "test",
    );
    let counting = Arc::new(Counting {
        sync: sync.clone(),
        ops: AtomicUsize::new(0),
    });
    let journal = Arc::new(Journal {
        oplog: oplog.clone(),
        projection: projection.clone(),
        blocked: opts.blocked.clone(),
    });
    let orgs = opts.orgs.clone();
    let mut options = MeshOptions::new(
        counting.clone(),
        journal,
        Arc::new(move || anchors.lock().unwrap().clone()),
        Arc::new(move || orgs.clone()),
    );
    options.is_super_peer = opts.super_peer;
    options.catch_up_interval = None;
    options.now = Arc::new(|| NOW);
    let mesh = MeshSync::new(options);
    let _ = mesh_slot.set(mesh.clone());
    let mut events = sync.subscribe();
    let driver = mesh.clone();
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            driver.handle(&event).await;
        }
    });
    sync.start().await.unwrap();
    mesh.start();
    Node {
        key: key.clone(),
        oplog,
        projection,
        sync,
        mesh,
        counting,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

async fn until(what: &str, check: impl Fn() -> bool) {
    for _ in 0..100 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

fn org_a() -> (Key, Arc<Mutex<TrustAnchors>>) {
    let org = keypair();
    let a = anchors(&[("org-a", &org)], None);
    (org, a)
}

async fn pair(net: &MemoryNetwork) -> (Key, Node, Node) {
    let (org, anchors) = org_a();
    let (ka, kb) = (keypair(), keypair());
    let a = node(
        net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    let b = node(
        net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    until("mutual trust", || {
        a.mesh.peers().len() == 1 && b.mesh.peers().len() == 1
    })
    .await;
    (org, a, b)
}

#[tokio::test]
async fn two_members_of_an_org_converge() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    a.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    until("convergence", || b.row("p1").is_some()).await;
    assert_eq!(b.row("p1"), Some(json!({ "name": "Alpha" })));
}

#[tokio::test]
async fn a_node_without_certificate_is_refused_and_receives_nothing() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let (ka, kx) = (keypair(), keypair());
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    let x = node(&net, &kx, vec![], anchors, member(&["org-a"])).await;
    settle().await;
    assert!(a.mesh.peers().is_empty());
    a.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    settle().await;
    assert_eq!(x.row("p1"), None);
}

#[tokio::test]
async fn a_member_of_another_org_is_not_trusted() {
    let net = MemoryNetwork::new();
    let (org_a, org_b) = (keypair(), keypair());
    let anchors = anchors(&[("org-a", &org_a), ("org-b", &org_b)], None);
    let (ka, kb) = (keypair(), keypair());
    let a = node(
        &net,
        &ka,
        vec![cert(&org_a, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org_b, &kb.public, "u-b", &["org-b"], false)],
        anchors,
        member(&["org-b"]),
    )
    .await;
    settle().await;
    assert!(a.mesh.peers().is_empty());
    assert!(b.mesh.peers().is_empty());
}

#[tokio::test]
async fn a_late_node_catches_up_with_the_history() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let (ka, kb) = (keypair(), keypair());
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    a.write(
        "p1",
        json!({ "name": "écrit avant l'arrivée de b" }),
        "org-a",
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    until("catch-up", || b.row("p1").is_some()).await;
    assert_eq!(
        b.row("p1"),
        Some(json!({ "name": "écrit avant l'arrivée de b" }))
    );
}

#[tokio::test]
async fn both_sides_catch_up_after_a_partition() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    net.partition(&a.key.public, &b.key.public);
    a.write("pa", json!({ "name": "hors ligne côté a" }), "org-a")
        .await;
    b.write("pb", json!({ "name": "hors ligne côté b" }), "org-a")
        .await;
    settle().await;
    assert_eq!(b.row("pa"), None);
    net.heal(&a.key.public, &b.key.public);
    until("convergence", || a.count() == 2 && b.count() == 2).await;
    let expected = json!({
        "pa": { "name": "hors ligne côté a" },
        "pb": { "name": "hors ligne côté b" },
    });
    assert_eq!(a.rows(), expected);
    assert_eq!(b.rows(), expected);
}

async fn super_peer(net: &MemoryNetwork, key: &Key, anchors: Arc<Mutex<TrustAnchors>>) -> Node {
    node(
        net,
        key,
        vec![cert(key, &key.public, "superpeer", &[], true)],
        anchors,
        Opts {
            super_peer: true,
            ..Opts::default()
        },
    )
    .await
}

#[tokio::test]
async fn the_super_peer_relays_without_mixing_orgs() {
    let net = MemoryNetwork::new();
    let (org_a, org_b, sk) = (keypair(), keypair(), keypair());
    let anchors = anchors(&[("org-a", &org_a), ("org-b", &org_b)], Some(&sk));
    let (ka, kb) = (keypair(), keypair());
    let s = super_peer(&net, &sk, anchors.clone()).await;
    let a = node(
        &net,
        &ka,
        vec![cert(&org_a, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org_b, &kb.public, "u-b", &["org-b"], false)],
        anchors,
        member(&["org-b"]),
    )
    .await;
    until("the super-peer trusts both", || s.mesh.peers().len() == 2).await;
    a.write("pa", json!({ "name": "secret de org-a" }), "org-a")
        .await;
    b.write("pb", json!({ "name": "secret de org-b" }), "org-b")
        .await;
    until("the super-peer holds both", || s.count() == 2).await;
    settle().await;
    assert_eq!(a.rows(), json!({ "pa": { "name": "secret de org-a" } }));
    assert_eq!(b.rows(), json!({ "pb": { "name": "secret de org-b" } }));
}

#[tokio::test]
async fn gossip_hops_through_the_super_peer() {
    let net = MemoryNetwork::new();
    let (org, sk) = (keypair(), keypair());
    let anchors = anchors(&[("org-a", &org)], Some(&sk));
    let (ka, kb) = (keypair(), keypair());
    let s = super_peer(&net, &sk, anchors.clone()).await;
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    until("trust", || {
        s.mesh.peers().len() == 2 && a.mesh.peers().len() == 2
    })
    .await;
    net.partition(&ka.public, &kb.public);
    settle().await;
    a.write("p1", json!({ "name": "par relais" }), "org-a")
        .await;
    until("relayed", || b.row("p1").is_some()).await;
    assert_eq!(s.row("p1"), Some(json!({ "name": "par relais" })));
}

#[tokio::test]
async fn a_peer_cannot_inject_an_op_into_an_org_it_is_not_trusted_for() {
    let net = MemoryNetwork::new();
    let (org_a, org_b) = (keypair(), keypair());
    let anchors = anchors(&[("org-a", &org_a), ("org-b", &org_b)], None);
    let (kn, kp) = (keypair(), keypair());
    let n = node(
        &net,
        &kn,
        vec![
            cert(&org_a, &kn.public, "u-n", &["org-a"], false),
            cert(&org_b, &kn.public, "u-n", &["org-b"], false),
        ],
        anchors.clone(),
        member(&["org-a", "org-b"]),
    )
    .await;
    let p = node(
        &net,
        &kp,
        vec![cert(&org_a, &kp.public, "u-p", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    until("trust", || n.mesh.peers().len() == 1).await;
    let forged: Op = serde_json::from_value(json!({
        "id": "forged-1",
        "hlc": { "wall": NOW * 1000, "counter": 0 },
        "nodeId": kp.public,
        "orgId": "org-b",
        "entity": "Projects",
        "entityId": "forged",
        "kind": "upsert",
        "fields": { "name": "injecté par un pair non habilité pour org-b" },
    }))
    .unwrap();
    p.sync
        .send(&kn.public, MeshMsg::Ops { ops: vec![forged] }.to_value());
    settle().await;
    assert_eq!(n.row("forged"), None);
}

#[tokio::test]
async fn a_batch_applies_despite_a_dependency_arriving_after_its_dependent() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let (ka, kb) = (keypair(), keypair());
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    a.write("enfant", json!({ "name": "dépend du parent" }), "org-a")
        .await;
    a.write("parent", json!({ "name": "Parent" }), "org-a")
        .await;
    let blocked: Blocked = Arc::new(|op: &Op, projection: &MemoryProjection| {
        op.entity_id == "enfant" && projection.row("Projects", "parent").is_none()
    });
    let b = node(
        &net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors,
        Opts {
            blocked: Some(blocked),
            ..member(&["org-a"])
        },
    )
    .await;
    until("both rows", || b.count() == 2).await;
    assert_eq!(
        b.rows(),
        json!({ "enfant": { "name": "dépend du parent" }, "parent": { "name": "Parent" } })
    );
}

#[tokio::test]
async fn an_op_without_org_is_kept_by_the_super_peer_only() {
    let net = MemoryNetwork::new();
    let (org, sk) = (keypair(), keypair());
    let anchors = anchors(&[("org-a", &org)], Some(&sk));
    let ka = keypair();
    let s = super_peer(&net, &sk, anchors.clone()).await;
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    until("trust", || s.mesh.peers().len() == 1).await;
    s.oplog
        .record(RecordInput::upsert(
            "Projects",
            "orphan",
            serde_json::from_value(json!({ "name": "sans org" })).unwrap(),
        ))
        .await
        .unwrap();
    settle().await;
    assert_eq!(a.row("orphan"), None);
}

#[tokio::test]
async fn the_status_reports_what_the_ui_needs() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    assert_eq!(a.mesh.status().last_sync_at, None);
    assert_eq!(a.mesh.pull_now(), (true, 1));
    assert!(a.mesh.status().syncing);
    b.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    until("sync", || a.mesh.status().last_sync_at.is_some()).await;
    assert_eq!(a.mesh.status().trusted_peers, 1);
}

#[tokio::test]
async fn pull_now_says_so_without_trusted_peers() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let ka = keypair();
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors,
        member(&["org-a"]),
    )
    .await;
    settle().await;
    assert_eq!(a.mesh.pull_now(), (false, 0));
}

#[tokio::test]
async fn a_catch_up_with_nothing_new_sends_no_op() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    for i in 0..30 {
        a.write(
            &format!("p{i}"),
            json!({ "name": format!("Projet {i}") }),
            "org-a",
        )
        .await;
    }
    until("30 rows", || b.count() == 30).await;
    settle().await;
    let before = (a.sent(), b.sent());
    a.mesh.pull_now();
    b.mesh.pull_now();
    settle().await;
    assert_eq!((a.sent(), b.sent()), before);
}

#[tokio::test]
async fn only_the_delta_travels_after_a_cut() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    for i in 0..20 {
        a.write(
            &format!("p{i}"),
            json!({ "name": format!("Projet {i}") }),
            "org-a",
        )
        .await;
    }
    until("20 rows", || b.count() == 20).await;
    net.partition(&a.key.public, &b.key.public);
    settle().await;
    a.write("tardif-1", json!({ "name": "raté 1" }), "org-a")
        .await;
    a.write("tardif-2", json!({ "name": "raté 2" }), "org-a")
        .await;
    settle().await;
    let before = a.sent();
    net.heal(&a.key.public, &b.key.public);
    until("the delta", || b.row("tardif-2").is_some()).await;
    settle().await;
    assert_eq!(a.oplog.store().list(None).await.unwrap().len(), 22);
    assert_eq!(a.sent() - before, 2);
}

#[tokio::test]
async fn first_contact_exchanges_both_ways_without_duplicates() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    net.partition(&a.key.public, &b.key.public);
    settle().await;
    for i in 0..3 {
        a.write(&format!("a{i}"), json!({ "n": i }), "org-a").await;
    }
    for i in 0..2 {
        b.write(&format!("b{i}"), json!({ "n": i }), "org-a").await;
    }
    settle().await;
    let before = (a.sent(), b.sent());
    net.heal(&a.key.public, &b.key.public);
    until("convergence", || a.count() == 5 && b.count() == 5).await;
    settle().await;
    assert_eq!(a.sent() - before.0, 3);
    assert_eq!(b.sent() - before.1, 2);
}

#[tokio::test]
async fn an_old_op_from_an_unheard_node_is_not_skipped() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let (ka, kb, kc) = (keypair(), keypair(), keypair());
    let clocked = |clock: Option<i64>| Opts {
        clock,
        ..member(&["org-a"])
    };
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        clocked(Some(9_000_000)),
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors.clone(),
        clocked(None),
    )
    .await;
    let c = node(
        &net,
        &kc,
        vec![cert(&org, &kc.public, "u-c", &["org-a"], false)],
        anchors,
        clocked(Some(1_000)),
    )
    .await;
    until("trust", || b.mesh.peers().len() == 2).await;
    net.partition(&ka.public, &kc.public);
    a.write("recent", json!({ "name": "écrit par a" }), "org-a")
        .await;
    until("b has a's op", || b.row("recent").is_some()).await;
    net.partition(&ka.public, &kb.public);
    settle().await;
    c.write(
        "ancien",
        json!({ "name": "écrit par c, horloge en retard" }),
        "org-a",
    )
    .await;
    until("b has c's op", || b.row("ancien").is_some()).await;
    assert_eq!(a.row("ancien"), None);
    net.heal(&ka.public, &kb.public);
    until("a catches up", || a.row("ancien").is_some()).await;
    assert_eq!(
        a.row("ancien"),
        Some(json!({ "name": "écrit par c, horloge en retard" }))
    );
    assert!(a.mesh.version().contains_key(&kc.public));
}

#[tokio::test]
async fn a_peer_announcing_no_vector_is_served_everything() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    a.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    a.write("p2", json!({ "name": "Beta" }), "org-a").await;
    until("two rows", || b.count() == 2).await;
    settle().await;
    let before = a.sent();
    b.sync.send(
        &a.key.public,
        MeshMsg::Pull {
            since_hlc: None,
            have: None,
        }
        .to_value(),
    );
    settle().await;
    assert_eq!(a.sent() - before, 2);
}

#[tokio::test]
async fn a_departed_peer_is_forgotten() {
    let net = MemoryNetwork::new();
    let (_, a, b) = pair(&net).await;
    assert_eq!(a.mesh.status().trusted_peers, 1);
    b.sync.destroy();
    until("forgotten", || a.mesh.status().trusted_peers == 0).await;
}

#[tokio::test]
async fn a_refused_peer_is_trusted_once_the_anchor_arrives() {
    let net = MemoryNetwork::new();
    let org = keypair();
    let (ka, kb) = (keypair(), keypair());
    let anchors_a = anchors(&[], None);
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors_a.clone(),
        member(&["org-a"]),
    )
    .await;
    let b = node(
        &net,
        &kb,
        vec![cert(&org, &kb.public, "u-b", &["org-a"], false)],
        anchors(&[("org-a", &org)], None),
        member(&["org-a"]),
    )
    .await;
    settle().await;
    assert!(a.mesh.peers().is_empty());
    anchors_a
        .lock()
        .unwrap()
        .org_keys
        .insert("org-a".into(), org.public.clone());
    a.mesh.reevaluate_known_peers().await;
    until("trusted", || a.mesh.peers().len() == 1).await;
    b.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    until("synced", || a.row("p1").is_some()).await;
}

#[tokio::test]
async fn a_device_paired_later_is_accepted_once_it_announces() {
    let net = MemoryNetwork::new();
    let (org, anchors) = org_a();
    let (ka, kb) = (keypair(), keypair());
    let a = node(
        &net,
        &ka,
        vec![cert(&org, &ka.public, "u-a", &["org-a"], false)],
        anchors.clone(),
        member(&["org-a"]),
    )
    .await;
    a.write("p1", json!({ "name": "Alpha" }), "org-a").await;
    let b = node(&net, &kb, vec![], anchors, member(&["org-a"])).await;
    settle().await;
    assert!(a.mesh.peers().is_empty());
    assert_eq!(b.row("p1"), None);
    b.mesh
        .announce(&[cert(&org, &kb.public, "u-b", &["org-a"], false)], None)
        .await;
    until("trusted", || a.mesh.peers().len() == 1).await;
    until("caught up", || b.row("p1").is_some()).await;
    assert_eq!(b.row("p1"), Some(json!({ "name": "Alpha" })));
}
