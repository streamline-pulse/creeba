use std::collections::HashSet;

use indexmap::IndexMap;

use crate::{compare_ops, Hlc, Op, OpKind};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompactResult {
    pub keep: Vec<Op>,
    pub drop: Vec<Op>,
}

fn is_before(a: &Hlc, b: &Hlc) -> bool {
    (a.wall, a.counter) < (b.wall, b.counter)
}

/// Splits the journal into what must be kept and what can be dropped:
/// replaying `keep` yields exactly the state of replaying everything. Ops at
/// or after `before` are always kept.
pub fn compact(ops: &[Op], before: Option<Hlc>) -> CompactResult {
    let mut sorted: Vec<&Op> = ops.iter().collect();
    sorted.sort_by(|a, b| compare_ops(a, b));

    let mut rows: IndexMap<(&str, &str), Vec<usize>> = IndexMap::new();
    for (i, op) in sorted.iter().enumerate() {
        rows.entry((op.entity.as_str(), op.entity_id.as_str()))
            .or_default()
            .push(i);
    }

    let mut keep: HashSet<usize> = HashSet::new();
    for indexes in rows.values() {
        let last_delete = indexes
            .iter()
            .rev()
            .find(|&&i| sorted[i].kind == OpKind::Delete)
            .copied();
        if let Some(d) = last_delete {
            keep.insert(d);
        }
        let mut winners: IndexMap<&str, usize> = IndexMap::new();
        for &i in indexes {
            let live = last_delete.is_none_or(|d| compare_ops(sorted[i], sorted[d]).is_gt());
            if live && sorted[i].kind == OpKind::Upsert {
                for field in sorted[i].fields.keys() {
                    winners.insert(field.as_str(), i);
                }
            }
        }
        keep.extend(winners.values().copied());
    }

    let mut result = CompactResult::default();
    for (i, op) in sorted.into_iter().enumerate() {
        let recent = before.is_some_and(|b| !is_before(&op.hlc, &b));
        if recent || keep.contains(&i) {
            result.keep.push(op.clone());
        } else {
            result.drop.push(op.clone());
        }
    }
    result
}
