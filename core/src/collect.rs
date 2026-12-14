// The collector: one sample every 30 s (5 s while someone watches, see `fast`), a keyframe with the heavier details
// every 10 minutes, the text appended to the file of the day every 10 minutes, downsampling every 6 hours.
// One thread, nice 19, no timer between two samples.
use crate::{
    machine::{self, Sensors},
    net::{self, Scope, Sock},
    procs::{self, GroupId, Kind, Proc},
    store::{self, Detail, GroupRow, Machine},
    traffic::{self, Counter, Entry},
    versions::Versions,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    os::unix::io::AsRawFd,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SLOW: Duration = Duration::from_secs(30);
const FAST: Duration = Duration::from_secs(5);
const KEYFRAME: u64 = 600;
const FLUSH: u64 = 600;
const COMPACT: u64 = 6 * 3600;
const CHECK: u64 = 3600;
// Bytes on the interface before the sockets are read again (the read is the costly part of a sample)
const NET_MIN: u64 = 256 * 1024;
const PEERS_MAX: usize = 1024;
// Bytes between a program and a local server in one keyframe before the link is written
const LINK_MIN: u64 = 1024;

static STOP: AtomicBool = AtomicBool::new(false);
static FLUSH_NOW: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}
extern "C" fn on_flush(_: libc::c_int) {
    FLUSH_NOW.store(true, Ordering::SeqCst);
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// Fast samples while the file `fast` was touched less than a minute ago (the window touches it while open)
fn interval(dir: &Path) -> Duration {
    let fresh = fs::metadata(dir.join("fast"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < Duration::from_secs(60));
    if fresh { FAST } else { SLOW }
}

#[derive(Default)]
struct State {
    first: bool,
    prev: HashMap<u32, Proc>,
    no_io: HashMap<(u32, u64), ()>,
    names: HashMap<(u32, u64), String>,
    groups: HashMap<(u32, u64), GroupId>,
    socks: HashMap<u64, Sock>,                    // by cookie, at the last dump
    owners: HashMap<u64, Option<(u32, GroupId)>>, // cookie -> process and group (None: searched, not found)
    peers: HashMap<net::Peer, GroupId>,           // last known owner of a remote address, for short connections
    counter: Option<Counter>,
    counts: Option<HashMap<u64, (u64, u64)>>, // received and sent by cookie, at the last reading of the counter
    past: HashMap<u32, GroupId>,              // groups of the processes seen since that reading
    listener: Option<net::Closed>,
    closed: Vec<Sock>,                        // final counters of the connections closed since the last dump
    links: BTreeMap<(GroupId, GroupId), u64>, // client, local server -> bytes since the last keyframe
    users: HashMap<u32, String>,
    packages: Versions,
    versions: HashMap<GroupId, String>, // last version written of each live group
    iface: Option<(String, u64, u64)>,
    pending: (u64, u64), // interface bytes (down, up) since the sockets were last read
    counters: machine::Counters,
    written: HashMap<GroupId, (u64, u64)>, // rss, procs of the last line written
    live: HashSet<GroupId>,
    detail_prev: HashMap<(u32, u64), (u64, u64)>, // slices, gpu ns at the previous keyframe
    last_key: u64,
    last_day: String,
    suspended: u64,
}

pub fn run() -> i32 {
    let dir = store::dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("fili-stats: {}: {e}", dir.display());
        return 1;
    }
    // One collector per user: the lock lives as long as the process
    let lock = match OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("collector.pid")) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("fili-stats: lock: {e}");
            return 1;
        }
    };
    // SAFETY: flock on a descriptor we own
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        eprintln!("fili-stats: the collector is already running");
        return 0;
    }
    let _ = lock.set_len(0);
    let _ = (&lock).write_all(format!("{}\n", std::process::id()).as_bytes());
    // SAFETY: plain signal handlers that only store to atomics; nice and mallopt have no precondition
    unsafe {
        // Large blocks (the list of the sockets, every sample) go back to the system: by default glibc raises this limit once
        // one is freed, then keeps them in the heap for good
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(s, on_stop as *const () as libc::sighandler_t);
        }
        libc::signal(libc::SIGUSR1, on_flush as *const () as libc::sighandler_t);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN); // a niri socket that closes must not end the collector
        libc::signal(libc::SIGCHLD, libc::SIG_IGN); // `check` is never waited for
        libc::nice(19);
    }

    let (page_kb, hz) = (procs::page_kb(), procs::clock_hz());
    let sensors = Sensors::find();
    let mut st = State { first: true, suspended: machine::suspended_s(), listener: net::Closed::listen(), ..Default::default() };
    let mut buf = String::with_capacity(4096);
    let mut out = String::with_capacity(64 * 1024);
    let mut out_day = String::new();
    let mut last_tick = Instant::now();
    let (mut last_flush, mut last_compact, mut last_check) = (now(), 0u64, now());

    loop {
        let t = now();
        let day = store::day_of(t);
        if day != out_day && !out.is_empty() {
            flush(&dir, &out_day, hz, &mut out);
        }
        out_day = day.clone();
        let dt = last_tick.elapsed();
        last_tick = Instant::now();
        sample(&mut st, &sensors, page_kb, t, &day, dt, &mut buf, &mut out);

        if t.saturating_sub(last_flush) >= FLUSH || FLUSH_NOW.swap(false, Ordering::SeqCst) {
            flush(&dir, &out_day, hz, &mut out);
            last_flush = t;
        }
        if t.saturating_sub(last_compact) >= COMPACT {
            apart("compact");
            last_compact = t;
        }
        if t.saturating_sub(last_check) >= CHECK {
            flush(&dir, &out_day, hz, &mut out);
            apart("check");
            last_check = t;
        }
        // Sleep until the next sample; a signal ends the sleep early (nanosleep is never restarted)
        let wait = interval(&dir).saturating_sub(last_tick.elapsed());
        let ts = libc::timespec { tv_sec: wait.as_secs() as libc::time_t, tv_nsec: wait.subsec_nanos() as libc::c_long };
        // SAFETY: valid timespec; the remainder is not needed
        unsafe { libc::nanosleep(&ts, std::ptr::null_mut()) };
        while !STOP.load(Ordering::SeqCst) && FLUSH_NOW.load(Ordering::SeqCst) {
            FLUSH_NOW.store(false, Ordering::SeqCst);
            flush(&dir, &out_day, hz, &mut out);
            last_flush = now();
            let rest = interval(&dir).saturating_sub(last_tick.elapsed());
            if rest.is_zero() {
                break;
            }
            let ts = libc::timespec { tv_sec: rest.as_secs() as libc::time_t, tv_nsec: rest.subsec_nanos() as libc::c_long };
            // SAFETY: as above
            unsafe { libc::nanosleep(&ts, std::ptr::null_mut()) };
        }
        if STOP.load(Ordering::SeqCst) {
            store::line_e(&mut out, now(), "collector", "stop");
            flush(&dir, &out_day, hz, &mut out);
            return 0;
        }
    }
}

