use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use creeba_oplog::{
    replay, Fields, MemoryOpStore, MemoryProjection, Op, OpKind, OpLog, OpLogDeps, OpStore,
    RecordInput,
};
use serde_json::{json, Value};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Node {
    oplog: OpLog<MemoryOpStore>,
    projection: Arc<MemoryProjection>,
    clock: Arc<AtomicI64>,
    emitted: Arc<Mutex<Vec<Op>>>,
}

impl Node {
    async fn new(id: &str) -> Self {
        let projection = Arc::new(MemoryProjection::default());
        let clock = Arc::new(AtomicI64::new(1_000));
        let emitted = Arc::new(Mutex::new(vec![]));
        let (local, now, sink) = (projection.clone(), clock.clone(), emitted.clone());
        let oplog = OpLog::new(
            MemoryOpStore::default(),
            id,
            OpLogDeps {
                new_id: Box::new(|| format!("op-{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1)),
                now: Box::new(move || now.load(Ordering::SeqCst)),
                on_local_op: Some(Box::new(move |op: &Op| {
                    sink.lock().unwrap().push(op.clone());
                    match op.kind {
                        OpKind::Delete => local.remove_now(&op.entity, &op.entity_id),
                        OpKind::Upsert => local.upsert_now(&op.entity, &op.entity_id, &op.fields),
                    }
                })),
            },
        );
        oplog.init().await.unwrap();
        Self {
            oplog,
            projection,
            clock,
            emitted,
        }
    }

    fn tick(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    async fn write(&self, entity_id: &str, fields: Value) -> Op {
        self.oplog
            .record(RecordInput::upsert(
                "Projects",
                entity_id,
                fields_of(fields),
            ))
            .await
            .unwrap()
    }

    async fn remove(&self, entity_id: &str) -> Op {
        self.oplog
            .record(RecordInput::delete("Projects", entity_id))
            .await
            .unwrap()
    }

    async fn ops(&self) -> Vec<Op> {
        self.oplog.store().list(None).await.unwrap()
    }

    fn row(&self, id: &str) -> Option<Value> {
        self.projection
            .row("Projects", id)
            .map(|f| serde_json::to_value(f).unwrap())
    }

    fn rows(&self) -> Value {
        serde_json::to_value(self.projection.rows("Projects")).unwrap()
    }
}

fn fields_of(value: Value) -> Fields {
    serde_json::from_value(value).unwrap()
}

async fn push(from: &Node, to: &Node) {
    for op in from.ops().await {
        to.oplog
            .apply_remote(&op, to.projection.as_ref())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_local_mutation_is_journaled_and_notified() {
    let a = Node::new("a").await;
    a.write("p1", json!({ "name": "Alpha" })).await;
    assert_eq!(a.oplog.store().len(), 1);
    let emitted = a.emitted.lock().unwrap().clone();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].node_id, "a");
}

#[tokio::test]
async fn replaying_the_journal_rebuilds_the_state() {
    let a = Node::new("a").await;
    a.write("p1", json!({ "name": "Alpha" })).await;
    a.tick(10);
    a.write("p1", json!({ "name": "Beta" })).await;
    let rebuilt = MemoryProjection::default();
    replay(&a.ops().await, &rebuilt).await.unwrap();
    assert_eq!(
        serde_json::to_value(rebuilt.row("Projects", "p1")).unwrap(),
        json!({ "name": "Beta" })
    );
}

#[tokio::test]
async fn replaying_twice_changes_nothing() {
    let a = Node::new("a").await;
    a.write("p1", json!({ "name": "Alpha", "tag": "x" })).await;
    let rebuilt = MemoryProjection::default();
    let ops = a.ops().await;
    replay(&ops, &rebuilt).await.unwrap();
    replay(&ops, &rebuilt).await.unwrap();
    assert_eq!(
        serde_json::to_value(rebuilt.rows("Projects")).unwrap(),
        json!({ "p1": { "name": "Alpha", "tag": "x" } })
    );
}

#[tokio::test]
async fn a_creation_reaches_the_other_node() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "Alpha" })).await;
    push(&a, &b).await;
    assert_eq!(b.row("p1"), Some(json!({ "name": "Alpha" })));
}

#[tokio::test]
async fn an_op_applied_twice_is_ignored() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "Alpha" })).await;
    push(&a, &b).await;
    let again = b
        .oplog
        .apply_remote(&a.ops().await[0], b.projection.as_ref())
        .await
        .unwrap();
    assert!(!again);
}

#[tokio::test]
async fn the_latest_write_wins_on_a_field() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "depuis-a" })).await;
    b.tick(500);
    b.write("p1", json!({ "name": "depuis-b" })).await;
    push(&a, &b).await;
    push(&b, &a).await;
    assert_eq!(a.row("p1"), Some(json!({ "name": "depuis-b" })));
    assert_eq!(b.row("p1"), Some(json!({ "name": "depuis-b" })));
}

