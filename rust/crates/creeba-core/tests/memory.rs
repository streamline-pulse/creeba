use std::sync::{Arc, Mutex};
use std::time::Duration;

use creeba_core::{
    decode_frame, encode_frame, CodecError, CompositeTransport, CreebaSync, Identity, Map,
    MemoryNetwork, SyncEvent, SyncTransport, Value,
};
use serde_json::json;

async fn settle() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

#[derive(Default)]
struct Seen {
    received: Vec<(Option<String>, Value)>,
    peers: Vec<String>,
    lists: Vec<Vec<String>>,
}

struct Node {
    sync: CreebaSync,
    seen: Arc<Mutex<Seen>>,
}

impl Node {
    fn received(&self) -> Vec<(Option<String>, Value)> {
        self.seen.lock().unwrap().received.clone()
    }

    fn peers_seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().peers.clone()
    }
}

fn watch(sync: &CreebaSync) -> Arc<Mutex<Seen>> {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut events = sync.subscribe();
    let sink = seen.clone();
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let mut seen = sink.lock().unwrap();
            match event {
                SyncEvent::Data { payload, from } => {
                    seen.received.push((from.map(|p| p.peer_id), payload))
                }
                SyncEvent::Peer(peer) => seen.peers.push(peer.peer_id),
                SyncEvent::Peers(peers) => seen
                    .lists
                    .push(peers.into_iter().map(|p| p.peer_id).collect()),
                SyncEvent::Status(_) => {}
            }
        }
    });
    seen
}

fn identity(user: &str) -> Identity {
    let mut metadata = Map::new();
    metadata.insert("name".into(), user.into());
    Identity::new(user).with_metadata(metadata)
}

async fn node_on(transport: Arc<dyn SyncTransport>, id: &str, topic: &str) -> Node {
    let sync = CreebaSync::new(transport, identity(id), topic);
    let seen = watch(&sync);
    sync.start().await.unwrap();
    Node { sync, seen }
}

async fn node(net: &MemoryNetwork, id: &str) -> Node {
    node_on(Arc::new(net.transport(id)), id, "room").await
}

fn msg(kind: &str, value: i64) -> Value {
    Value::from_json(json!({ "kind": kind, "value": value }))
}

#[tokio::test]
async fn two_nodes_discover_each_other_on_the_same_topic() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    settle().await;

    assert_eq!(a.peers_seen(), ["b"]);
    assert_eq!(b.peers_seen(), ["a"]);
    assert_eq!(a.sync.peers()[0].user_id, "b");
    assert_eq!(
        a.sync.peers()[0].metadata.as_ref().unwrap()["name"],
        Value::from("b")
    );
}

#[tokio::test]
async fn payloads_travel_both_ways() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    settle().await;

    a.sync.broadcast(msg("ping", 1));
    b.sync.broadcast(msg("pong", 2));
    settle().await;

    assert_eq!(b.received(), [(Some("a".into()), msg("ping", 1))]);
    assert_eq!(a.received(), [(Some("b".into()), msg("pong", 2))]);
}

#[tokio::test]
async fn a_payload_goes_to_one_peer() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    let c = node(&net, "c").await;
    settle().await;

    a.sync.send("b", msg("direct", 0));
    settle().await;

    assert_eq!(b.received().len(), 1);
    assert!(c.received().is_empty());
}

#[tokio::test]
async fn nodes_on_other_topics_stay_apart() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let _outsider = node_on(Arc::new(net.transport("z")), "z", "other-room").await;
    settle().await;

    assert!(a.peers_seen().is_empty());
}

#[tokio::test]
async fn a_partition_cuts_delivery_and_healing_restores_it() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    settle().await;

    net.partition("a", "b");
    a.sync.broadcast(msg("during", 0));
    settle().await;
    assert!(b.received().is_empty());

    net.heal("a", "b");
    a.sync.broadcast(msg("after", 0));
    settle().await;
    let payloads: Vec<Value> = b.received().into_iter().map(|(_, v)| v).collect();
    assert_eq!(payloads, [msg("after", 0)]);
}

