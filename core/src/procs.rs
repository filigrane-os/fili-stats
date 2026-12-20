// Processes read from /proc and their grouping into applications and services.
//
// Every 30 s only /proc/PID/stat (all processes) and /proc/PID/io (the user's own) are read: both hold cumulative
// counters, so nothing is lost between two samples. The heavier files (status, smaps_rollup, fd, task/*/schedstat)
// are read for the keyframe, every 10 minutes (see `Detail`).
//
// Grouping. niri double-forks what it spawns, so applications are children of PID 1, not of niri. The group of a
// process is found from the top of its ancestry:
// - kernel threads (children of kthreadd): "kernel";
// - under `runsvdir` -> `runsv NAME`: the runit service NAME, except a login session (`login`), whose programs are
//   grouped like the ones below;
// - under a terminal or multiplexer (foot, fili-term, tmux, herdr...): the first program below its shell (`claude`,
//   `cargo`); the shell alone counts for the terminal;
// - under `conmon`: "containers";
// - otherwise the first program that is not a shell or a wrapper; a `sh -c SCRIPT` is named after the first
//   program of its script (`while :; do quickshell; ...` -> quickshell).
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact
#![allow(clippy::cast_precision_loss)]
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
};

pub const KERNEL: &str = "kernel";

// Programs that only start another one
const WRAPPERS: &[&str] =
    &["sh", "bash", "dash", "zsh", "fish", "env", "setsid", "nohup", "timeout", "nice", "ionice", "dbus-run-sessio", "login"];
const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "fish"];
// Terminals and multiplexers: what runs inside is grouped by its own name
const TERMINALS: &[&str] =
    &["foot", "fili-term", "fili-term-daemo", "alacritty", "kitty", "wezterm-gui", "tmux: server", "herdr", "zellij", "screen"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    App,
    Service,
    Terminal,
    Kernel,
    Containers,
    Users, // network of the sockets of other users (root services)
    Other, // network that no socket explains (UDP, QUIC, closed connections)
}

impl Kind {
    pub fn code(self) -> char {
        match self {
            Kind::App => 'a',
            Kind::Service => 's',
            Kind::Terminal => 't',
            Kind::Kernel => 'k',
            Kind::Containers => 'c',
            Kind::Users => 'u',
            Kind::Other => 'o',
        }
    }
    pub fn from_code(c: char) -> Kind {
        match c {
            's' => Kind::Service,
            't' => Kind::Terminal,
            'k' => Kind::Kernel,
            'c' => Kind::Containers,
            'u' => Kind::Users,
            'o' => Kind::Other,
            _ => Kind::App,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Service => "service",
            Kind::Terminal => "command",
            Kind::Kernel => "kernel",
            Kind::Containers => "containers",
            Kind::Users => "user",
            Kind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupId {
    pub kind: char,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub ppid: u32,
    pub comm: String,
    pub start: u64,  // start time in clock ticks after boot: (pid, start) identifies a process
    pub ticks: u64,  // utime + stime
    pub cticks: u64, // cutime + cstime: children that were waited for
    pub threads: u64,
    pub rss_kb: u64,
    pub rd: u64, // bytes read from storage (/proc/PID/io read_bytes)
    pub wr: u64, // bytes written to storage, cancelled writes removed
}

// Reads a small /proc file into a reused buffer (no allocation per read)
pub fn read_into(path: &str, buf: &mut String) -> bool {
    buf.clear();
    File::open(path).and_then(|mut f| f.read_to_string(buf)).is_ok()
}

// Parses /proc/PID/stat. The name is between the first "(" and the last ")" (it can hold spaces or parentheses).
pub fn parse_stat(stat: &str, page_kb: u64) -> Option<Proc> {
    let (a, b) = (stat.find('(')?, stat.rfind(')')?);
    let f: Vec<&str> = stat.get(b + 2..)?.split_whitespace().collect();
    if f.len() < 22 {
        return None;
    }
    let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
    Some(Proc {
        ppid: u32::try_from(n(1)).unwrap_or(0),
        comm: stat[a + 1..b].to_string(),
        start: n(19),
        ticks: n(11) + n(12),
        cticks: n(13) + n(14),
        threads: n(17),
        rss_kb: n(21) * page_kb,
        rd: 0,
        wr: 0,
    })
}

pub fn parse_io(io: &str) -> (u64, u64) {
    let field = |k: &str| io.lines().find_map(|l| l.strip_prefix(k)?.trim().parse::<u64>().ok()).unwrap_or(0);
    let cancelled = field("cancelled_write_bytes:");
    (field("read_bytes:"), field("write_bytes:").saturating_sub(cancelled))
}

pub fn page_kb() -> u64 {
    (crate::sys::sysconf(libc::_SC_PAGESIZE) / 1024).max(1)
}

pub fn clock_hz() -> u64 {
    crate::sys::sysconf(libc::_SC_CLK_TCK)
}

pub fn pids() -> Vec<u32> {
    let Ok(dir) = fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).collect()
}

// All processes. `no_io` remembers the processes whose io file cannot be read (other users), to skip them. A process
// that used no CPU since `prev` keeps its former disk counters: they are cumulative, so nothing is lost, only later.
pub fn scan(page_kb: u64, buf: &mut String, prev: &HashMap<u32, Proc>, no_io: &mut HashSet<(u32, u64)>) -> HashMap<u32, Proc> {
    let mut out = HashMap::default();
    for pid in pids() {
        if !read_into(&format!("/proc/{pid}/stat"), buf) {
            continue;
        }
        let Some(mut p) = parse_stat(buf, page_kb) else { continue };
        let kernel = pid == 2 || p.ppid == 2;
        let idle = prev.get(&pid).filter(|q| q.start == p.start && q.ticks == p.ticks);
        if let Some(q) = idle {
            (p.rd, p.wr) = (q.rd, q.wr);
        } else if !kernel && !no_io.contains(&(pid, p.start)) {
            if read_into(&format!("/proc/{pid}/io"), buf) {
                (p.rd, p.wr) = parse_io(buf);
            } else {
                no_io.insert((pid, p.start));
            }
        }
        out.insert(pid, p);
    }
    no_io.retain(|(pid, start)| out.get(pid).is_some_and(|p| p.start == *start));
    out
}

pub fn cmdline(pid: u32) -> Vec<String> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| b.split(|c| *c == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect())
        .unwrap_or_default()
}

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

// Display name of a process: its comm, or the base name of argv[0] when the comm was cut at 15 characters
// (fili-term-daemo -> fili-term-daemon). Spaces become "_" so that names stay one word in the data files.
pub fn proc_name(pid: u32, comm: &str) -> String {
    let mut name = comm.to_string();
    if comm.len() >= 15
        && let Some(arg0) = cmdline(pid).first()
    {
        let b = basename(arg0.split_whitespace().next().unwrap_or(arg0));
        if b.starts_with(comm) {
            name = b.to_string();
        }
    }
    clean(&name)
}

pub fn clean(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_whitespace() || c.is_control() { '_' } else { c }).collect();
    if s.is_empty() { "?".into() } else { s }
}