// Work on the history, in a process of its own: the days it reads would stay in the memory of the collector
fn apart(command: &str) {
    let exe = std::env::current_exe().ok().filter(|p| p.exists()).unwrap_or_else(|| "fili-stats".into());
    let _ = Command::new(exe).arg(command).stdin(Stdio::null()).stdout(Stdio::null()).spawn();
}

fn flush(dir: &Path, day: &str, hz: u64, out: &mut String) {
    if out.is_empty() || day.is_empty() {
        return;
    }
    if let Err(e) = store::append(dir, day, hz, out) {
        eprintln!("fili-stats: write: {e}");
    }
    out.clear();
}

#[allow(clippy::too_many_arguments)]
fn sample(st: &mut State, sensors: &Sensors, page_kb: u64, t: u64, day: &str, dt: Duration, buf: &mut String, out: &mut String) {
    let first = st.first;
    st.first = false;
    let dt_ms = if first { 0 } else { dt.as_millis() as u64 };
    let procs = procs::scan(page_kb, buf, &st.prev, &mut st.no_io);

    // Group of every process (kept for its whole life: a daemon that detaches stays with what started it)
    st.groups.retain(|(pid, start), _| procs.get(pid).is_some_and(|p| p.start == *start));
    st.names.retain(|(pid, start), _| procs.get(pid).is_some_and(|p| p.start == *start));
    let mut pid_group: HashMap<u32, GroupId> = HashMap::with_capacity(procs.len());
    let mut started: Vec<u32> = Vec::new();
    for (&pid, p) in &procs {
        let key = (pid, p.start);
        let g = match st.groups.get(&key) {
            Some(g) => g.clone(),
            None => {
                let g = procs::group_of(pid, &procs, &mut st.names);
                st.groups.insert(key, g.clone());
                started.push(pid);
                g
            }
        };
        pid_group.insert(pid, g);
    }

    // Version of the applications and services that start (a daemon keeps the one it was started with), again on a new day
    if day != st.last_day {
        for (g, v) in &st.versions {
            store::line_e(out, t, "version", &format!("{}:{} {v}", g.kind, g.name));
        }
    }
    for pid in started {
        let g = &pid_group[&pid];
        // Only the first process of the group: its helpers may come from other packages
        if !matches!(g.kind, 'a' | 's') || pid_group.get(&procs[&pid].ppid) == Some(g) {
            continue;
        }
        if let Some(v) = st.packages.of(&g.name, pid)
            && st.versions.get(g) != Some(&v)
        {
            store::line_e(out, t, "version", &format!("{}:{} {v}", g.kind, g.name));
            st.versions.insert(g.clone(), v);
        }
    }

    // CPU and disk deltas per group; children that ended are caught through cutime/cstime of their parent
    let mut rows: BTreeMap<GroupId, GroupRow> = BTreeMap::new();
    let mut gone_by_parent: HashMap<u32, u64> = HashMap::new();
    for (pid, p) in &st.prev {
        if !procs.get(pid).is_some_and(|c| c.start == p.start) {
            *gone_by_parent.entry(p.ppid).or_default() += p.ticks + p.cticks;
        }
    }
    for (pid, p) in &procs {
        let g = &pid_group[pid];
        let row = rows.entry(g.clone()).or_default();
        row.procs += 1;
        row.rss += p.rss_kb;
        if first {
            continue;
        }
        match st.prev.get(pid).filter(|q| q.start == p.start) {
            Some(q) => {
                let children = p.cticks.saturating_sub(q.cticks).saturating_sub(gone_by_parent.get(pid).copied().unwrap_or(0));
                row.cpu += p.ticks.saturating_sub(q.ticks) + children;
                row.rd += p.rd.saturating_sub(q.rd);
                row.wr += p.wr.saturating_sub(q.wr);
            }
            None => {
                row.cpu += p.ticks + p.cticks;
                row.rd += p.rd;
                row.wr += p.wr;
            }
        }
    }
    for r in rows.values_mut() {
        r.rss_max = r.rss;
    }

    // Network
    let iface = net::default_iface().map(|i| {
        let (rx, tx) = net::iface_bytes(&i);
        (i, rx, tx)
    });
    let (mut rx, mut tx) = (0, 0);
    if let (Some((name, r1, t1)), Some((pname, r0, t0))) = (&iface, &st.iface)
        && name == pname
    {
        rx = r1.saturating_sub(*r0);
        tx = t1.saturating_sub(*t0);
    }
    st.iface = iface;
    st.pending.0 += rx;
    st.pending.1 += tx;
    if let Some(l) = &st.listener {
        l.drain(&mut st.closed);
    }
    // Almost nothing since the last read: the counters are cumulative, the next read catches up
    let due = t.saturating_sub(st.last_key) >= KEYFRAME;
    if first || due || st.pending.0 + st.pending.1 >= NET_MIN {
        if first || due {
            st.counter = Counter::open(); // again now and then: it may have been started, or started again
        }
        let known = match st.counter.as_ref().and_then(Counter::read) {
            Some(list) => from_counter(st, &list, first || due, &mut rows, &procs, &pid_group),
            None => {
                // What the counter already attributed is not counted twice
                let fresh = first || st.counts.take().is_some();
                let sum = from_sockets(st, Some(&mut rows).filter(|_| !fresh), &procs, &pid_group);
                (!fresh).then_some(sum)
            }
        };
        let (prx, ptx) = std::mem::take(&mut st.pending);
        if let Some((rx, tx)) = known
            && (prx > rx || ptx > tx)
        {
            let other = rows.entry(GroupId { kind: Kind::Other.code(), name: "other-traffic".into() }).or_default();
            other.rx = prx.saturating_sub(rx);
            other.tx = ptx.saturating_sub(tx);
        }
    }

    // Focus and lock
    let secs = dt_ms / 1000;
    let swaylock = procs.values().any(|p| p.comm == "swaylock");
    let locked = machine::locked(swaylock);
    if !first
        && !locked
        && let Some(g) = machine::focused_pid().and_then(|pid| pid_group.get(&pid))
        && let Some(r) = rows.get_mut(g)
    {
        r.focus_s += secs;
    }

    // Machine
    let c = machine::counters(buf);
    let (mem_kb, swap_kb) = machine::memory(buf);
    let p = st.counters;
    let m = Machine {
        cpu_busy: c.cpu_busy.saturating_sub(p.cpu_busy) * (!first as u64),
        cpu_total: machine::cpu_total(p.cpu_total, c.cpu_total, dt_ms) * (!first as u64),
        mem_kb,
        swap_kb,
        psi_cpu: c.psi_cpu.saturating_sub(p.psi_cpu) * (!first as u64),
        psi_mem: c.psi_mem.saturating_sub(p.psi_mem) * (!first as u64),
        psi_mem_full: c.psi_mem_full.saturating_sub(p.psi_mem_full) * (!first as u64),
        psi_io: c.psi_io.saturating_sub(p.psi_io) * (!first as u64),
        rx,
        tx,
        bat_mw: sensors.battery_mw(),
        temp_c: sensors.temp_c(),
        freq_mhz: sensors.freq_mhz(),
        locked_s: if locked { secs } else { 0 },
        throttle_ms: c.throttle_ms.saturating_sub(p.throttle_ms) * (!first as u64),
    };
    st.counters = c;

    // Events
    if first {
        store::line_e(out, t, "collector", concat!("start ", env!("CARGO_PKG_VERSION")));
    }
    let susp = machine::suspended_s();
    if susp > st.suspended + 5 {
        store::line_e(out, t, "sleep", &(susp - st.suspended).to_string());
    }
    st.suspended = susp;
    let live: HashSet<GroupId> =
        rows.iter().filter(|(g, r)| r.procs > 0 && !matches!(g.kind, 'u' | 'o')).map(|(g, _)| g.clone()).collect();
    if !first {
        for g in live.difference(&st.live) {
            store::line_e(out, t, "start", &format!("{}:{}", g.kind, g.name));
        }
        for g in st.live.difference(&live) {
            store::line_e(out, t, "end", &format!("{}:{}", g.kind, g.name));
            rows.entry(g.clone()).or_default(); // procs 0: the group ended, its last traffic stays
        }
    }
    st.live = live;

    // Sample lines
    let key = first || t.saturating_sub(st.last_key) >= KEYFRAME || st.last_day != day;
    st.last_day = day.to_string();
    store::line_t(out, t, dt_ms, key);
    store::line_m(out, &m);
    for (g, r) in &rows {
        let last = st.written.get(g).copied();
        let changed = match last {
            None => true,
            Some((rss, procs)) => procs != r.procs || rss.abs_diff(r.rss) >= 1024.max(rss / 50),
        };
        let net_only = matches!(g.kind, 'u' | 'o');
        if (key && !net_only) || r.active() || (changed && !net_only) {
            store::line_g(out, g, r, false);
            st.written.insert(g.clone(), (r.rss, r.procs));
        }
    }
    st.written.retain(|g, _| rows.get(g).is_some_and(|r| r.procs > 0));
    if key {
        keyframe(st, &procs, &pid_group, buf, out);
        for ((client, server), bytes) in std::mem::take(&mut st.links).into_iter().filter(|(_, b)| *b >= LINK_MIN) {
            let detail = format!("{}:{} {}:{} {bytes}", client.kind, client.name, server.kind, server.name);
            store::line_e(out, t, "link", &detail);
        }
        st.last_key = t;
    }
    st.prev = procs;
    if st.counter.is_some() {
        st.past.extend(pid_group);
    }
}

