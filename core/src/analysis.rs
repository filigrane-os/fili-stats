// What the history says: rules without AI, each explained in one sentence.
//   busy        an application or service keeps a CPU core while nobody looks at it
//   bursts      it works at regular intervals, like a program that polls; an average would hide it
//   locked      it works while the screen is locked
//   leak        its memory, descriptors or threads only go up, for hours
//   wakeups     it wakes the CPU all the time without doing much
//   writes      it writes a lot to the disk in the background
//   unusual     today it uses far more than on its own usual day
//   regression  a new version is heavier than the one before
//   pressure    programs waited for the CPU, the memory or the disk
//   heat        the processor slowed itself down because it was too hot, or stayed close to it
// A finding on the work of a local server names its main client: the cause is often there.
// Commands typed in a terminal (kind t) are the work of the user: only the leak rule looks at them.
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact; the casts back to integers are of
// rounded averages and ratios, never negative, and saturate in Rust anyway
// Short names follow the formulas and the file format: t time, dt its step, n count, g group, d detail
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
use crate::{
    machine::Sensors,
    procs::GroupId,
    store::{self, Event, Tick},
};
use std::{cell::RefCell, collections::BTreeMap, path::Path};

const BUCKET: u64 = 300;
const HOUR: f64 = 3600.0;
const DAY: u64 = 86400;
const MIB: f64 = 1_048_576.0;

#[derive(Default, Clone, Copy)]
pub struct Bucket {
    pub t: u64, // end of the bucket
    pub secs: f64,
    pub cpu: f64,    // CPU seconds
    pub bg: f64,     // ... while the application had not the focus
    pub locked: f64, // ... while the screen was locked
    pub locked_s: f64,
    pub net: f64,
    pub wr_bg: f64,
}

#[derive(Default, Clone, Copy)]
pub struct Key {
    pub t: u64,
    pub own: f64, // MiB
    pub fds: f64,
    pub threads: f64,
    pub wake: f64,
    pub procs: f64,
    pub span: f64, // seconds since the previous keyframe
}

#[derive(Default, Clone)]
pub struct Use {
    pub secs: f64,
    pub focus_s: f64,
    pub cpu: f64,
    pub bg: f64,
    pub net: f64,
    pub wr: f64,
    pub own_sum: f64,
    pub own_n: f64,
    pub own_max: f64,
    pub last: u64,
}

impl Use {
    // Share of one core while in the background, while focused; average memory
    pub fn bg_pct(&self) -> f64 {
        self.bg / (self.secs - self.focus_s).max(1.0) * 100.0
    }
    pub fn focus_pct(&self) -> f64 {
        (self.cpu - self.bg) / self.focus_s.max(1.0) * 100.0
    }
    pub fn own(&self) -> f64 {
        self.own_sum / self.own_n.max(1.0)
    }
    pub fn net_mib_h(&self) -> f64 {
        self.net / MIB / (self.secs / HOUR).max(1e-6)
    }
}

// Background CPU of one raw sample, at least LEAST seconds long
#[derive(Default, Clone, Copy)]
pub struct Beat {
    pub t: u64,
    pub secs: f64,
    pub bg: f64,
}
const LEAST: f64 = 25.0;

#[derive(Default)]
pub struct Group {
    pub beats: Vec<Beat>, // last 24 hours, applications and services only
    pub buckets: Vec<Bucket>,
    pub keys: Vec<Key>,               // since the application started
    pub versions: Vec<(String, Use)>, // in the order they were first seen
}

#[derive(Default, Clone, Copy)]
pub struct Pressure {
    pub cpu_s: f64,
    pub mem_s: f64,
    pub io_s: f64,
}

// Time of the samples where the processor was slowed down by its heat, or only close to it
#[derive(Default)]
pub struct Heat {
    pub slowed_s: f64,
    pub hot_s: f64,
    pub first: u64, // the first and the last of these samples
    pub last: u64,
    pub max_c: u64,
    pub blame: BTreeMap<GroupId, f64>, // CPU seconds of each group in these samples
}