// First program of a shell script: `while :; do $HOME/.local/bin/x; sleep 1; done` -> x
pub fn script_program(script: &str) -> Option<String> {
    // Words before the program of a command
    const PREFIX: &[&str] = &[
        "while", "until", "do", "done", "if", "then", "else", "elif", "fi", "esac", "exec", "command", "builtin", "!", "{", "}",
        "env", "nohup", "setsid", "nice", "ionice",
    ];
    // Commands that only prepare or test something: the program is in a later command
    const HELPER: &[&str] = &[
        ":", "true", "false", "test", "[", "[[", "export", "set", "unset", "cd", "echo", "printf", "sleep", "wait", "trap",
        "read", "local", "for", "case", "mkdir", "rm", "cat", "date", "grep", "pgrep", "pkill", "pidof", "kill",
    ];
    for command in script.split([';', '&', '|', '(', ')', '`', '\n']) {
        for w in command.split_whitespace() {
            let w = w.trim_matches(|c| c == '"' || c == '\'');
            if w.is_empty() || w.starts_with('-') || w.contains(['>', '<', '=']) || PREFIX.contains(&w) {
                continue;
            }
            if HELPER.contains(&w) {
                break;
            }
            let b = basename(w);
            if b.is_empty() || b.starts_with('$') || b.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            return Some(clean(b));
        }
    }
    None
}

