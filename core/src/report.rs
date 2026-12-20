// Reading commands: top, series, events, status. Text for people, --json for programs (window, Lia, scripts).
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact; the casts back to integers are of
// rounded averages and ratios, never negative, and saturate in Rust anyway
// Short names follow the formulas and the file format: t time, dt its step, n count, g group, d detail
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
use crate::{
    collect::now,
    procs::{self, GroupId, Kind},
    store::{self, Event, Tick},
};
use std::fmt::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

// "90s", "30m", "6h", "7d", "2w"
pub fn duration(s: &str) -> Option<u64> {
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = n.parse().ok()?;
    Some(match unit {
        "" | "s" => n,
        "m" => n * 60,
        "h" => n * 3600,
        "d" => n * 86400,
        "w" => n * 7 * 86400,
        _ => return None,
    })
}

pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn num(v: f64) -> String {
    if v.is_finite() { format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string() } else { "null".into() }
}

pub fn local_time(t: u64) -> String {
    let tm = crate::sys::local_tm(t);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

// Asks the collector to write what it holds in memory, and waits for it (at most half a second)
pub fn request_flush(dir: &Path) {
    let Some(pid) = collector_pid(dir) else { return };
    let path = dir.join(format!("{}.log", store::day_of(now())));
    let before = fs::metadata(&path).and_then(|m| m.modified()).ok();
    crate::sys::signal_usr1(pid);
    for _ in 0..25 {
        std::thread::sleep(Duration::from_millis(20));
        if fs::metadata(&path).and_then(|m| m.modified()).ok() != before {
            break;
        }
    }
}

fn collector_pid(dir: &Path) -> Option<u32> {
    let pid: u32 = fs::read_to_string(dir.join("collector.pid")).ok()?.trim().parse().ok()?;
    let comm = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    (comm.trim() == "fili-stats").then_some(pid)
}

#[derive(Default, Clone)]
pub struct Totals {
    pub id: Option<GroupId>,
    pub cpu_s: f64,
    pub bg_cpu_s: f64,
    pub alive_s: f64,
    pub rss_kb_s: f64,
    pub rss_max: u64,
    pub rd: u64,
    pub wr: u64,
    pub rx: u64,
    pub tx: u64,
    pub focus_s: u64,
    pub wake: u64,
    pub gpu_ms: u64,
    pub own_sum: u64,
    pub own_n: u64,
    pub own_max: u64,
    pub fds_max: u64,
    pub threads_max: u64,
}

impl Totals {
    // Memory the programs allocated themselves; the resident size when no keyframe saw the group
    pub fn own_avg_mib(&self) -> f64 {
        if self.own_n > 0 { self.own_sum as f64 / self.own_n as f64 / 1024.0 } else { self.mem_avg_mib() }
    }
    fn mem_avg_mib(&self) -> f64 {
        if self.alive_s > 0.0 { self.rss_kb_s / self.alive_s / 1024.0 } else { 0.0 }
    }
}

pub fn totals(dir: &Path, from: u64, to: u64) -> (BTreeMap<GroupId, Totals>, f64) {
    let mut map: BTreeMap<GroupId, Totals> = BTreeMap::new();
    let mut span = 0.0;
    store::read(
        dir,
        from,
        to,
        |t: &Tick| {
            let secs = t.dt_ms as f64 / 1000.0;
            span += secs;
            let hz = t.hz.max(1) as f64;
            for (g, r) in &t.groups {
                let e = map.entry(g.clone()).or_insert_with(|| Totals { id: Some(g.clone()), ..Default::default() });
                let cpu = r.cpu as f64 / hz;
                e.cpu_s += cpu;
                e.bg_cpu_s += r.bg_cpu as f64 / hz;
                if r.procs > 0 {
                    e.alive_s += secs;
                    e.rss_kb_s += r.rss as f64 * secs;
                }
                e.rss_max = e.rss_max.max(r.rss_max.max(r.rss));
                e.rd += r.rd;
                e.wr += r.wr;
                e.rx += r.rx;
                e.tx += r.tx;
                e.focus_s += r.focus_s;
            }
            for (g, d) in &t.detail {
                let e = map.entry(g.clone()).or_insert_with(|| Totals { id: Some(g.clone()), ..Default::default() });
                e.wake += d.wake;
                e.gpu_ms += d.gpu_ms;
                e.own_sum += d.own;
                e.own_n += 1;
                e.own_max = e.own_max.max(d.own);
                e.fds_max = e.fds_max.max(d.fds);
                e.threads_max = e.threads_max.max(d.threads);
            }
        },
        |_| {},
    );
    (map, span)
}

fn mib(b: u64) -> f64 {
    b as f64 / 1_048_576.0
}

#[allow(clippy::too_many_lines)] // a command: arguments, reading, then text or JSON
pub fn top(args: &[String]) -> i32 {
    let mut since = 86400;
    let mut by = "cpu".to_string();
    let mut n = 20usize;
    let mut json = false;
    let mut kind: Option<char> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--since" => since = it.next().and_then(|s| duration(s)).unwrap_or(since),
            "--by" => by = it.next().cloned().unwrap_or(by),
            "-n" => n = it.next().and_then(|s| s.parse().ok()).unwrap_or(n),
            "--kind" => kind = it.next().and_then(|s| s.chars().next()),
            "--json" => json = true,
            _ => {
                eprintln!("fili-stats top: unknown argument {a}");
                return 2;
            }
        }
    }
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let (map, span) = totals(&dir, to.saturating_sub(since), to);
    let mut rows: Vec<Totals> =
        map.into_values().filter(|t| kind.is_none_or(|k| t.id.as_ref().is_some_and(|g| g.kind == k))).collect();
    let key = |t: &Totals| -> f64 {
        match by.as_str() {
            "mem" => t.own_avg_mib(),
            "peak" => t.rss_max as f64,
            "disk" => (t.rd + t.wr) as f64,
            "write" => t.wr as f64,
            "net" => (t.rx + t.tx) as f64,
            "wake" => t.wake as f64,
            "bg" => t.bg_cpu_s,
            "gpu" => t.gpu_ms as f64,
            "focus" => t.focus_s as f64,
            _ => t.cpu_s,
        }
    };
    rows.sort_by(|a, b| key(b).total_cmp(&key(a)));
    rows.truncate(n);
    let span = span.max(1.0);
    if json {
        let items: Vec<String> = rows
            .iter()
            .map(|t| {
                let g = t.id.clone().unwrap();
                format!(
                    "{{\"name\":{},\"kind\":{},\"cpu_s\":{},\"cpu_pct\":{},\"bg_cpu_s\":{},\"mem_avg_mib\":{},\"mem_max_mib\":{},\"own_avg_mib\":{},\"own_max_mib\":{},\"read\":{},\"write\":{},\"rx\":{},\"tx\":{},\"wake_per_s\":{},\"gpu_s\":{},\"focus_s\":{},\"alive_s\":{},\"fds_max\":{},\"threads_max\":{}}}",
                    json_str(&g.name),
                    json_str(Kind::from_code(g.kind).label()),
                    num(t.cpu_s),
                    num(t.cpu_s / span * 100.0),
                    num(t.bg_cpu_s),
                    num(t.mem_avg_mib()),
                    num(t.rss_max as f64 / 1024.0),
                    num(t.own_avg_mib()),
                    num(t.own_max as f64 / 1024.0),
                    t.rd,
                    t.wr,
                    t.rx,
                    t.tx,
                    num(t.wake as f64 / span),
                    num(t.gpu_ms as f64 / 1000.0),
                    t.focus_s,
                    num(t.alive_s),
                    t.fds_max,
                    t.threads_max
                )
            })
            .collect();
        println!(
            "{{\"from\":{},\"to\":{},\"span_s\":{},\"groups\":[{}]}}",
            to.saturating_sub(since),
            to,
            num(span),
            items.join(",")
        );
        return 0;
    }
    if rows.is_empty() {
        println!("No data yet over this period (is the collector running? fili-stats status)");
        return 0;
    }
    println!(
        "{:<22} {:<8} {:>6} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7}",
        "NAME", "KIND", "CPU%", "BG%", "MEM MiB", "RSS max", "WRITE MB", "DOWN MB", "UP MB", "WAKE/s"
    );
    for t in &rows {
        let g = t.id.clone().unwrap();
        let name: String = g.name.chars().take(22).collect();
        println!(
            "{:<22} {:<8} {:>6.2} {:>6.2} {:>8.0} {:>8.0} {:>8.1} {:>8.1} {:>8.1} {:>7.1}",
            name,
            Kind::from_code(g.kind).label(),
            t.cpu_s / span * 100.0,
            t.bg_cpu_s / span * 100.0,
            t.own_avg_mib(),
            t.rss_max as f64 / 1024.0,
            mib(t.wr),
            mib(t.rx),
            mib(t.tx),
            t.wake as f64 / span,
        );
    }
    println!(
        "\nOver {} of awake time. CPU% = share of one core; BG = while not focused.\nMEM = allocated by the programs; RSS max also counts shared pages, once per process.",
        human(span as u64)
    );
    0
}