#[tokio::test]
async fn a_destroyed_node_leaves_the_peer_list() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    settle().await;

    b.sync.destroy();
    settle().await;

    assert!(a.sync.peers().is_empty());
    assert_eq!(a.seen.lock().unwrap().lists.last().unwrap().len(), 0);
}

#[tokio::test]
async fn a_broadcast_reaches_every_node_of_the_room() {
    let net = MemoryNetwork::new();
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    let c = node(&net, "c").await;
    settle().await;

    a.sync.broadcast(msg("all", 0));
    settle().await;

    assert_eq!(b.received().len(), 1);
    assert_eq!(c.received().len(), 1);
}

#[tokio::test]
async fn deliveries_keep_their_order_with_latency() {
    let net = MemoryNetwork::with_latency(Duration::from_millis(5));
    let a = node(&net, "a").await;
    let b = node(&net, "b").await;
    settle().await;

    for i in 0..20 {
        a.sync.send("b", msg("seq", i));
    }
    tokio::time::sleep(Duration::from_millis(80)).await;

    let values: Vec<Value> = b.received().into_iter().map(|(_, v)| v).collect();
    assert_eq!(values, (0..20).map(|i| msg("seq", i)).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_peer_reachable_twice_is_one_peer_through_a_composite() {
    let lan = MemoryNetwork::new();
    let wan = MemoryNetwork::new();
    let both: Arc<dyn SyncTransport> = Arc::new(
        CompositeTransport::new(vec![
            Arc::new(lan.transport("a")),
            Arc::new(wan.transport("a")),
        ])
        .unwrap(),
    );
    let a = node_on(both, "a", "room").await;
    let b_both: Arc<dyn SyncTransport> = Arc::new(
        CompositeTransport::new(vec![
            Arc::new(lan.transport("b")),
            Arc::new(wan.transport("b")),
        ])
        .unwrap(),
    );
    let b = node_on(b_both, "b", "room").await;
    settle().await;

    assert_eq!(a.peers_seen(), ["b"]);
    a.sync.broadcast(msg("once", 1));
    settle().await;
    assert_eq!(b.received().len(), 1, "one delivery per peer");

    lan.partition("a", "b");
    settle().await;
    assert_eq!(a.sync.peers().len(), 1, "still reachable over the wan");
    a.sync.broadcast(msg("over-wan", 2));
    settle().await;
    assert_eq!(b.received().last().unwrap().1, msg("over-wan", 2));

    wan.partition("a", "b");
    settle().await;
    assert!(a.sync.peers().is_empty());
}

#[tokio::test]
async fn a_transport_grafted_after_start_joins_the_room() {
    let lan = MemoryNetwork::new();
    let wan = MemoryNetwork::new();
    let composite = CompositeTransport::new(vec![Arc::new(lan.transport("a"))]).unwrap();
    let a = node_on(Arc::new(composite.clone()), "a", "room").await;
    let b = node(&wan, "b").await;
    settle().await;
    assert!(a.peers_seen().is_empty());

    composite.add_transport(Arc::new(wan.transport("a")));
    settle().await;
    assert_eq!(a.peers_seen(), ["b"]);
    assert_eq!(b.peers_seen(), ["a"]);
}

#[test]
fn a_truncated_envelope_is_refused() {
    let mut map = Map::new();
    map.insert("chunk".into(), Value::Bytes(vec![0; 64]));
    let bytes = encode_frame(&Value::Object(map));
    assert_eq!(
        decode_frame(&bytes[..bytes.len() - 10]),
        Err(CodecError::Truncated)
    );
    assert!(decode_frame(&[]).is_err());
    assert!(decode_frame(&[1, 0, 0]).is_err());
}

#[test]
fn a_missing_attachment_is_refused() {
    let head = br#"{"a":{"$bin":3}}"#;
    let mut bytes = vec![1];
    bytes.extend_from_slice(&(head.len() as u32).to_be_bytes());
    bytes.extend_from_slice(head);
    bytes.extend_from_slice(&0u32.to_be_bytes());
    assert_eq!(decode_frame(&bytes), Err(CodecError::MissingAttachment));
}
