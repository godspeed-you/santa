//! Progress-aware connection management (S-070, S-102; review R-03/R-04/R-10).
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

/// Shared state of one live connection.
pub struct Slot {
    last_progress: AtomicI64,
    killed: AtomicBool,
    waker: Mutex<Option<Waker>>,
    ip: Option<IpAddr>,
}

impl Slot {
    fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
        if let Some(w) = self.waker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            w.wake();
        }
    }
}

/// Live connections of one listener (or one listener class).
pub struct Registry {
    epoch: Instant,
    sem: Arc<Semaphore>,
    slots: Mutex<HashMap<u64, Arc<Slot>>>,
    next: AtomicI64,
    per_ip: usize,
    evict_after: Duration,
    stall: Duration,
}

/// Admission outcome for a new connection.
pub enum Admit {
    Ok(Ticket),
    /// Refused (per-peer cap, or no slot became free in time).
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
            .slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.id);
    }
}

impl Registry {
    /// `max`: total slots; `per_ip`: 0 = unlimited; `stall`: no-progress
    /// deadline for pending writes; `evict_after`: minimum no-progress time
    /// before a connection may be evicted under pressure.
    pub fn new(max: usize, per_ip: usize, stall: Duration, evict_after: Duration) -> Arc<Self> {
        Arc::new(Registry {
            epoch: Instant::now(),
            sem: Arc::new(Semaphore::new(max)),
            slots: Mutex::new(HashMap::new()),
            next: AtomicI64::new(1),
            per_ip,
            evict_after,
            stall,
        })
    }

    pub fn live(&self) -> usize {
        self.slots.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Closes the connection with the oldest progress if it has made no
    /// progress for at least `evict_after`. Returns whether one was evicted.
    fn evict_stalest(&self) -> bool {
        let now = now_ms(self.epoch);
        let min = i64::try_from(self.evict_after.as_millis()).unwrap_or(i64::MAX);
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let victim = slots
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

    /// Admits a connection from `ip`, waiting up to `wait` for a slot and
    /// evicting stalled connections while waiting.
    pub async fn admit(self: &Arc<Self>, ip: Option<IpAddr>, wait: Duration) -> Admit {
        if self.per_ip > 0
            && let Some(ip) = ip
        {
            let n = self
                .slots
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values()
                .filter(|s| s.ip == Some(ip))
                .count();
            if n >= self.per_ip {
                return Admit::Refused;
            }
        }
        let deadline = Instant::now() + wait;
        let permit = loop {
            if let Ok(p) = self.sem.clone().try_acquire_owned() {
                break p;
            }
            self.evict_stalest();
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Admit::Refused;
            }
            match tokio::time::timeout(
                left.min(Duration::from_millis(250)),
                self.sem.clone().acquire_owned(),
            )
            .await
            {
                Ok(Ok(p)) => break p,
                Ok(Err(_)) => return Admit::Refused,
                Err(_) => continue,
            }
        };
        let id = u64::try_from(self.next.fetch_add(1, Ordering::SeqCst)).unwrap_or(0);
        let slot = Arc::new(Slot {
            last_progress: AtomicI64::new(now_ms(self.epoch)),
            killed: AtomicBool::new(false),
            waker: Mutex::new(None),
            ip,
        });
        self.slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id, slot.clone());
        Admit::Ok(Ticket {
            reg: self.clone(),
            id,
            slot,
            _permit: permit,
        })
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
}
