//! Progress-aware connection management (S-070, S-102; review R-03/R-04/R-10,
//! re-review N-02).
//!
//! Every accepted connection is wrapped in [`Guarded`], which records the
//! time of the last byte read or written and enforces a *no-progress*
//! deadline on pending writes (`idle_timeout_secs`). A [`Registry`] tracks
//! live connections per listener and per peer address. When all slots are
//! taken, the connection that has made no progress for the longest time
//! (at least `evict_after`) is closed to make room: stalled or idle clients
//! are reclaimed under pressure, while transfers that keep making progress
//! — however slowly — are never cut by a total-duration deadline.
//!
//! Admission never blocks the accept loop ([`Registry::try_admit`]): a new
//! connection is admitted at once, refused at once, or — when every slot is
//! busy — handed to a **bounded wait queue** (`max_pending` entries). Each
//! waiter waits independently for at most `admission_wait` while stalled
//! connections are reclaimed, then gets a slot or a `503`. Waiting times do
//! not add up across clients, and the number of waiting tasks and their
//! descriptors is bounded. The per-address cap counts admitted *and*
//! waiting connections; IPv6 peers are aggregated by /64 prefix and
//! IPv4-mapped IPv6 addresses count as IPv4.
//!
//! This is application-level fairness, not protection against volumetric or
//! widely distributed denial of service.

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use tokio::time::Instant;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

fn now_ms(epoch: Instant) -> i64 {
    i64::try_from(epoch.elapsed().as_millis()).unwrap_or(i64::MAX)
}

/// Accounting key of a peer for the per-address cap: the IPv4 address, or
/// the /64 prefix of an IPv6 address (one subscriber or host usually holds
/// a whole /64). IPv4-mapped IPv6 addresses are treated as IPv4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddrKey {
    V4([u8; 4]),
    V6Net([u8; 8]),
}

pub fn addr_key(ip: IpAddr) -> AddrKey {
    match ip {
        IpAddr::V4(v4) => AddrKey::V4(v4.octets()),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => AddrKey::V4(v4.octets()),
            None => {
                let o = v6.octets();
                let mut n = [0u8; 8];
                n.copy_from_slice(&o[..8]);
                AddrKey::V6Net(n)
            }
        },
    }
}

/// Shared state of one live connection.
pub struct Slot {
    last_progress: AtomicI64,
    killed: AtomicBool,
    waker: Mutex<Option<Waker>>,
    key: Option<AddrKey>,
}

impl Slot {
    fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
        if let Some(w) = self.waker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            w.wake();
        }
    }
}

#[derive(Default)]
struct Inner {
    slots: HashMap<u64, Arc<Slot>>,
    /// Waiting (not yet admitted) connections per address key.
    pending: HashMap<AddrKey, usize>,
}

/// Live connections of one listener (or one listener class).
pub struct Registry {
    epoch: Instant,
    sem: Arc<Semaphore>,
    queue: Arc<Semaphore>,
    inner: Mutex<Inner>,
    next: AtomicI64,
    per_ip: usize,
    evict_after: Duration,
    stall: Duration,
}

/// Admission outcome for a new connection (async interface).
pub enum Admit {
    Ok(Ticket),
    /// Refused (per-address cap, queue full, or no slot became free in time).
    Refused,
}

/// Immediate admission decision ([`Registry::try_admit`]).
pub enum TryAdmit {
    /// A slot was free.
    Ready(Ticket),
    /// All slots are busy; the connection holds a place in the bounded wait
    /// queue and must be resolved with [`Waiter::wait`] off the accept loop.
    Wait(Waiter),
    /// Per-address cap reached or wait queue full: refuse now.
    Refused,
}

/// Held for the lifetime of a connection; releases its slot on drop
/// (including cancellation and disconnect).
pub struct Ticket {
    reg: Arc<Registry>,
    id: u64,
    pub slot: Arc<Slot>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.reg
            .inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .slots
            .remove(&self.id);
    }
}

/// A place in the wait queue; released on drop (also on cancellation).
pub struct Waiter {
    reg: Arc<Registry>,
    key: Option<AddrKey>,
    _queued: OwnedSemaphorePermit,
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if let Some(k) = self.key {
            let mut g = self.reg.inner.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(n) = g.pending.get_mut(&k) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    g.pending.remove(&k);
                }
            }
        }
    }
}

