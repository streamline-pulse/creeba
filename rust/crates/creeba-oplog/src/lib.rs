mod compact;
mod memory;

use std::cmp::Ordering;

use async_trait::async_trait;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

pub use compact::{compact, CompactResult};
pub use memory::{MemoryOpStore, MemoryProjection};

pub type Fields = IndexMap<String, serde_json::Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Hlc {
    pub wall: i64,
    pub counter: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpKind {
    Upsert,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Op {
    pub id: String,
    pub hlc: Hlc,
    pub node_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_id: Option<String>,
    pub entity: String,
    pub entity_id: String,
    pub kind: OpKind,
    #[serde(default)]
    pub fields: Fields,
}

/// Node ids break ties in UTF-16 code unit order, as the TypeScript peers do.
pub fn compare_node(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

pub fn compare_hlc(a: &Hlc, b: &Hlc, a_node: &str, b_node: &str) -> Ordering {
    a.wall
        .cmp(&b.wall)
        .then(a.counter.cmp(&b.counter))
        .then_with(|| compare_node(a_node, b_node))
}

pub fn compare_ops(a: &Op, b: &Op) -> Ordering {
    compare_hlc(&a.hlc, &b.hlc, &a.node_id, &b.node_id)
}

#[derive(Debug, Clone, Default)]
pub struct HybridLogicalClock {
    state: Hlc,
}

impl HybridLogicalClock {
    pub fn new(initial: Hlc) -> Self {
        Self { state: initial }
    }

    pub fn current(&self) -> Hlc {
        self.state
    }

    pub fn tick(&mut self, now_ms: i64) -> Hlc {
        let wall = now_ms.max(self.state.wall);
        let counter = if wall == self.state.wall {
            self.state.counter + 1
        } else {
            0
        };
        self.state = Hlc { wall, counter };
        self.state
    }

    pub fn receive(&mut self, remote: Hlc, now_ms: i64) -> Hlc {
        let wall = now_ms.max(self.state.wall).max(remote.wall);
        let counter = if wall == self.state.wall && wall == remote.wall {
            self.state.counter.max(remote.counter) + 1
        } else if wall == self.state.wall {
            self.state.counter + 1
        } else if wall == remote.wall {
            remote.counter + 1
        } else {
            0
        };
        self.state = Hlc { wall, counter };
        self.state
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub hlc: Hlc,
    pub node_id: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowState {
    pub fields: IndexMap<String, Stamp>,
    pub deleted: Option<Stamp>,
}

pub type StoreError = Box<dyn std::error::Error + Send + Sync>;

#[async_trait]
pub trait OpStore: Send + Sync {
    async fn append(&self, op: &Op) -> Result<(), StoreError>;
    async fn list(&self, since: Option<Hlc>) -> Result<Vec<Op>, StoreError>;
    async fn load_clock(&self) -> Result<Option<Hlc>, StoreError>;
    async fn save_clock(&self, hlc: Hlc) -> Result<(), StoreError>;
    async fn load_row_state(
        &self,
        entity: &str,
        entity_id: &str,
    ) -> Result<Option<RowState>, StoreError>;
    async fn save_field_stamp(
        &self,
        entity: &str,
        entity_id: &str,
        field: &str,
        stamp: &Stamp,
    ) -> Result<(), StoreError>;
    async fn save_deleted_stamp(
        &self,
        entity: &str,
        entity_id: &str,
        stamp: &Stamp,
    ) -> Result<(), StoreError>;
}

/// Materializes ops into the application's tables; `upsert` merges fields.
#[async_trait]
pub trait Projection: Send + Sync {
    async fn upsert(
        &self,
        entity: &str,
        entity_id: &str,
        fields: &Fields,
    ) -> Result<(), StoreError>;
    async fn remove(&self, entity: &str, entity_id: &str) -> Result<(), StoreError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordInput {
    pub entity: String,
    pub entity_id: String,
    pub kind: OpKind,
    pub fields: Fields,
    pub actor_id: Option<String>,
    pub org_id: Option<String>,
}

impl RecordInput {
    pub fn upsert(entity: &str, entity_id: &str, fields: Fields) -> Self {
        Self {
            entity: entity.into(),
            entity_id: entity_id.into(),
            kind: OpKind::Upsert,
            fields,
            actor_id: None,
            org_id: None,
        }
    }

    pub fn delete(entity: &str, entity_id: &str) -> Self {
        Self {
            entity: entity.into(),
            entity_id: entity_id.into(),
            kind: OpKind::Delete,
            fields: Fields::new(),
            actor_id: None,
            org_id: None,
        }
    }
}

type NewId = Box<dyn Fn() -> String + Send + Sync>;
type Now = Box<dyn Fn() -> i64 + Send + Sync>;
type OnLocalOp = Box<dyn Fn(&Op) + Send + Sync>;

pub struct OpLogDeps {
    pub new_id: NewId,
    pub now: Now,
    pub on_local_op: Option<OnLocalOp>,
}

pub struct OpLog<S: OpStore> {
    store: S,
    node_id: String,
    deps: OpLogDeps,
    clock: std::sync::Mutex<HybridLogicalClock>,
}

impl<S: OpStore> OpLog<S> {
    pub fn new(store: S, node_id: impl Into<String>, deps: OpLogDeps) -> Self {
        Self {
            store,
            node_id: node_id.into(),
            deps,
            clock: std::sync::Mutex::new(HybridLogicalClock::default()),
        }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, HybridLogicalClock> {
        self.clock.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn init(&self) -> Result<(), StoreError> {
        if let Some(saved) = self.store.load_clock().await? {
            *self.clock() = HybridLogicalClock::new(saved);
        }
        Ok(())
    }

    pub async fn record(&self, input: RecordInput) -> Result<Op, StoreError> {
        let hlc = self.clock().tick((self.deps.now)());
        self.store.save_clock(hlc).await?;
        let op = Op {
            id: (self.deps.new_id)(),
            hlc,
            node_id: self.node_id.clone(),
            actor_id: input.actor_id,
            org_id: input.org_id,
            entity: input.entity,
            entity_id: input.entity_id,
            kind: input.kind,
            fields: input.fields,
        };
        self.store.append(&op).await?;
        let stamp = Stamp {
            hlc: op.hlc,
            node_id: self.node_id.clone(),
        };
        match op.kind {
            OpKind::Delete => {
                self.store
                    .save_deleted_stamp(&op.entity, &op.entity_id, &stamp)
                    .await?
            }
            OpKind::Upsert => {
                for field in op.fields.keys() {
                    self.store
                        .save_field_stamp(&op.entity, &op.entity_id, field, &stamp)
                        .await?;
                }
            }
        }
        if let Some(hook) = &self.deps.on_local_op {
            hook(&op);
        }
        Ok(op)
    }

    /// Field-level last-writer-wins: a field applies only if its HLC beats the
    /// field's applied stamp and the row's tombstone. Returns whether anything
    /// was applied.
    pub async fn apply_remote(
        &self,
        op: &Op,
        projection: &dyn Projection,
    ) -> Result<bool, StoreError> {
        let current = self.clock().receive(op.hlc, (self.deps.now)());
        self.store.save_clock(current).await?;
        let state = self
            .store
            .load_row_state(&op.entity, &op.entity_id)
            .await?
            .unwrap_or_default();
        let stamp = Stamp {
            hlc: op.hlc,
            node_id: op.node_id.clone(),
        };
        let beats = |other: Option<&Stamp>| {
            other.is_none_or(|o| compare_hlc(&op.hlc, &o.hlc, &op.node_id, &o.node_id).is_gt())
        };
        if op.kind == OpKind::Delete {
            if !beats(state.deleted.as_ref()) {
                return Ok(false);
            }
            let outliving: Vec<(&String, &Stamp)> = state
                .fields
                .iter()
                .filter(|(_, s)| !beats(Some(s)))
                .collect();
            projection.remove(&op.entity, &op.entity_id).await?;
            self.store
                .save_deleted_stamp(&op.entity, &op.entity_id, &stamp)
                .await?;
            self.store.append(op).await?;
            if !outliving.is_empty() {
                // Fields written after this delete outlive it, as when the delete arrives first.
                let journal = self.store.list(None).await?;
                let mut values = Fields::new();
                for (field, s) in outliving {
                    let source = journal.iter().find(|o| {
                        o.kind == OpKind::Upsert
                            && o.entity == op.entity
                            && o.entity_id == op.entity_id
                            && o.node_id == s.node_id
                            && o.hlc == s.hlc
                            && o.fields.contains_key(field)
                    });
                    if let Some(value) = source.and_then(|o| o.fields.get(field)) {
                        values.insert(field.clone(), value.clone());
                    }
                }
                if !values.is_empty() {
                    projection
                        .upsert(&op.entity, &op.entity_id, &values)
                        .await?;
                }
            }
            return Ok(true);
        }
        let winning: Fields = op
            .fields
            .iter()
            .filter(|(field, _)| beats(state.fields.get(*field)) && beats(state.deleted.as_ref()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if winning.is_empty() {
            return Ok(false);
        }
        projection
            .upsert(&op.entity, &op.entity_id, &winning)
            .await?;
        for field in winning.keys() {
            self.store
                .save_field_stamp(&op.entity, &op.entity_id, field, &stamp)
                .await?;
        }
        self.store.append(op).await?;
        Ok(true)
    }
}

pub async fn replay(ops: &[Op], projection: &dyn Projection) -> Result<(), StoreError> {
    let mut sorted: Vec<&Op> = ops.iter().collect();
    sorted.sort_by(|a, b| compare_ops(a, b));
    for op in sorted {
        match op.kind {
            OpKind::Delete => projection.remove(&op.entity, &op.entity_id).await?,
            OpKind::Upsert => {
                projection
                    .upsert(&op.entity, &op.entity_id, &op.fields)
                    .await?
            }
        }
    }
    Ok(())
}