// Group of one process, from its ancestry. `names` caches runsv service names and shell scripts per (pid, start).
pub fn group_of(pid: u32, procs: &HashMap<u32, Proc>, names: &mut HashMap<(u32, u64), String>) -> GroupId {
    let gid = |kind: Kind, name: String| GroupId { kind: kind.code(), name };
    let Some(p) = procs.get(&pid) else { return gid(Kind::App, "?".into()) };
    if pid == 2 || p.ppid == 2 {
        return gid(Kind::Kernel, KERNEL.into());
    }
    // Ancestry from the top (child of PID 1) down to the process
    let mut chain = vec![pid];
    let mut cur = p.ppid;
    while cur > 1 && chain.len() < 64 {
        let Some(q) = procs.get(&cur) else { break };
        chain.push(cur);
        cur = q.ppid;
    }
    chain.reverse();
    let comm = |pid: u32| procs.get(&pid).map_or("", |p| p.comm.as_str());
    let name_of = |pid: u32, names: &mut HashMap<(u32, u64), String>| {
        let key = (pid, procs.get(&pid).map_or(0, |p| p.start));
        names.entry(key).or_insert_with(|| proc_name(pid, comm(pid))).clone()
    };

    if chain.iter().any(|&p| comm(p) == "conmon") {
        return gid(Kind::Containers, "containers".into());
    }
    let mut from = 0;
    let mut kind = Kind::App;
    if comm(chain[0]) == "runsvdir" {
        // runsvdir -> runsv NAME -> service (or login session)
        let Some(&runsv) = chain.get(1) else { return gid(Kind::Service, "runsvdir".into()) };
        let login = chain.iter().position(|&p| comm(p) == "login");
        if let Some(i) = login {
            from = i + 1;
        } else {
            let key = (runsv, procs.get(&runsv).map_or(0, |p| p.start));
            let service = names
                .entry(key)
                .or_insert_with(|| cmdline(runsv).get(1).map_or_else(|| "runsv".into(), |s| clean(basename(s))))
                .clone();
            return gid(Kind::Service, service);
        }
    }
    // Last terminal of the chain: what runs below its shell is grouped by its own name
    if let Some(t) = chain.iter().rposition(|&p| TERMINALS.contains(&comm(p))) {
        let below = chain[t + 1..].iter().find(|&&p| !SHELLS.contains(&comm(p)) && !TERMINALS.contains(&comm(p)));
        return if let Some(&p) = below {
            gid(Kind::Terminal, name_of(p, names))
        } else {
            // A multiplexer keeps its name inside a terminal; the daemon of a terminal is that terminal
            let daemon = t > 0 && TERMINALS.contains(&comm(chain[t - 1])) && comm(chain[t]).starts_with(comm(chain[t - 1]));
            let top = if daemon { t - 1 } else { t };
            gid(Kind::App, name_of(chain[top], names))
        };
    }
    for &p in &chain[from.min(chain.len())..] {
        let c = comm(p);
        if SHELLS.contains(&c) {
            // sh -c SCRIPT: named after its script
            let key = (p, procs.get(&p).map_or(0, |q| q.start));
            if let Some(n) = names.get(&key) {
                return gid(kind, n.clone());
            }
            let args = cmdline(p);
            if let Some(i) = args.iter().position(|a| a == "-c")
                && let Some(prog) = args.get(i + 1).and_then(|s| script_program(s))
            {
                names.insert(key, prog.clone());
                return gid(kind, prog);
            }
            continue;
        }
        if WRAPPERS.contains(&c) {
            continue;
        }
        kind = Kind::App;
        return gid(kind, name_of(p, names));
    }
    // Only shells and wrappers: the topmost one
    gid(kind, name_of(chain[from.min(chain.len() - 1)], names))
}

// Group of a program that has ended, by the name the kernel kept and its parents, the closest first: the same as if they were
// all still there. A parent that has ended and whose name was not kept is skipped
pub fn group_of_ended(name: &str, parents: &[(u32, Option<String>)], procs: &HashMap<u32, Proc>) -> GroupId {
    let mut names = HashMap::new();
    // Started by the multiplexer itself, without a shell: its own work, not a command of the user
    if let Some((pid, _)) = parents.first()
        && procs.get(pid).is_some_and(|p| TERMINALS.contains(&p.comm.as_str()))
    {
        return group_of(*pid, procs, &mut names);
    }
    let living = parents.iter().position(|(pid, _)| procs.contains_key(pid)).unwrap_or(parents.len());
    // Only its ancestors matter. Those that have ended get numbers no process has: theirs may be taken again
    let ended = parents[..living].iter().filter(|(pid, _)| *pid > 1).filter_map(|(_, name)| name.as_deref());
    let ended: Vec<&str> = std::iter::once(name).chain(ended).collect();
    let mut cur = parents.get(living).map_or(1, |(pid, _)| *pid);
    let number = |i: usize| u32::MAX - u32::try_from(i).unwrap_or(u32::MAX);
    let mut chain = HashMap::default();
    for (i, comm) in ended.iter().enumerate() {
        let ppid = if i + 1 < ended.len() { number(i + 1) } else { cur };
        chain.insert(number(i), Proc { ppid, comm: (*comm).into(), ..Default::default() });
    }
    while let Some(p) = procs.get(&cur).filter(|_| !chain.contains_key(&cur)) {
        chain.insert(cur, p.clone());
        cur = p.ppid;
    }
    let g = group_of(number(0), &chain, &mut names);
    // Behind it only shells that have ended: its own name says more
    if SHELLS.contains(&g.name.as_str()) { GroupId { kind: g.kind, name: name.into() } } else { g }
}