#[tokio::test]
async fn concurrent_edits_of_distinct_fields_merge() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "Alpha" })).await;
    push(&a, &b).await;
    a.write("p1", json!({ "name": "renommé-par-a" })).await;
    b.write("p1", json!({ "note": "annoté-par-b" })).await;
    push(&a, &b).await;
    push(&b, &a).await;
    let expected = json!({ "name": "renommé-par-a", "note": "annoté-par-b" });
    assert_eq!(a.row("p1"), Some(expected.clone()));
    assert_eq!(b.row("p1"), Some(expected));
}

#[tokio::test]
async fn the_arrival_order_does_not_matter() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "un" })).await;
    a.tick(10);
    a.write("p1", json!({ "name": "deux" })).await;
    for op in a.ops().await.iter().rev() {
        b.oplog
            .apply_remote(op, b.projection.as_ref())
            .await
            .unwrap();
    }
    assert_eq!(b.row("p1"), Some(json!({ "name": "deux" })));
}

#[tokio::test]
async fn a_delete_spreads_and_an_older_write_does_not_resurrect_the_row() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "Alpha" })).await;
    push(&a, &b).await;
    b.write("p1", json!({ "name": "modifié-par-b" })).await;
    a.tick(1_000);
    a.remove("p1").await;
    push(&a, &b).await;
    push(&b, &a).await;
    assert_eq!(a.row("p1"), None);
    assert_eq!(b.row("p1"), None);
}

#[tokio::test]
async fn three_nodes_converge_to_the_same_state() {
    let (a, b, c) = (
        Node::new("a").await,
        Node::new("b").await,
        Node::new("c").await,
    );
    a.write("p1", json!({ "name": "Alpha" })).await;
    b.tick(100);
    b.write("p2", json!({ "name": "Beta" })).await;
    c.tick(200);
    c.write("p1", json!({ "note": "vu-par-c" })).await;
    for (from, to) in [(&a, &b), (&a, &c), (&b, &a), (&b, &c), (&c, &a), (&c, &b)] {
        push(from, to).await;
    }
    let expected = json!({
        "p1": { "name": "Alpha", "note": "vu-par-c" },
        "p2": { "name": "Beta" },
    });
    for node in [&a, &b, &c] {
        let rows = node.rows();
        assert_eq!(rows["p1"], expected["p1"]);
        assert_eq!(rows["p2"], expected["p2"]);
        assert_eq!(rows.as_object().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn catching_up_after_a_cut_sends_only_the_delta() {
    let (a, b) = (Node::new("a").await, Node::new("b").await);
    a.write("p1", json!({ "name": "avant" })).await;
    push(&a, &b).await;
    let cursor = a.ops().await.last().unwrap().hlc;
    a.tick(50);
    a.write("p2", json!({ "name": "pendant" })).await;
    let delta = a.oplog.store().list(Some(cursor)).await.unwrap();
    assert_eq!(delta.len(), 1);
    for op in &delta {
        b.oplog
            .apply_remote(op, b.projection.as_ref())
            .await
            .unwrap();
    }
    assert_eq!(b.row("p1"), Some(json!({ "name": "avant" })));
    assert_eq!(b.row("p2"), Some(json!({ "name": "pendant" })));
}

#[tokio::test]
async fn an_older_delete_arriving_late_spares_a_newer_write() {
    let writer = Node::new("w").await;
    let deleter = Node::new("d").await;
    writer
        .write("p1", json!({ "name": "ancien", "note": "gardée ?" }))
        .await;
    push(&writer, &deleter).await;
    deleter.remove("p1").await;
    writer.tick(5_000);
    writer.write("p1", json!({ "name": "récent" })).await;
    let mut all = writer.ops().await;
    for op in deleter.ops().await {
        if !all.iter().any(|o| o.id == op.id) {
            all.push(op);
        }
    }
    let delete = all
        .iter()
        .find(|o| o.kind == OpKind::Delete)
        .unwrap()
        .clone();
    let writes: Vec<Op> = all
        .iter()
        .filter(|o| o.kind == OpKind::Upsert)
        .cloned()
        .collect();

    let first = Node::new("x").await;
    let second = Node::new("y").await;
    for op in [writes[0].clone(), writes[1].clone(), delete.clone()] {
        first
            .oplog
            .apply_remote(&op, first.projection.as_ref())
            .await
            .unwrap();
    }
    for op in [writes[0].clone(), delete, writes[1].clone()] {
        second
            .oplog
            .apply_remote(&op, second.projection.as_ref())
            .await
            .unwrap();
    }
    let replayed = MemoryProjection::default();
    replay(&all, &replayed).await.unwrap();

    assert_eq!(first.row("p1"), Some(json!({ "name": "récent" })));
    assert_eq!(second.row("p1"), Some(json!({ "name": "récent" })));
    assert_eq!(
        replayed
            .row("Projects", "p1")
            .map(|f| serde_json::to_value(f).unwrap()),
        Some(json!({ "name": "récent" }))
    );
}