#[derive(Default)]
pub struct History {
    pub groups: BTreeMap<GroupId, Group>,
    pub pressure: Pressure, // last 24 hours: time of the samples where programs waited a lot
    pub blame: BTreeMap<GroupId, f64>,
    pub heat: Heat,                                         // last 24 hours
    pub clients: BTreeMap<GroupId, BTreeMap<GroupId, f64>>, // local server -> bytes of each client, last 24 hours
    pub first: u64, // the first measure: a rule over 24 h on a younger history dates from it
    pub to: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Severity {
    Warning, // worth an incident
    Notice,  // listed, never notified
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: &'static str,
    pub severity: Severity,
    pub group: Option<GroupId>,
    pub since: u64,
    pub metric: &'static str, // the series that shows it
    pub text: &'static str,   // the message in English, with %1, %2...: what the window translates
    pub args: Vec<String>,
    pub client: Option<GroupId>, // the program that asks most of the work of this local server
}

const CLIENT: &str = "main client: %1";

impl Finding {
    pub fn message(&self) -> String {
        let text = fill(self.text, &self.args);
        match &self.client {
            Some(c) => format!("{text} ({})", fill(CLIENT, std::slice::from_ref(&c.name))),
            None => text,
        }
    }
}

pub fn fill(text: &str, args: &[String]) -> String {
    args.iter().enumerate().fold(text.to_string(), |s, (i, a)| s.replace(&format!("%{}", i + 1), a))
}

type Said = (&'static str, Vec<String>);
fn say<const N: usize>(text: &'static str, args: [String; N]) -> Said {
    (text, args.into())
}

#[allow(clippy::too_many_lines)] // one pass over the history, a branch per kind of line
pub fn load(dir: &Path, from: u64, to: u64) -> History {
    struct Work {
        h: History,
        version: BTreeMap<GroupId, String>,
        last_key: u64,
    }
    let w = RefCell::new(Work { h: History { to, ..Default::default() }, version: BTreeMap::new(), last_key: 0 });
    let hot_c = Sensors::find().hot_c();
    let on_tick = |t: &Tick| {
        let w = &mut *w.borrow_mut();
        let secs = t.dt_ms as f64 / 1000.0;
        if w.h.first == 0 {
            w.h.first = t.t;
        }
        let hz = t.hz.max(1) as f64;
        let end = t.t.saturating_sub(1) / BUCKET * BUCKET + BUCKET;
        let m = &t.machine;
        let locked = m.locked_s > 0;
        let recent = t.t + DAY >= to;
        if recent && secs > 0.0 {
            // Microseconds of waiting over the sample
            let waited = |us: u64, share: f64| if us as f64 / 1e6 >= secs * share { secs } else { 0.0 };
            let cpu = waited(m.psi_cpu, 0.4);
            w.h.pressure.cpu_s += cpu;
            w.h.pressure.mem_s += waited(m.psi_mem, 0.1);
            w.h.pressure.io_s += waited(m.psi_io, 0.4);
            if cpu > 0.0
                && let Some((g, _)) = t.groups.iter().max_by_key(|(_, r)| r.cpu)
            {
                *w.h.blame.entry(g.clone()).or_default() += cpu;
            }
        }
        if recent && secs > 0.0 {
            // The stalls are short (tens of milliseconds) but stop everything: one part in a hundred is already heard
            let slowed = m.throttle_ms as f64 >= secs * 10.0;
            let hot = m.temp_c >= hot_c;
            if slowed || hot {
                let heat = &mut w.h.heat;
                heat.slowed_s += if slowed { secs } else { 0.0 };
                heat.hot_s += if hot { secs } else { 0.0 };
                heat.first = if heat.first == 0 { t.t } else { heat.first };
                heat.last = t.t;
                heat.max_c = heat.max_c.max(m.temp_c);
                for (g, r) in t.groups.iter().filter(|(_, r)| r.cpu > 0) {
                    *heat.blame.entry(g.clone()).or_default() += r.cpu as f64 / hz;
                }
            }
        }
        let span = if w.last_key == 0 { 0.0 } else { t.t.saturating_sub(w.last_key) as f64 };
        for (g, r) in &t.groups {
            let e = w.h.groups.entry(g.clone()).or_default();
            if r.procs == 0 && !matches!(g.kind, 'u' | 'o') {
                e.keys.clear();
            }
            let cpu = r.cpu as f64 / hz;
            let bg = r.bg_cpu as f64 / hz;
            if e.buckets.last().is_none_or(|b| b.t != end) {
                e.buckets.push(Bucket { t: end, ..Default::default() });
            }
            let b = e.buckets.last_mut().unwrap();
            b.secs += secs;
            b.cpu += cpu;
            b.bg += bg;
            b.net += (r.rx + r.tx) as f64;
            b.wr_bg += r.bg_wr as f64;
            if recent && secs > 0.0 && secs <= 60.0 && matches!(g.kind, 'a' | 's') {
                match e.beats.last_mut().filter(|b| b.secs < LEAST) {
                    Some(b) => *b = Beat { t: t.t, secs: b.secs + secs, bg: b.bg + bg },
                    None => e.beats.push(Beat { t: t.t, secs, bg }),
                }
            }
            if locked {
                b.locked += cpu;
                b.locked_s += secs;
            }
            if let Some(v) = w.version.get(g) {
                let i = e.versions.iter().position(|(n, _)| n == v).unwrap_or_else(|| {
                    e.versions.push((v.clone(), Use::default()));
                    e.versions.len() - 1
                });
                let u = &mut e.versions[i].1;
                u.secs += secs;
                u.focus_s += r.focus_s as f64;
                u.cpu += cpu;
                u.bg += bg;
                u.net += (r.rx + r.tx) as f64;
                u.wr += r.wr as f64;
                u.last = t.t;
                if let Some(d) = t.detail.get(g) {
                    let own = d.own as f64 / 1024.0;
                    u.own_sum += own;
                    u.own_n += 1.0;
                    u.own_max = u.own_max.max(own);
                }
            }
        }
        if !t.detail.is_empty() {
            for (g, d) in &t.detail {
                let procs = t.groups.get(g).map_or(0, |r| r.procs) as f64;
                w.h.groups.entry(g.clone()).or_default().keys.push(Key {
                    t: t.t,
                    own: d.own as f64 / 1024.0,
                    fds: d.fds as f64,
                    threads: d.threads as f64,
                    wake: d.wake as f64,
                    procs,
                    span,
                });
            }
            w.last_key = t.t;
        }
    };
    let on_event = |e: Event| {
        let group = |s: &str| {
            let (k, n) = s.split_once(':')?;
            Some(GroupId { kind: k.chars().next()?, name: n.into() })
        };
        if e.kind == "link" && e.t + DAY >= to {
            let mut f = e.detail.split(' ');
            if let (Some(client), Some(server), Some(bytes)) =
                (f.next().and_then(group), f.next().and_then(group), f.next().and_then(|b| b.parse::<f64>().ok()))
            {
                *w.borrow_mut().h.clients.entry(server).or_default().entry(client).or_default() += bytes;
            }
        }
        if e.kind == "version"
            && let Some((g, v)) = e.detail.rsplit_once(' ')
            && let Some(id) = group(g)
        {
            w.borrow_mut().version.insert(id, v.into());
        }
    };
    store::read(dir, from, to, on_tick, on_event);
    w.into_inner().h
}

// Still going: the last bucket is partial, and one may be a pause
fn going(end: u64, to: u64) -> bool {
    end + 2 * BUCKET >= to
}

// The run of buckets of the last day where `test` holds, `min` awake seconds at least: the one still going, else the
// longest, the most recent of equal ones. One bucket that fails (a pause, a restart of the collector) does not end it.
// (start, awake seconds, sum of `value`, end)
fn longest_run(
    b: &[Bucket],
    to: u64,
    min: f64,
    test: impl Fn(&Bucket) -> bool,
    value: impl Fn(&Bucket) -> f64,
) -> Option<(u64, f64, f64, u64)> {
    let mut best: Option<(u64, f64, f64, u64)> = None;
    let mut cur: Option<(u64, f64, f64, u64)> = None;
    let mut dip: Option<(f64, f64)> = None;
    for x in b.iter().filter(|x| x.t + DAY >= to && x.secs > 0.0) {
        if !test(x) {
            // A second one in a row ends the run
            if dip.replace((x.secs, value(x))).is_some() {
                cur = None;
            }
            continue;
        }
        let (secs, sum) = dip.take().filter(|_| cur.is_some()).unwrap_or_default();
        let c = cur.get_or_insert((x.t - BUCKET, 0.0, 0.0, x.t));
        c.1 += x.secs + secs;
        c.2 += value(x) + sum;
        c.3 = x.t;
        if best.is_none_or(|b| c.1 >= b.1) {
            best = Some(*c);
        }
    }
    cur.filter(|c| c.1 >= min && going(c.3, to)).or(best.filter(|b| b.1 >= min))
}

fn minutes(s: f64) -> String {
    if s >= 2.0 * HOUR { format!("{:.1} h", s / HOUR) } else { format!("{:.0} min", s / 60.0) }
}

#[allow(clippy::float_cmp)] // both sides are whole numbers of seconds, exact in f64
fn interval(s: f64) -> String {
    if s < 600.0 && (s / 60.0).round() * 60.0 != (s / 30.0).round() * 30.0 { format!("{s:.0} s") } else { minutes(s) }
}

// A value that only goes up: the minimum of each sixth of the period is above the one before
pub fn rising(points: &[(u64, f64)], hours: f64) -> Option<(f64, f64)> {
    let (first, last) = (points.first()?.0, points.last()?.0);
    if ((last - first) as f64) < hours * HOUR || points.len() < 24 {
        return None;
    }
    let size = points.len().div_ceil(6);
    let mins: Vec<f64> = points.chunks(size).map(|c| c.iter().map(|p| p.1).fold(f64::MAX, f64::min)).collect();
    mins.windows(2).all(|w| w[1] > w[0]).then(|| (mins[0], *mins.last().unwrap()))
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() { 0.0 } else { v[v.len() / 2] }
}

// Regular bursts of background work over the last day: their number, the CPU seconds of one, the seconds between two starts,
// the time of the first
pub fn bursts(beats: &[Beat]) -> Option<(usize, f64, f64, u64)> {
    let mut rates: Vec<f64> = beats.iter().map(|b| b.bg / b.secs).collect();
    rates.sort_by(f64::total_cmp);
    let quiet = *rates.get(rates.len() / 4)?;
    let mut starts: Vec<u64> = Vec::new();
    let (mut work, mut on) = (0.0, false);
    for b in beats {
        let hot = b.bg / b.secs >= 2.0 * quiet + 0.02;
        if hot && !on {
            starts.push(b.t);
        }
        if hot {
            work += b.bg - quiet * b.secs;
        }
        on = hot;
    }
    if starts.len() < 8 {
        return None;
    }
    let gaps: Vec<f64> = starts.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
    let period = median(&mut gaps.clone());
    // The samples are 30 s apart: a start is only known to that precision
    let regular = gaps.iter().filter(|g| (*g - period).abs() <= (period * 0.25).max(31.0)).count();
    let one = work / starts.len() as f64;
    (period >= 90.0 && regular as f64 >= gaps.len() as f64 * 0.75 && one / period >= 0.01)
        .then(|| (starts.len(), one, period, starts[0]))
}

pub fn findings(h: &History) -> Vec<Finding> {
    let mut out = Vec::new();
    for (id, g) in &h.groups {
        let mut add = |rule, severity, since, metric, (text, args): Said| {
            // Two thirds of what went through the server
            let client = h.clients.get(id).filter(|_| matches!(rule, "busy" | "bursts" | "wakeups" | "unusual")).and_then(|c| {
                let all: f64 = c.values().sum();
                c.iter().find(|(_, bytes)| **bytes >= all * 0.66).map(|(g, _)| g.clone())
            });
            out.push(Finding { rule, severity, group: Some(id.clone()), since, metric, text, args, client });
        };
        leak(h, g, &mut add);
        if !matches!(id.kind, 'a' | 's') {
            continue;
        }
        // busy: a whole core is a loop, a tenth of one for an hour is only worth a line
        let share = |x: f64| move |b: &Bucket| b.bg / b.secs >= x;
        let loops = longest_run(&g.buckets, h.to, 1200.0, share(0.8), |b| b.bg);
        let steady = longest_run(&g.buckets, h.to, HOUR, share(0.1), |b| b.bg);
        let bursts = bursts(&g.beats);
        if let Some((_, one, period, since)) = bursts
            && loops.is_none()
        {
            let args = [format!("{one:.1}"), interval(period)];
            add("bursts", Severity::Notice, since, "bg-cpu", say("works in bursts: %1 s of CPU every %2", args));
        }
        // The bursts say more than their average
        if let Some((since, secs, cpu, end)) = loops.or(steady.filter(|_| bursts.is_none())) {
            let on = going(end, h.to);
            let severity = if loops.is_some() && on { Severity::Warning } else { Severity::Notice };
            let args = [format!("{:.0}", cpu / secs * 100.0), minutes(secs)];
            let message = if on {
                say("%1 % of a core in the background for %2, still going", args)
            } else {
                say("%1 % of a core in the background for %2", args)
            };
            add("busy", severity, since, "bg-cpu", message);
        }
        let day = || g.buckets.iter().filter(|b| b.t + DAY >= h.to);
        let (locked, locked_s) = day().fold((0.0, 0.0), |a, b| (a.0 + b.locked, a.1 + b.locked_s));
        if locked_s >= 1800.0 && locked / locked_s >= 0.05 {
            let args = [format!("{:.0}", locked / locked_s * 100.0), minutes(locked_s)];
            let message = say("%1 % of a core while the screen was locked (%2)", args);
            add("locked", Severity::Notice, h.to - DAY, "cpu", message);
        }
        let keys = || g.keys.iter().filter(|k| k.t + DAY >= h.to && k.span > 0.0);
        let (wake, span) = keys().fold((0.0, 0.0), |a, k| (a.0 + k.wake, a.1 + k.span));
        let focused = day().any(|b| b.cpu > b.bg);
        if span >= HOUR && wake / span >= 300.0 && !focused && bursts.is_none() {
            add(
                "wakeups",
                Severity::Notice,
                h.to - DAY,
                "wake",
                say("wakes the CPU %1 times per second", [format!("{:.0}", wake / span)]),
            );
        }
        let written: f64 = day().map(|b| b.wr_bg).sum();
        if written >= 4096.0 * MIB {
            let message = say("wrote %1 GiB in the background in 24 h", [format!("{:.1}", written / MIB / 1024.0)]);
            add("writes", Severity::Notice, h.to - DAY, "write", message);
        }
        unusual(h, g, &mut add);
        regression(g, &mut add);
    }
    pressure(h, &mut out);
    out.extend(heat(h));
    for f in &mut out {
        f.since = f.since.max(h.first);
    }
    out.sort_by_key(|f| f.severity != Severity::Warning);
    out
}

type Add<'a> = dyn FnMut(&'static str, Severity, u64, &'static str, Said) + 'a;

type Count = (&'static str, f64, fn(&Key) -> f64);

fn leak(h: &History, g: &Group, add: &mut Add) {
    let (Some(first), Some(last)) = (g.keys.first(), g.keys.last()) else { return };
    // More processes explain more memory; an application that ended is not looked at
    if last.t + 1800 < h.to || last.procs > first.procs {
        return;
    }
    let points = |f: fn(&Key) -> f64| g.keys.iter().map(|k| (k.t, f(k))).collect::<Vec<_>>();
    if let Some((a, b)) = rising(&points(|k| k.own), 6.0)
        && b - a >= 100.0
        && b >= a * 1.3
    {
        let severity = if b - a >= 500.0 { Severity::Warning } else { Severity::Notice };
        add(
            "leak",
            severity,
            first.t,
            "own",
            say(
                "its memory only goes up: %1 to %2 MiB in %3",
                [format!("{a:.0}"), format!("{b:.0}"), minutes((last.t - first.t) as f64)],
            ),
        );
    }
    let counts: [Count; 2] = [("fds", 200.0, |k| k.fds), ("threads", 50.0, |k| k.threads)];
    for (metric, floor, f) in counts {
        if let Some((a, b)) = rising(&points(f), 6.0)
            && b - a >= floor
            && b >= a * 1.5
        {
            let args = [format!("{a:.0}"), format!("{b:.0}"), minutes((last.t - first.t) as f64)];
            let message = if metric == "fds" {
                say("its open files only go up: %1 to %2 in %3", args)
            } else {
                say("its threads only go up: %1 to %2 in %3", args)
            };
            add("leak", Severity::Warning, first.t, metric, message);
        }
    }
}

// The last 24 hours against the days before (at least four): median and median deviation of the same application
fn unusual(h: &History, g: &Group, add: &mut Add) {
    type Daily = (&'static str, fn(&Bucket) -> f64, f64);
    let metrics: [Daily; 2] = [("bg-cpu", |b| b.bg, 1800.0), ("rx", |b| b.net, 500.0 * MIB)];
    for (metric, f, floor) in metrics {
        let mut days: BTreeMap<u64, f64> = BTreeMap::new();
        for b in &g.buckets {
            *days.entry(h.to.saturating_sub(b.t) / DAY).or_default() += f(b);
        }
        let today = days.remove(&0).unwrap_or(0.0);
        if days.len() < 4 {
            continue;
        }
        let mut v: Vec<f64> = days.into_values().collect();
        let usual = median(&mut v);
        let mut dev: Vec<f64> = v.iter().map(|x| (x - usual).abs()).collect();
        let mad = median(&mut dev);
        if today - usual >= floor && today >= 2.0 * usual && today >= usual + 5.0 * mad {
            let message = if metric == "rx" {
                say(
                    "%1 MiB on the network in 24 h, %2 on a usual day",
                    [format!("{:.0}", today / MIB), format!("{:.0}", usual / MIB)],
                )
            } else {
                say("%1 of background CPU in 24 h, %2 on a usual day", [minutes(today), minutes(usual)])
            };
            add("unusual", Severity::Notice, h.to - DAY, metric, message);
        }
    }
}

// The two last packaged versions, each seen for at least four hours
fn regression(g: &Group, add: &mut Add) {
    let seen: Vec<&(String, Use)> = g.versions.iter().filter(|(v, u)| v != "dev" && u.secs >= 4.0 * HOUR).collect();
    let [.., (old, a), (new, b)] = seen[..] else { return };
    let since = b.last.saturating_sub(b.secs as u64);
    if b.bg_pct() >= a.bg_pct() * 1.5 && b.bg_pct() - a.bg_pct() >= 1.0 {
        let message = say(
            "%1 uses %2 % of a core in the background, %3 used %4 %",
            [new.clone(), format!("{:.1}", b.bg_pct()), old.clone(), format!("{:.1}", a.bg_pct())],
        );
        add("regression", Severity::Notice, since, "bg-cpu", message);
    }
    if a.own_n >= 6.0 && b.own_n >= 6.0 && b.own() >= a.own() * 1.3 && b.own() - a.own() >= 50.0 {
        let message = say(
            "%1 uses %2 MiB of memory, %3 used %4 MiB",
            [new.clone(), format!("{:.0}", b.own()), old.clone(), format!("{:.0}", a.own())],
        );
        add("regression", Severity::Notice, since, "own", message);
    }
}

fn pressure(h: &History, out: &mut Vec<Finding>) {
    let p = h.pressure;
    let mut add = |secs: f64, floor: f64, metric, group: Option<GroupId>, text| {
        if secs >= floor {
            let (text, args) = say(text, [minutes(secs)]);
            out.push(Finding {
                rule: "pressure",
                severity: Severity::Notice,
                group,
                since: h.to - DAY,
                metric,
                text,
                args,
                client: None,
            });
        }
    };
    let top = h.blame.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(g, _)| g.clone());
    let cpu = "programs waited for the CPU (the program named used the most) during %1 in 24 h";
    add(p.cpu_s, 1800.0, "cpu", top, cpu);
    add(p.mem_s, 300.0, "psi-mem", None, "programs waited for the memory during %1 in 24 h");
    add(p.io_s, 900.0, "psi-io", None, "programs waited for the disk during %1 in 24 h");
}

// About the computer, not the program: a processor that is cooled and limited as it should be takes any load
fn heat(h: &History) -> Option<Finding> {
    let x = &h.heat;
    let top = x.blame.iter().max_by(|a, b| a.1.total_cmp(b.1)).map_or("?".to_string(), |(g, _)| g.name.clone());
    // Two hours: the check runs every hour, and an alert must not outlive its correction for a day
    let (severity, metric, text, secs) = if x.slowed_s >= 600.0 && x.last + 7200 >= h.to {
        (Severity::Warning, "throttle", SLOWED, x.slowed_s)
    } else if x.slowed_s >= 120.0 {
        (Severity::Notice, "throttle", SLOWED, x.slowed_s)
    } else if x.hot_s >= 1800.0 {
        (Severity::Notice, "temp", HOT, x.hot_s)
    } else {
        return None;
    };
    let args = vec![minutes(secs), x.max_c.to_string(), top];
    Some(Finding { rule: "heat", severity, group: None, since: x.first, metric, text, args, client: None })
}
const SLOWED: &str = "the processor was slowed down by its heat during %1 in 24 h, up to %2 °C (%3 used it the most)";
const HOT: &str = "the processor was close to its heat limit during %1 in 24 h, up to %2 °C (%3 used it the most)";

#[cfg(test)]
mod tests {
    use super::*;

    const TO: u64 = 10 * DAY;

    fn id(kind: char) -> GroupId {
        GroupId { kind, name: "x".into() }
    }
    // `n` buckets ending at TO, each with `bg` CPU seconds
    fn flat(n: u64, bg: f64) -> Vec<Bucket> {
        (0..n).map(|i| Bucket { t: TO - (n - 1 - i) * BUCKET, secs: 300.0, cpu: bg, bg, ..Default::default() }).collect()
    }
    fn rules(kind: char, g: Group) -> Vec<(&'static str, Severity)> {
        let h = History { groups: [(id(kind), g)].into(), to: TO, ..Default::default() };
        findings(&h).iter().map(|f| (f.rule, f.severity)).collect()
    }
    fn keys(own: impl Fn(u64) -> f64, procs: impl Fn(u64) -> f64) -> Vec<Key> {
        (0..48).map(|i| Key { t: TO - (47 - i) * 600, own: own(i), procs: procs(i), span: 600.0, ..Default::default() }).collect()
    }

    #[test]
    fn a_run_survives_one_pause_and_the_current_one_wins() {
        let day = |busy: &dyn Fn(u64) -> bool| -> Vec<Bucket> {
            (1..=100)
                .map(|i| Bucket { t: i * BUCKET, secs: 300.0, bg: if busy(i) { 60.0 } else { 0.0 }, ..Default::default() })
                .collect()
        };
        let run = |b: &[Bucket]| longest_run(b, 100 * BUCKET, HOUR, |b| b.bg / b.secs >= 0.1, |b| b.bg).unwrap();
        // One bucket missing in the middle: counted in
        let r = run(&day(&|i| i > 60 && i != 80));
        assert_eq!((r.0, r.1, r.3), (60 * BUCKET, 12000.0, 100 * BUCKET));
        // Two: the run still going comes before a longer one that is over
        let r = run(&day(&|i| i <= 60 || i > 80));
        assert_eq!((r.0, r.3), (80 * BUCKET, 100 * BUCKET));
        // Too short to tell: the longest
        assert_eq!(run(&day(&|i| i <= 60 || i > 95)).3, 60 * BUCKET);
    }

    #[test]
    fn a_loop_is_a_warning_and_a_command_is_work() {
        let g = || Group { buckets: flat(6, 290.0), ..Default::default() };
        assert_eq!(rules('a', g()), vec![("busy", Severity::Warning)]);
        assert_eq!(rules('t', g()), vec![]);
        assert_eq!(rules('a', Group { buckets: flat(3, 290.0), ..Default::default() }), vec![]);
        assert_eq!(rules('a', Group { buckets: flat(13, 45.0), ..Default::default() }), vec![("busy", Severity::Notice)]);
    }

    #[test]
    fn a_loop_that_ended_is_only_listed() {
        let mut b = flat(10, 290.0);
        b.iter_mut().skip(6).for_each(|b| b.bg = 0.0);
        assert_eq!(rules('a', Group { buckets: b, ..Default::default() }), vec![("busy", Severity::Notice)]);
    }

    // One sample every 30 s during six hours, `work` CPU seconds in the samples where `when` holds
    fn beats(work: f64, when: impl Fn(u64) -> bool) -> Vec<Beat> {
        (0..720).map(|i| Beat { t: TO - (719 - i) * 30, secs: 30.0, bg: if when(i) { work } else { 0.03 } }).collect()
    }

    #[test]
    fn a_program_that_polls() {
        let every = |n: u64| move |i: u64| i.is_multiple_of(n);
        let g = || Group { beats: beats(5.0, every(4)), buckets: flat(72, 12.5), ..Default::default() };
        let h = |clients| History { groups: [(id('a'), g())].into(), to: TO, clients, ..Default::default() };
        let list = findings(&h(BTreeMap::new()));
        assert_eq!(list.iter().map(super::Finding::message).collect::<Vec<_>>(), ["works in bursts: 5.0 s of CPU every 2 min"]);
        // a local server: the program behind most of its traffic is named
        let who = |n: &str| GroupId { kind: 'a', name: n.into() };
        let list = findings(&h([(id('a'), [(who("mail"), 9e6), (who("other"), 1e6)].into())].into()));
        assert_eq!(list[0].message(), "works in bursts: 5.0 s of CPU every 2 min (main client: mail)");
        let list = findings(&h([(id('a'), [(who("mail"), 5e6), (who("other"), 5e6)].into())].into()));
        assert_eq!(list[0].client, None);
    }

    #[test]
    fn what_is_not_a_poll() {
        assert!(bursts(&beats(0.5, |i| i % 4 == 0)).is_none(), "too little work");
        assert!(bursts(&beats(5.0, |i| i % 100 == 0)).is_none(), "every 50 minutes: light on average");
        assert!(bursts(&beats(5.0, |_| true)).is_none(), "steady");
        assert!(bursts(&beats(5.0, |i| (i * i) % 41 < 10)).is_none(), "irregular");
        assert!(bursts(&[]).is_none());
    }

    #[test]
    fn links_and_beats_are_read() {
        let dir = std::env::temp_dir().join(format!("fili-stats-analysis-{}", std::process::id()));
        let mut s = String::new();
        let g = |n: &str| GroupId { kind: 'a', name: n.into() };
        for i in 0..20u64 {
            store::line_t(&mut s, TO - 600 + i * 10, 10_000, i == 0);
            store::line_g(&mut s, &g("bridge"), &store::GroupRow { cpu: 50, procs: 1, ..Default::default() }, false);
        }
        store::line_e(&mut s, TO - 300, "link", "a:mail a:bridge 5000");
        store::append(&dir, &store::day_of(TO - 600), 100, &s).unwrap();
        let h = load(&dir, TO - DAY, TO);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(h.clients[&g("bridge")][&g("mail")], 5000.0);
        let b = &h.groups[&g("bridge")].beats;
        assert_eq!((b.len(), b[0].secs, b[0].bg), (7, 30.0, 1.5));
    }

    #[test]
    fn a_processor_that_is_too_hot() {
        // `n` samples of 30 s that ended `ago` seconds before TO
        let of = |n: u64, ago: u64, throttle_ms: u64, temp_c: u64| {
            let dir = std::env::temp_dir().join(format!("fili-stats-heat-{}", std::process::id()));
            let mut s = String::new();
            for i in 0..n {
                store::line_t(&mut s, TO - ago - (n - 1 - i) * 30, 30_000, i == 0);
                store::line_m(&mut s, &store::Machine { temp_c, throttle_ms, ..Default::default() });
                let row = store::GroupRow { cpu: 100, procs: 1, ..Default::default() };
                store::line_g(&mut s, &GroupId { kind: 't', name: "make".into() }, &row, false);
            }
            store::append(&dir, &store::day_of(TO - DAY), 100, &s).unwrap();
            let h = load(&dir, TO - DAY, TO);
            std::fs::remove_dir_all(&dir).unwrap();
            findings(&h).iter().map(|f| (f.rule, f.severity, f.metric, f.message())).collect::<Vec<_>>()
        };
        let slowed = "the processor was slowed down by its heat during 20 min in 24 h, up to 80 °C (make used it the most)";
        assert_eq!(of(40, 60, 600, 80), [("heat", Severity::Warning, "throttle", slowed.to_string())]);
        // Over for hours (corrected, or the load ended): listed, no alert
        assert_eq!(of(40, 10_800, 600, 80), [("heat", Severity::Notice, "throttle", slowed.to_string())]);
        // Hot without being slowed down, or on a processor that does not say it
        let hot = of(80, 60, 0, 110);
        assert_eq!((hot.len(), hot[0].1, hot[0].2), (1, Severity::Notice, "temp"));
        assert_eq!(of(20, 60, 0, 110), [], "a short load");
        assert_eq!(of(80, 60, 100, 80), [], "a stall now and then");
    }

    #[test]
    fn memory_that_only_goes_up() {
        let leak =
            |own: fn(u64) -> f64, procs: fn(u64) -> f64| rules('a', Group { keys: keys(own, procs), ..Default::default() });
        assert_eq!(leak(|i| 100.0 + i as f64 * 5.0, |_| 1.0), vec![("leak", Severity::Notice)]);
        assert_eq!(leak(|i| 100.0 + i as f64 * 20.0, |_| 1.0), vec![("leak", Severity::Warning)]);
        // comes back down; explained by more processes
        assert_eq!(leak(|i| 100.0 + (i % 12) as f64 * 50.0, |_| 1.0), vec![]);
        assert_eq!(leak(|i| 100.0 + i as f64 * 20.0, |i| i as f64), vec![]);
    }

    #[test]
    fn a_day_unlike_the_others() {
        let day = |ago: u64, bg: f64| Bucket { t: TO - ago * DAY, secs: 300.0, bg, ..Default::default() };
        let g = |today: f64| {
            let mut buckets: Vec<Bucket> = (1..7).rev().map(|d| day(d, 100.0 + d as f64)).collect();
            buckets.push(day(0, today));
            Group { buckets, ..Default::default() }
        };
        assert_eq!(rules('s', g(5000.0)), vec![("unusual", Severity::Notice)]);
        assert_eq!(rules('s', g(150.0)), vec![]);
    }

    #[test]
    fn a_heavier_version() {
        let v = |bg: f64, own: f64| Use { secs: 20000.0, cpu: bg, bg, own_sum: own * 10.0, own_n: 10.0, ..Default::default() };
        let g = |b: Use| Group { versions: vec![("1.0".into(), v(100.0, 80.0)), ("1.1".into(), b)], ..Default::default() };
        assert_eq!(rules('a', g(v(1000.0, 80.0))), vec![("regression", Severity::Notice)]);
        assert_eq!(rules('a', g(v(100.0, 200.0))), vec![("regression", Severity::Notice)]);
        assert_eq!(rules('a', g(v(110.0, 85.0))), vec![]);
    }
}