// Keyframe detail of one process (every 10 minutes): swap, anonymous memory (RssAnon: what the process
// allocated itself, so shared pages are not counted once per process; PSS would be exact but costs 4 times the rest), descriptors, GPU time, CPU slices of all threads
#[derive(Default, Clone, Copy, Debug)]
pub struct Detail {
    pub swap_kb: u64,
    pub own_kb: u64,
    pub fds: u64,
    pub gpu_ns: u64,
    pub slices: u64, // times a thread was put on a CPU (schedstat): wakeups
}

pub fn detail(pid: u32, buf: &mut String, gpu_clients: &mut Vec<(u32, u64)>) -> Detail {
    let mut d = Detail::default();
    if read_into(&format!("/proc/{pid}/status"), buf) {
        let kb = |key: &str| buf.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok()).unwrap_or(0);
        d.swap_kb = kb("VmSwap:");
        d.own_kb = kb("RssAnon:");
    }
    if let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) {
        for t in tasks.flatten() {
            let path = format!("/proc/{pid}/task/{}/schedstat", t.file_name().to_string_lossy());
            if read_into(&path, buf) {
                d.slices += buf.split_whitespace().nth(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            }
        }
    }
    if let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) {
        for fd in fds.flatten() {
            d.fds += 1;
            let Ok(link) = fs::read_link(fd.path()) else { continue };
            if !link.to_string_lossy().starts_with("/dev/dri/") {
                continue;
            }
            let path = format!("/proc/{pid}/fdinfo/{}", fd.file_name().to_string_lossy());
            if read_into(&path, buf) {
                let (client, ns) = parse_drm_fdinfo(buf);
                // one DRM client can be open through several descriptors: count it once
                if let Some(c) = client {
                    if gpu_clients.iter().any(|(id, _)| *id == c) {
                        continue;
                    }
                    gpu_clients.push((c, ns));
                }
                d.gpu_ns += ns;
            }
        }
    }
    d
}

