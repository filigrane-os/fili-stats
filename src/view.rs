//! What the window shows for a period: the measures of the collector in about 150 steps, read in one pass, then served as
//! JSON (the overview and the tables at once, the page of an application when it is opened).
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact; the casts back to integers are of
// rounded averages and ratios, never negative, and saturate in Rust anyway
// Short names follow the formulas and the file format: t time, dt its step, n count, g group, d detail
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use crate::names::Names;
use fili_stats::{
    analysis::{self, Severity},
    procs::{GroupId, Kind},
    store::{self, Event, Tick},
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, path::Path};

const DAY: u64 = 86400;
/// Colours of the charts (`palette` of Main.qml), and how many applications get one at a time
const SLOTS: usize = 7;
const TOP: usize = 6;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Period {
    pub len: u64,
    pub step: u64,
}

pub fn period(id: &str) -> Period {
    match id {
        "hour" => Period { len: 3600, step: 60 },
        "week" => Period { len: 7 * DAY, step: 3600 },
        "month" => Period { len: 30 * DAY, step: 4 * 3600 },
        _ => Period { len: DAY, step: 600 },
    }
}

#[derive(Default, Clone, Copy)]
struct Cell {
    cpu: f32, // CPU seconds
    bg: f32,
    own: f32, // KiB x seconds
    rx: f32,
    tx: f32,
    rd: f32,
    wr: f32,
}

#[derive(Default, Clone)]
struct Group {
    cells: Vec<Cell>,
    sum: [f64; 7], // the same fields over the whole period
    before: Before,
    alive: f64,
    focus: f64,
    own_max: u64,
    wake: u64,
    wake_s: f64,
    gpu_ms: u64,
    fds: u64,
    threads: u64,
    procs: u64,
}

#[derive(Default, Clone, Copy)]
struct Before {
    cpu: f64,
    own: f64,
    net: f64,
}

#[derive(Default, Clone, Copy)]
struct Moment {
    secs: f64,
    busy: f64,
    mem: f64, // KiB x seconds
    waited: [f64; 3],
    net: f64,
    power: f64, // mW x seconds on battery
    power_s: f64,
    temp: f64,
    temp_s: f64,
}

impl Moment {
    fn add(&mut self, t: &Tick, secs: f64) {
        let m = &t.machine;
        self.secs += secs;
        self.busy += if m.cpu_total > 0 { m.cpu_busy as f64 / m.cpu_total as f64 * secs } else { 0.0 };
        self.mem += m.mem_kb as f64 * secs;
        for (w, us) in self.waited.iter_mut().zip([m.psi_cpu, m.psi_mem, m.psi_io]) {
            *w += us as f64 / 1e6;
        }
        self.net += (m.rx + m.tx) as f64;
        if m.bat_mw > 0 {
            self.power += m.bat_mw as f64 * secs;
            self.power_s += secs;
        }
        if m.temp_c > 0 {
            self.temp += m.temp_c as f64 * secs;
            self.temp_s += secs;
        }
    }
    fn busy_pct(&self) -> f64 {
        self.busy / self.secs.max(1e-9) * 100.0
    }
    fn mem_mib(&self) -> f64 {
        self.mem / self.secs.max(1e-9) / 1024.0
    }
}

struct Mark {
    t: u64,
    group: GroupId,
    from: String,
    to: String,
}

pub struct Data {
    from: u64,
    to: u64,
    step: u64,
    groups: BTreeMap<GroupId, Group>,
    moments: Vec<Moment>,
    all: Moment,
    before: Moment,
    hours: BTreeMap<(i64, u32), Moment>, // local day, local hour
    marks: Vec<Mark>,
}

/// Local day (counted from 1970) and hour
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // seconds since 1970 fit an i64; the hour is 0 to 23
fn local(t: u64) -> (i64, u32) {
    let tm = fili_stats::sys::local_tm(t);
    let s = t as i64 + tm.tm_gmtoff;
    (s.div_euclid(DAY as i64), tm.tm_hour as u32)
}

