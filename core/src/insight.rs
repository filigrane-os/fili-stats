// Commands built on the analysis: findings, report, compare, release, check.
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact; the casts back to integers are of
// rounded averages and ratios, never negative, and saturate in Rust anyway
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
use crate::{
    analysis::{self, Finding, Severity, Use},
    collect::now,
    machine,
    procs::{GroupId, Kind},
    report::{Totals, duration, human, json_str, local_time, num, request_flush, totals},
    store,
};
use std::fmt::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::{Command, Stdio},
};

const WEEK: u64 = 7 * 86400;
const YEAR: u64 = 366 * 86400;

struct Args {
    since: u64,
    json: bool,
    words: Vec<String>,
}

fn parse(command: &str, args: &[String], since: u64) -> Option<Args> {
    let mut a = Args { since, json: false, words: Vec::new() };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--json" => a.json = true,
            "--since" => a.since = it.next().and_then(|s| duration(s))?,
            w if w.starts_with('-') => {
                eprintln!("fili-stats {command}: unknown argument {w}");
                return None;
            }
            w => a.words.push(w.to_string()),
        }
    }
    Some(a)
}

fn group_name(g: Option<&GroupId>) -> &str {
    g.as_ref().map_or("machine", |g| g.name.as_str())
}

fn finding_json(f: &Finding) -> String {
    format!(
        "{{\"rule\":{},\"severity\":{},\"id\":{},\"name\":{},\"kind\":{},\"since\":{},\"metric\":{},\"client\":{},\"message\":{}}}",
        json_str(f.rule),
        json_str(if f.severity == Severity::Warning { "warning" } else { "notice" }),
        f.group.as_ref().map_or("null".into(), |g| json_str(&format!("{}:{}", g.kind, g.name))),
        json_str(group_name(f.group.as_ref())),
        f.group.as_ref().map_or("null".into(), |g| json_str(Kind::from_code(g.kind).label())),
        f.since,
        json_str(f.metric),
        f.client.as_ref().map_or("null".into(), |g| json_str(&format!("{}:{}", g.kind, g.name))),
        json_str(&f.message())
    )
}

fn print_findings(list: &[Finding]) {
    if list.is_empty() {
        println!("Nothing unusual.");
    }
    for f in list {
        let mark = if f.severity == Severity::Warning { "!" } else { " " };
        println!("{mark} {:<22} {:<11} {}", group_name(f.group.as_ref()), f.rule, f.message());
    }
}

pub fn findings(args: &[String]) -> i32 {
    let Some(a) = parse("findings", args, WEEK) else { return 2 };
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let list = analysis::findings(&analysis::load(&dir, to.saturating_sub(a.since), to));
    if a.json {
        println!("{{\"findings\":[{}]}}", list.iter().map(finding_json).collect::<Vec<_>>().join(","));
    } else {
        print_findings(&list);
    }
    0
}

// What the bar shows when its panel opens: the last hour of the computer in minutes, who used it, and what looks wrong
pub fn glance() -> i32 {
    const STEP: u64 = 60;
    const LEN: usize = 60;
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let first = to / STEP + 1 - LEN as u64;
    // per minute: CPU busy, CPU total, memory KiB x s, seconds, network bytes
    let mut cells = [[0u64; 5]; LEN];
    let mut hour = [0u64; 2];
    store::read(
        &dir,
        first * STEP,
        to,
        |t| {
            let Some(c) = (t.t / STEP).checked_sub(first).and_then(|i| cells.get_mut(i as usize)) else { return };
            let m = &t.machine;
            for (sum, v) in c.iter_mut().zip([m.cpu_busy, m.cpu_total, m.mem_kb * t.dt_ms / 1000, t.dt_ms / 1000, m.rx + m.tx]) {
                *sum += v;
            }
            hour[0] += m.rx;
            hour[1] += m.tx;
        },
        |_| {},
    );
    let line = |f: &dyn Fn(&[u64; 5]) -> (f64, u64)| {
        let one = |c: &[u64; 5]| {
            let (v, weight) = f(c);
            if weight == 0 { "null".to_string() } else { num(v / weight as f64) }
        };
        cells.iter().map(one).collect::<Vec<_>>().join(",")
    };
    let (all, span) = totals(&dir, first * STEP, to);
    let mut top: Vec<(&GroupId, f64, f64)> =
        all.iter().map(|(g, t)| (g, t.cpu_s / span.max(1.0) * 100.0, t.own_avg_mib())).filter(|r| r.1 >= 0.1).collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top: Vec<String> = top
        .iter()
        .take(5)
        .map(|(g, cpu, own)| {
            let (name, kind) = (json_str(&g.name), json_str(&g.kind.to_string()));
            format!("{{\"name\":{name},\"kind\":{kind},\"cpu_pct\":{},\"own_mib\":{}}}", num(*cpu), num(*own))
        })
        .collect();
    let list = analysis::findings(&analysis::load(&dir, to.saturating_sub(WEEK), to));
    println!(
        "{{\"cpu\":[{}],\"mem_mib\":[{}],\"mem_total_mib\":{},\"net\":[{}],\"rx\":{},\"tx\":{},\"top\":[{}],\"findings\":[{}]}}",
        line(&|c| (c[0] as f64 * 100.0, c[1])),
        line(&|c| (c[2] as f64 / 1024.0, c[3])),
        machine::memory_total() / 1024,
        line(&|c| (c[4] as f64, c[3])),
        hour[0],
        hour[1],
        top.join(","),
        list.iter().map(finding_json).collect::<Vec<_>>().join(",")
    );
    0
}

