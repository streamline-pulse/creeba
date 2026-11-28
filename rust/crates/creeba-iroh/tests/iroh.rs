use std::sync::{Arc, Mutex};
use std::time::Duration;

use creeba_core::{CreebaSync, Identity, Map, SyncEvent, Value};
use creeba_iroh::{
    generate_secret_key, public_key_of, sign, verify, IrohOptions, IrohTransport, Network,
};

fn local(options: IrohOptions) -> IrohOptions {
    IrohOptions {
        network: Network::LocalOnly,
        mdns: false,
        ..options
    }
}

#[derive(Default)]
struct Seen {
    data: Vec<(Option<String>, Value)>,
    peers: Vec<String>,
    lists: Vec<usize>,
}

struct Node {
    transport: IrohTransport,
    sync: CreebaSync,
    seen: Arc<Mutex<Seen>>,
}

async fn node(user: &str, options: IrohOptions, topic: &str) -> Node {
    let transport = IrohTransport::new(options);
    let mut metadata = Map::new();
    metadata.insert("name".into(), user.into());
    let sync = CreebaSync::new(
        Arc::new(transport.clone()),
        Identity::new(user).with_metadata(metadata),
        topic,
    );
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut events = sync.subscribe();
    let sink = seen.clone();
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let mut seen = sink.lock().unwrap();
            match event {
                SyncEvent::Data { payload, from } => {
                    seen.data.push((from.map(|p| p.user_id), payload))
                }
                SyncEvent::Peer(peer) => seen.peers.push(peer.user_id),
                SyncEvent::Peers(peers) => seen.lists.push(peers.len()),
                SyncEvent::Status(_) => {}
            }
        }
    });
    sync.start().await.unwrap();
    Node {
        transport,
        sync,
        seen,
    }
}

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn payload(tag: &str, bytes: Vec<u8>) -> Value {
    let mut map = Map::new();
    map.insert("tag".into(), tag.into());
    map.insert("chunk".into(), Value::Bytes(bytes));
    Value::Object(map)
}

#[tokio::test]
async fn two_rust_nodes_talk_over_quic_with_raw_bytes() {
    let a = node("alice", local(IrohOptions::default()), "room").await;
    let b = node("bob", local(IrohOptions::default()), "room").await;
    b.transport
        .dial_ticket(&a.transport.ticket().unwrap())
        .await
        .unwrap();
    until("both hellos", || {
        a.seen.lock().unwrap().peers == ["bob"] && b.seen.lock().unwrap().peers == ["alice"]
    })
    .await;
    assert_eq!(a.sync.peers()[0].peer_id, b.transport.node_id().unwrap());
    assert_eq!(
        a.sync.peers()[0].metadata.as_ref().unwrap()["name"],
        Value::from("bob")
    );

    let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    a.sync.broadcast(payload("from-a", big.clone()));
    b.sync.send(
        &a.transport.node_id().unwrap(),
        payload("from-b", vec![0, 255]),
    );
    until("both payloads", || {
        !a.seen.lock().unwrap().data.is_empty() && !b.seen.lock().unwrap().data.is_empty()
    })
    .await;
    assert_eq!(
        b.seen.lock().unwrap().data[0],
        (Some("alice".into()), payload("from-a", big))
    );
    assert_eq!(
        a.seen.lock().unwrap().data[0],
        (Some("bob".into()), payload("from-b", vec![0, 255]))
    );

    b.sync.destroy();
    until("the peer leaves", || a.sync.peers().is_empty()).await;
    a.sync.destroy();
}

#[tokio::test]
async fn a_denied_peer_never_opens() {
    let a = node(
        "alice",
        local(IrohOptions {
            allow_peer: Some(Arc::new(|_| false)),
            ..IrohOptions::default()
        }),
        "room",
    )
    .await;
    let b = node("bob", local(IrohOptions::default()), "room").await;
    let _ = b
        .transport
        .dial_ticket(&a.transport.ticket().unwrap())
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(a.transport.peers().is_empty());
    assert!(a.seen.lock().unwrap().peers.is_empty());
    a.sync.destroy();
    b.sync.destroy();
}

#[tokio::test]
async fn an_oversized_frame_drops_the_peer() {
    let a = node(
        "alice",
        local(IrohOptions {
            max_frame_size: 1024,
            ..IrohOptions::default()
        }),
        "room",
    )
    .await;
    let b = node("bob", local(IrohOptions::default()), "room").await;
    b.transport
        .dial_ticket(&a.transport.ticket().unwrap())
        .await
        .unwrap();
    until("connected", || a.seen.lock().unwrap().peers == ["bob"]).await;
    b.sync.broadcast(payload("too-big", vec![7; 4096]));
    until("the peer is dropped", || a.transport.peers().is_empty()).await;
    assert!(a.seen.lock().unwrap().data.is_empty());
    a.sync.destroy();
    b.sync.destroy();
}

#[tokio::test]
async fn a_stable_secret_key_gives_a_stable_node_id() {
    let secret = generate_secret_key();
    let a = node(
        "alice",
        local(IrohOptions {
            secret_key: Some(secret),
            ..IrohOptions::default()
        }),
        "room",
    )
    .await;
    assert_eq!(a.transport.node_id().unwrap(), public_key_of(&secret));
    assert_eq!(a.transport.node_id().unwrap().len(), 64);
    let signature = sign(&secret, b"hello");
    assert!(verify(&public_key_of(&secret), b"hello", &signature));
    assert!(!verify(&public_key_of(&secret), b"other", &signature));
    a.sync.destroy();
}

#[tokio::test]
async fn rust_nodes_find_each_other_over_mdns() {
    if std::env::var("CREEBA_SKIP_MDNS").is_ok() {
        return;
    }
    let mdns = |o: IrohOptions| IrohOptions {
        mdns: true,
        service_type: "creebatest".into(),
        ..local(o)
    };
    let a = node("alice", mdns(IrohOptions::default()), "lan-room").await;
    let b = node("bob", mdns(IrohOptions::default()), "lan-room").await;
    let c = node("carol", mdns(IrohOptions::default()), "other-room").await;
    until("mdns discovery", || {
        a.seen.lock().unwrap().peers == ["bob"] && b.seen.lock().unwrap().peers == ["alice"]
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        c.seen.lock().unwrap().peers.is_empty(),
        "another room stays apart"
    );
    for n in [a, b, c] {
        n.sync.destroy();
    }
}
