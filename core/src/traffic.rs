// The traffic counter in the kernel: three tiny eBPF programs on the root cgroup add up the bytes of every socket, TCP, UDP
// and QUIC alike, with the process that opened it. Loading them takes root, once, at boot (`fili-stats traffic on`, the runit
// service `fili-stats`); nothing of ours stays running as root. They only count: every packet is let through, no address, no
// port and no content is kept. The map is readable by everyone through bpffs, the collector opens it read only. Without it the
// collector falls back on the TCP counters of sock_diag (net.rs).
// The programs are written as instructions below: no compiler, no library, nothing to parse at run time.
// Kernel ABI: the structures of netlink and bpf fix the integer widths; every value cast fits them
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
use crate::btf;
use std::{
    ffi::CString,
    fs, io, mem,
    os::unix::fs::PermissionsExt,
    os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::Path,
};

const BPFFS: &str = "/sys/fs/bpf";
const CGROUP: &str = "/sys/fs/cgroup";
const DIR: &str = "/sys/fs/bpf/fili-stats";
// The name carries the layout of Entry: a collector older or newer than the counter does not misread it
const MAP: &str = "/sys/fs/bpf/fili-stats/sockets-3";
const ENTRIES: u32 = 8192;

// What the map holds for one socket, under its cookie (the same as in sock_diag)
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Entry {
    pub rx: u64, // whole frames, as the interface counts them
    pub tx: u64,
    pub pid: u32, // process that opened it; 0: accepted by a server, or opened before the counter
    pub uid: u32,
    pub comm: [u8; 16], // name of that program when it opened it: still known once it has ended; empty with pid 0
    pub parents: [u32; PARENTS], // its parent, the parent of that one...: who is behind a `curl` that has ended. 0: none
    pub names: [[u8; 16]; NAMED],
}
pub const PARENTS: usize = 6;
const NAMED: usize = 4; // the closest ones keep their name too: they may have ended as well
impl Entry {
    pub fn program(&self) -> Option<String> {
        text(&self.comm)
    }
    // Its parents, the closest first, with their name when the kernel kept it
    pub fn lineage(&self) -> Vec<(u32, Option<String>)> {
        let names = self.names.iter().map(text).chain(std::iter::repeat(None));
        self.parents.iter().copied().zip(names).take_while(|(pid, _)| *pid != 0).collect()
    }
}
fn text(comm: &[u8; 16]) -> Option<String> {
    let end = comm.iter().position(|&b| b == 0).unwrap_or(comm.len());
    (end > 0).then(|| crate::procs::clean(&String::from_utf8_lossy(&comm[..end])))
}
const VALUE: usize = mem::size_of::<Entry>();

// ---- the system call ----

const MAP_CREATE: libc::c_int = 0;
const PROG_LOAD: libc::c_int = 5;
const OBJ_PIN: libc::c_int = 6;
const OBJ_GET: libc::c_int = 7;
const MAP_LOOKUP_BATCH: libc::c_int = 24;
const LINK_CREATE: libc::c_int = 28;

const LRU_HASH: u32 = 9;
const RDONLY: u32 = 1 << 3;
const PROG_SKB: u32 = 8;
const PROG_SOCK: u32 = 9;
const INGRESS: u32 = 0;
const EGRESS: u32 = 1;
const SOCK_CREATE: u32 = 2;

// union bpf_attr, filled by offset
#[repr(C, align(8))]
struct Attr([u8; 144]);

