// Network bytes per process: every TCP socket through netlink sock_diag (tcp_info, no privilege needed), between two
// samples, then socket inode -> process through /proc/PID/fd. Sockets of other users (root services) are summed per
// user. Loopback connections never count as traffic: they only tell which program asks work of which local server. Two
// things make the sum close to the counters of the interface:
//   - the headers: the interface counts whole frames, so each segment adds its Ethernet, IP and TCP headers;
//   - the closed connections: the kernel announces each one with its final counters (multicast group of sock_diag),
//     without inode nor user. The cookie of the socket links it to an earlier dump; a connection that lived between two
//     dumps goes to the last known owner of the same remote address (kept in memory only, never written).
// What is left (UDP and QUIC, other protocols, unknown owners) is the "other traffic".
// The netlink part comes from apps/bar-stats/src/traffic.rs.
// Kernel ABI: the structures of netlink and bpf fix the integer widths; every value cast fits them
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
use std::{collections::HashMap, fs, mem};

const TCPDIAG_GETSOCK: u16 = 18;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const INET_DIAG_INFO: u16 = 2;
const DIAG_MSG_LEN: usize = 72; // struct inet_diag_msg
const TCP_LISTEN: u8 = 10;
const DESTROY_GROUPS: [libc::c_int; 2] = [1, 3]; // SKNLGRP_INET_TCP_DESTROY, SKNLGRP_INET6_TCP_DESTROY
// Ethernet (14) + IP (20 or 40) + TCP with the timestamp option (32)
const HEADERS_V4: u64 = 66;
const HEADERS_V6: u64 = 86;

pub type Peer = ([u8; 16], u16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sock {
    pub cookie: u64,
    pub inode: u32, // 0: no process holds it any more
    pub peer: Peer,
    pub uid: u32,
    pub rx: u64,
    pub tx: u64,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    Net,
    Local,       // both ends on this machine (loopback)
    Listen(u16), // waits for connections on this port
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_ne_bytes(s.try_into().unwrap()))
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |s| u64::from_ne_bytes(s.try_into().unwrap()))
}

// Remote address of a socket (inet_diag_sockid.idiag_dst) inside the machine: 127.0.0.0/8, ::1, ::ffff:127.x
fn loopback(family: u8, dst: &[u8]) -> bool {
    if family == libc::AF_INET as u8 {
        return dst[0] == 127;
    }
    let v4mapped = dst[..10].iter().all(|b| *b == 0) && dst[10] == 0xff && dst[11] == 0xff;
    (dst[..15].iter().all(|b| *b == 0) && dst[15] == 1) || (v4mapped && dst[12] == 127)
}

// Sockets of one netlink reply buffer; None at the end of the dump (NLMSG_DONE or NLMSG_ERROR)
fn parse(buf: &[u8], out: &mut Vec<Sock>) -> Option<()> {
    let mut o = 0;
    while o + 16 <= buf.len() {
        let len = u32_at(buf, o) as usize;
        let kind = u16::from_ne_bytes([buf[o + 4], buf[o + 5]]);
        if len < 16 || o + len > buf.len() {
            return None;
        }
        if kind == libc::NLMSG_DONE as u16 || kind == libc::NLMSG_ERROR as u16 {
            return None;
        }
        let msg = &buf[o + 16..o + len];
        if matches!(kind, SOCK_DIAG_BY_FAMILY | TCPDIAG_GETSOCK) && msg.len() >= DIAG_MSG_LEN {
            let scope = if msg[1] == TCP_LISTEN {
                Scope::Listen(u16::from_be_bytes([msg[4], msg[5]]))
            } else if loopback(msg[0], &msg[24..40]) {
                Scope::Local
            } else {
                Scope::Net
            };
            // The fields of a listening socket mean something else
            let count = |bytes: u64| if matches!(scope, Scope::Listen(_)) { 0 } else { bytes };
            let (uid, inode) = (u32_at(msg, 64), u32_at(msg, 68));
            let mut a = DIAG_MSG_LEN;
            while a + 4 <= msg.len() {
                let alen = u16::from_ne_bytes([msg[a], msg[a + 1]]) as usize;
                let atype = u16::from_ne_bytes([msg[a + 2], msg[a + 3]]);
                if alen < 4 || a + alen > msg.len() {
                    break;
                }
                // struct tcp_info: tcpi_bytes_acked at 120, tcpi_bytes_received at 128
                // tcpi_segs_out at 136, tcpi_segs_in at 140
                if atype == INET_DIAG_INFO && alen >= 4 + 144 {
                    let info = &msg[a + 4..a + alen];
                    let v4 = msg[0] == libc::AF_INET as u8 || (msg[24..34] == [0; 10] && msg[34..36] == [0xff; 2]);
                    let headers = if v4 { HEADERS_V4 } else { HEADERS_V6 };
                    out.push(Sock {
                        cookie: u64_at(msg, 44),
                        inode,
                        peer: (msg[24..40].try_into().unwrap(), u16::from_be_bytes([msg[6], msg[7]])),
                        uid,
                        rx: count(u64_at(info, 128) + u64::from(u32_at(info, 140)) * headers),
                        tx: count(u64_at(info, 120) + u64::from(u32_at(info, 136)) * headers),
                        scope,
                    });
                }
                a += (alen + 3) & !3;
            }
        }
        o += (len + 3) & !3;
    }
    Some(())
}

