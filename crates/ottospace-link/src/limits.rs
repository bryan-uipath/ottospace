//! What a peer gets before its handshake passes: a few connections, seconds and bytes, and a
//! back-off after a failure. No queue, job or approval exists for a peer without a key.

use std::collections::BTreeMap;
use std::net::IpAddr;

/// The shell's number for one connection.
pub type ConnId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Connections whose handshake has not passed, from every source together.
    pub pending: usize,
    /// Of those, from one source.
    pub per_source: usize,
    /// Time to send a first byte.
    pub silent_ms: u64,
    /// Time to finish a handshake.
    pub handshake_ms: u64,
    /// Bytes to finish it in.
    pub handshake_bytes: usize,
    /// A source whose handshake fails is not heard for this long, doubling each time up to `max_backoff_ms`.
    pub backoff_ms: u64,
    pub max_backoff_ms: u64,
    /// Sources remembered for back-off. Past it, the one whose back-off ends first is forgotten.
    pub sources: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            pending: 8,
            per_source: 2,
            silent_ms: 1_000,
            handshake_ms: 10_000,
            handshake_bytes: 4096,
            backoff_ms: 2_000,
            max_backoff_ms: 60_000,
            sources: 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `Limits::pending` connections are already in handshakes.
    Busy,
    /// This source failed lately.
    BackOff,
    /// Over `handshake_bytes`.
    TooLarge,
    /// Over `handshake_ms`.
    TooSlow,
    /// Not a connection the gate admitted, or one already done.
    Unknown,
}

struct Pending {
    source: IpAddr,
    started: u64,
    bytes: usize,
}

struct Block {
    until: u64,
    next: u64,
}

/// Admits connections and counts them until their handshake passes or fails. Times are the
/// caller's clock in milliseconds.
pub struct Gate {
    limits: Limits,
    pending: BTreeMap<ConnId, Pending>,
    blocked: BTreeMap<IpAddr, Block>,
}

impl Gate {
    pub fn new(limits: Limits) -> Self {
        Self { limits, pending: BTreeMap::new(), blocked: BTreeMap::new() }
    }

    pub fn admit(&mut self, conn: ConnId, source: IpAddr, now: u64) -> Result<(), Refusal> {
        let source = network(source);
        if self.blocked.get(&source).is_some_and(|b| now < b.until) {
            return Err(Refusal::BackOff);
        }
        let mine = self.pending.values().filter(|p| p.source == source).count();
        if self.pending.len() >= self.limits.pending || mine >= self.limits.per_source {
            return Err(Refusal::Busy);
        }
        self.pending.insert(conn, Pending { source, started: now, bytes: 0 });
        Ok(())
    }

    /// `bytes` more read from `conn` before its handshake passed. A refusal fails it.
    pub fn read(&mut self, conn: ConnId, bytes: usize, now: u64) -> Result<(), Refusal> {
        let p = self.pending.get_mut(&conn).ok_or(Refusal::Unknown)?;
        let age = now.saturating_sub(p.started);
        let silent = p.bytes == 0 && age > self.limits.silent_ms;
        p.bytes += bytes;
        let refusal = if silent {
            Refusal::TooSlow
        } else if p.bytes > self.limits.handshake_bytes {
            Refusal::TooLarge
        } else if now.saturating_sub(p.started) > self.limits.handshake_ms {
            Refusal::TooSlow
        } else {
            return Ok(());
        };
        self.failed(conn, now);
        Err(refusal)
    }

    /// The handshake passed: no longer counted, and its source's back-off is forgotten.
    pub fn passed(&mut self, conn: ConnId) {
        if let Some(p) = self.pending.remove(&conn) {
            self.blocked.remove(&p.source);
        }
    }

    /// No longer counted, neither passed nor failed: its source's back-off stays as it was. A
    /// pairing's first message with no window open, say: the worker tries again, unpenalized.
    pub fn release(&mut self, conn: ConnId) {
        self.pending.remove(&conn);
    }

    /// The handshake failed (or the peer left): its source backs off.
    pub fn failed(&mut self, conn: ConnId, now: u64) {
        let Some(p) = self.pending.remove(&conn) else { return };
        let first = self.limits.backoff_ms;
        let b = self.blocked.entry(p.source).or_insert(Block { until: 0, next: first });
        b.until = now + b.next;
        b.next = (b.next * 2).min(self.limits.max_backoff_ms);
        if self.blocked.len() > self.limits.sources {
            let oldest = self.blocked.iter().min_by_key(|(_, b)| b.until).map(|(ip, _)| *ip);
            oldest.map(|ip| self.blocked.remove(&ip));
        }
    }

    /// Connections out of time (silent past `silent_ms`, or unfinished past `handshake_ms`), to
    /// close; each counts as failed.
    pub fn expired(&mut self, now: u64) -> Vec<ConnId> {
        let l = self.limits;
        let late: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, p)| {
                let age = now.saturating_sub(p.started);
                age > l.handshake_ms || (p.bytes == 0 && age > l.silent_ms)
            })
            .map(|(c, _)| *c)
            .collect();
        late.iter().for_each(|c| self.failed(*c, now));
        late
    }
}