type Rows = BTreeMap<GroupId, GroupRow>;

// Traffic of each group by the counter in the kernel (traffic.rs): the sum that found its owner, None the first time.
// The sockets of sock_diag are then only read for what it does not know: the links to local servers, at the keyframes, and
// the owner of the connections a server accepted.
fn from_counter(
    st: &mut State,
    list: &[(u64, Entry)],
    links: bool,
    rows: &mut Rows,
    procs: &HashMap<u32, Proc>,
    pid_group: &HashMap<u32, GroupId>,
) -> Option<(u64, u64)> {
    owners_by_pid(st, list, procs, pid_group);
    let news: Vec<(u64, &Entry, u64, u64)> = match &st.counts {
        Some(old) => list
            .iter()
            .map(|(cookie, e)| (*cookie, e, traffic::delta(old.get(cookie), e)))
            .filter(|(_, _, (rx, tx))| rx + tx > 0)
            .map(|(cookie, e, (rx, tx))| (cookie, e, rx, tx))
            .collect(),
        None => Vec::new(),
    };
    let unknown: u64 = news.iter().filter(|n| !st.owners.contains_key(&n.0)).map(|n| n.2 + n.3).sum();
    if links || unknown >= NET_MIN {
        from_sockets(st, None, procs, pid_group);
        owners_by_pid(st, list, procs, pid_group); // it only kept the owners of the sockets it knows
    }
    st.past.clear();
    // SAFETY: getuid has no precondition
    let me = unsafe { libc::getuid() };
    let mut sum = (0, 0);
    for (cookie, e, rx, tx) in news {
        let g = match st.owners.get(&cookie) {
            Some(Some((_, g))) => g.clone(),
            _ if e.uid != me => user_group(st, e.uid),
            _ => continue, // accepted by a server that is gone, or older than the counter: in the other traffic
        };
        let row = rows.entry(g).or_default();
        row.rx += rx;
        row.tx += tx;
        sum = (sum.0 + rx, sum.1 + tx);
    }
    let counts: HashMap<u64, (u64, u64)> = list.iter().map(|(cookie, e)| (*cookie, (e.rx, e.tx))).collect();
    st.owners.retain(|cookie, _| counts.contains_key(cookie) || st.socks.contains_key(cookie));
    st.counts.replace(counts).map(|_| sum)
}