fn group_id(text: &str) -> Option<GroupId> {
    let (kind, name) = text.split_once(':')?;
    Some(GroupId { kind: kind.chars().next()?, name: name.into() })
}

#[allow(clippy::too_many_lines)] // one pass over the history, a branch per kind of line
pub fn load(dir: &Path, now: u64, p: Period) -> Data {
    struct Work {
        d: Data,
        own: BTreeMap<GroupId, u64>,
        version: BTreeMap<GroupId, String>,
        last_key: u64,
        hour: (u64, (i64, u32)),
    }
    let to = now.div_ceil(p.step) * p.step;
    let from = to - p.len;
    let n = (p.len / p.step) as usize;
    let d = Data {
        from,
        to,
        step: p.step,
        groups: BTreeMap::new(),
        moments: vec![Moment::default(); n],
        all: Moment::default(),
        before: Moment::default(),
        hours: BTreeMap::new(),
        marks: Vec::new(),
    };
    let w = RefCell::new(Work { d, own: BTreeMap::new(), version: BTreeMap::new(), last_key: 0, hour: (0, (0, 0)) });
    let on_tick = |t: &Tick| {
        let w = &mut *w.borrow_mut();
        let secs = t.dt_ms as f64 / 1000.0;
        let hz = t.hz.max(1) as f64;
        // The measured memory comes every ten minutes: it holds until the next time, as long as the program runs
        if !t.detail.is_empty() {
            w.own = t.detail.iter().map(|(g, d)| (g.clone(), d.own)).collect();
        }
        let current = t.t > from;
        let at = ((t.t.saturating_sub(1).saturating_sub(from)) / p.step) as usize;
        if current && at < n {
            w.d.moments[at].add(t, secs);
            w.d.all.add(t, secs);
            let quarter = t.t / 900;
            if w.hour.0 != quarter {
                w.hour = (quarter, local(t.t));
            }
            w.d.hours.entry(w.hour.1).or_default().add(t, secs);
        } else {
            w.d.before.add(t, secs);
        }
        for (g, r) in &t.groups {
            let e = w.d.groups.entry(g.clone()).or_default();
            let own = if r.procs > 0 { w.own.get(g).copied().unwrap_or(0) } else { 0 };
            let cpu = r.cpu as f64 / hz;
            if !current || at >= n {
                e.before.cpu += cpu;
                e.before.own += own as f64 * secs;
                e.before.net += (r.rx + r.tx) as f64;
                continue;
            }
            if e.cells.is_empty() {
                e.cells = vec![Cell::default(); n];
            }
            let v = [cpu, r.bg_cpu as f64 / hz, own as f64 * secs, r.rx as f64, r.tx as f64, r.rd as f64, r.wr as f64];
            for (s, v) in e.sum.iter_mut().zip(v) {
                *s += v;
            }
            let c = &mut e.cells[at];
            for (f, v) in [&mut c.cpu, &mut c.bg, &mut c.own, &mut c.rx, &mut c.tx, &mut c.rd, &mut c.wr].into_iter().zip(v) {
                *f += v as f32;
            }
            if r.procs > 0 {
                e.alive += secs;
                e.procs = e.procs.max(r.procs);
            }
            e.focus += r.focus_s as f64;
            e.own_max = e.own_max.max(own);
        }
        if !t.detail.is_empty() {
            let span = if w.last_key == 0 { 0.0 } else { t.t.saturating_sub(w.last_key) as f64 };
            for (g, k) in t.detail.iter().filter(|_| current) {
                let e = w.d.groups.entry(g.clone()).or_default();
                if span > 0.0 {
                    e.wake += k.wake;
                    e.wake_s += span;
                }
                e.gpu_ms += k.gpu_ms;
                e.fds = e.fds.max(k.fds);
                e.threads = e.threads.max(k.threads);
            }
            w.last_key = t.t;
        }
    };
    let on_event = |e: Event| {
        if e.kind == "version"
            && let Some((g, v)) = e.detail.rsplit_once(' ')
            && let Some(id) = group_id(g)
        {
            let w = &mut *w.borrow_mut();
            // The collector says every version again when it starts: only a change is worth a mark
            if let Some(old) = w.version.insert(id.clone(), v.into())
                && old != v
                && e.t > from
            {
                w.d.marks.push(Mark { t: e.t, group: id, from: old, to: v.into() });
            }
        }
    };
    store::read(dir, from.saturating_sub(p.len), to, on_tick, on_event);
    let mut d = w.into_inner().d;
    d.groups.retain(|_, g| !g.cells.is_empty() || g.before.cpu > 0.0);
    d
}