/// What one host holds: its IPv4 address, or its IPv6 /64 (a host picks any address in it). An
/// IPv4-mapped address (a dual-stack listener's) is its IPv4 one: never one `::` for them all.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        v4 @ IpAddr::V4(_) => v4,
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1));
    const B: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 2));

    fn ip(i: u8) -> IpAddr {
        IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 1, i))
    }

    #[test]
    fn at_most_eight_pending_two_a_source_then_room_again() {
        let mut g = Gate::new(Limits::default());
        g.admit(0, A, 0).unwrap();
        g.admit(1, A, 0).unwrap();
        assert_eq!(g.admit(2, A, 0), Err(Refusal::Busy), "two from one source");
        for c in 2..8 {
            g.admit(c, ip(c as u8), 0).unwrap();
        }
        assert_eq!(g.admit(8, B, 0), Err(Refusal::Busy));
        g.passed(0);
        assert_eq!(g.admit(8, B, 0), Ok(()));
    }

    #[test]
    fn a_release_keeps_the_sources_back_off() {
        let mut g = Gate::new(Limits::default());
        g.admit(1, A, 0).unwrap();
        g.failed(1, 0);
        g.admit(2, A, 2_000).unwrap();
        g.release(2);
        assert_eq!(g.admit(3, B, 2_000), Ok(()));
        g.failed(3, 2_000);
        g.admit(4, A, 2_000).unwrap();
        g.failed(4, 2_000);
        assert_eq!(g.admit(5, A, 5_999), Err(Refusal::BackOff), "doubled: the release reset nothing");
    }

    #[test]
    fn too_many_bytes_or_too_slow_fail_and_back_off_doubling() {
        let mut g = Gate::new(Limits::default());
        g.admit(1, A, 0).unwrap();
        assert_eq!(g.read(1, 4000, 0), Ok(()));
        assert_eq!(g.read(1, 97, 0), Err(Refusal::TooLarge));
        assert_eq!(g.admit(2, A, 1_999), Err(Refusal::BackOff));
        assert_eq!(g.admit(2, B, 0), Ok(()), "another source is heard");
        g.admit(3, A, 2_000).unwrap();
        assert_eq!(g.read(3, 1, 12_001), Err(Refusal::TooSlow));
        assert_eq!(g.admit(4, A, 15_999), Err(Refusal::BackOff), "4 s the second time");
        assert_eq!(g.admit(4, A, 16_001), Ok(()));
        assert_eq!(g.read(9, 1, 0), Err(Refusal::Unknown));
    }

    #[test]
    fn expired_closes_the_silent_and_the_late_and_backs_them_off() {
        let mut g = Gate::new(Limits::default());
        g.admit(1, A, 0).unwrap();
        g.read(1, 32, 0).unwrap();
        g.admit(2, B, 9_500).unwrap();
        g.admit(3, ip(3), 9_500).unwrap();
        g.read(3, 32, 9_600).unwrap();
        assert_eq!(g.expired(10_001), vec![1], "too slow");
        g.admit(4, ip(4), 10_000).unwrap();
        assert_eq!(g.read(4, 32, 11_001), Err(Refusal::TooSlow), "a first byte after 1 s");
        assert_eq!(g.expired(10_501), vec![2], "silent");
        assert_eq!(g.admit(3, A, 10_002), Err(Refusal::BackOff));
    }

    #[test]
    fn an_ipv6_host_is_its_64() {
        let mut g = Gate::new(Limits::default());
        let a: IpAddr = "2001:db8::1".parse().unwrap();
        let b: IpAddr = "2001:db8::ffff:2".parse().unwrap();
        g.admit(1, a, 0).unwrap();
        g.failed(1, 0);
        assert_eq!(g.admit(2, b, 1), Err(Refusal::BackOff));
        assert_eq!(g.admit(2, "2001:db8:0:1::1".parse().unwrap(), 1), Ok(()));
    }

    #[test]
    fn ipv4_mapped_hosts_are_their_own_sources() {
        let mut g = Gate::new(Limits::default());
        let a: IpAddr = "::ffff:10.0.0.1".parse().unwrap();
        g.admit(1, a, 0).unwrap();
        g.failed(1, 0);
        assert_eq!(g.admit(2, "::ffff:192.168.7.9".parse().unwrap(), 1), Ok(()), "another host");
        assert_eq!(g.admit(3, A, 1), Err(Refusal::BackOff), "the same host, unmapped");
    }

    #[test]
    fn back_off_table_is_bounded() {
        let mut g = Gate::new(Limits { sources: 4, ..Limits::default() });
        for i in 0..10u8 {
            g.admit(u64::from(i), ip(i), u64::from(i)).unwrap();
            g.failed(u64::from(i), u64::from(i));
        }
        assert_eq!(g.blocked.len(), 4);
    }
}
