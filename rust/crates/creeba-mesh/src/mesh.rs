use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use creeba_core::{CreebaSync, Identity, Map, Peer, SyncEvent, Value};
use creeba_oplog::{Hlc, Op, StoreError};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tokio::task::JoinHandle;

use crate::certs::SignedMembership;
use crate::crypto::{Ed25519, NodeCrypto};
use crate::trust::{
    advance, is_missing_from, may_accept, may_serve, unix_seconds, vector_from, Anchors, Clock,
    OrgIds, PeerTrust, Refusal, TrustResult, TrustedPeer, VersionVector,
};

pub const MEMBERSHIPS_KEY: &str = "memberships";
pub const DEFAULT_MAX_BATCH_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum MeshMsg {
    Ops {
        ops: Vec<Op>,
    },
    Pull {
        #[serde(rename = "sinceHlc", default)]
        since_hlc: Option<Hlc>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        have: Option<VersionVector>,
    },
}

impl MeshMsg {
    pub fn to_value(&self) -> Value {
        Value::from_serialize(self).expect("a mesh message always serializes")
    }
}

/// Splits ops into consecutive batches whose serialized size stays under
/// `max`, measured like the TypeScript peers (UTF-16 length of the JSON). An
/// op larger than `max` still travels, alone in its batch.
pub fn batch_by_size<T: Serialize + Clone>(ops: &[T], max: usize) -> Vec<Vec<T>> {
    let mut batches = vec![];
    let mut current: Vec<T> = vec![];
    let mut size = 0;
    for op in ops {
        let bytes = serde_json::to_string(op)
            .map(|s| s.encode_utf16().count())
            .unwrap_or_default()
            + 1;
        if !current.is_empty() && size + bytes > max {
            batches.push(std::mem::take(&mut current));
            size = 0;
        }
        current.push(op.clone());
        size += bytes;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

pub trait MeshPeerSync: Send + Sync {
    fn send(&self, peer: &str, msg: &MeshMsg);
    fn peers(&self) -> Vec<Peer>;
    fn set_identity(&self, identity: Identity);
}

impl MeshPeerSync for CreebaSync {
    fn send(&self, peer: &str, msg: &MeshMsg) {
        CreebaSync::send(self, peer, msg.to_value());
    }

    fn peers(&self) -> Vec<Peer> {
        CreebaSync::peers(self)
    }

    fn set_identity(&self, identity: Identity) {
        CreebaSync::set_identity(self, identity);
    }
}

/// The journal seen from the mesh. `apply` returns `false` for an op stale
/// under LWW, and an error for an op not applicable yet (a missing
/// dependency), which is retried in a later pass.
#[async_trait]
pub trait MeshJournal: Send + Sync {
    async fn ready(&self) {}
    async fn list(&self, since: Option<Hlc>) -> Result<Vec<Op>, StoreError>;
    async fn apply(&self, op: &Op) -> Result<bool, StoreError>;
}

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

pub struct MeshOptions {
    pub sync: Arc<dyn MeshPeerSync>,
    pub journal: Arc<dyn MeshJournal>,
    pub anchors: Anchors,
    pub my_org_ids: OrgIds,
    pub is_super_peer: bool,
    pub crypto: Arc<dyn NodeCrypto>,
    pub catch_up_interval: Option<Duration>,
    pub pull_window: Duration,
    pub apply_passes: usize,
    pub max_batch_bytes: usize,
    pub now: Clock,
    pub log: Log,
}

impl MeshOptions {
    pub fn new(
        sync: Arc<dyn MeshPeerSync>,
        journal: Arc<dyn MeshJournal>,
        anchors: Anchors,
        my_org_ids: OrgIds,
    ) -> Self {
        Self {
            sync,
            journal,
            anchors,
            my_org_ids,
            is_super_peer: false,
            crypto: Arc::new(Ed25519),
            catch_up_interval: Some(Duration::from_secs(20)),
            pull_window: Duration::from_secs(4),
            apply_passes: 5,
            max_batch_bytes: DEFAULT_MAX_BATCH_BYTES,
            now: Arc::new(unix_seconds),
            log: Arc::new(|_| {}),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshStatus {
    pub trusted_peers: usize,
    pub last_sync_at: Option<i64>,
    pub syncing: bool,
}

struct Inner {
    sync: Arc<dyn MeshPeerSync>,
    journal: Arc<dyn MeshJournal>,
    my_org_ids: OrgIds,
    is_super_peer: bool,
    catch_up_interval: Option<Duration>,
    pull_window: Duration,
    apply_passes: usize,
    max_batch_bytes: usize,
    log: Log,
    trust: Mutex<PeerTrust>,
    have: Mutex<VersionVector>,
    have_loaded: OnceCell<()>,
    last_sync_at: Mutex<Option<i64>>,
    pulling: AtomicBool,
    evaluating: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    catch_up: Mutex<Option<JoinHandle<()>>>,
    window: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn short(peer: &str) -> String {
    format!("{}…", peer.chars().take(12).collect::<String>())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

impl Inner {
    async fn load_have(&self) {
        self.have_loaded
            .get_or_init(|| async {
                self.journal.ready().await;
                if let Ok(ops) = self.journal.list(None).await {
                    *lock(&self.have) = vector_from(&ops);
                }
            })
            .await;
    }

    fn pull_msg(&self) -> MeshMsg {
        MeshMsg::Pull {
            since_hlc: None,
            have: Some(lock(&self.have).clone()),
        }
    }

    fn broadcast_op(&self, op: &Op, except: Option<&str>) {
        let peers = lock(&self.trust).peers();
        for peer in peers {
            if Some(peer.peer_id.as_str()) != except && may_serve(op, &peer) {
                self.sync.send(
                    &peer.peer_id,
                    &MeshMsg::Ops {
                        ops: vec![op.clone()],
                    },
                );
            }
        }
    }

    fn evaluation_lock(&self, peer: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.evaluating)
            .entry(peer.to_string())
            .or_default()
            .clone()
    }

    async fn evaluate_peer(&self, peer: &Peer) {
        let memberships: Vec<SignedMembership> = peer
            .metadata
            .as_ref()
            .and_then(|m| m.get(MEMBERSHIPS_KEY))
            .and_then(|v| v.deserialize().ok())
            .unwrap_or_default();
        let (result, known) = {
            let mut trust = lock(&self.trust);
            let known = trust.has(&peer.peer_id);
            (trust.evaluate(&peer.peer_id, &memberships), known)
        };
        match result {
            TrustResult::Refused(reason) => {
                if !memberships.is_empty() && !known {
                    let reason = match reason {
                        Refusal::NoMembership => "no-membership".to_string(),
                        Refusal::Rejected(r) => serde_json::to_value(r)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            .unwrap_or_default(),
                    };
                    (self.log)(&format!("peer refused {} — {reason}", short(&peer.peer_id)));
                }
            }
            TrustResult::Trusted {
                peer: trusted,
                grew,
            } => {
                if !grew {
                    return;
                }
                (self.log)(&format!(
                    "peer trusted {} (user={}, orgs={})",
                    short(&trusted.peer_id),
                    trusted.user_id,
                    trusted.org_ids.len()
                ));
                self.load_have().await;
                self.sync.send(&peer.peer_id, &self.pull_msg());
            }
        }
    }

    async fn apply_ops(&self, ops: Vec<Op>, from: &TrustedPeer) -> Vec<Op> {
        let my_org_ids = (self.my_org_ids)();
        let mut pending: Vec<Op> = ops
            .into_iter()
            .filter(|op| may_accept(op, &my_org_ids, self.is_super_peer) && may_serve(op, from))
            .collect();
        let mut applied = vec![];
        for _ in 0..self.apply_passes {
            if pending.is_empty() {
                break;
            }
            let mut failed = vec![];
            for op in &pending {
                match self.journal.apply(op).await {
                    Ok(true) => {
                        applied.push(op.clone());
                        advance(&mut lock(&self.have), op);
                    }
                    Ok(false) => advance(&mut lock(&self.have), op),
                    Err(_) => failed.push(op.clone()),
                }
            }
            if failed.len() == pending.len() {
                for op in &failed {
                    (self.log)(&format!(
                        "op not applicable (missing dependency?): {}",
                        op.entity
                    ));
                }
                break;
            }
            pending = failed;
        }
        applied
    }
}

/// Trust evaluation, org scoping, catch-up and multi-hop gossip over a
/// `MeshPeerSync`. Feed it the core's events with `handle`.
#[derive(Clone)]
pub struct MeshSync {
    inner: Arc<Inner>,
}

impl MeshSync {
    pub fn new(options: MeshOptions) -> Self {
        let trust = PeerTrust::new(
            options.anchors,
            options.my_org_ids.clone(),
            options.is_super_peer,
            options.crypto,
            options.now,
        );
        Self {
            inner: Arc::new(Inner {
                sync: options.sync,
                journal: options.journal,
                my_org_ids: options.my_org_ids,
                is_super_peer: options.is_super_peer,
                catch_up_interval: options.catch_up_interval,
                pull_window: options.pull_window,
                apply_passes: options.apply_passes,
                max_batch_bytes: options.max_batch_bytes,
                log: options.log,
                trust: Mutex::new(trust),
                have: Mutex::new(VersionVector::new()),
                have_loaded: OnceCell::new(),
                last_sync_at: Mutex::new(None),
                pulling: AtomicBool::new(false),
                evaluating: Mutex::new(HashMap::new()),
                catch_up: Mutex::new(None),
                window: Mutex::new(None),
            }),
        }
    }

    pub fn start(&self) {
        let inner = self.inner.clone();
        tokio::spawn(async move { inner.load_have().await });
        let Some(every) = self.inner.catch_up_interval else {
            return;
        };
        self.stop();
        let mesh = self.clone();
        *lock(&self.inner.catch_up) = Some(tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            ticks.tick().await;
            loop {
                ticks.tick().await;
                mesh.pull_from_peers();
            }
        }));
    }

    pub fn stop(&self) {
        if let Some(task) = lock(&self.inner.catch_up).take() {
            task.abort();
        }
        if let Some(task) = lock(&self.inner.window).take() {
            task.abort();
        }
    }

    /// Publishes our certificates and re-evaluates the peers already known:
    /// our anchors may now let us trust someone refused a moment ago, and the
    /// peers that refused us will now answer a new pull.
    pub async fn announce(&self, memberships: &[SignedMembership], user_id: Option<&str>) {
        let user_id = user_id
            .map(str::to_string)
            .or_else(|| memberships.first().map(|m| m.cert.user_id.clone()))
            .unwrap_or_default();
        let mut metadata = Map::new();
        metadata.insert(
            MEMBERSHIPS_KEY.into(),
            Value::from_serialize(&memberships).unwrap_or_default(),
        );
        self.inner
            .sync
            .set_identity(Identity::new(user_id).with_metadata(metadata));
        self.reevaluate_known_peers().await;
        self.pull_from_peers();
    }

    pub async fn reevaluate_known_peers(&self) {
        let peers = self.inner.sync.peers();
        self.on_peers(&peers).await;
    }

    pub async fn on_peers(&self, peers: &[Peer]) {
        {
            let mut trust = lock(&self.inner.trust);
            for known in trust.peers() {
                if !peers.iter().any(|p| p.peer_id == known.peer_id) {
                    trust.forget(&known.peer_id);
                }
            }
        }
        lock(&self.inner.evaluating).retain(|id, _| peers.iter().any(|p| &p.peer_id == id));
        for peer in peers {
            self.on_peer(peer).await;
        }
    }

    pub async fn on_peer(&self, peer: &Peer) {
        let gate = self.inner.evaluation_lock(&peer.peer_id);
        let _held = gate.lock().await;
        self.inner.evaluate_peer(peer).await;
    }

    /// Returns `false` for a message that is not for the mesh.
    pub async fn on_data(&self, msg: &Value, from: &Peer) -> bool {
        let kind = msg.get("t").and_then(Value::as_str);
        if !matches!(kind, Some("ops" | "pull")) {
            return false;
        }
        let mut peer = lock(&self.inner.trust).get(&from.peer_id).cloned();
        if peer.is_none() {
            let gate = self.inner.evaluation_lock(&from.peer_id);
            drop(gate.lock().await);
            peer = lock(&self.inner.trust).get(&from.peer_id).cloned();
        }
        let Some(peer) = peer else {
            return true;
        };
        let Ok(msg) = msg.deserialize::<MeshMsg>() else {
            return true;
        };
        self.inner.journal.ready().await;
        match msg {
            MeshMsg::Pull { since_hlc, have } => {
                let Ok(all) = self.inner.journal.list(since_hlc).await else {
                    return true;
                };
                let ops: Vec<Op> = all
                    .into_iter()
                    .filter(|op| may_serve(op, &peer) && is_missing_from(op, have.as_ref()))
                    .collect();
                for batch in batch_by_size(&ops, self.inner.max_batch_bytes) {
                    self.inner
                        .sync
                        .send(&from.peer_id, &MeshMsg::Ops { ops: batch });
                }
            }
            MeshMsg::Ops { ops } => {
                let total = ops.len();
                let applied = self.inner.apply_ops(ops, &peer).await;
                if !applied.is_empty() {
                    *lock(&self.inner.last_sync_at) = Some(now_ms());
                    self.inner.pulling.store(false, Ordering::SeqCst);
                    (self.inner.log)(&format!(
                        "{}/{total} op(s) applied from {}",
                        applied.len(),
                        short(&from.peer_id)
                    ));
                    for op in &applied {
                        self.inner.broadcast_op(op, Some(&from.peer_id));
                    }
                }
            }
        }
        true
    }

    /// Feeds one event of the core. Returns `false` for data that is not for
    /// the mesh, so the application can handle it.
    pub async fn handle(&self, event: &SyncEvent) -> bool {
        match event {
            SyncEvent::Peer(peer) => {
                self.on_peer(peer).await;
                true
            }
            SyncEvent::Peers(peers) => {
                self.on_peers(peers).await;
                true
            }
            SyncEvent::Data {
                payload,
                from: Some(from),
            } => self.on_data(payload, from).await,
            SyncEvent::Data { from: None, .. } => false,
            SyncEvent::Status(_) => true,
        }
    }

    pub fn on_local_op(&self, op: &Op) {
        advance(&mut lock(&self.inner.have), op);
        self.inner.broadcast_op(op, None);
    }

    pub fn pull_now(&self) -> (bool, usize) {
        let peers = lock(&self.inner.trust).len();
        self.pull_from_peers();
        (peers > 0, peers)
    }

    fn pull_from_peers(&self) {
        let peers = lock(&self.inner.trust).peers();
        if peers.is_empty() {
            return;
        }
        self.inner.pulling.store(true, Ordering::SeqCst);
        let inner = self.inner.clone();
        let window = self.inner.pull_window;
        let previous = lock(&self.inner.window).replace(tokio::spawn(async move {
            tokio::time::sleep(window).await;
            inner.pulling.store(false, Ordering::SeqCst);
        }));
        if let Some(previous) = previous {
            previous.abort();
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            inner.load_have().await;
            let msg = inner.pull_msg();
            for peer in peers {
                inner.sync.send(&peer.peer_id, &msg);
            }
        });
    }

    pub fn peers(&self) -> Vec<TrustedPeer> {
        lock(&self.inner.trust).peers()
    }

    pub fn peer(&self, peer_id: &str) -> Option<TrustedPeer> {
        lock(&self.inner.trust).get(peer_id).cloned()
    }

    pub fn status(&self) -> MeshStatus {
        MeshStatus {
            trusted_peers: lock(&self.inner.trust).len(),
            last_sync_at: *lock(&self.inner.last_sync_at),
            syncing: self.inner.pulling.load(Ordering::SeqCst),
        }
    }

    pub fn version(&self) -> VersionVector {
        lock(&self.inner.have).clone()
    }
}
