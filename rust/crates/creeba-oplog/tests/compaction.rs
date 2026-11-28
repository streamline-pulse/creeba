use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use creeba_oplog::{
    compact, replay, Fields, Hlc, MemoryOpStore, MemoryProjection, Op, OpKind, OpLog, OpLogDeps,
    OpStore, RecordInput,
};
use serde_json::{json, Value};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Journal {
    oplog: OpLog<MemoryOpStore>,
    clock: Arc<AtomicI64>,
}

impl Journal {
    async fn new() -> Self {
        let clock = Arc::new(AtomicI64::new(1_000));
        let now = clock.clone();
        let oplog = OpLog::new(
            MemoryOpStore::default(),
            "n1",
            OpLogDeps {
                new_id: Box::new(|| format!("op-{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1)),
                now: Box::new(move || now.load(Ordering::SeqCst)),
                on_local_op: None,
            },
        );
        oplog.init().await.unwrap();
        Self { oplog, clock }
    }

    fn tick(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    async fn write_in(&self, entity: &str, id: &str, fields: Value) {
        self.tick(1);
        let fields: Fields = serde_json::from_value(fields).unwrap();
        self.oplog
            .record(RecordInput::upsert(entity, id, fields))
            .await
            .unwrap();
    }

    async fn write(&self, id: &str, fields: Value) {
        self.write_in("Projects", id, fields).await;
    }

    async fn remove(&self, id: &str) {
        self.tick(1);
        self.oplog
            .record(RecordInput::delete("Projects", id))
            .await
            .unwrap();
    }

    async fn ops(&self) -> Vec<Op> {
        self.oplog.store().list(None).await.unwrap()
    }
}

async fn state(ops: &[Op]) -> Value {
    let projection = MemoryProjection::default();
    replay(ops, &projection).await.unwrap();
    let mut out = BTreeMap::new();
    for entity in ops.iter().map(|op| op.entity.clone()) {
        let rows: BTreeMap<String, BTreeMap<String, Value>> = projection
            .rows(&entity)
            .into_iter()
            .map(|(id, fields)| (id, fields.into_iter().collect()))
            .collect();
        if !rows.is_empty() {
            out.insert(entity, rows);
        }
    }
    serde_json::to_value(out).unwrap()
}

async fn same_state(ops: &[Op], keep: &[Op]) {
    assert_eq!(state(keep).await, state(ops).await);
}

#[tokio::test]
async fn only_the_last_write_of_a_field_is_kept() {
    let log = Journal::new().await;
    for name in ["un", "deux", "trois"] {
        log.write("p1", json!({ "name": name })).await;
    }
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert_eq!(result.drop.len(), 2);
    assert_eq!(result.keep.len(), 1);
    same_state(&ops, &result.keep).await;
}

#[tokio::test]
async fn the_winner_of_every_field_is_kept() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "Alpha", "note": "à garder" }))
        .await;
    log.write("p1", json!({ "name": "Beta" })).await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert!(result.drop.is_empty());
    assert_eq!(result.keep.len(), 2);
    same_state(&ops, &result.keep).await;
}

#[tokio::test]
async fn an_op_whose_fields_were_all_rewritten_is_dropped() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "Alpha", "note": "ancienne" }))
        .await;
    log.write("p1", json!({ "name": "Beta", "note": "nouvelle" }))
        .await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert_eq!(result.drop.len(), 1);
    same_state(&ops, &result.keep).await;
}

#[tokio::test]
async fn a_deleted_row_keeps_only_its_tombstone() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "Alpha" })).await;
    log.write("p1", json!({ "name": "Beta" })).await;
    log.write("p1", json!({ "note": "annotée" })).await;
    log.remove("p1").await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert_eq!(result.drop.len(), 3);
    assert_eq!(result.keep.len(), 1);
    assert_eq!(result.keep[0].kind, OpKind::Delete);
    same_state(&ops, &result.keep).await;
}

#[tokio::test]
async fn the_tombstone_is_kept_forever() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "Alpha" })).await;
    log.remove("p1").await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert!(result.keep.iter().any(|op| op.kind == OpKind::Delete));
    let without: Vec<Op> = ops
        .iter()
        .filter(|op| op.kind != OpKind::Delete)
        .cloned()
        .collect();
    assert_ne!(state(&without).await, state(&ops).await);
}

