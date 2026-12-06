//! Long-lived connections: the live stream every open window holds and the tunnel
//! every paired computer holds. They sit idle for hours, so they have their own
//! bounded allowance instead of the places that ordinary requests need.

use std::cell::RefCell;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Long-lived connections one server holds at once.
const MAX_LIVE: usize = 2048;
/// Of those, the most one person's windows or one paired computer may hold.
const MAX_LIVE_PER_OWNER: usize = 64;
/// Of the request places, the most one public address may hold at once, so one
/// slow client cannot take them all. Private and loopback peers are not counted:
/// behind a reverse proxy every visitor arrives from the proxy's address.
const MAX_REQUEST_PLACES_PER_IP: usize = 32;

/// One of the places for connections that are serving a request.
pub(super) struct RequestPlace {
    /// Requests being served by this server.
    pub(super) active: Arc<AtomicUsize>,
    /// This server's long-lived connections, for a request that turns into one.
    pub(super) live: Arc<LiveConns>,
    /// The public address this place is counted against, if any.
    pub(super) ip: Option<IpAddr>,
}

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
        if let Some(ip) = self.ip {
            let mut by_ip = self.live.by_ip.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(held) = by_ip.get_mut(&ip) {
                *held -= 1;
                if *held == 0 {
                    by_ip.remove(&ip);
                }
            }
        }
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
    by_ip: Mutex<HashMap<IpAddr, usize>>,
}

pub(super) struct LivePlace {
    conns: Arc<LiveConns>,
    owner: String,
}

impl LiveConns {
    pub(super) fn count(&self) -> usize {
        self.total.load(Ordering::SeqCst)
    }

    /// Counts a new request place against a public peer address; `None` when that
    /// address already holds its share. Other addresses are not counted (`Some(None)`).
    pub(super) fn claim_ip(&self, peer: Option<IpAddr>) -> Option<Option<IpAddr>> {
        let Some(ip) = peer.filter(|ip| matches!(crate::tripwire::classify_ip(*ip), crate::tripwire::AddrClass::Public)) else {
            return Some(None);
        };
        let mut by_ip = self.by_ip.lock().unwrap_or_else(|p| p.into_inner());
        let held = by_ip.entry(ip).or_insert(0);
        if *held >= MAX_REQUEST_PLACES_PER_IP {
            return None;
        }
        *held += 1;
        Some(Some(ip))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_public_address_cannot_take_every_request_place() {
        let live = Arc::<LiveConns>::default();
        let active = Arc::new(AtomicUsize::new(0));
        let attacker: IpAddr = "203.0.113.9".parse().unwrap();
        let mut held = Vec::new();
        for _ in 0..MAX_REQUEST_PLACES_PER_IP {
            let ip = live.claim_ip(Some(attacker)).expect("within its share");
            held.push(RequestPlace { active: active.clone(), live: live.clone(), ip });
        }
        assert!(live.claim_ip(Some(attacker)).is_none(), "one address over its share is refused");
        assert_eq!(live.claim_ip(Some("198.51.100.1".parse().unwrap())), Some(Some("198.51.100.1".parse().unwrap())));
        assert_eq!(live.claim_ip(Some("10.0.0.2".parse().unwrap())), Some(None), "a proxy is not counted");
        held.pop();
        assert!(live.claim_ip(Some(attacker)).is_some(), "a closed connection frees its place");
    }
}