// Owner of the connections by the process that opened them, even when it ended since the last reading, or was never seen: the
// kernel kept its name and its parents. Found once: the number of an ended process is given again to another one
fn owners_by_pid(st: &mut State, list: &[(u64, Entry)], procs: &HashMap<u32, Proc>, pid_group: &HashMap<u32, GroupId>) {
    for (cookie, e) in list.iter().filter(|(_, e)| e.pid != 0) {
        if matches!(st.owners.get(cookie), Some(Some(_))) {
            continue;
        }
        let seen = pid_group.get(&e.pid).or_else(|| st.past.get(&e.pid)).cloned();
        let g = seen.or_else(|| e.program().map(|name| procs::group_of_ended(&name, &e.lineage(), procs)));
        if let Some(g) = g {
            st.owners.insert(*cookie, Some((e.pid, g)));
        }
    }
}

// The TCP sockets by sock_diag: the traffic of each group in `rows` when it is asked for, and always the links between the
// programs and the local servers
fn from_sockets(
    st: &mut State,
    mut rows: Option<&mut Rows>,
    procs: &HashMap<u32, Proc>,
    pid_group: &HashMap<u32, GroupId>,
) -> (u64, u64) {
    let first = st.socks.is_empty();
    let mut socks: HashMap<u64, Sock> = net::sockets().into_iter().map(|s| (s.cookie, s)).collect();
    find_owners(st, &socks, procs, pid_group);
    let closed = std::mem::take(&mut st.closed);
    socks.extend(closed.iter().map(|s| (s.cookie, *s)));
    let mut sum = (0, 0);
    if !first {
        let owner_of = |cookie: &u64| st.owners.get(cookie).and_then(|o| o.as_ref()).map(|(_, g)| g);
        let servers: HashMap<u16, &GroupId> = socks
            .values()
            .filter_map(|s| if let Scope::Listen(port) = s.scope { Some((port, owner_of(&s.cookie)?)) } else { None })
            .collect();
        for s in net::deltas(&st.socks, &socks) {
            let owner = owner_of(&s.cookie);
            if s.scope != Scope::Net {
                // Seen from the client: its remote port is the one a server listens on
                if let (Some(client), Some(server)) = (owner, servers.get(&s.peer.1))
                    && client != *server
                    && server.kind != Kind::Users.code()
                {
                    *st.links.entry((client.clone(), (*server).clone())).or_default() += s.rx + s.tx;
                }
                continue;
            }
            let Some(rows) = &mut rows else { continue };
            // Owner unknown: counted in the other traffic
            let Some(g) = owner.or_else(|| st.peers.get(&s.peer)) else { continue };
            let row = rows.entry(g.clone()).or_default();
            row.rx += s.rx;
            row.tx += s.tx;
            sum = (sum.0 + s.rx, sum.1 + s.tx);
        }
    }
    for s in &closed {
        socks.remove(&s.cookie);
    }
    st.owners.retain(|cookie, _| socks.contains_key(cookie) || st.counts.as_ref().is_some_and(|c| c.contains_key(cookie)));
    st.socks = socks;
    sum
}