#[tokio::test]
async fn what_was_written_after_the_delete_is_kept() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "Alpha" })).await;
    log.remove("p1").await;
    log.write("p1", json!({ "name": "recréée" })).await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    same_state(&ops, &result.keep).await;
    assert_eq!(
        state(&result.keep).await,
        json!({ "Projects": { "p1": { "name": "recréée" } } })
    );
}

#[tokio::test]
async fn rows_and_entities_stay_apart() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "un" })).await;
    log.write("p2", json!({ "name": "deux" })).await;
    log.write("p1", json!({ "name": "un-bis" })).await;
    log.write_in("Users", "u1", json!({ "name": "utilisateur" }))
        .await;
    log.write_in("Users", "u1", json!({ "name": "utilisateur-bis" }))
        .await;
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert_eq!(result.drop.len(), 2);
    same_state(&ops, &result.keep).await;
    assert_eq!(
        state(&result.keep).await,
        json!({
            "Projects": { "p1": { "name": "un-bis" }, "p2": { "name": "deux" } },
            "Users": { "u1": { "name": "utilisateur-bis" } },
        })
    );
}

#[tokio::test]
async fn a_compact_journal_loses_nothing() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "un" })).await;
    log.write("p2", json!({ "name": "deux" })).await;
    let result = compact(&log.ops().await, None);
    assert!(result.drop.is_empty());
    assert_eq!(result.keep.len(), 2);
}

#[tokio::test]
async fn compacting_twice_drops_nothing_more() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "un" })).await;
    log.write("p1", json!({ "name": "deux" })).await;
    log.write("p2", json!({ "name": "trois" })).await;
    log.remove("p2").await;
    let ops = log.ops().await;
    let first = compact(&ops, None);
    let second = compact(&first.keep, None);
    assert!(second.drop.is_empty());
    same_state(&ops, &second.keep).await;
}

#[tokio::test]
async fn before_protects_recent_ops_even_when_they_lost() {
    let log = Journal::new().await;
    log.write("p1", json!({ "name": "ancienne" })).await;
    log.write("p1", json!({ "name": "intermédiaire" })).await;
    log.tick(10_000);
    log.write("p1", json!({ "name": "récente" })).await;
    let ops = log.ops().await;
    let pivot: Hlc = ops.last().unwrap().hlc;
    assert_eq!(compact(&ops, None).drop.len(), 2);
    let with = compact(&ops, Some(pivot));
    assert_eq!(with.drop.len(), 2);
    same_state(&ops, &with.keep).await;
    assert!(compact(&ops, Some(ops[0].hlc)).drop.is_empty());
}

fn rng(seed: u32) -> impl FnMut() -> f64 {
    let mut s = seed;
    move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(s) / 4_294_967_296.0
    }
}

#[tokio::test]
async fn the_state_survives_two_hundred_random_journals() {
    let ids = ["p1", "p2", "p3", "p4"];
    let names = ["name", "note", "tag"];
    for seed in 1..=200u32 {
        let mut rand = rng(seed);
        let pick = |len: usize, r: f64| (r * len as f64) as usize;
        let log = Journal::new().await;
        let moves = 5 + (rand() * 20.0) as usize;
        for i in 0..moves {
            let id = ids[pick(ids.len(), rand())];
            if rand() < 0.15 {
                log.remove(id).await;
            } else {
                let count = 1 + (rand() * names.len() as f64) as usize;
                let mut fields = serde_json::Map::new();
                for _ in 0..count {
                    fields.insert(names[pick(names.len(), rand())].into(), json!(i));
                }
                log.write(id, Value::Object(fields)).await;
            }
            if rand() < 0.2 {
                log.tick(1 + (rand() * 500.0) as i64);
            }
        }
        let ops = log.ops().await;
        let result = compact(&ops, None);
        assert_eq!(
            state(&result.keep).await,
            state(&ops).await,
            "seed {seed}: state diverged"
        );
    }
}

#[tokio::test]
async fn repeated_rewrites_shrink_massively() {
    let log = Journal::new().await;
    for round in 0..50 {
        for id in ["p1", "p2", "p3"] {
            log.write(id, json!({ "name": format!("tour {round}") }))
                .await;
        }
    }
    let ops = log.ops().await;
    let result = compact(&ops, None);
    assert_eq!(ops.len(), 150);
    assert_eq!(result.keep.len(), 3);
    assert_eq!(result.drop.len(), 147);
    same_state(&ops, &result.keep).await;
}