impl Waiter {
    /// Waits at most `wait` for a slot, reclaiming stalled connections
    /// meanwhile. Independent of every other waiter.
    pub async fn wait(self, wait: Duration) -> Option<Ticket> {
        let reg = self.reg.clone();
        let deadline = Instant::now() + wait;
        let permit = loop {
            if let Ok(p) = reg.sem.clone().try_acquire_owned() {
                break p;
            }
            reg.evict_stalest();
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            match tokio::time::timeout(
                left.min(Duration::from_millis(250)),
                reg.sem.clone().acquire_owned(),
            )
            .await
            {
                Ok(Ok(p)) => break p,
                Ok(Err(_)) => return None,
                Err(_) => continue,
            }
        };
        let t = reg.ticket(self.key, permit);
        drop(self);
        Some(t)
    }
}

impl Registry {
    /// `max`: total slots; `per_ip`: 0 = unlimited; `stall`: no-progress
    /// deadline for pending writes; `evict_after`: minimum no-progress time
    /// before a connection may be evicted under pressure. The wait queue
    /// holds up to `max` connections (see [`Registry::with_queue`]).
    pub fn new(max: usize, per_ip: usize, stall: Duration, evict_after: Duration) -> Arc<Self> {
        Self::with_queue(max, per_ip, stall, evict_after, max)
    }

    /// As [`Registry::new`] with an explicit wait-queue size (0 = refuse
    /// immediately when all slots are busy and none is reclaimable).
    pub fn with_queue(
        max: usize,
        per_ip: usize,
        stall: Duration,
        evict_after: Duration,
        max_pending: usize,
    ) -> Arc<Self> {
        Arc::new(Registry {
            epoch: Instant::now(),
            sem: Arc::new(Semaphore::new(max)),
            queue: Arc::new(Semaphore::new(max_pending)),
            inner: Mutex::new(Inner::default()),
            next: AtomicI64::new(1),
            per_ip,
            evict_after,
            stall,
        })
    }

    pub fn live(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .slots
            .len()
    }

    /// Connections currently waiting in the queue.
    pub fn waiting(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pending
            .values()
            .sum()
    }

    /// Closes the connection with the oldest progress if it has made no
    /// progress for at least `evict_after`. Returns whether one was evicted.
    fn evict_stalest(&self) -> bool {
        let now = now_ms(self.epoch);
        let min = i64::try_from(self.evict_after.as_millis()).unwrap_or(i64::MAX);
        let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let victim = g
            .slots
            .values()
            .filter(|s| !s.killed.load(Ordering::SeqCst))
            .map(|s| (s.last_progress.load(Ordering::SeqCst), s))
            .filter(|(t, _)| now - *t >= min)
            .min_by_key(|(t, _)| *t);
        match victim {
            Some((_, s)) => {
                s.kill();
                true
            }
            None => false,
        }
    }

    fn ticket(self: &Arc<Self>, key: Option<AddrKey>, permit: OwnedSemaphorePermit) -> Ticket {
        let id = u64::try_from(self.next.fetch_add(1, Ordering::SeqCst)).unwrap_or(0);
        let slot = Arc::new(Slot {
            last_progress: AtomicI64::new(now_ms(self.epoch)),
            killed: AtomicBool::new(false),
            waker: Mutex::new(None),
            key,
        });
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .slots
            .insert(id, slot.clone());
        Ticket {
            reg: self.clone(),
            id,
            slot,
            _permit: permit,
        }
    }

    /// Immediate, non-blocking admission decision for accept loops.
    pub fn try_admit(self: &Arc<Self>, ip: Option<IpAddr>) -> TryAdmit {
        let key = ip.map(addr_key);
        {
            // Per-address cap over admitted + waiting connections, checked
            // and reserved atomically.
            let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            if self.per_ip > 0
                && let Some(k) = key
            {
                let held = g.slots.values().filter(|s| s.key == Some(k)).count()
                    + g.pending.get(&k).copied().unwrap_or(0);
                if held >= self.per_ip {
                    return TryAdmit::Refused;
                }
            }
            if let Ok(p) = self.sem.clone().try_acquire_owned() {
                drop(g);
                return TryAdmit::Ready(self.ticket(key, p));
            }
            let Ok(q) = self.queue.clone().try_acquire_owned() else {
                drop(g);
                // Queue full: still reclaim a stalled slot for later arrivals.
                self.evict_stalest();
                return TryAdmit::Refused;
            };
            if let Some(k) = key {
                *g.pending.entry(k).or_insert(0) += 1;
            }
            drop(g);
            // Start reclaiming right away; the waiter picks up the slot.
            self.evict_stalest();
            TryAdmit::Wait(Waiter {
                reg: self.clone(),
                key,
                _queued: q,
            })
        }
    }

