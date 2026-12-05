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
pub(super) struct RequestPlace {
    /// Requests being served by this server.
    pub(super) active: Arc<AtomicUsize>,
    /// This server's long-lived connections, for a request that turns into one.
    pub(super) live: Arc<LiveConns>,
}

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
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

    fn claim(self: &Arc<Self>, owner: String) -> Result<LivePlace, (u16, &'static str)> {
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
        Ok(LivePlace {
            conns: self.clone(),
            owner,
        })
    }
}

/// Moves the connection this worker is serving from a request place to a
/// long-lived one. A thread that serves no accepted connection holds no request
/// place, so there is nothing to count. `Err` carries the HTTP status and message.
pub(super) fn take(owner: String) -> Result<Option<LivePlace>, (u16, &'static str)> {
    let live = REQUEST_PLACE.with(|place| place.borrow().as_ref().map(|r| r.live.clone()));
    let Some(live) = live else {
        return Ok(None);
    };
    let place = live.claim(owner)?;
    REQUEST_PLACE.with(|place| place.borrow_mut().take());
    Ok(Some(place))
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