type Metric = (&'static str, &'static str, fn(&Totals) -> f64);
const METRICS: [Metric; 5] = [
    ("cpu", "% of a core", |t| t.cpu_s),
    ("memory", "MiB", |t| t.own_avg_mib()),
    ("network", "MiB", |t| (t.rx + t.tx) as f64 / 1_048_576.0),
    ("write", "MiB", |t| t.wr as f64 / 1_048_576.0),
    ("wakeups", "per s", |t| t.wake as f64),
];

// Top consumers of a period next to the same period before
pub fn report(args: &[String]) -> i32 {
    let Some(a) = parse("report", args, WEEK) else { return 2 };
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let from = to.saturating_sub(a.since);
    let (cur, span) = totals(&dir, from, to);
    let (before, before_span) = totals(&dir, from.saturating_sub(a.since), from.saturating_sub(1));
    let list = analysis::findings(&analysis::load(&dir, from, to));
    let mut json = Vec::new();
    if !a.json {
        println!("{} to {}: {} of awake time", local_time(from), local_time(to), human(span as u64));
    }
    for (name, unit, f) in METRICS {
        // CPU and wakeups are rates, network and writes are amounts: compared at equal awake time
        let value = |t: &Totals, span: f64| match name {
            "cpu" => f(t) / span.max(1.0) * 100.0,
            "wakeups" => f(t) / span.max(1.0),
            _ => f(t),
        };
        let mut rows: Vec<(&GroupId, f64, Option<f64>)> = cur
            .iter()
            .map(|(g, t)| {
                let scale = if matches!(name, "network" | "write") { span / before_span.max(1.0) } else { 1.0 };
                (g, value(t, span), before.get(g).filter(|_| before_span >= 3600.0).map(|t| value(t, before_span) * scale))
            })
            .filter(|r| r.1 > 0.05)
            .collect();
        rows.sort_by(|x, y| y.1.total_cmp(&x.1));
        rows.truncate(5);
        if a.json {
            let items: Vec<String> = rows
                .iter()
                .map(|(g, v, b)| {
                    format!(
                        "{{\"name\":{},\"kind\":{},\"value\":{},\"before\":{}}}",
                        json_str(&g.name),
                        json_str(Kind::from_code(g.kind).label()),
                        num(*v),
                        b.map_or("null".into(), num)
                    )
                })
                .collect();
            json.push(format!("{{\"metric\":{},\"unit\":{},\"top\":[{}]}}", json_str(name), json_str(unit), items.join(",")));
            continue;
        }
        println!("\n{name} ({unit})");
        for (g, v, b) in rows {
            let change = match b {
                Some(b) if b > 0.0 => format!("{:+.0} %", (v / b - 1.0) * 100.0),
                _ => String::new(),
            };
            println!("  {:<24} {v:>9.1}  {change:>7}", g.name);
        }
    }
    if a.json {
        println!(
            "{{\"from\":{from},\"to\":{to},\"span_s\":{},\"tops\":[{}],\"findings\":[{}]}}",
            num(span),
            json.join(","),
            list.iter().map(finding_json).collect::<Vec<_>>().join(",")
        );
    } else {
        println!("\nfindings");
        print_findings(&list);
    }
    0
}

fn versions_of(app: &str, since: u64) -> Vec<(String, Use)> {
    let dir = store::dir();
    request_flush(&dir);
    let to = now();
    let h = analysis::load(&dir, to.saturating_sub(since), to);
    h.groups.into_iter().filter(|(g, _)| g.name == app).flat_map(|(_, g)| g.versions).collect()
}