// All TCP sockets (IPv4 and IPv6). One dump walks the whole hash table of the kernel (several
// milliseconds, even with ten sockets), so this uses the older request TCPDIAG_GETSOCK, which answers for both families
// at once; SOCK_DIAG_BY_FAMILY would walk it twice.
pub fn sockets() -> Vec<Sock> {
    let mut out = Vec::new();
    // SAFETY: socket(2), the descriptor is closed below
    let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_SOCK_DIAG) };
    if fd < 0 {
        return out;
    }
    // nlmsghdr (16) + inet_diag_req (60): family, src_len, dst_len, ext, inet_diag_sockid (48), states, dbs
    let mut req = [0u8; 76];
    req[0..4].copy_from_slice(&76u32.to_ne_bytes());
    req[4..6].copy_from_slice(&TCPDIAG_GETSOCK.to_ne_bytes());
    req[6..8].copy_from_slice(&((libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16).to_ne_bytes());
    req[19] = 1 << (INET_DIAG_INFO - 1);
    req[68..72].copy_from_slice(&u32::MAX.to_ne_bytes());
    // SAFETY: a zeroed sockaddr_nl (kernel as destination), buffers owned by this function
    unsafe {
        let mut sa: libc::sockaddr_nl = mem::zeroed();
        sa.nl_family = libc::AF_NETLINK as u16;
        let sent = libc::sendto(
            fd,
            req.as_ptr().cast(),
            req.len(),
            0,
            (&raw const sa).cast(),
            mem::size_of::<libc::sockaddr_nl>() as u32,
        );
        let mut buf = vec![0u8; 32768];
        if sent > 0 {
            loop {
                let n = libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0);
                if n <= 0 || parse(&buf[..n as usize], &mut out).is_none() {
                    break;
                }
            }
        }
        libc::close(fd);
    }
    out
}

// The connections that close, announced by the kernel. The messages wait in the buffer of the socket (a few hundred):
// the collector is not woken, it reads them at its next sample.
pub struct Closed(libc::c_int);

impl Closed {
    pub fn listen() -> Option<Closed> {
        // SAFETY: socket(2), setsockopt with an int; the descriptor lives as long as the collector
        unsafe {
            let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
            let fd = libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_SOCK_DIAG);
            if fd < 0 {
                return None;
            }
            for g in DESTROY_GROUPS {
                let (p, len) = ((&raw const g).cast(), mem::size_of::<libc::c_int>() as u32);
                if libc::setsockopt(fd, libc::SOL_NETLINK, libc::NETLINK_ADD_MEMBERSHIP, p, len) != 0 {
                    libc::close(fd);
                    return None;
                }
            }
            Some(Closed(fd))
        }
    }

    pub fn drain(&self, out: &mut Vec<Sock>) {
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: buffer owned by this function
            let n = unsafe { libc::recv(self.0, buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n > 0 {
                parse(&buf[..n as usize], out);
            } else if n == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOBUFS) {
                return; // empty; ENOBUFS only says that messages were lost, the others follow
            }
        }
    }
}

// Bytes per socket between two dumps: a socket absent from the first one was opened in between (all its bytes)
pub fn deltas(prev: &HashMap<u64, Sock>, cur: &HashMap<u64, Sock>) -> Vec<Sock> {
    cur.values()
        .map(|s| match prev.get(&s.cookie) {
            Some(p) => Sock { rx: s.rx.saturating_sub(p.rx), tx: s.tx.saturating_sub(p.tx), ..*s },
            None => *s,
        })
        .filter(|s| s.rx + s.tx > 0)
        .collect()
}