fn user_group(st: &mut State, uid: u32) -> GroupId {
    let name = st.users.entry(uid).or_insert_with(|| net::user_name(uid)).clone();
    GroupId { kind: Kind::Users.code(), name }
}

// Process and group of the sockets seen for the first time
fn find_owners(st: &mut State, socks: &HashMap<u64, Sock>, procs: &HashMap<u32, Proc>, pid_group: &HashMap<u32, GroupId>) {
    // SAFETY: getuid has no precondition
    let me = unsafe { libc::getuid() };
    let new: Vec<&Sock> = socks.values().filter(|s| s.inode != 0 && !st.owners.contains_key(&s.cookie)).collect();
    let wanted: Vec<u32> = new.iter().filter(|s| s.uid == me).map(|s| s.inode).collect();
    let mut pids = HashMap::new();
    if !wanted.is_empty() {
        let known: HashSet<u32> = st.owners.values().flatten().map(|(pid, _)| *pid).filter(|&p| p != 0).collect();
        // Kernel threads and unreadable processes never
        let readable = |pid: &u32| {
            let p = &procs[pid];
            p.ppid != 2 && *pid != 2 && !st.no_io.contains_key(&(*pid, p.start))
        };
        // A new socket is usually opened by a new process or one that owns sockets already: those first
        let fresh = procs.keys().copied().filter(|p| !st.prev.contains_key(p) && readable(p));
        let owning = procs.keys().copied().filter(|p| st.prev.contains_key(p) && known.contains(p) && readable(p));
        let rest = procs.keys().copied().filter(|p| st.prev.contains_key(p) && !known.contains(p) && readable(p));
        net::owners(fresh.chain(owning).chain(rest), &wanted, &mut pids);
    }
    if st.peers.len() > PEERS_MAX {
        st.peers.clear();
    }
    for s in new {
        let owner = if s.uid == me {
            pids.get(&s.inode).and_then(|pid| Some((*pid, pid_group.get(pid)?.clone())))
        } else {
            Some((0, user_group(st, s.uid)))
        };
        if s.scope == Scope::Net
            && let Some((_, g)) = &owner
        {
            st.peers.insert(s.peer, g.clone());
        }
        // Not found (closed already, or held by a process we cannot read): never searched again
        st.owners.insert(s.cookie, owner);
    }
}

