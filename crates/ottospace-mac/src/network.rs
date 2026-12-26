//! What the Mac sends and receives, for the status bar (`network_usage`): the interfaces' counters,
//! and each process's sockets from the lists `netstat` reads. Neither needs rights or a child process.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::time::Instant;

unsafe extern "C" {
    fn sysctl(name: *const i32, count: u32, old: *mut c_void, len: *mut usize, new: *const c_void, newlen: usize) -> i32;
    fn sysctlbyname(name: *const c_char, old: *mut c_void, len: *mut usize, new: *const c_void, newlen: usize) -> i32;
    fn if_indextoname(index: u32, name: *mut c_char) -> *mut c_char;
}

/// `{CTL_NET, PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0}`: every interface, its counters in 64 bits.
const INTERFACES: [i32; 6] = [4, 17, 0, 0, 6, 0];
/// `RTM_IFINFO2`: an `if_msghdr2`, its `if_data64` 32 bytes in.
const IFINFO2: u8 = 0x12;

/// The records of a socket in `pcblist_n` (`XSO_SOCKET`, `XSO_STATS`, `XSO_INPCB`: XNU's `socketvar.h`).
const SOCKET: u32 = 0x001;
const STATS: u32 = 0x008;
const INPCB: u32 = 0x010;

/// Bytes received and sent, or that a second.
pub type Bytes = (u64, u64);

/// The Mac's rates and each process's, each since the look before: the first says none.
#[derive(Default)]
pub struct Sampler {
    at: Option<Instant>,
    /// Each interface's counters at the last look, by its index.
    interfaces: HashMap<u16, Bytes>,
    /// Each socket's bytes both ways at the last look, by its number, never used again.
    sockets: HashMap<u64, u64>,
}

/// What a look says, a second: the Mac's bytes received and sent, and each process's both ways.
#[derive(Debug, Default, PartialEq)]
pub struct Rates {
    pub mac: Option<Bytes>,
    pub processes: HashMap<i32, u64>,
}

impl Sampler {
    /// `loopback`: count what stays on this Mac too (a test run, which reaches no network).
    pub fn sample(&mut self, loopback: bool) -> Rates {
        let now = Instant::now();
        let millis = self.at.replace(now).map(|at| now.duration_since(at).as_millis() as u64);
        let (interfaces, sockets) = (interfaces(), sockets());
        self.since(millis, interfaces, sockets.into_iter().filter(|s| loopback || !s.local).collect())
    }

    fn since(&mut self, millis: Option<u64>, interfaces: HashMap<u16, Bytes>, sockets: Vec<Socket>) -> Rates {
        let mut rates = Rates::default();
        if let Some(millis) = millis.filter(|ms| *ms > 0) {
            let rate = |bytes: u64| (u128::from(bytes) * 1_000 / u128::from(millis)) as u64;
            // An interface new since, or whose count restarted (an adapter plugged in again), counts from its next look.
            let moved = interfaces.iter().filter_map(|(index, now)| {
                let before = self.interfaces.get(index)?;
                Some((now.0.checked_sub(before.0)?, now.1.checked_sub(before.1)?))
            });
            let (down, up) = moved.fold((0, 0), |sum, n| (sum.0 + n.0, sum.1 + n.1));
            rates.mac = (!interfaces.is_empty()).then(|| (rate(down), rate(up)));
            // A socket new since counts from its start; what one moved between the last look and its close is missed.
            for socket in &sockets {
                let before = self.sockets.get(&socket.id).copied().unwrap_or(0);
                *rates.processes.entry(socket.pid).or_default() += rate(socket.bytes.saturating_sub(before));
            }
        }
        self.interfaces = interfaces;
        self.sockets = sockets.into_iter().map(|s| (s.id, s.bytes)).collect();
        rates
    }
}

