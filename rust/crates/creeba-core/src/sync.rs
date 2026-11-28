use std::sync::{Arc, Mutex, MutexGuard};

use indexmap::IndexMap;
use tokio::sync::mpsc;

use crate::emitter::Emitter;
use crate::transport::{SyncTransport, TransportError, TransportEvent};
use crate::types::{Identity, Peer, PeerId, Status, WireFrame};
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum SyncEvent {
    Data { payload: Value, from: Option<Peer> },
    Peer(Peer),
    Peers(Vec<Peer>),
    Status(Status),
}

struct State {
    identity: Identity,
    peers: IndexMap<PeerId, Peer>,
    status: Status,
}

struct Inner {
    transport: Arc<dyn SyncTransport>,
    topic: String,
    state: Mutex<State>,
    events: Emitter<SyncEvent>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn peers(&self) -> Vec<Peer> {
        self.state().peers.values().cloned().collect()
    }

    fn on_event(&self, event: TransportEvent) {
        match event {
            TransportEvent::PeerOpen(peer) => {
                let hello = WireFrame::hello(&self.state().identity);
                self.transport.send(&peer, hello);
            }
            TransportEvent::PeerClose(peer) => {
                if self.state().peers.shift_remove(&peer).is_some() {
                    self.events.emit(SyncEvent::Peers(self.peers()));
                }
            }
            TransportEvent::Frame(peer_id, WireFrame::Hello { user_id, metadata }) => {
                let peer = Peer {
                    peer_id: peer_id.clone(),
                    user_id,
                    metadata,
                };
                let is_new = self.state().peers.insert(peer_id, peer.clone()).is_none();
                if is_new {
                    self.events.emit(SyncEvent::Peer(peer));
                }
                self.events.emit(SyncEvent::Peers(self.peers()));
            }
            TransportEvent::Frame(peer_id, WireFrame::Data { payload }) => {
                let from = self.state().peers.get(&peer_id).cloned();
                self.events.emit(SyncEvent::Data { payload, from });
            }
            TransportEvent::Error(_) => {}
        }
    }
}

#[derive(Clone)]
pub struct CreebaSync {
    inner: Arc<Inner>,
}

impl CreebaSync {
    pub fn new(
        transport: Arc<dyn SyncTransport>,
        identity: Identity,
        topic: impl Into<String>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                transport,
                topic: topic.into(),
                state: Mutex::new(State {
                    identity,
                    peers: IndexMap::new(),
                    status: Status::default(),
                }),
                events: Emitter::default(),
            }),
        }
    }

    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<SyncEvent> {
        self.inner.events.subscribe()
    }

    pub async fn start(&self) -> Result<String, TransportError> {
        let inner = self.inner.clone();
        let identity = inner.state().identity.clone();
        inner.transport.set_identity(&identity);
        let mut events = inner.transport.subscribe();
        let weak = Arc::downgrade(&inner);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                match weak.upgrade() {
                    Some(inner) => inner.on_event(event),
                    None => break,
                }
            }
        });
        let public_key = inner.transport.start().await?;
        let status = {
            let mut state = inner.state();
            state.status = Status {
                ready: true,
                public_key: Some(public_key.clone()),
            };
            state.status.clone()
        };
        inner.transport.join(&inner.topic);
        inner.events.emit(SyncEvent::Status(status));
        Ok(public_key)
    }

    pub fn broadcast(&self, payload: impl Into<Value>) {
        self.inner.transport.broadcast(WireFrame::data(payload));
    }

    pub fn send(&self, peer: &str, payload: impl Into<Value>) {
        self.inner.transport.send(peer, WireFrame::data(payload));
    }

    pub fn set_identity(&self, identity: Identity) {
        self.inner.state().identity = identity.clone();
        self.inner.transport.set_identity(&identity);
        self.inner.transport.broadcast(WireFrame::hello(&identity));
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.inner.peers()
    }

    pub fn status(&self) -> Status {
        self.inner.state().status.clone()
    }

    pub fn identity(&self) -> Identity {
        self.inner.state().identity.clone()
    }

    pub fn destroy(&self) {
        self.inner.transport.destroy();
        self.inner.events.clear();
    }
}