impl Attr {
    fn new() -> Attr {
        Attr([0; 144])
    }
    fn u32(mut self, at: usize, v: u32) -> Attr {
        self.0[at..at + 4].copy_from_slice(&v.to_ne_bytes());
        self
    }
    fn ptr<T>(mut self, at: usize, p: *const T) -> Attr {
        self.0[at..at + 8].copy_from_slice(&(p as usize as u64).to_ne_bytes());
        self
    }
    fn name(mut self, at: usize, s: &str) -> Attr {
        self.0[at..at + s.len()].copy_from_slice(s.as_bytes());
        self
    }
    fn fd(&mut self, cmd: libc::c_int) -> io::Result<OwnedFd> {
        // SAFETY: the kernel returned a new descriptor that nothing else owns
        self.call(cmd).map(|fd| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
    }
    fn call(&mut self, cmd: libc::c_int) -> io::Result<libc::c_long> {
        // SAFETY: a zeroed attribute of the given size; the pointers in it outlive the call (held by the callers)
        let r = unsafe { libc::syscall(libc::SYS_bpf, cmd, self.0.as_mut_ptr(), self.0.len()) };
        if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
    }
}

fn pin(fd: &OwnedFd, name: &str) -> io::Result<()> {
    let path = CString::new(name)?;
    Attr::new().ptr(0, path.as_ptr()).u32(8, fd.as_raw_fd() as u32).call(OBJ_PIN).map(|_| ())
}

// ---- the programs ----

// struct bpf_insn: code, destination and source registers, offset, immediate
fn op(code: u8, dst: u8, src: u8, off: i16, imm: i32) -> u64 {
    u64::from(code) | u64::from(dst | src << 4) << 8 | u64::from(off as u16) << 16 | u64::from(imm as u32) << 32
}
fn mov(dst: u8, src: u8) -> u64 {
    op(0xbf, dst, src, 0, 0)
}
fn mov_imm(dst: u8, imm: i32) -> u64 {
    op(0xb7, dst, 0, 0, imm)
}
fn add_imm(dst: u8, imm: i32) -> u64 {
    op(0x07, dst, 0, 0, imm)
}
fn load32(dst: u8, src: u8, off: i16) -> u64 {
    op(0x61, dst, src, off, 0)
}
fn store32(dst: u8, off: i16, src: u8) -> u64 {
    op(0x63, dst, src, off, 0)
}
fn store64(dst: u8, off: i16, src: u8) -> u64 {
    op(0x7b, dst, src, off, 0)
}
fn zero64(dst: u8, off: i16) -> u64 {
    op(0x7a, dst, 0, off, 0)
}
fn call(helper: i32) -> u64 {
    op(0x85, 0, 0, 0, helper)
}
const EXIT: u64 = 0x95;

const LOOKUP: i32 = 1;
const UPDATE: i32 = 2;
const CURRENT_PID: i32 = 14;
const CURRENT_UID: i32 = 15;
const CURRENT_COMM: i32 = 16;
const CURRENT_TASK: i32 = 35;
const READ_KERNEL: i32 = 113;
const SOCKET_COOKIE: i32 = 46;
const SOCKET_UID: i32 = 47;

// Stack of every program: the key at -8, a value at -136, a task at -144
const KEY: i16 = -8;
const NEW: i16 = -136;
const NEW_PID: i16 = NEW + 16;
const NEW_UID: i16 = NEW + 20;
const NEW_COMM: i16 = NEW + 24;
const NEW_PARENTS: i16 = NEW + 40;
const NEW_NAMES: i16 = NEW_PARENTS + 4 * PARENTS as i16;
const TASK: i16 = -144;

// r1 = the map, r2 = the key
fn map_and_key(map: RawFd) -> [u64; 4] {
    [op(0x18, 1, 1, 0, map), 0, mov(2, 10), add_imm(2, i32::from(KEY))]
}

// Each jump to the end is written as `0` offset, then fixed: the end is `r0 = 1; exit` (let the packet or the socket pass)
fn finish(mut code: Vec<u64>, jumps: &[usize]) -> Vec<u64> {
    for &j in jumps {
        code[j] |= ((code.len() - j - 1) as u64) << 16;
    }
    code.extend([mov_imm(0, 1), EXIT]);
    code
}

// One packet: its bytes go to the field of the socket at `field` (0 received, 8 sent)
fn count(map: RawFd, field: i16) -> Vec<u64> {
    const IPV6: i32 = 0x86dd_u16.to_be() as i32;
    // struct __sk_buff: len 0, protocol 16, ifindex 40, gso_segs 164
    let mut c = vec![mov(6, 1), load32(2, 6, 40)];
    let mut to_end = vec![c.len()];
    c.push(op(0x15, 2, 0, 0, 1)); // the loopback interface is always the first
    c.extend([load32(7, 6, 0), add_imm(7, 14)]); // the Ethernet header is not in len
    // A packet joined from several frames has the headers of one: Ethernet 14, IPv4 20 or IPv6 40, TCP with its timestamps 32
    c.extend([
        load32(8, 6, 164),
        op(0xb5, 8, 0, 7, 1),
        mov_imm(9, 66),
        load32(1, 6, 16),
        op(0x55, 1, 0, 1, IPV6),
        mov_imm(9, 86),
    ]);
    c.extend([add_imm(8, -1), op(0x2f, 8, 9, 0, 0), op(0x0f, 7, 8, 0, 0)]);
    c.extend([mov(1, 6), call(SOCKET_COOKIE)]);
    to_end.push(c.len());
    c.push(op(0x15, 0, 0, 0, 0));
    c.push(store64(10, KEY, 0));
    c.extend(map_and_key(map));
    c.push(call(LOOKUP));
    let known = c.len();
    c.push(op(0x55, 0, 0, 0, 0));
    // First packet of a socket that was not seen at its creation
    c.extend([mov(1, 6), call(SOCKET_UID), store32(10, NEW_UID, 0), mov_imm(1, 0), store32(10, NEW_PID, 1)]);
    c.extend([zero64(10, NEW), zero64(10, NEW + 8), zero64(10, NEW_COMM), zero64(10, NEW_COMM + 8)]);
    c.extend(no_parents());
    c.extend(map_and_key(map));
    c.extend([mov(3, 10), add_imm(3, i32::from(NEW)), mov_imm(4, 1), call(UPDATE)]); // 1: only if it is still absent
    c.extend(map_and_key(map));
    c.push(call(LOOKUP));
    to_end.push(c.len());
    c.push(op(0x15, 0, 0, 0, 0));
    c[known] |= ((c.len() - known - 1) as u64) << 16;
    c.push(op(0xdb, 0, 7, field, 0)); // atomic add: several CPUs may carry the same socket
    finish(c, &to_end)
}

fn no_parents() -> [u64; PARENTS / 2 + 2 * NAMED] {
    std::array::from_fn(|i| zero64(10, NEW_PARENTS + 8 * i as i16))
}

// Copies `size` bytes of the kernel, at r7 + `from`, to the stack at `to`; zeroes when it cannot
fn read_kernel(to: i16, size: i32, from: u32) -> [u64; 6] {
    [mov(1, 10), add_imm(1, i32::from(to)), mov_imm(2, size), mov(3, 7), add_imm(3, from as i32), call(READ_KERNEL)]
}

// One new socket: who opens it, and from which programs when the place of the fields in the kernel is known
fn created(map: RawFd, task: Option<btf::Task>) -> Vec<u64> {
    let mut c = vec![call(SOCKET_COOKIE), store64(10, KEY, 0)];
    c.extend([call(CURRENT_PID), op(0x77, 0, 0, 0, 32), store32(10, NEW_PID, 0)]);
    c.extend([call(CURRENT_UID), store32(10, NEW_UID, 0), zero64(10, NEW), zero64(10, NEW + 8)]);
    c.extend([mov(1, 10), add_imm(1, i32::from(NEW_COMM)), mov_imm(2, 16), call(CURRENT_COMM)]);
    c.extend(no_parents());
    if let Some(task) = task {
        c.extend([call(CURRENT_TASK), mov(7, 0)]);
        for i in 0..PARENTS as i16 {
            c.extend(read_kernel(TASK, 8, task.parent));
            c.push(op(0x79, 7, 10, TASK, 0)); // r7 = the parent
            c.extend(read_kernel(NEW_PARENTS + 4 * i, 4, task.pid));
            if i < NAMED as i16 {
                c.extend(read_kernel(NEW_NAMES + 16 * i, 16, task.comm));
            }
        }
    }
    c.extend(map_and_key(map));
    c.extend([mov(3, 10), add_imm(3, i32::from(NEW)), mov_imm(4, 0), call(UPDATE)]);
    finish(c, &[])
}

fn load(name: &str, kind: u32, attach: u32, code: &[u64]) -> io::Result<OwnedFd> {
    let license = c"GPL";
    let attr = || {
        Attr::new()
            .u32(0, kind)
            .u32(4, code.len() as u32)
            .ptr(8, code.as_ptr())
            .ptr(16, license.as_ptr())
            .name(48, name)
            .u32(68, attach)
    };
    attr().fd(PROG_LOAD).map_err(|e| {
        // Once more for the reason
        let mut log = vec![0u8; 65536];
        let _ = attr().u32(24, 1).u32(28, log.len() as u32).ptr(32, log.as_mut_ptr()).fd(PROG_LOAD);
        let log = String::from_utf8_lossy(&log);
        let why = log.trim_end_matches('\0').lines().rev().take(4).collect::<Vec<_>>().join(" | ");
        io::Error::new(e.kind(), format!("{name}: {e} {why}"))
    })
}

// ---- on, off, reading ----

fn step<T>(what: &str, r: io::Result<T>) -> io::Result<T> {
    r.map_err(|e| io::Error::new(e.kind(), format!("{what}: {e}")))
}

fn mount_bpffs() -> io::Result<()> {
    const BPF_FS_MAGIC: i64 = 0xcafe_4a11;
    let path = CString::new(BPFFS)?;
    // SAFETY: statfs fills the zeroed structure; mount reads constant strings
    unsafe {
        let mut s: libc::statfs = mem::zeroed();
        if libc::statfs(path.as_ptr(), &raw mut s) == 0 && s.f_type as i64 == BPF_FS_MAGIC {
            return Ok(());
        }
        let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        if libc::mount(c"bpf".as_ptr(), path.as_ptr(), c"bpf".as_ptr(), flags, c"mode=0755".as_ptr().cast()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

// Loads and attaches the programs. Whatever fails, nothing stays behind
pub fn on() -> io::Result<()> {
    step(BPFFS, mount_bpffs())?;
    off()?;
    let r = attach();
    if r.is_err() {
        let _ = off();
    }
    r
}

fn attach() -> io::Result<()> {
    let cgroup = step(CGROUP, fs::File::open(CGROUP))?;
    step(DIR, fs::create_dir(DIR))?;
    fs::set_permissions(DIR, fs::Permissions::from_mode(0o755))?;
    let map = Attr::new().u32(0, LRU_HASH).u32(4, 8).u32(8, VALUE as u32).u32(12, ENTRIES).name(28, "fili_stats").fd(MAP_CREATE);
    let map = step("map", map)?;
    let fd = map.as_raw_fd();
    let link = |name: &str, kind: u32, at: u32, code: Vec<u64>| {
        let prog = load(name, kind, at, &code)?;
        let link = Attr::new().u32(0, prog.as_raw_fd() as u32).u32(4, cgroup.as_raw_fd() as u32).u32(8, at).fd(LINK_CREATE);
        // The pin keeps the link, the link keeps the program; removing the pin detaches it
        step(name, link.and_then(|l| pin(&l, &format!("{DIR}/{name}"))))
    };
    // The owner first: without it (kernel before 6.10) the bytes still count, /proc finds the owners
    let task = btf::task();
    let first = link("created", PROG_SOCK, SOCK_CREATE, created(fd, task));
    let made = match first {
        Err(e) if task.is_some() => {
            eprintln!("fili-stats traffic: without the parents: {e}");
            link("created", PROG_SOCK, SOCK_CREATE, created(fd, None))
        }
        r => r,
    };
    if let Err(e) = made {
        eprintln!("fili-stats traffic: {e}");
    }
    link("received", PROG_SKB, INGRESS, count(fd, 0))?;
    link("sent", PROG_SKB, EGRESS, count(fd, 8))?;
    step("map", pin(&map, MAP))?;
    fs::set_permissions(MAP, fs::Permissions::from_mode(0o444))
}

pub fn off() -> io::Result<()> {
    if !Path::new(DIR).exists() {
        return Ok(());
    }
    step(DIR, fs::remove_dir_all(DIR))
}

pub struct Counter(OwnedFd);

impl Counter {
    pub fn open() -> Option<Counter> {
        let path = CString::new(MAP).ok()?;
        Attr::new().ptr(0, path.as_ptr()).u32(12, RDONLY).fd(OBJ_GET).ok().map(Counter)
    }

    // Every socket of the map that carried something, by cookie; None when the kernel refuses. The map also keeps the ones that
    // never did (more than half of it, ended or local): they would only take memory
    #[allow(clippy::large_stack_arrays)] // one batch of the kernel's lookup on the stack: no allocation at every sample
    pub fn read(&self) -> Option<Vec<(u64, Entry)>> {
        const CHUNK: usize = 512;
        let mut out = Vec::new();
        let mut keys = [0u64; CHUNK];
        let mut values = [Entry::default(); CHUNK];
        let (mut from, mut next) = (0u64, 0u64);
        // Twice the size of the map: a bound, entries may come in meanwhile
        for turn in 0..2 * ENTRIES as usize / CHUNK {
            let mut a = Attr::new()
                .ptr(8, &raw mut next)
                .ptr(16, keys.as_mut_ptr())
                .ptr(24, values.as_mut_ptr())
                .u32(32, CHUNK as u32)
                .u32(36, self.0.as_raw_fd() as u32);
            if turn > 0 {
                a = a.ptr(0, &raw const from);
            }
            let r = a.call(MAP_LOOKUP_BATCH);
            let end = match &r {
                Ok(_) => false,
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => true,
                Err(_) => return None,
            };
            let n = u32::from_ne_bytes(a.0[32..36].try_into().unwrap()) as usize;
            out.extend(keys.iter().copied().zip(values).take(n).filter(|(_, e)| e.rx + e.tx > 0));
            if end {
                break;
            }
            from = next;
        }
        Some(out)
    }
}

// Bytes since the last reading. An entry that went down was dropped for lack of room, then made again: all its bytes are new
pub fn delta(old: Option<&(u64, u64)>, e: &Entry) -> (u64, u64) {
    match old {
        Some(&(rx, tx)) if e.rx >= rx && e.tx >= tx => (e.rx - rx, e.tx - tx),
        _ => (e.rx, e.tx),
    }
}

// fili-stats traffic on|off|show
pub fn command(args: &[String]) -> i32 {
    let r = match args.first().map(String::as_str) {
        Some("on") => on(),
        Some("off") => off(),
        Some("show") => match Counter::open().and_then(|c| c.read()) {
            Some(mut list) => {
                list.sort_by_key(|(_, e)| std::cmp::Reverse(e.rx + e.tx));
                println!("{:>14} {:>14} {:>8} {:>6}  PROGRAM [PARENTS]", "RECEIVED", "SENT", "PID", "USER");
                for (_, e) in &list {
                    println!(
                        "{:>14} {:>14} {:>8} {:>6}  {} {:?}",
                        e.rx,
                        e.tx,
                        e.pid,
                        e.uid,
                        e.program().unwrap_or_default(),
                        e.parents
                    );
                }
                Ok(())
            }
            None => Err(io::Error::other("the counter is off (root: fili-stats traffic on)")),
        },
        _ => {
            eprintln!("usage: fili-stats traffic on|off|show");
            return 2;
        }
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("fili-stats traffic: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_are_encoded_as_the_kernel_reads_them() {
        assert_eq!(mov(6, 1).to_le_bytes(), [0xbf, 0x16, 0, 0, 0, 0, 0, 0]);
        assert_eq!(store64(10, -8, 0).to_le_bytes(), [0x7b, 0x0a, 0xf8, 0xff, 0, 0, 0, 0]);
        assert_eq!(mov_imm(0, -1).to_le_bytes(), [0xb7, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    }

    #[test]
    fn every_jump_lands_on_the_end() {
        for code in [count(3, 0), created(3, None), created(3, Some(btf::Task { parent: 1, pid: 2, comm: 3 }))] {
            let end = code.len() - 2;
            assert_eq!(code[end..], [mov_imm(0, 1), EXIT]);
            for (i, c) in code.iter().enumerate().filter(|(_, c)| *c & 0xff == 0x15) {
                assert_eq!(i + 1 + (c >> 16 & 0xffff) as usize, end);
            }
        }
    }

    #[test]
    fn the_name_of_an_ended_program_is_read() {
        let mut e = Entry::default();
        assert_eq!(e.program(), None);
        e.comm[..8].copy_from_slice(b"git push");
        assert_eq!(e.program().as_deref(), Some("git_push"));
        e.comm = *b"git-remote-https"; // no final zero: never read past the end
        assert_eq!(e.program().as_deref(), Some("git-remote-https"));
    }

    #[test]
    fn an_entry_made_again_counts_whole() {
        let e = Entry { rx: 100, tx: 10, ..Default::default() };
        assert_eq!(delta(Some(&(40, 10)), &e), (60, 0));
        assert_eq!(delta(Some(&(400, 5)), &e), (100, 10));
        assert_eq!(delta(None, &e), (100, 10));
    }
}