pub fn human(s: u64) -> String {
    if s >= 86400 {
        format!("{:.1} d", s as f64 / 86400.0)
    } else if s >= 3600 {
        format!("{:.1} h", s as f64 / 3600.0)
    } else {
        format!("{} min", s / 60)
    }
}

fn find_group(name: &str, known: &BTreeSet<GroupId>) -> Option<GroupId> {
    if let Some((k, n)) = name.split_once(':') {
        return Some(GroupId { kind: k.chars().next()?, name: n.to_string() });
    }
    known.iter().find(|g| g.name == name).cloned().or_else(|| Some(GroupId { kind: 'a', name: name.into() }))
}

// One metric over time, in buckets of `step` seconds
#[allow(clippy::too_many_lines)] // a command: arguments, reading, then text or JSON
pub fn series(args: &[String]) -> i32 {
    let (Some(name), Some(metric)) = (args.first(), args.get(1)) else {
        eprintln!("usage: fili-stats series NAME|machine METRIC [--since 1d] [--step 5m]");
        return 2;
    };
    let mut since = 86400;
    let mut step = 0;
    let mut it = args[2..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--since" => since = it.next().and_then(|s| duration(s)).unwrap_or(since),
            "--step" => step = it.next().and_then(|s| duration(s)).unwrap_or(0),
            _ => {
                eprintln!("fili-stats series: unknown argument {a}");
                return 2;
            }
        }
    }
    if step == 0 {
        step = (since / 200).max(30);
    }
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let from = to.saturating_sub(since);
    let machine = name == "machine";
    // first pass only to resolve a bare name to its kind
    let mut known: BTreeSet<GroupId> = BTreeSet::new();
    if !machine && !name.contains(':') {
        store::read(&dir, from, to, |t: &Tick| known.extend(t.groups.keys().cloned()), |_| {});
    }
    let gid = if machine { None } else { find_group(name, &known) };
    let Some(unit) = unit_of(machine, metric) else {
        eprintln!("fili-stats series: unknown metric {metric}");
        return 2;
    };
    // bucket -> (value sum, weight sum)
    let mut buckets: BTreeMap<u64, (f64, f64)> = BTreeMap::new();
    let mut last_key: Option<u64> = None;
    store::read(
        &dir,
        from,
        to,
        |t: &Tick| {
            let secs = t.dt_ms as f64 / 1000.0;
            let hz = t.hz.max(1) as f64;
            let b = t.t / step * step;
            let e = buckets.entry(b).or_default();
            let mut add = |v: f64, w: f64| {
                e.0 += v;
                e.1 += w;
            };
            if machine {
                let m = &t.machine;
                match metric.as_str() {
                    "cpu" => add(m.cpu_busy as f64 * 100.0, m.cpu_total as f64),
                    "mem" => add(m.mem_kb as f64 / 1024.0 * secs, secs),
                    "swap" => add(m.swap_kb as f64 / 1024.0 * secs, secs),
                    "psi-cpu" => add(m.psi_cpu as f64 / 1e4, secs),
                    "psi-mem" => add(m.psi_mem as f64 / 1e4, secs),
                    "psi-mem-full" => add(m.psi_mem_full as f64 / 1e4, secs),
                    "psi-io" => add(m.psi_io as f64 / 1e4, secs),
                    "rx" => add(m.rx as f64, secs),
                    "tx" => add(m.tx as f64, secs),
                    "battery" => add(m.bat_mw as f64 / 1000.0 * secs, secs),
                    "temp" => add(m.temp_c as f64 * secs, secs),
                    "freq" => add(m.freq_mhz as f64 * secs, secs),
                    "throttle" => add(m.throttle_ms as f64 / 10.0, secs),
                    "locked" => add(m.locked_s as f64 * 100.0, secs),
                    _ => {}
                }
                return;
            }
            let g = gid.as_ref().unwrap();
            let r = t.groups.get(g).copied().unwrap_or_default();
            match metric.as_str() {
                "cpu" => add(r.cpu as f64 / hz * 100.0, secs),
                "bg-cpu" => add(if r.focus_s == 0 { r.cpu as f64 / hz * 100.0 } else { 0.0 }, secs),
                "rss" => add(r.rss as f64 / 1024.0 * secs, secs),
                "read" => add(r.rd as f64, secs),
                "write" => add(r.wr as f64, secs),
                "rx" => add(r.rx as f64, secs),
                "tx" => add(r.tx as f64, secs),
                "procs" => add(r.procs as f64 * secs, secs),
                "focus" => add(r.focus_s as f64 * 100.0, secs),
                _ => {
                    // keyframe metrics
                    if t.detail.is_empty() {
                        return;
                    }
                    let span = last_key.map_or(0.0, |k| t.t.saturating_sub(k) as f64);
                    last_key = Some(t.t);
                    let Some(d) = t.detail.get(g) else { return };
                    match metric.as_str() {
                        "own" => add(d.own as f64 / 1024.0, 1.0),
                        "swap" => add(d.swap as f64 / 1024.0, 1.0),
                        "threads" => add(d.threads as f64, 1.0),
                        "fds" => add(d.fds as f64, 1.0),
                        "wake" if span > 0.0 => add(d.wake as f64, span),
                        "gpu" if span > 0.0 => add(d.gpu_ms as f64 / 10.0, span),
                        _ => {}
                    }
                }
            }
        },
        |_| {},
    );
    let points: Vec<String> =
        buckets.iter().filter(|(_, (_, w))| *w > 0.0).map(|(b, (v, w))| format!("[{},{}]", b, num(v / w))).collect();
    let name = gid.map_or("machine".to_string(), |g| format!("{}:{}", g.kind, g.name));
    println!(
        "{{\"name\":{},\"metric\":{},\"unit\":{},\"step\":{step},\"points\":[{}]}}",
        json_str(&name),
        json_str(metric),
        json_str(unit),
        points.join(",")
    );
    0
}

