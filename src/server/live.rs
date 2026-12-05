//! Long-lived connections: the live stream every open window holds and the tunnel
//! every paired computer holds. They sit idle for hours, so they have their own
//! bounded allowance instead of the places that ordinary requests need.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Long-lived connections one server holds at once.
const MAX_LIVE: usize = 2048;
/// Of those, the most one person's windows or one paired computer may hold.
const MAX_LIVE_PER_OWNER: usize = 64;

/// One of the places for connections that are serving a request.
pub(super) struct RequestPlace(pub(super) Arc<AtomicUsize>);

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

thread_local! {
    /// The place held by the connection this worker thread is serving.
    pub(super) static REQUEST_PLACE: RefCell<Option<RequestPlace>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub(super) struct LiveConns {
    total: AtomicUsize,
    owners: Mutex<HashMap<String, usize>>,
}

pub(super) struct LivePlace {
    conns: Arc<LiveConns>,
    owner: String,
}

impl LiveConns {
    pub(super) fn count(&self) -> usize {
        self.total.load(Ordering::SeqCst)
    }

    /// Moves this worker's connection from a request place to a long-lived one.
    /// `Err` carries the HTTP status and message to answer with.
    pub(super) fn take(self: &Arc<Self>, owner: String) -> Result<LivePlace, (u16, &'static str)> {
        {
            let mut owners = self.owners.lock().unwrap_or_else(|p| p.into_inner());
            if self.count() >= MAX_LIVE {
                return Err((503, "server busy — too many live connections"));
            }
            let held = owners.entry(owner.clone()).or_insert(0);
            if *held >= MAX_LIVE_PER_OWNER {
                return Err((429, "too many open windows — close some and try again"));
            }
            *held += 1;
            self.total.fetch_add(1, Ordering::SeqCst);
        }
        REQUEST_PLACE.with(|place| place.borrow_mut().take());
        Ok(LivePlace {
            conns: self.clone(),
            owner,
        })
    }
}

impl Drop for LivePlace {
    fn drop(&mut self) {
        let mut owners = self.conns.owners.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(held) = owners.get_mut(&self.owner) {
            *held -= 1;
            if *held == 0 {
                owners.remove(&self.owner);
            }
        }
        self.conns.total.fetch_sub(1, Ordering::SeqCst);
    }
}
