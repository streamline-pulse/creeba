use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use async_trait::async_trait;
use indexmap::IndexMap;
use tokio::sync::mpsc;

use crate::emitter::Emitter;
use crate::transport::{SyncTransport, TransportError, TransportEvent};
use crate::types::{Identity, PeerId, WireFrame};

#[derive(Default)]
struct State {
    transports: Vec<Arc<dyn SyncTransport>>,
    routes: IndexMap<PeerId, Vec<usize>>,
    topic: Option<String>,
    identity: Option<Identity>,
}

struct Inner {
    state: Mutex<State>,
    started: AtomicBool,
    destroyed: AtomicBool,
    events: Emitter<TransportEvent>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn on_child(&self, index: usize, event: TransportEvent) {
        match event {
            TransportEvent::PeerOpen(peer) => {
                let first = {
                    let mut state = self.state();
                    let route = state.routes.entry(peer.clone()).or_default();
                    let first = route.is_empty();
                    if !route.contains(&index) {
                        route.push(index);
                    }
                    first
                };
                if first {
                    self.events.emit(TransportEvent::PeerOpen(peer));
                }
            }
            TransportEvent::PeerClose(peer) => {
                let last = {
                    let mut state = self.state();
                    let Some(route) = state.routes.get_mut(&peer) else {
                        return;
                    };
                    route.retain(|i| *i != index);
                    let last = route.is_empty();
                    if last {
                        state.routes.shift_remove(&peer);
                    }
                    last
                };
                if last {
                    self.events.emit(TransportEvent::PeerClose(peer));
                }
            }
            other => self.events.emit(other),
        }
    }
}

#[derive(Clone)]
pub struct CompositeTransport {
    inner: Arc<Inner>,
}

fn forward(inner: Weak<Inner>, index: usize, mut events: mpsc::UnboundedReceiver<TransportEvent>) {
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            match inner.upgrade() {
                Some(inner) => inner.on_child(index, event),
                None => break,
            }
        }
    });
}

impl CompositeTransport {
    pub fn new(transports: Vec<Arc<dyn SyncTransport>>) -> Result<Self, TransportError> {
        if transports.is_empty() {
            return Err(TransportError(
                "a composite transport needs at least one transport".into(),
            ));
        }
        let composite = Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State::default()),
                started: AtomicBool::new(false),
                destroyed: AtomicBool::new(false),
                events: Emitter::default(),
            }),
        };
        for transport in transports {
            composite.attach(transport);
        }
        Ok(composite)
    }

    fn attach(&self, transport: Arc<dyn SyncTransport>) -> usize {
        let events = transport.subscribe();
        let index = {
            let mut state = self.inner.state();
            state.transports.push(transport);
            state.transports.len() - 1
        };
        forward(Arc::downgrade(&self.inner), index, events);
        index
    }

    pub fn add_transport(&self, transport: Arc<dyn SyncTransport>) {
        if self.inner.destroyed.load(Ordering::SeqCst) {
            return;
        }
        self.attach(transport.clone());
        if !self.inner.started.load(Ordering::SeqCst) {
            return;
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            match transport.start().await {
                Ok(_) => {
                    let (identity, topic) = {
                        let state = inner.state();
                        (state.identity.clone(), state.topic.clone())
                    };
                    if let Some(identity) = identity {
                        transport.set_identity(&identity);
                    }
                    if let Some(topic) = topic {
                        transport.join(&topic);
                    }
                }
                Err(e) => inner.events.emit(TransportEvent::Error(e.0)),
            }
        });
    }

    fn transports(&self) -> Vec<Arc<dyn SyncTransport>> {
        self.inner.state().transports.clone()
    }
}

#[async_trait]
impl SyncTransport for CompositeTransport {
    async fn start(&self) -> Result<String, TransportError> {
        let mut first = None;
        for transport in self.transports() {
            match transport.start().await {
                Ok(id) if !id.is_empty() => {
                    first.get_or_insert(id);
                }
                Ok(_) => {}
                Err(e) => self.inner.events.emit(TransportEvent::Error(e.0)),
            }
        }
        let id = first.ok_or_else(|| TransportError("no transport could start".into()))?;
        self.inner.started.store(true, Ordering::SeqCst);
        Ok(id)
    }

    fn join(&self, topic: &str) {
        self.inner.state().topic = Some(topic.to_string());
        for transport in self.transports() {
            transport.join(topic);
        }
    }

    fn set_identity(&self, identity: &Identity) {
        self.inner.state().identity = Some(identity.clone());
        for transport in self.transports() {
            transport.set_identity(identity);
        }
    }

    fn send(&self, peer: &str, frame: WireFrame) {
        let transport = {
            let state = self.inner.state();
            state
                .routes
                .get(peer)
                .and_then(|route| route.first())
                .and_then(|i| state.transports.get(*i).cloned())
        };
        if let Some(transport) = transport {
            transport.send(peer, frame);
        }
    }

    fn broadcast(&self, frame: WireFrame) {
        let peers: Vec<PeerId> = self.inner.state().routes.keys().cloned().collect();
        for peer in peers {
            self.send(&peer, frame.clone());
        }
    }

    fn destroy(&self) {
        self.inner.destroyed.store(true, Ordering::SeqCst);
        for transport in self.transports() {
            transport.destroy();
        }
        self.inner.state().routes.clear();
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<TransportEvent> {
        self.inner.events.subscribe()
    }
}