// Socket inode -> pid for the processes whose descriptors we can read, looking only for `wanted`
pub fn owners(pids: impl Iterator<Item = u32>, wanted: &[u32], out: &mut HashMap<u32, u32>) {
    let mut left = wanted.len();
    for pid in pids {
        if left == 0 {
            break;
        }
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        for fd in fds.flatten() {
            let Ok(link) = fs::read_link(fd.path()) else { continue };
            let Some(ino) = link.to_str().and_then(|l| l.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u32>().ok()) else {
                continue;
            };
            if wanted.contains(&ino) && out.insert(ino, pid).is_none() {
                left = left.saturating_sub(1);
            }
        }
    }
}

pub fn user_name(uid: u32) -> String {
    fs::read_to_string("/etc/passwd")
        .unwrap_or_default()
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 2 && f[2].parse() == Ok(uid)).then(|| f[0].to_string())
        })
        .unwrap_or_else(|| uid.to_string())
}

pub fn default_iface() -> Option<String> {
    fs::read_to_string("/proc/net/route").ok()?.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() > 1 && f[1] == "00000000").then(|| f[0].to_string())
    })
}

pub fn iface_bytes(iface: &str) -> (u64, u64) {
    let c = |name: &str| {
        fs::read_to_string(format!("/sys/class/net/{iface}/statistics/{name}"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    };
    (c("rx_bytes"), c("tx_bytes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(cookie: u64, inode: u32, uid: u32, rx: u64, tx: u64, segs: u32) -> Vec<u8> {
        let mut m = vec![0u8; 16 + DIAG_MSG_LEN + 4 + 144];
        let len = m.len() as u32;
        m[0..4].copy_from_slice(&len.to_ne_bytes());
        m[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
        let d = 16;
        m[d] = libc::AF_INET as u8;
        m[d + 6..d + 8].copy_from_slice(&443u16.to_be_bytes());
        m[d + 24] = 93; // remote 93.x.x.x
        m[d + 44..d + 52].copy_from_slice(&cookie.to_ne_bytes());
        m[d + 64..d + 68].copy_from_slice(&uid.to_ne_bytes());
        m[d + 68..d + 72].copy_from_slice(&inode.to_ne_bytes());
        let a = d + DIAG_MSG_LEN;
        m[a..a + 2].copy_from_slice(&(4u16 + 144).to_ne_bytes());
        m[a + 2..a + 4].copy_from_slice(&INET_DIAG_INFO.to_ne_bytes());
        let i = a + 4;
        m[i + 120..i + 128].copy_from_slice(&tx.to_ne_bytes());
        m[i + 128..i + 136].copy_from_slice(&rx.to_ne_bytes());
        m[i + 136..i + 140].copy_from_slice(&segs.to_ne_bytes());
        m[i + 140..i + 144].copy_from_slice(&segs.to_ne_bytes());
        m
    }

    fn sock(cookie: u64, rx: u64, tx: u64) -> Sock {
        let mut ip = [0; 16];
        ip[0] = 93;
        Sock { cookie, inode: 7, peer: (ip, 443), uid: 1000, rx, tx, scope: Scope::Net }
    }

    #[test]
    fn parses_tcp_info_bytes_with_headers() {
        let mut buf = msg(1, 7, 1000, 500, 20, 0);
        buf.extend(msg(2, 7, 1000, 1, 2, 10));
        let mut out = Vec::new();
        assert!(parse(&buf, &mut out).is_some());
        assert_eq!(out, vec![sock(1, 500, 20), sock(2, 661, 662)]);
    }

    #[test]
    fn tells_local_and_listening_sockets() {
        let mut local = msg(1, 7, 1000, 500, 20, 0);
        local[16 + 24] = 127;
        let mut server = msg(2, 8, 1000, 500, 20, 3);
        server[16 + 1] = TCP_LISTEN;
        server[16 + 4..16 + 6].copy_from_slice(&1143u16.to_be_bytes());
        let mut out = Vec::new();
        parse(&[local, server].concat(), &mut out);
        assert_eq!(out.iter().map(|s| (s.scope, s.rx)).collect::<Vec<_>>(), [(Scope::Local, 500), (Scope::Listen(1143), 0)]);
    }

    #[test]
    fn deltas_count_new_sockets_whole() {
        let prev: HashMap<u64, Sock> = [(1, sock(1, 100, 10))].into();
        let cur: HashMap<u64, Sock> = [(1, sock(1, 150, 10)), (2, sock(2, 5, 0))].into();
        let mut d = deltas(&prev, &cur);
        d.sort_by_key(|s| s.cookie);
        assert_eq!(d, vec![sock(1, 50, 0), sock(2, 5, 0)]);
    }

    // The kernel announces a closed connection to a normal user: the collector relies on it
    #[test]
    fn closed_connections_can_be_listened_to() {
        let c = Closed::listen().expect("sock_diag multicast group");
        c.drain(&mut Vec::new());
    }
}