fn round(v: f64, digits: i32) -> Value {
    let p = 10f64.powi(digits);
    json!((v * p).round() / p)
}

/// "busy" applications keep their colour from one period to the next: `slots` is the memory of the window
pub type Slots = [Option<GroupId>; SLOTS];

fn give_slots(slots: &mut Slots, top: &[GroupId]) {
    for g in top {
        if slots.iter().flatten().any(|s| s == g) {
            continue;
        }
        let free = slots.iter().position(Option::is_none);
        let left = slots.iter().position(|s| s.as_ref().is_some_and(|s| !top.contains(s)));
        if let Some(i) = free.or(left) {
            slots[i] = Some(g.clone());
        }
    }
}

type Pick = fn(&Cell) -> f32;

impl Data {
    /// Per step: CPU as a share of one core, memory in MiB, traffic in bytes per second; null while the computer was asleep
    fn scale(&self, i: usize, v: f64, metric: &str) -> Value {
        let secs = self.moments[i].secs;
        if secs < self.step as f64 * 0.02 {
            return Value::Null;
        }
        match metric {
            "cpu" => round(v / secs * 100.0, 2),
            "own" => round(v / secs / 1024.0, 1),
            _ => round(v / secs, 0),
        }
    }

    fn series(&self, g: &Group, metric: &str, f: Pick) -> Value {
        g.cells.iter().enumerate().map(|(i, c)| self.scale(i, f64::from(f(c)), metric)).collect()
    }

    /// The applications drawn with a colour: the largest shares of the CPU, the memory and the traffic together
    fn top(&self) -> Vec<GroupId> {
        let used = |g: &Group| [g.sum[0], g.sum[2], g.sum[3] + g.sum[4]];
        let mut all = [0.0; 3];
        for g in self.groups.values() {
            all.iter_mut().zip(used(g)).for_each(|(a, v)| *a += v);
        }
        let mut v: Vec<(f64, &GroupId)> = self
            .groups
            .iter()
            .filter(|(id, _)| id.kind != 'o')
            .map(|(id, g)| (used(g).iter().zip(all).map(|(v, a)| if a > 0.0 { v / a } else { 0.0 }).sum(), id))
            .filter(|(s, _): &(f64, _)| *s > 0.005)
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.into_iter().take(TOP).map(|(_, id)| id.clone()).collect()
    }

    fn rest(&self, top: &[GroupId], metric: &str, f: Pick) -> Value {
        let others: Vec<&Group> = self.groups.iter().filter(|(id, _)| !top.contains(id)).map(|(_, g)| g).collect();
        (0..self.moments.len())
            .map(|i| self.scale(i, others.iter().filter_map(|g| g.cells.get(i)).map(|c| f64::from(f(c))).sum(), metric))
            .collect()
    }