    /// Admits a connection from `ip`, waiting up to `wait` (used where a
    /// caller may wait; accept loops use [`Registry::try_admit`]).
    pub async fn admit(self: &Arc<Self>, ip: Option<IpAddr>, wait: Duration) -> Admit {
        match self.try_admit(ip) {
            TryAdmit::Ready(t) => Admit::Ok(t),
            TryAdmit::Refused => Admit::Refused,
            TryAdmit::Wait(w) => match w.wait(wait).await {
                Some(t) => Admit::Ok(t),
                None => Admit::Refused,
            },
        }
    }

    /// Wraps an IO stream for a ticket.
    pub fn guard<S>(self: &Arc<Self>, io: S, t: &Ticket) -> Guarded<S> {
        Guarded {
            io,
            slot: t.slot.clone(),
            epoch: self.epoch,
            stall: self.stall,
            sleep: None,
        }
    }
}

/// IO wrapper: progress tracking, no-progress write deadline, eviction.
pub struct Guarded<S> {
    io: S,
    slot: Arc<Slot>,
    epoch: Instant,
    stall: Duration,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<S> Guarded<S> {
    fn progress(&mut self) {
        self.slot
            .last_progress
            .store(now_ms(self.epoch), Ordering::SeqCst);
        self.sleep = None;
    }
    fn check_killed(&self) -> io::Result<()> {
        if self.slot.killed.load(Ordering::SeqCst) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "connection reclaimed",
            ));
        }
        Ok(())
    }
    fn register(&self, cx: &Context<'_>) {
        *self.slot.waker.lock().unwrap_or_else(|p| p.into_inner()) = Some(cx.waker().clone());
    }
    /// Arms/polls the no-progress deadline while a write is pending.
    fn poll_stall(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        let stall = self.stall;
        let s = self
            .sleep
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(stall)));
        if s.as_mut().poll(cx).is_ready() {
            self.slot.kill();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no write progress"));
        }
        Ok(())
    }
}

use std::future::Future as _;

