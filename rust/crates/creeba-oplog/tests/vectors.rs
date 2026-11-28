use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering as Atomic};
use std::sync::{Arc, Mutex};

use creeba_oplog::{
    compact, compare_hlc, replay, Fields, Hlc, HybridLogicalClock, MemoryOpStore, MemoryProjection,
    Op, OpKind, OpLog, OpLogDeps, OpStore, RecordInput,
};
use serde_json::{json, Value};

const VECTORS: &str = include_str!("../../../interop/vectors.json");

fn vectors() -> Value {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    assert_eq!(vectors["contract"], "creeba wire 1");
    vectors
}

fn hlc(value: &Value) -> Hlc {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn the_clock_advances_like_the_typescript_clock() {
    let mut clock = HybridLogicalClock::default();
    for step in vectors()["hlc"].as_array().unwrap() {
        let got = match step.get("tick") {
            Some(now) => clock.tick(now.as_i64().unwrap()),
            None => clock.receive(hlc(&step["receive"]), step["now"].as_i64().unwrap()),
        };
        assert_eq!(got, hlc(&step["expect"]), "{step}");
    }
}

#[test]
fn clocks_compare_like_the_typescript_peers() {
    for case in vectors()["compare"].as_array().unwrap() {
        let got = compare_hlc(
            &hlc(&case["a"]),
            &hlc(&case["b"]),
            case["aNode"].as_str().unwrap(),
            case["bNode"].as_str().unwrap(),
        );
        let expected = match case["expect"].as_i64().unwrap() {
            n if n < 0 => Ordering::Less,
            0 => Ordering::Equal,
            _ => Ordering::Greater,
        };
        assert_eq!(got, expected, "{case}");
    }
}

struct Node {
    oplog: OpLog<MemoryOpStore>,
    projection: Arc<MemoryProjection>,
    now: Arc<AtomicI64>,
    next_id: Arc<Mutex<String>>,
}

fn node(id: &str) -> Node {
    let projection = Arc::new(MemoryProjection::default());
    let now = Arc::new(AtomicI64::new(0));
    let next_id = Arc::new(Mutex::new(String::new()));
    let local = projection.clone();
    let clock = now.clone();
    let ids = next_id.clone();
    let oplog = OpLog::new(
        MemoryOpStore::default(),
        id,
        OpLogDeps {
            new_id: Box::new(move || ids.lock().unwrap().clone()),
            now: Box::new(move || clock.load(Atomic::SeqCst)),
            on_local_op: Some(Box::new(move |op: &Op| match op.kind {
                OpKind::Delete => local.remove_now(&op.entity, &op.entity_id),
                OpKind::Upsert => local.upsert_now(&op.entity, &op.entity_id, &op.fields),
            })),
        },
    );
    Node {
        oplog,
        projection,
        now,
        next_id,
    }
}

fn record_input(value: &Value) -> RecordInput {
    RecordInput {
        entity: value["entity"].as_str().unwrap().into(),
        entity_id: value["entityId"].as_str().unwrap().into(),
        kind: serde_json::from_value(value["kind"].clone()).unwrap(),
        fields: serde_json::from_value(value.get("fields").cloned().unwrap_or(json!({}))).unwrap(),
        actor_id: value["actorId"].as_str().map(str::to_string),
        org_id: value["orgId"].as_str().map(str::to_string),
    }
}

fn tables(projection: &MemoryProjection, entities: &[String]) -> Value {
    let mut out = serde_json::Map::new();
    for entity in entities {
        out.insert(
            entity.clone(),
            serde_json::to_value(projection.rows(entity)).unwrap(),
        );
    }
    Value::Object(out)
}

#[tokio::test]
async fn nodes_converge_exactly_like_the_typescript_op_log() {
    for scenario in vectors()["convergence"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
        for id in scenario["nodes"].as_array().unwrap() {
            let id = id.as_str().unwrap();
            nodes.insert(id.to_string(), node(id));
        }
        for node in nodes.values() {
            node.oplog.init().await.unwrap();
        }
        for (i, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            let node = &nodes[step["node"].as_str().unwrap()];
            node.now
                .store(step["now"].as_i64().unwrap(), Atomic::SeqCst);
            if let Some(input) = step.get("record") {
                *node.next_id.lock().unwrap() = step["expect"]["id"].as_str().unwrap().into();
                let op = node.oplog.record(record_input(input)).await.unwrap();
                assert_eq!(
                    serde_json::to_string(&op).unwrap(),
                    serde_json::to_string(&step["expect"]).unwrap(),
                    "{name} step {i}: the op serializes like the TypeScript one"
                );
            } else {
                let op: Op = serde_json::from_value(step["apply"].clone()).unwrap();
                let applied = node
                    .oplog
                    .apply_remote(&op, node.projection.as_ref())
                    .await
                    .unwrap();
                assert_eq!(
                    Value::Bool(applied),
                    step["expect"],
                    "{name} step {i}: applied"
                );
            }
        }
        for (id, node) in &nodes {
            let expected = &scenario["finals"][id];
            let entities: Vec<String> = expected["tables"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            assert_eq!(
                tables(&node.projection, &entities),
                expected["tables"],
                "{name}: tables of {id}"
            );
            let journal: Vec<String> = node
                .oplog
                .store()
                .list(None)
                .await
                .unwrap()
                .into_iter()
                .map(|op| op.id)
                .collect();
            assert_eq!(
                serde_json::to_value(journal).unwrap(),
                expected["journal"],
                "{name}: journal of {id}"
            );
            assert_eq!(
                serde_json::to_value(node.oplog.store().load_clock().await.unwrap()).unwrap(),
                expected["clock"],
                "{name}: clock of {id}"
            );
        }
    }
}

async fn state(ops: &[Op]) -> BTreeMap<String, Value> {
    let projection = MemoryProjection::default();
    replay(ops, &projection).await.unwrap();
    let entities: std::collections::BTreeSet<String> =
        ops.iter().map(|op| op.entity.clone()).collect();
    entities
        .into_iter()
        .map(|e| {
            let rows: BTreeMap<String, Fields> = projection.rows(&e).into_iter().collect();
            (e, serde_json::to_value(rows).unwrap())
        })
        .collect()
}

#[tokio::test]
async fn compaction_keeps_the_same_ops_as_the_typescript_one() {
    for case in vectors()["compaction"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let ops: Vec<Op> = serde_json::from_value(case["ops"].clone()).unwrap();
        let before = (!case["before"].is_null()).then(|| hlc(&case["before"]));
        let result = compact(&ops, before);
        let ids = |ops: &[Op]| ops.iter().map(|op| op.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            serde_json::to_value(ids(&result.keep)).unwrap(),
            case["keep"],
            "{name}: keep"
        );
        assert_eq!(
            serde_json::to_value(ids(&result.drop)).unwrap(),
            case["drop"],
            "{name}: drop"
        );
        assert_eq!(
            state(&result.keep).await,
            state(&ops).await,
            "{name}: replaying what is kept gives the full state"
        );
    }
}