    fn row(&self, id: &GroupId, g: &Group, names: &Names) -> Value {
        let (secs, before) = (self.all.secs.max(1.0), self.before.secs);
        let rate = |v: f64| v / secs;
        // No comparison with a period the collector did not see at least a third of
        let known = before >= self.all.secs * 0.33;
        let change = |now: f64, then: f64, floor: f64| {
            let (now, then) = (now / secs, then / before.max(1.0));
            if known && now.max(then) >= floor { json!([round(now, 4), round(then, 4)]) } else { Value::Null }
        };
        json!({
            "id": format!("{}:{}", id.kind, id.name), "label": names.of(&id.name), "program": id.name,
            "kind": Kind::from_code(id.kind).label(),
            "cpu": round(rate(g.sum[0]) * 100.0, 2), "bg": round(rate(g.sum[1]) * 100.0, 2),
            "own": round(g.sum[2] / g.alive.max(1.0) / 1024.0, 1), "peak": round(g.own_max as f64 / 1024.0, 1),
            "rx": g.sum[3], "tx": g.sum[4], "net": g.sum[3] + g.sum[4], "rd": g.sum[5], "wr": g.sum[6],
            "wake": round(g.wake as f64 / g.wake_s.max(1.0), 1), "gpu": round(g.gpu_ms as f64 / 1000.0, 1),
            "focus": round(g.focus, 0), "alive": round(g.alive, 0), "procs": g.procs, "fds": g.fds, "threads": g.threads,
            "bgPct": round((g.sum[1]) / (g.alive - g.focus).max(1.0) * 100.0, 2),
            "usePct": round((g.sum[0] - g.sum[1]).max(0.0) / g.focus.max(1.0) * 100.0, 2),
            "changeCpu": change(g.sum[0] * 100.0, g.before.cpu * 100.0, 0.2),
            "changeOwn": change(g.sum[2] / 1024.0, g.before.own / 1024.0, 10.0),
            "changeNet": change(g.sum[3] + g.sum[4], g.before.net, 50.0),
        })
    }

    pub fn overview(&self, slots: &mut Slots, names: &Names) -> Value {
        let top = self.top();
        give_slots(slots, &top);
        // Bands in the order of the colours: the neighbours in a stack are the pairs that were checked
        let shown: Vec<(usize, GroupId)> =
            slots.iter().enumerate().filter_map(|(i, s)| Some((i, s.clone().filter(|s| top.contains(s))?))).collect();
        let metrics: [(&str, &str, Pick); 5] = [
            ("cpu", "cpu", |c| c.cpu),
            ("own", "own", |c| c.own),
            ("net", "net", |c| c.rx + c.tx),
            ("rx", "net", |c| c.rx),
            ("tx", "net", |c| c.tx),
        ];
        let series: serde_json::Map<String, Value> = metrics
            .into_iter()
            .map(|(name, metric, f)| {
                let mut v: Vec<Value> = shown.iter().map(|(_, g)| self.series(&self.groups[g], metric, f)).collect();
                v.push(self.rest(&top, metric, f));
                (name.to_string(), Value::Array(v))
            })
            .collect();
        let m = &self.all;
        let waited = |i: usize| -> Value {
            self.moments
                .iter()
                .map(|x| if x.secs < self.step as f64 * 0.02 { Value::Null } else { round(x.waited[i] / x.secs * 100.0, 2) })
                .collect()
        };
        let first = self.hours.first_key_value().map_or(0, |(k, _)| k.0);
        let heat: Vec<Value> = self
            .hours
            .iter()
            .filter(|(_, x)| x.secs >= 60.0)
            .map(|((day, hour), x)| {
                json!({ "day": day - first, "hour": hour, "cpu": round(x.busy_pct(), 1), "own": round(x.mem_mib(), 0),
                        "net": round(x.net, 0) })
            })
            .collect();
        json!({
            "from": self.from, "to": self.to, "step": self.step, "cores": cores(),
            "legend": shown.iter().map(|(slot, g)| json!({ "id": format!("{}:{}", g.kind, g.name), "label": names.of(&g.name), "slot": slot })).collect::<Vec<_>>(),
            "series": series,
            "waited": { "cpu": waited(0), "mem": waited(1), "io": waited(2) },
            "awake": round(m.secs, 0), "busy": round(m.busy_pct(), 1), "mem": round(m.mem_mib(), 0), "net": m.net,
            "power": if m.power_s > 60.0 { round(m.power / m.power_s / 1000.0, 1) } else { Value::Null },
            "temp": if m.temp_s > 0.0 { round(m.temp / m.temp_s, 0) } else { Value::Null },
            "before": if self.before.secs >= m.secs * 0.33 {
                json!({ "busy": round(self.before.busy_pct(), 1), "mem": round(self.before.mem_mib(), 0),
                        "net": self.before.net / self.before.secs * m.secs })
            } else { Value::Null },
            "marks": self.marks.iter().map(|k| json!({ "t": k.t, "id": format!("{}:{}", k.group.kind, k.group.name),
                "label": names.of(&k.group.name), "from": k.from, "to": k.to })).collect::<Vec<_>>(),
            "heat": { "day0": first, "cells": heat },
            "rows": self.groups.iter().filter(|(_, g)| !g.cells.is_empty()).map(|(id, g)| self.row(id, g, names)).collect::<Vec<_>>(),
        })
    }