// Heavier details of every group: anonymous memory, swap, threads, descriptors, wakeups and GPU time since the last keyframe
fn keyframe(st: &mut State, procs: &HashMap<u32, Proc>, pid_group: &HashMap<u32, GroupId>, buf: &mut String, out: &mut String) {
    let mut details: BTreeMap<GroupId, Detail> = BTreeMap::new();
    let mut gpu_clients = Vec::new();
    let mut seen = HashMap::with_capacity(procs.len());
    let first = st.detail_prev.is_empty();
    for (&pid, p) in procs {
        if pid == 2 || p.ppid == 2 {
            continue;
        }
        let d = procs::detail(pid, buf, &mut gpu_clients);
        let key = (pid, p.start);
        let (wake, gpu) = match st.detail_prev.get(&key) {
            Some(&(s0, g0)) => (d.slices.saturating_sub(s0), d.gpu_ns.saturating_sub(g0)),
            None if first => (0, 0),
            None => (d.slices, d.gpu_ns),
        };
        seen.insert(key, (d.slices, d.gpu_ns));
        let g = details.entry(pid_group[&pid].clone()).or_default();
        g.own += d.own_kb;
        g.swap += d.swap_kb;
        g.threads += p.threads;
        g.fds += d.fds;
        g.wake += wake;
        g.gpu_ms += gpu / 1_000_000;
    }
    st.detail_prev = seen;
    for (g, d) in &details {
        store::line_k(out, g, d);
    }
}