/// The counters of the Mac's own links (`en0`, `en8`: Wi-Fi, Ethernet). A VPN's tunnel is left out:
/// what it carries leaves by one of these.
fn interfaces() -> HashMap<u16, Bytes> {
    let list = read(|old, len| {
        // SAFETY: `INTERFACES` holds the six integers said; `old` has room for `len` bytes, or is null.
        unsafe { sysctl(INTERFACES.as_ptr(), 6, old, len, std::ptr::null(), 0) }
    });
    let mut found = HashMap::new();
    let mut rest = &list[..];
    while let Some(size) = number::<2>(rest, 0).map(|n| n as usize).filter(|n| *n >= 4 && *n <= rest.len()) {
        let (message, after) = rest.split_at(size);
        rest = after;
        if message[3] != IFINFO2 {
            continue;
        }
        let (Some(index), Some(down), Some(up)) =
            (number::<2>(message, 12), number::<8>(message, 96), number::<8>(message, 104))
        else {
            continue;
        };
        let mut name = [0 as c_char; 16];
        // SAFETY: `name` has the IF_NAMESIZE bytes asked for, and ends in a zero when the call succeeds.
        let named = unsafe {
            !if_indextoname(index as u32, name.as_mut_ptr()).is_null()
                && CStr::from_ptr(name.as_ptr()).to_bytes().starts_with(b"en")
        };
        if named {
            found.insert(index as u16, (down, up));
        }
    }
    found
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Socket {
    id: u64,
    pid: i32,
    /// Both ends are on this Mac.
    local: bool,
    /// Received and sent.
    bytes: u64,
}

/// Every TCP and UDP socket (QUIC's too).
fn sockets() -> Vec<Socket> {
    let lists = [c"net.inet.tcp.pcblist_n", c"net.inet.udp.pcblist_n"];
    let list = |name: &CStr| {
        read(|old, len| {
            // SAFETY: `name` ends in a zero; `old` has room for `len` bytes, or is null.
            unsafe { sysctlbyname(name.as_ptr(), old, len, std::ptr::null(), 0) }
        })
    };
    lists.into_iter().flat_map(|name| parse(&list(name))).collect()
}

/// The sockets in a `pcblist_n`: a header, then records, each its length and kind first and padded
/// to 8 bytes; a socket's start at its `XSO_INPCB`. A record too short is passed over.
fn parse(list: &[u8]) -> Vec<Socket> {
    let mut found: Vec<Socket> = Vec::new();
    let mut at = number::<4>(list, 0).unwrap_or(0) as usize;
    while let (Some(size), Some(kind)) = (number::<4>(list, at), number::<4>(list, at + 4)) {
        // The closing header is as long as the first: its kind is a count, its length no record's.
        let Some(record) = list.get(at..at + size as usize).filter(|r| r.len() > 24) else { break };
        at += record.len().next_multiple_of(8);
        match (kind as u32, found.last_mut()) {
            (INPCB, _) => {
                let (id, v4) = (number::<8>(record, 28), number::<1>(record, 44).is_some_and(|flags| flags & 1 != 0));
                let (Some(id), Some(far), Some(near)) = (id, record.get(48..64), record.get(64..80)) else { continue };
                found.push(Socket { id, local: stays(far, near, v4), ..Socket::default() });
            }
            (SOCKET, Some(socket)) => {
                // The process it is used for (`so_e_pid`), else the last that used it.
                let pid = |at| number::<4>(record, at).map_or(0, |pid| pid as i32);
                socket.pid = if pid(72) != 0 { pid(72) } else { pid(68) };
            }
            (STATS, Some(socket)) => {
                // By traffic class: packets and bytes received, packets and bytes sent.
                let classes = record[8..].as_chunks::<32>().0;
                let both = |class: &[u8; 32]| Some(number::<8>(class, 8)? + number::<8>(class, 24)?);
                socket.bytes = classes.iter().filter_map(both).sum();
            }
            _ => {}
        }
    }
    found
}

/// Whether a socket's far end is this Mac: a loopback address, or its own. IPv4 is in the last 4 bytes.
fn stays(far: &[u8], near: &[u8], v4: bool) -> bool {
    let from = if v4 { 12 } else { 0 };
    let (far, near) = (&far[from..], &near[from..]);
    let loopback = if v4 { far[0] == 127 } else { far[..15].iter().all(|b| *b == 0) && far[15] == 1 };
    loopback || (far == near && far.iter().any(|b| *b != 0))
}

/// The `N` bytes at `at` as a number, in the Mac's order.
fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<u64> {
    let mut whole = [0; 8];
    whole[..N].copy_from_slice(bytes.get(at..at.checked_add(N)?)?);
    Some(u64::from_le_bytes(whole))
}

/// A list the kernel gives: its size asked first, with room for what is added meanwhile. Empty: refused.
fn read(mut call: impl FnMut(*mut c_void, *mut usize) -> i32) -> Vec<u8> {
    let mut len = 0;
    if call(std::ptr::null_mut(), &mut len) != 0 {
        return Vec::new();
    }
    len += len / 4 + 4096;
    let mut list = vec![0u8; len];
    if call(list.as_mut_ptr().cast(), &mut len) != 0 {
        return Vec::new();
    }
    list.truncate(len);
    list
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream, UdpSocket};

    use super::*;

    /// The kernel's own lists: a process's bytes over TCP and UDP, IPv4 and IPv6, known to stay here.
    #[test]
    fn a_processs_sockets_are_found_with_what_they_moved() {
        const SENT: usize = 300_000;
        let own = std::process::id() as i32;
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let mut sampler = Sampler::default();
            assert_eq!(sampler.sample(true), Rates::default(), "nothing before");
            let listener = TcpListener::bind(address).expect("a port");
            let mut to = TcpStream::connect(listener.local_addr().expect("its address")).expect("connected");
            let (mut from, _) = listener.accept().expect("accepted");
            let sending = std::thread::spawn(move || {
                to.write_all(&vec![7; SENT]).expect("sent");
                to
            });
            from.read_exact(&mut vec![0; SENT]).expect("read");
            let to = sending.join().expect("the sender");
            let ports = [to.local_addr().expect("its address").port(), from.local_addr().expect("its address").port()];
            let ours: Vec<_> = sockets().into_iter().filter(|s| s.pid == own && s.bytes >= SENT as u64).collect();
            assert!(ours.len() >= 2, "both ends, ports {ports:?}: {ours:?}");
            assert!(ours.iter().all(|s| s.local), "{ours:?}");
            assert!(sampler.sample(true).processes.get(&own).is_some_and(|rate| *rate > 0));
        }
        let (a, b) = (UdpSocket::bind("127.0.0.1:0").expect("a port"), UdpSocket::bind("127.0.0.1:0").expect("a port"));
        a.connect(b.local_addr().expect("its address")).expect("connected");
        (0..10).for_each(|_| assert_eq!(a.send(&[7; 1_000]).expect("sent"), 1_000));
        assert!(sockets().iter().any(|s| s.pid == own && s.local && s.bytes == 10_000), "the UDP sender");
    }

    #[test]
    fn rates_are_since_the_last_look() {
        let mut sampler = Sampler::default();
        let links = |list: &[(u16, Bytes)]| list.iter().copied().collect::<HashMap<_, _>>();
        let socket = |id, pid, bytes| Socket { id, pid, local: false, bytes };
        let first = sampler.since(None, links(&[(1, (1_000, 500)), (2, (9_000, 9_000))]), vec![socket(1, 10, 50_000)]);
        assert_eq!(first, Rates::default(), "no look before");
        // Over 2 s: link 2 restarted, link 3 is new; socket 2 is new, and 3 is another process's.
        let now = links(&[(1, (5_000, 2_500)), (2, (10, 10)), (3, (70_000, 70_000))]);
        let rates = sampler.since(Some(2_000), now, vec![socket(1, 10, 54_000), socket(2, 10, 2_000), socket(3, 11, 0)]);
        assert_eq!(rates.mac, Some((2_000, 1_000)));
        assert_eq!(rates.processes, HashMap::from([(10, 3_000), (11, 0)]));
        // Nothing read: not said, never a zero.
        assert_eq!(sampler.since(Some(2_000), HashMap::new(), Vec::new()), Rates::default());
    }

    #[test]
    fn a_far_end_on_this_mac_stays() {
        let v4 = |ip: [u8; 4]| [&[0; 12][..], &ip].concat();
        assert!(stays(&v4([127, 0, 0, 1]), &v4([127, 0, 0, 1]), true));
        assert!(stays(&v4([192, 0, 2, 7]), &v4([192, 0, 2, 7]), true), "its own address");
        assert!(!stays(&v4([192, 0, 2, 1]), &v4([192, 0, 2, 7]), true));
        assert!(!stays(&[0; 16], &[0; 16], false), "not connected");
    }

    #[test]
    fn a_list_cut_short_is_read_to_its_cut() {
        assert_eq!(parse(&[]), []);
        assert_eq!(parse(&[24, 0, 0, 0]), []);
        let mut list = vec![0; 24];
        list[0] = 24;
        list.extend([200, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(parse(&list), []);
    }
}