#[allow(clippy::match_same_arms)] // one line per metric family, the machine's and the groups' apart
fn unit_of(machine: bool, metric: &str) -> Option<&'static str> {
    Some(match (machine, metric) {
        (true, "cpu") => "% of all CPUs",
        (true, "mem" | "swap") => "MiB",
        (true, "psi-cpu" | "psi-mem" | "psi-mem-full" | "psi-io") => "% of time",
        (true, "rx" | "tx") => "B/s",
        (true, "battery") => "W",
        (true, "temp") => "°C",
        (true, "freq") => "MHz",
        (true, "locked" | "throttle") => "% of time",
        (false, "cpu" | "bg-cpu") => "% of one CPU",
        (false, "rss" | "own" | "swap") => "MiB",
        (false, "read" | "write" | "rx" | "tx") => "B/s",
        (false, "procs" | "threads" | "fds") => "count",
        (false, "focus") => "% of time",
        (false, "wake") => "per s",
        (false, "gpu") => "% of one engine",
        _ => return None,
    })
}

pub fn events(args: &[String]) -> i32 {
    let mut since = 86400;
    let mut json = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--since" => since = it.next().and_then(|s| duration(s)).unwrap_or(since),
            "--json" => json = true,
            _ => {
                eprintln!("fili-stats events: unknown argument {a}");
                return 2;
            }
        }
    }
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let mut list: Vec<Event> = Vec::new();
    store::read(&dir, to.saturating_sub(since), to, |_| {}, |e| list.push(e));
    list.sort_by_key(|e| e.t);
    for e in list {
        if json {
            println!("{{\"t\":{},\"event\":{},\"detail\":{}}}", e.t, json_str(&e.kind), json_str(&e.detail));
        } else {
            println!("{}  {:<9} {}", local_time(e.t), e.kind, e.detail);
        }
    }
    0
}