pub fn compare(args: &[String]) -> i32 {
    let Some(a) = parse("compare", args, YEAR) else { return 2 };
    let Some((app, wanted)) = a.words.split_first() else {
        eprintln!("usage: fili-stats compare APP [VERSION...] [--since 1w] [--json]");
        return 2;
    };
    let mut list = versions_of(app, a.since);
    list.retain(|(v, _)| wanted.is_empty() || wanted.contains(v));
    if a.json {
        let items: Vec<String> = list
            .iter()
            .map(|(v, u)| {
                format!(
                    "{{\"version\":{},\"alive_s\":{},\"focus_s\":{},\"bg_cpu_pct\":{},\"focus_cpu_pct\":{},\"own_avg_mib\":{},\"own_max_mib\":{},\"net_mib_h\":{},\"write\":{}}}",
                    json_str(v),
                    num(u.secs),
                    num(u.focus_s),
                    num(u.bg_pct()),
                    num(u.focus_pct()),
                    num(u.own()),
                    num(u.own_max),
                    num(u.net_mib_h()),
                    num(u.wr)
                )
            })
            .collect();
        println!("{{\"name\":{},\"versions\":[{}]}}", json_str(app), items.join(","));
        return 0;
    }
    if list.is_empty() {
        println!("No version of {app} in the history.");
        return 1;
    }
    println!(
        "{:<12} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "VERSION", "RUNNING", "FOCUSED", "BG CPU%", "IN USE%", "MEM MiB", "MEM max", "NET MB/h"
    );
    for (v, u) in &list {
        println!(
            "{v:<12} {:>9} {:>9} {:>8.2} {:>8.2} {:>8.0} {:>8.0} {:>8.1}",
            human(u.secs as u64),
            human(u.focus_s as u64),
            u.bg_pct(),
            u.focus_pct(),
            u.own(),
            u.own_max,
            u.net_mib_h()
        );
    }
    0
}

// The line of a README: the last version, measured in real use
pub fn release(args: &[String]) -> i32 {
    let Some(a) = parse("release", args, YEAR) else { return 2 };
    let Some(app) = a.words.first() else {
        eprintln!("usage: fili-stats release APP");
        return 2;
    };
    let Some((v, u)) = versions_of(app, a.since).into_iter().rfind(|(v, u)| v != "dev" && u.own_n > 0.0) else {
        eprintln!("fili-stats: no packaged version of {app} measured yet");
        return 1;
    };
    println!(
        "| {v} | {:.2} % | {:.1} % | {:.0} MiB | {:.0} MiB | measured by fili-stats over {} ({} focused) |",
        u.bg_pct(),
        u.focus_pct(),
        u.own(),
        u.own_max,
        human(u.secs as u64),
        human(u.focus_s as u64)
    );
    0
}

// Findings of the state file that were notified less than a week ago
fn notified(dir: &Path, to: u64) -> BTreeMap<String, u64> {
    let text = fs::read_to_string(dir.join("notified")).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .filter_map(|(t, k)| Some((k.to_string(), t.parse().ok()?)))
        .filter(|(_, t)| t + WEEK > to)
        .collect()
}

// Run by the collector every hour: a warning becomes an incident, once a week at most for the same cause
pub fn check() -> i32 {
    let dir = store::dir();
    let to = now();
    let list = analysis::findings(&analysis::load(&dir, to.saturating_sub(WEEK), to));
    let mut known = notified(&dir, to);
    let mut sent = BTreeSet::new();
    for f in list.iter().filter(|f| f.severity == Severity::Warning) {
        let name = group_name(f.group.as_ref());
        let key = format!("{} {} {name}", f.rule, f.metric);
        if known.contains_key(&key) || !sent.insert(key.clone()) {
            continue;
        }
        let message = match f.group {
            Some(_) => format!("Uses too much: {}.", f.message()),
            None => format!("Something to fix on the computer: {}.", f.message()),
        };
        // Without fili-incident the finding stays in `findings`. It waits for the answer to its notification: not waited for
        let started = Command::new("fili-incident")
            .args(["usage", name, &message])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if started.is_ok() {
            known.insert(key, to);
        }
    }
    if !sent.is_empty() {
        let text = known.iter().fold(String::new(), |mut text, (k, t)| {
            let _ = writeln!(text, "{t} {k}");
            text
        });
        if let Err(e) = fs::write(dir.join("notified"), text) {
            eprintln!("fili-stats: notified: {e}");
            return 1;
        }
    }
    0
}