    /// The page of an application for the period in hand (`versions` comes apart: it reads a month)
    pub fn app(&self, id: &str, names: &Names) -> Value {
        let Some((gid, g)) = group_id(id).and_then(|g| self.groups.get_key_value(&g)).filter(|(_, g)| !g.cells.is_empty()) else {
            // It did not run in this period: its name stays, without curves
            let name = id.split_once(':').map_or(id, |(_, n)| n);
            let none = json!({ "id": id, "label": names.of(name), "program": name, "row": null });
            return none;
        };
        let series: [(&str, &str, Pick); 7] = [
            ("use", "cpu", |c| (c.cpu - c.bg).max(0.0)),
            ("bg", "cpu", |c| c.bg),
            ("own", "own", |c| c.own),
            ("rx", "net", |c| c.rx),
            ("tx", "net", |c| c.tx),
            ("rd", "net", |c| c.rd),
            ("wr", "net", |c| c.wr),
        ];
        let series: serde_json::Map<String, Value> =
            series.into_iter().map(|(n, m, f)| (n.to_string(), self.series(g, m, f))).collect();
        json!({ "id": id, "label": names.of(&gid.name), "program": gid.name, "row": self.row(gid, g, names), "series": series })
    }
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

/// The versions of an application over the last month, the last one first
pub fn versions(dir: &Path, now: u64, id: &str) -> Value {
    let Some(gid) = group_id(id) else { return json!([]) };
    let mut h = analysis::load(dir, now.saturating_sub(30 * DAY), now);
    let list = h.groups.remove(&gid).map(|g| g.versions).unwrap_or_default();
    list.iter()
        .rev()
        .map(|(v, u)| {
            json!({ "version": v, "hours": round(u.secs / 3600.0, 1), "bg": round(u.bg_pct(), 2),
                    "use": if u.focus_s > 0.0 { round(u.focus_pct(), 2) } else { Value::Null },
                    "own": round(u.own(), 0), "peak": round(u.own_max, 0), "net": round(u.net_mib_h(), 2) })
        })
        .collect()
}

/// What the rules of the collector say about the last week
pub fn findings(dir: &Path, now: u64, names: &Names) -> Value {
    let h = analysis::load(dir, now.saturating_sub(7 * DAY), now);
    analysis::findings(&h)
        .into_iter()
        .map(|f| {
            let mut args = f.args;
            if let ("heat", Some(program)) = (f.rule, args.get_mut(2)) {
                *program = names.of(program);
            }
            json!({ "rule": f.rule, "warning": f.severity == Severity::Warning, "metric": f.metric, "since": f.since,
                    "id": f.group.as_ref().map(|g| format!("{}:{}", g.kind, g.name)),
                    "label": f.group.as_ref().map(|g| names.of(&g.name)), "text": f.text, "args": args,
                    "client": f.client.as_ref().map(|g| names.of(&g.name)) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fili_stats::store::{Detail, GroupRow, Machine, append, day_of, line_e, line_g, line_k, line_m, line_t};
    use std::path::PathBuf;

    const NOW: u64 = 1_796_688_000 + 43_200;

    fn id(name: &str) -> GroupId {
        GroupId { kind: 'a', name: name.into() }
    }

    /// One hour of samples every 30 s, a hole of ten minutes in it; `a` uses half a core, `b` a tenth
    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fili-stats-view-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = String::new();
        line_e(&mut s, NOW - 3600, "version", "a:a 1.0");
        for i in 1..=120u64 {
            let t = NOW - 3600 + i * 30;
            if (40..60).contains(&i) {
                continue;
            }
            let key = i % 20 == 1 || i == 60;
            line_t(&mut s, t, 30_000, key);
            line_m(&mut s, &Machine { cpu_busy: 300, cpu_total: 1200, mem_kb: 2048, ..Default::default() });
            line_g(
                &mut s,
                &id("a"),
                &GroupRow { cpu: 1500, bg_cpu: 1500, rss: 4096, procs: 1, rx: 3000, ..Default::default() },
                false,
            );
            line_g(&mut s, &id("b"), &GroupRow { cpu: 300, bg_cpu: 300, rss: 4096, procs: 1, ..Default::default() }, false);
            if key {
                line_k(&mut s, &id("a"), &Detail { own: 1024, ..Default::default() });
                line_k(&mut s, &id("b"), &Detail { own: 2048, ..Default::default() });
            }
            if i == 80 {
                line_e(&mut s, t, "version", "a:a 1.0");
                line_e(&mut s, t, "version", "a:a 1.1");
            }
        }
        append(&dir, &day_of(NOW), 100, &s).unwrap();
        dir
    }

    #[test]
    fn an_hour_in_steps() {
        let dir = fixture("hour");
        let d = load(&dir, NOW, period("hour"));
        let names = Names::none();
        let mut slots = Slots::default();
        let v = d.overview(&mut slots, &names);
        assert_eq!(v["legend"].as_array().unwrap().len(), 2);
        assert_eq!(v["legend"][0]["label"], "a");
        let cpu = v["series"]["cpu"][0].as_array().unwrap();
        assert_eq!(cpu.len(), 60);
        assert_eq!(cpu[5], 50.0);
        // asleep: a hole, not a zero
        assert!(cpu[25].is_null());
        assert_eq!(v["series"]["own"][1][5], 2.0);
        assert_eq!(v["series"]["rx"][0][5], 100.0);
        assert_eq!(v["busy"], 25.0);
        assert!(v["before"].is_null());
        // the same version said again is not a change
        assert_eq!(v["marks"].as_array().unwrap().len(), 1);
        assert_eq!(v["marks"][0]["to"], "1.1");
        let a = d.app("a:a", &names);
        assert_eq!((&a["series"]["bg"][5], &a["series"]["use"][5]), (&json!(50.0), &json!(0.0)));
        assert_eq!(a["row"]["own"], 1.0);
        assert!(d.app("a:gone", &names)["row"].is_null());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_application_keeps_its_colour() {
        let ids: Vec<GroupId> = (0..9).map(|i| id(&i.to_string())).collect();
        let mut s = Slots::default();
        give_slots(&mut s, &ids[..6]);
        let at = |s: &Slots, g: &GroupId| s.iter().position(|x| x.as_ref() == Some(g));
        assert_eq!(at(&s, &ids[2]), Some(2));
        let next = [ids[2].clone(), ids[7].clone(), ids[8].clone(), ids[4].clone()];
        give_slots(&mut s, &next);
        assert_eq!((at(&s, &ids[2]), at(&s, &ids[4]), at(&s, &ids[7])), (Some(2), Some(4), Some(6)));
        assert!(at(&s, &ids[8]).is_some());
    }
}
