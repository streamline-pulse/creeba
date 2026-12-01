use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::emitter::Emitter;
use crate::transport::{SyncTransport, TransportError, TransportEvent};
use crate::types::{Identity, PeerId, WireFrame};

struct Member {
    transport: Weak<TransportInner>,
    topic: Option<String>,
}

struct Delivery {
    from: PeerId,
    to: PeerId,
    frame: WireFrame,
    due: Instant,
}

struct NetworkInner {
    members: Mutex<HashMap<PeerId, Member>>,
    latency: Duration,
    queue: OnceLock<mpsc::UnboundedSender<Delivery>>,
}

#[derive(Clone)]
pub struct MemoryNetwork {
    inner: Arc<NetworkInner>,
}

impl Default for MemoryNetwork {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryNetwork {
    pub fn new() -> Self {
        Self::with_latency(Duration::ZERO)
    }

    pub fn with_latency(latency: Duration) -> Self {
        Self {
            inner: Arc::new(NetworkInner {
                members: Mutex::new(HashMap::new()),
                latency,
                queue: OnceLock::new(),
            }),
        }
    }

    pub fn transport(&self, peer_id: impl Into<PeerId>) -> MemoryTransport {
        let id = peer_id.into();
        let inner = Arc::new(TransportInner {
            id: id.clone(),
            network: Arc::downgrade(&self.inner),
            connected: Mutex::new(HashSet::new()),
            destroyed: AtomicBool::new(false),
            events: Emitter::default(),
        });
        self.inner.members().insert(
            id,
            Member {
                transport: Arc::downgrade(&inner),
                topic: None,
            },
        );
        MemoryTransport { inner }
    }

    pub fn partition(&self, a: &str, b: &str) {
        if let Some(t) = self.inner.transport_of(a) {
            t.close(b);
        }
        if let Some(t) = self.inner.transport_of(b) {
            t.close(a);
        }
    }

    pub fn heal(&self, a: &str, b: &str) {
        let (Some(ta), Some(tb)) = (self.inner.transport_of(a), self.inner.transport_of(b)) else {
            return;
        };
        ta.link(b);
        tb.link(a);
        ta.announce(b);
        tb.announce(a);
    }
}

impl NetworkInner {
    fn members(&self) -> MutexGuard<'_, HashMap<PeerId, Member>> {
        self.members.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn transport_of(&self, peer: &str) -> Option<Arc<TransportInner>> {
        self.members().get(peer).and_then(|m| m.transport.upgrade())
    }

    fn roommates(&self, peer: &str) -> Vec<Arc<TransportInner>> {
        let members = self.members();
        let Some(topic) = members.get(peer).and_then(|m| m.topic.clone()) else {
            return vec![];
        };
        let mut ids: Vec<&PeerId> = members
            .iter()
            .filter(|(id, m)| id.as_str() != peer && m.topic.as_deref() == Some(topic.as_str()))
            .map(|(id, _)| id)
            .collect();
        ids.sort();
        ids.into_iter()
            .filter_map(|id| members.get(id).and_then(|m| m.transport.upgrade()))
            .collect()
    }

    fn join(&self, peer: &str, topic: &str) {
        let moving = self
            .members()
            .get(peer)
            .is_some_and(|m| m.topic.as_deref().is_some_and(|t| t != topic));
        if moving {
            if let Some(me) = self.transport_of(peer) {
                for other in self.roommates(peer) {
                    other.close(peer);
                    me.close(&other.id);
                }
            }
        }
        match self.members().get_mut(peer) {
            Some(member) => member.topic = Some(topic.to_string()),
            None => return,
        }
        let Some(me) = self.transport_of(peer) else {
            return;
        };
        let others = self.roommates(peer);
        for other in &others {
            other.link(peer);
            me.link(&other.id);
        }
        for other in &others {
            other.announce(peer);
            me.announce(&other.id);
        }
    }

    fn leave(&self, peer: &str) {
        for other in self.roommates(peer) {
            other.close(peer);
        }
        self.members().remove(peer);
    }

    fn queue(self: &Arc<Self>) -> &mpsc::UnboundedSender<Delivery> {
        self.queue.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Delivery>();
            let network = Arc::downgrade(self);
            tokio::spawn(async move {
                while let Some(delivery) = rx.recv().await {
                    tokio::time::sleep_until(delivery.due).await;
                    tokio::task::yield_now().await;
                    let Some(network) = network.upgrade() else {
                        break;
                    };
                    if let Some(target) = network.transport_of(&delivery.to) {
                        if target.connected_to(&delivery.from) {
                            target.receive(&delivery.from, delivery.frame);
                        }
                    }
                }
            });
            tx
        })
    }

    fn deliver(self: &Arc<Self>, from: &str, to: &str, frame: WireFrame) {
        let _ = self.queue().send(Delivery {
            from: from.to_string(),
            to: to.to_string(),
            frame,
            due: Instant::now() + self.latency,
        });
    }
}

struct TransportInner {
    id: PeerId,
    network: Weak<NetworkInner>,
    connected: Mutex<HashSet<PeerId>>,
    destroyed: AtomicBool,
    events: Emitter<TransportEvent>,
}

impl TransportInner {
    fn connected(&self) -> MutexGuard<'_, HashSet<PeerId>> {
        self.connected.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }

    fn connected_to(&self, peer: &str) -> bool {
        self.connected().contains(peer)
    }

    fn link(&self, peer: &str) {
        if !self.destroyed() {
            self.connected().insert(peer.to_string());
        }
    }

    fn announce(&self, peer: &str) {
        if !self.destroyed() && self.connected_to(peer) {
            self.events.emit(TransportEvent::PeerOpen(peer.to_string()));
        }
    }

    fn close(&self, peer: &str) {
        if self.connected().remove(peer) {
            self.events
                .emit(TransportEvent::PeerClose(peer.to_string()));
        }
    }

    fn receive(&self, from: &str, frame: WireFrame) {
        if !self.destroyed() {
            self.events
                .emit(TransportEvent::Frame(from.to_string(), frame));
        }
    }
}

#[derive(Clone)]
pub struct MemoryTransport {
    inner: Arc<TransportInner>,
}

impl MemoryTransport {
    pub fn id(&self) -> &str {
        &self.inner.id
    }
}

#[async_trait]
impl SyncTransport for MemoryTransport {
    async fn start(&self) -> Result<String, TransportError> {
        Ok(self.inner.id.clone())
    }

    fn join(&self, topic: &str) {
        if self.inner.destroyed() {
            return;
        }
        if let Some(network) = self.inner.network.upgrade() {
            network.join(&self.inner.id, topic);
        }
    }

    fn set_identity(&self, _identity: &Identity) {}

    fn send(&self, peer: &str, frame: WireFrame) {
        if self.inner.destroyed() {
            return;
        }
        if let Some(network) = self.inner.network.upgrade() {
            network.deliver(&self.inner.id, peer, frame);
        }
    }

    fn broadcast(&self, frame: WireFrame) {
        let mut peers: Vec<PeerId> = self.inner.connected().iter().cloned().collect();
        peers.sort();
        for peer in peers {
            self.send(&peer, frame.clone());
        }
    }

    fn destroy(&self) {
        self.inner.destroyed.store(true, Ordering::SeqCst);
        self.inner.connected().clear();
        if let Some(network) = self.inner.network.upgrade() {
            network.leave(&self.inner.id);
        }
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<TransportEvent> {
        self.inner.events.subscribe()
    }
}