impl<S: AsyncRead + Unpin> AsyncRead for Guarded<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.check_killed()?;
        let before = buf.filled().len();
        match Pin::new(&mut self.io).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                if buf.filled().len() > before {
                    self.slot
                        .last_progress
                        .store(now_ms(self.epoch), Ordering::SeqCst);
                }
                Poll::Ready(Ok(()))
            }
            Poll::Pending => {
                self.register(cx);
                Poll::Pending
            }
            r => r,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Guarded<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check_killed()?;
        match Pin::new(&mut self.io).poll_write(cx, b) {
            Poll::Ready(Ok(n)) => {
                if n > 0 {
                    self.progress();
                }
                Poll::Ready(Ok(n))
            }
            Poll::Pending => {
                self.register(cx);
                self.poll_stall(cx)?;
                Poll::Pending
            }
            r => r,
        }
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check_killed()?;
        match Pin::new(&mut self.io).poll_flush(cx) {
            Poll::Pending => {
                self.register(cx);
                self.poll_stall(cx)?;
                Poll::Pending
            }
            r => r,
        }
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn per_ip_cap_and_eviction() {
        let r = Registry::new(2, 1, Duration::from_secs(30), Duration::from_secs(5));
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let ip2: IpAddr = "192.0.2.2".parse().unwrap();
        let ip3: IpAddr = "192.0.2.3".parse().unwrap();
        let Admit::Ok(a) = r.admit(Some(ip), Duration::ZERO).await else {
            panic!()
        };
        assert!(
            matches!(r.admit(Some(ip), Duration::ZERO).await, Admit::Refused),
            "per-IP cap"
        );
        let Admit::Ok(b) = r.admit(Some(ip2), Duration::ZERO).await else {
            panic!()
        };
        // Full; nothing has been idle for 5 s yet.
        assert!(matches!(
            r.admit(Some(ip3), Duration::from_millis(100)).await,
            Admit::Refused
        ));
        tokio::time::advance(Duration::from_secs(6)).await;
        b.slot
            .last_progress
            .store(now_ms(r.epoch), Ordering::SeqCst); // b is progressing
        // a is the stalest and gets evicted; its ticket is dropped by its task.
        let wait = {
            let r = r.clone();
            tokio::spawn(async move { r.admit(Some(ip3), Duration::from_secs(2)).await })
        };
        tokio::task::yield_now().await;
        assert!(a.slot.killed.load(Ordering::SeqCst));
        assert!(
            !b.slot.killed.load(Ordering::SeqCst),
            "progressing connection kept"
        );
        drop(a);
        assert!(matches!(wait.await.unwrap(), Admit::Ok(_)));
        drop(b);
    }

    #[test]
    fn ipv6_peers_are_aggregated_by_64() {
        let a: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        let c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        let m: IpAddr = "::ffff:192.0.2.7".parse().unwrap();
        let v4: IpAddr = "192.0.2.7".parse().unwrap();
        assert_eq!(addr_key(a), addr_key(b));
        assert_ne!(addr_key(a), addr_key(c));
        assert_eq!(addr_key(m), addr_key(v4));
        let r = Registry::new(8, 2, Duration::from_secs(30), Duration::from_secs(5));
        let TryAdmit::Ready(_t1) = r.try_admit(Some(a)) else {
            panic!()
        };
        let TryAdmit::Ready(_t2) = r.try_admit(Some(b)) else {
            panic!()
        };
        assert!(matches!(
            r.try_admit(Some("2001:db8:1:2::77".parse().unwrap())),
            TryAdmit::Refused
        ));
        assert!(matches!(r.try_admit(Some(c)), TryAdmit::Ready(_)));
    }

    /// N-02: admission never blocks the caller; waiters are bounded and
    /// independent; waiting counts against the per-address cap; capacity is
    /// handed over when a slot frees; cancellation releases the queue place.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn bounded_independent_waiting() {
        let r = Registry::with_queue(2, 3, Duration::from_secs(30), Duration::from_secs(5), 2);
        let ip = |n: u8| -> IpAddr { format!("198.51.100.{n}").parse().unwrap() };
        let TryAdmit::Ready(a) = r.try_admit(Some(ip(1))) else {
            panic!()
        };
        let TryAdmit::Ready(b) = r.try_admit(Some(ip(2))) else {
            panic!()
        };
        // Full and nothing reclaimable: two may wait, the third is refused at once.
        let TryAdmit::Wait(w1) = r.try_admit(Some(ip(3))) else {
            panic!()
        };
        let TryAdmit::Wait(w2) = r.try_admit(Some(ip(4))) else {
            panic!()
        };
        assert!(matches!(r.try_admit(Some(ip(5))), TryAdmit::Refused));
        assert_eq!(r.waiting(), 2);
        // Both waiters time out after the same bounded wait, not one after the other.
        let t0 = Instant::now();
        let h1 = tokio::spawn(w1.wait(Duration::from_secs(10)));
        let h2 = tokio::spawn(w2.wait(Duration::from_secs(10)));
        // Keep a and b progressing so neither is reclaimable.
        for _ in 0..12 {
            tokio::time::advance(Duration::from_secs(1)).await;
            a.slot
                .last_progress
                .store(now_ms(r.epoch), Ordering::SeqCst);
            b.slot
                .last_progress
                .store(now_ms(r.epoch), Ordering::SeqCst);
        }
        assert!(h1.await.unwrap().is_none());
        assert!(h2.await.unwrap().is_none());
        assert!(t0.elapsed() <= Duration::from_secs(12));
        assert_eq!(r.waiting(), 0, "queue places released");
        // A slot that frees is handed to a waiter.
        let TryAdmit::Wait(w3) = r.try_admit(Some(ip(6))) else {
            panic!()
        };
        let h3 = tokio::spawn(w3.wait(Duration::from_secs(10)));
        tokio::task::yield_now().await;
        drop(a);
        let t3 = h3.await.unwrap().expect("slot handed over");
        assert_eq!(r.live(), 2);
        // Cancelling a waiter releases its place.
        let TryAdmit::Wait(w4) = r.try_admit(Some(ip(7))) else {
            panic!()
        };
        let h4 = tokio::spawn(w4.wait(Duration::from_secs(10)));
        tokio::task::yield_now().await;
        h4.abort();
        let _ = h4.await;
        assert_eq!(r.waiting(), 0);
        drop((b, t3));
        // Waiting counts against the per-address cap: one slot, cap 2,
        // queue 4. The address holds one slot and one queue place; its
        // third connection is refused although the queue has room.
        let r = Registry::with_queue(1, 2, Duration::from_secs(30), Duration::from_secs(5), 4);
        let TryAdmit::Ready(_y0) = r.try_admit(Some(ip(9))) else {
            panic!()
        };
        let TryAdmit::Wait(_y1) = r.try_admit(Some(ip(9))) else {
            panic!()
        };
        assert!(
            matches!(r.try_admit(Some(ip(9))), TryAdmit::Refused),
            "per-address cap"
        );
        assert!(
            matches!(r.try_admit(Some(ip(10))), TryAdmit::Wait(_)),
            "queue had room"
        );
    }
}