// What the collector costs and how much it wrote
#[derive(Default)]
pub struct Status {
    pub pid: Option<u32>,
    pub up_s: u64,
    pub cpu_pct: f64, // share of one CPU since it started
    pub rss_kb: u64,
    pub bytes: u64,
    pub days: Vec<String>,
}

pub fn read_status(dir: &Path) -> Status {
    let files = store::day_files(dir);
    let mut s = Status {
        pid: collector_pid(dir),
        bytes: files.iter().filter_map(|(_, p)| fs::metadata(p).ok()).map(|m| m.len()).sum(),
        days: files.into_iter().map(|f| f.0).collect(),
        ..Default::default()
    };
    if let Some(pid) = s.pid
        && let Some(p) =
            fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| procs::parse_stat(&s, procs::page_kb()))
    {
        let hz = procs::clock_hz() as f64;
        let boot_up =
            fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0);
        let up = (boot_up - p.start as f64 / hz).max(1.0);
        s.up_s = up as u64;
        s.cpu_pct = (p.ticks as f64 / hz) / up * 100.0;
        s.rss_kb = p.rss_kb;
    }
    s
}

pub fn status(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let dir = store::dir();
    let Status { pid, up_s, cpu_pct, rss_kb, bytes: size, days } = read_status(&dir);
    if json {
        println!(
            "{{\"running\":{},\"pid\":{},\"uptime_s\":{},\"cpu_pct\":{},\"rss_kib\":{},\"files\":{},\"bytes\":{},\"first_day\":{},\"last_day\":{}}}",
            pid.is_some(),
            pid.map_or("null".into(), |p| p.to_string()),
            up_s,
            num(cpu_pct),
            rss_kb,
            days.len(),
            size,
            days.first().map_or("null".into(), |d| json_str(d)),
            days.last().map_or("null".into(), |d| json_str(d)),
        );
        return 0;
    }
    match pid {
        Some(p) => println!(
            "Collector: running (pid {p}), up {}, {:.3} % of one CPU on average, {:.1} MiB resident",
            human(up_s),
            cpu_pct,
            rss_kb as f64 / 1024.0
        ),
        None => println!("Collector: not running (fili-stats run)"),
    }
    println!(
        "Data: {} day(s), {:.1} MiB in {}{}",
        days.len(),
        size as f64 / 1_048_576.0,
        dir.display(),
        match (days.first(), days.last()) {
            (Some(a), Some(b)) => format!(", {a} to {b}"),
            _ => String::new(),
        }
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration("90"), Some(90));
        assert_eq!(duration("30m"), Some(1800));
        assert_eq!(duration("7d"), Some(604_800));
        assert_eq!(duration("2w"), Some(1_209_600));
        assert_eq!(duration("x"), None);
    }

    #[test]
    fn json_strings() {
        assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