// drm-client-id and the sum of the drm-engine-* busy times (ns) of one DRM descriptor
pub fn parse_drm_fdinfo(s: &str) -> (Option<u32>, u64) {
    let mut client = None;
    let mut ns = 0;
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("drm-client-id:") {
            client = v.trim().parse().ok();
        } else if let Some(v) = l.strip_prefix("drm-engine-")
            && let Some((_, val)) = v.split_once(':')
            && let Some(n) = val.split_whitespace().next().and_then(|x| x.parse::<u64>().ok())
            && val.trim_end().ends_with("ns")
        {
            ns += n;
        }
    }
    (client, ns)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(ppid: u32, comm: &str) -> Proc {
        Proc { ppid, comm: comm.into(), ..Default::default() }
    }

    #[test]
    fn stat_with_spaces_in_the_name() {
        let s = "123 (Web Content (x)) S 1 2 3 4 5 6 7 8 9 10 150 50 7 3 20 0 12 0 4242 999 250 x";
        let pr = parse_stat(s, 4).unwrap();
        assert_eq!(pr.comm, "Web Content (x)");
        assert_eq!((pr.ppid, pr.ticks, pr.cticks, pr.threads, pr.start, pr.rss_kb), (1, 200, 10, 12, 4242, 1000));
    }

    #[test]
    fn io_counts_cancelled_writes_out() {
        let io = "rchar: 5\nwchar: 6\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 4096\n";
        assert_eq!(parse_io(io), (4096, 4096));
    }

    #[test]
    fn script_names() {
        let s = "pgrep -f '^bridge --x' >/dev/null || while :; do protonmail-bridge --x; sleep 5; done";
        assert_eq!(script_program(s).as_deref(), Some("protonmail-bridge"));
        assert_eq!(script_program("while :; do quickshell; sleep 1; done").as_deref(), Some("quickshell"));
        assert_eq!(script_program("exec $HOME/.local/bin/fili-audio-guard").as_deref(), Some("fili-audio-guard"));
        assert_eq!(script_program("command -v fili-mail >/dev/null && exec fili-mail daemon").as_deref(), Some("fili-mail"));
        assert_eq!(
            script_program("while :; do $HOME/.local/bin/webapp-notify; sleep 30; done").as_deref(),
            Some("webapp-notify")
        );
        assert_eq!(script_program("FOO=1 /usr/bin/fili-file spare auto").as_deref(), Some("fili-file"));
    }

    #[test]
    fn an_ended_program_belongs_to_the_one_behind_it() {
        let procs = HashMap::from([
            (1, p(0, "runit")),
            (9, p(1, "fili-term")),
            (10, p(9, "herdr")),
            (11, p(10, "zsh")),
            (12, p(11, "claude")),
            (20, p(1, "runsvdir")),
            (30, p(1, "updater")),
        ]);
        let group = |name: &str, parents: &[(u32, &str)]| {
            let parents: Vec<_> = parents.iter().map(|(pid, n)| (*pid, (!n.is_empty()).then(|| n.to_string()))).collect();
            let g = group_of_ended(name, &parents, &procs);
            format!("{} {}", g.kind, g.name)
        };
        assert_eq!(group("curl", &[(10, "herdr"), (9, "fili-term"), (1, "runit")]), "a herdr"); // started by the multiplexer itself
        assert_eq!(group("curl", &[(11, "zsh"), (10, "herdr"), (9, "fili-term")]), "t curl"); // typed in its shell
        assert_eq!(group("ssh", &[(900, "git"), (11, "zsh"), (10, "herdr")]), "t git"); // git has ended too
        assert_eq!(group("ssh", &[(900, "git"), (901, "zsh"), (12, "claude"), (11, "zsh")]), "t claude");
        assert_eq!(group("curl", &[(902, "sh"), (30, "updater"), (1, "runit")]), "a updater");
        assert_eq!(group("curl", &[(903, "weather"), (1, "runit")]), "a weather"); // its parent has ended, and kept its name
        assert_eq!(group("curl", &[(903, "sh"), (904, "weather"), (1, "runit")]), "a weather");
        assert_eq!(group("curl", &[(903, "sh"), (1, "runit")]), "a curl");
        assert_eq!(group("curl", &[(903, ""), (1, "runit")]), "a curl");
        assert_eq!(group("curl", &[]), "a curl");
    }

    #[test]
    fn groups() {
        let procs: HashMap<u32, Proc> = [
            (2, p(0, "kthreadd")),
            (5_000_050, p(2, "kworker/0:1")),
            (5_000_889, p(1, "runsvdir")),
            (5_000_904, p(5_000_889, "runsv")),
            (5_000_905, p(5_000_904, "login")),
            (5_000_906, p(5_000_905, "zsh")),
            (5_000_907, p(5_000_906, "dbus-run-sessio")),
            (5_000_908, p(5_000_907, "niri")),
            (5_000_910, p(5_000_889, "runsv")),
            (5_000_911, p(5_000_910, "vlogger")),
            (5_002_586, p(1, "fili-term")),
            (5_002_588, p(5_002_586, "fili-term-daemo")),
            (5_002_621, p(5_002_588, "zsh")),
            (5_003_637, p(5_002_621, "claude")),
            (5_003_700, p(5_003_637, "zsh")),
            (5_003_701, p(5_003_700, "gh")),
            (5_002_647, p(5_002_588, "zsh")),
            (5_001_233, p(1, "pipewire")),
            (5_007_000, p(1, "conmon")),
            (5_007_001, p(5_007_000, "postgres")),
        ]
        .into_iter()
        .collect();
        let mut names = HashMap::new();
        names.insert((5_000_910, 0), "dhcpcd".to_string()); // runsv name, normally from its cmdline
        let mut g = |pid| {
            let g = group_of(pid, &procs, &mut names);
            format!("{}:{}", g.kind, g.name)
        };
        assert_eq!(g(5_000_050), "k:kernel");
        assert_eq!(g(5_000_908), "a:niri");
        assert_eq!(g(5_000_911), "s:dhcpcd");
        assert_eq!(g(5_003_701), "t:claude");
        assert_eq!(g(5_002_647), "a:fili-term");
        assert_eq!(g(5_002_588), "a:fili-term");
        assert_eq!(g(5_001_233), "a:pipewire");
        assert_eq!(g(5_007_001), "c:containers");
    }

    #[test]
    fn drm_fdinfo() {
        let s = "pos:\t0\ndrm-driver:\ti915\ndrm-client-id:\t42\ndrm-engine-render:\t1000 ns\ndrm-engine-video:\t500 ns\ndrm-engine-capacity-video:\t2\n";
        assert_eq!(parse_drm_fdinfo(s), (Some(42), 1500));
    }
}
