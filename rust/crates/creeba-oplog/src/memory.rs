use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use indexmap::IndexMap;

use crate::{compare_ops, Fields, Hlc, Op, OpStore, Projection, RowState, Stamp, StoreError};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub struct MemoryOpStore {
    ops: Mutex<Vec<Op>>,
    clock: Mutex<Option<Hlc>>,
    rows: Mutex<HashMap<(String, String), RowState>>,
}

impl MemoryOpStore {
    pub fn len(&self) -> usize {
        lock(&self.ops).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn with_row<R>(&self, entity: &str, entity_id: &str, f: impl FnOnce(&mut RowState) -> R) -> R {
        let mut rows = lock(&self.rows);
        f(rows
            .entry((entity.to_string(), entity_id.to_string()))
            .or_default())
    }
}

#[async_trait]
impl OpStore for MemoryOpStore {
    async fn append(&self, op: &Op) -> Result<(), StoreError> {
        lock(&self.ops).push(op.clone());
        Ok(())
    }

    async fn list(&self, since: Option<Hlc>) -> Result<Vec<Op>, StoreError> {
        let mut ops = lock(&self.ops).clone();
        ops.sort_by(compare_ops);
        if let Some(since) = since {
            ops.retain(|op| (op.hlc.wall, op.hlc.counter) > (since.wall, since.counter));
        }
        Ok(ops)
    }

    async fn load_clock(&self) -> Result<Option<Hlc>, StoreError> {
        Ok(*lock(&self.clock))
    }

    async fn save_clock(&self, hlc: Hlc) -> Result<(), StoreError> {
        *lock(&self.clock) = Some(hlc);
        Ok(())
    }

    async fn load_row_state(
        &self,
        entity: &str,
        entity_id: &str,
    ) -> Result<Option<RowState>, StoreError> {
        Ok(lock(&self.rows)
            .get(&(entity.to_string(), entity_id.to_string()))
            .cloned())
    }

    async fn save_field_stamp(
        &self,
        entity: &str,
        entity_id: &str,
        field: &str,
        stamp: &Stamp,
    ) -> Result<(), StoreError> {
        self.with_row(entity, entity_id, |row| {
            row.fields.insert(field.to_string(), stamp.clone())
        });
        Ok(())
    }

    async fn save_deleted_stamp(
        &self,
        entity: &str,
        entity_id: &str,
        stamp: &Stamp,
    ) -> Result<(), StoreError> {
        self.with_row(entity, entity_id, |row| row.deleted = Some(stamp.clone()));
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryProjection {
    tables: Mutex<HashMap<String, IndexMap<String, Fields>>>,
}

impl MemoryProjection {
    pub fn rows(&self, entity: &str) -> IndexMap<String, Fields> {
        lock(&self.tables).get(entity).cloned().unwrap_or_default()
    }

    pub fn row(&self, entity: &str, entity_id: &str) -> Option<Fields> {
        lock(&self.tables)
            .get(entity)
            .and_then(|rows| rows.get(entity_id).cloned())
    }

    pub fn upsert_now(&self, entity: &str, entity_id: &str, fields: &Fields) {
        let mut tables = lock(&self.tables);
        let row = tables
            .entry(entity.to_string())
            .or_default()
            .entry(entity_id.to_string())
            .or_default();
        for (k, v) in fields {
            row.insert(k.clone(), v.clone());
        }
    }

    pub fn remove_now(&self, entity: &str, entity_id: &str) {
        if let Some(rows) = lock(&self.tables).get_mut(entity) {
            rows.shift_remove(entity_id);
        }
    }
}

#[async_trait]
impl Projection for MemoryProjection {
    async fn upsert(
        &self,
        entity: &str,
        entity_id: &str,
        fields: &Fields,
    ) -> Result<(), StoreError> {
        self.upsert_now(entity, entity_id, fields);
        Ok(())
    }

    async fn remove(&self, entity: &str, entity_id: &str) -> Result<(), StoreError> {
        self.remove_now(entity, entity_id);
        Ok(())
    }
}
