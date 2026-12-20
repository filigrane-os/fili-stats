// Data files: one text file per UTC day, ~/.local/state/filigrane/fili-stats/YYYY-MM-DD.log, appended by the
// collector every 10 minutes. Lines:
//   H 1 <hz> <step_s>                         header; step 0 = raw samples, 300 or 3600 = downsampled
//   T <unix_s> <dt_ms> <key>                  one sample (or bucket) ending at unix_s, dt_ms of awake time; key=1:
//                                             keyframe, every live group follows (otherwise only the ones that changed)
//   M <cpu_busy> <cpu_total> <mem_kb> <swap_kb> <psi_cpu> <psi_mem> <psi_mem_full> <psi_io> <rx> <tx> <bat_mw>
//     <temp_c> <freq_mhz> <locked_s> [<throttle_ms>]
//                                             whole machine (counters are deltas over the sample)
//   G <kind> <name> <cpu_ticks> <rss_kb> <rd> <wr> <rx> <tx> <procs> <focus_s> [<rss_max_kb> <bg_cpu> <bg_wr>]
//                                             one group; procs 0 = it ended. Not written = no activity, same memory
//   K <kind> <name> <own_kb> <swap_kb> <threads> <fds> <wake> <gpu_ms>
//                                             keyframe detail (wake, gpu_ms: deltas since the previous keyframe)
//   E <unix_s> <event> <detail...>            start, end, sleep, collector, version (<kind>:<name> <version>),
//                                             link (<client kind>:<name> <local server kind>:<name> <bytes>)
// Downsampled files have the same lines, one T per bucket, every group written, rss = mean and rss_max = peak.
// bg_cpu, bg_wr: the part of cpu_ticks and wr of the samples without the focus, lost otherwise in a bucket half in use.
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact
// Short names follow the formulas and the file format: t time, dt its step, n count, g group, d detail
#![allow(clippy::many_single_char_names)]
#![allow(clippy::cast_precision_loss)]
// Dates: seconds and days since 1970 fit an i64, the fields of the civil calendar a u32; the averages of the compacted
// samples are at most the largest sample, so they fit back in a u64
#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
use crate::procs::GroupId;
use std::fmt::Write as _;
use std::{
    collections::BTreeMap,
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub const VERSION: u32 = 1;

pub fn dir() -> PathBuf {
    let state = env::var("XDG_STATE_HOME")
        .map_or_else(|_| PathBuf::from(env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(".local/state"), PathBuf::from);
    state.join("filigrane/fili-stats")
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct GroupRow {
    pub cpu: u64,
    pub rss: u64,
    pub rd: u64,
    pub wr: u64,
    pub rx: u64,
    pub tx: u64,
    pub procs: u64,
    pub focus_s: u64,
    pub rss_max: u64,
    pub bg_cpu: u64, // not written in raw samples: all or nothing, from focus_s
    pub bg_wr: u64,
}

impl GroupRow {
    pub fn active(&self) -> bool {
        self.cpu + self.rd + self.wr + self.rx + self.tx + self.focus_s > 0
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    pub own: u64,
    pub swap: u64,
    pub threads: u64,
    pub fds: u64,
    pub wake: u64,
    pub gpu_ms: u64,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Machine {
    pub cpu_busy: u64,
    pub cpu_total: u64,
    pub mem_kb: u64,
    pub swap_kb: u64,
    pub psi_cpu: u64,
    pub psi_mem: u64,
    pub psi_mem_full: u64,
    pub psi_io: u64,
    pub rx: u64,
    pub tx: u64,
    pub bat_mw: u64,
    pub temp_c: u64,
    pub freq_mhz: u64,
    pub locked_s: u64,
    pub throttle_ms: u64,
}

impl Machine {
    fn fields(&self) -> [u64; 15] {
        [
            self.cpu_busy,
            self.cpu_total,
            self.mem_kb,
            self.swap_kb,
            self.psi_cpu,
            self.psi_mem,
            self.psi_mem_full,
            self.psi_io,
            self.rx,
            self.tx,
            self.bat_mw,
            self.temp_c,
            self.freq_mhz,
            self.locked_s,
            self.throttle_ms,
        ]
    }
    fn from_fields(v: &[u64]) -> Machine {
        let g = |i: usize| v.get(i).copied().unwrap_or(0);
        Machine {
            cpu_busy: g(0),
            cpu_total: g(1),
            mem_kb: g(2),
            swap_kb: g(3),
            psi_cpu: g(4),
            psi_mem: g(5),
            psi_mem_full: g(6),
            psi_io: g(7),
            rx: g(8),
            tx: g(9),
            bat_mw: g(10),
            temp_c: g(11),
            freq_mhz: g(12),
            locked_s: g(13),
            throttle_ms: g(14),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub t: u64,
    pub kind: String,
    pub detail: String,
}

// State of the machine at one sample: every live group (carried forward when not written)
#[derive(Default, Clone, Debug)]
pub struct Tick {
    pub hz: u64,
    pub t: u64,
    pub dt_ms: u64,
    pub key: bool,
    pub machine: Machine,
    pub groups: BTreeMap<GroupId, GroupRow>,
    pub detail: BTreeMap<GroupId, Detail>,
}

// ---- writing ----

pub fn header(out: &mut String, hz: u64, step: u64) {
    let _ = writeln!(out, "H {VERSION} {hz} {step}");
}

pub fn line_t(out: &mut String, t: u64, dt_ms: u64, key: bool) {
    let _ = writeln!(out, "T {t} {dt_ms} {}", u8::from(key));
}

pub fn line_m(out: &mut String, m: &Machine) {
    out.push('M');
    for v in m.fields() {
        let _ = write!(out, " {v}");
    }
    out.push('\n');
}

pub fn line_g(out: &mut String, g: &GroupId, r: &GroupRow, bucket: bool) {
    let _ =
        write!(out, "G {} {} {} {} {} {} {} {} {} {}", g.kind, g.name, r.cpu, r.rss, r.rd, r.wr, r.rx, r.tx, r.procs, r.focus_s);
    if bucket {
        let _ = write!(out, " {} {} {}", r.rss_max, r.bg_cpu, r.bg_wr);
    }
    out.push('\n');
}

pub fn line_k(out: &mut String, g: &GroupId, d: &Detail) {
    let _ = writeln!(out, "K {} {} {} {} {} {} {} {}", g.kind, g.name, d.own, d.swap, d.threads, d.fds, d.wake, d.gpu_ms);
}

pub fn line_e(out: &mut String, t: u64, kind: &str, detail: &str) {
    let _ = writeln!(out, "E {t} {kind} {detail}");
}

// Appends text to the file of one day, with a header when the file is new
pub fn append(dir: &Path, day: &str, hz: u64, text: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{day}.log"));
    let new = fs::metadata(&path).map_or(true, |m| m.len() == 0);
    let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
    let mut s = String::new();
    if new {
        header(&mut s, hz, 0);
    }
    s.push_str(text);
    f.write_all(s.as_bytes())
}

// ---- dates (UTC, no time zone database) ----

pub fn day_of(t: u64) -> String {
    let (y, m, d) = civil(t as i64 / 86400);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

// Days since 1970-01-01 of "YYYY-MM-DD"
pub fn days_of(day: &str) -> Option<i64> {
    let mut it = day.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (it.next()??, it.next()??, it.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

// ---- reading ----

#[derive(Default)]
pub struct Reader {
    pub hz: u64,
    pub step: u64,
    tick: Tick,
    open: bool,
    ended: Vec<GroupId>,
}

impl Reader {
    pub fn new() -> Reader {
        Reader { hz: 100, ..Default::default() }
    }

    fn emit(&mut self, f: &mut impl FnMut(&Tick)) {
        if self.open {
            f(&self.tick);
            self.open = false;
        }
    }

    // One line; calls `f` for every completed sample and `ev` for every event
    pub fn line(&mut self, l: &str, f: &mut impl FnMut(&Tick), ev: &mut impl FnMut(Event)) {
        let mut w = l.split(' ');
        match w.next() {
            Some("H") => {
                let v: Vec<u64> = w.filter_map(|x| x.parse().ok()).collect();
                self.hz = v.get(1).copied().unwrap_or(100).max(1);
                self.step = v.get(2).copied().unwrap_or(0);
            }
            Some("T") => {
                self.emit(f);
                let v: Vec<u64> = w.filter_map(|x| x.parse().ok()).collect();
                let key = v.get(2) == Some(&1);
                let hz = self.hz;
                let t = &mut self.tick;
                t.hz = hz;
                for g in self.ended.drain(..) {
                    t.groups.remove(&g);
                }
                if key {
                    t.groups.clear();
                }
                for r in t.groups.values_mut() {
                    *r = GroupRow { rss: r.rss, rss_max: r.rss, procs: r.procs, ..Default::default() };
                }
                t.detail.clear();
                t.t = v.first().copied().unwrap_or(0);
                t.dt_ms = v.get(1).copied().unwrap_or(0);
                t.key = key;
                t.machine = Machine::default();
                self.open = true;
            }
            Some("M") => {
                let v: Vec<u64> = w.map(|x| x.parse().unwrap_or(0)).collect();
                self.tick.machine = Machine::from_fields(&v);
            }
            Some("G") => {
                let (Some(kind), Some(name)) = (w.next(), w.next()) else { return };
                let v: Vec<u64> = w.map(|x| x.parse().unwrap_or(0)).collect();
                let g = |i: usize| v.get(i).copied().unwrap_or(0);
                let bg = |i: usize, all: u64| v.get(i).copied().unwrap_or(if g(7) == 0 { all } else { 0 });
                let r = GroupRow {
                    cpu: g(0),
                    rss: g(1),
                    rd: g(2),
                    wr: g(3),
                    rx: g(4),
                    tx: g(5),
                    procs: g(6),
                    focus_s: g(7),
                    rss_max: v.get(8).copied().unwrap_or(g(1)),
                    bg_cpu: bg(9, g(0)),
                    bg_wr: bg(10, g(3)),
                };
                let id = GroupId { kind: kind.chars().next().unwrap_or('a'), name: name.to_string() };
                if r.procs == 0 && !matches!(id.kind, 'u' | 'o') {
                    self.ended.push(id.clone());
                }
                self.tick.groups.insert(id, r);
            }
            Some("K") => {
                let (Some(kind), Some(name)) = (w.next(), w.next()) else { return };
                let v: Vec<u64> = w.map(|x| x.parse().unwrap_or(0)).collect();
                let g = |i: usize| v.get(i).copied().unwrap_or(0);
                let d = Detail { own: g(0), swap: g(1), threads: g(2), fds: g(3), wake: g(4), gpu_ms: g(5) };
                self.tick.detail.insert(GroupId { kind: kind.chars().next().unwrap_or('a'), name: name.to_string() }, d);
            }
            Some("E") => {
                let t = w.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let kind = w.next().unwrap_or("").to_string();
                let detail = w.collect::<Vec<_>>().join(" ");
                ev(Event { t, kind, detail });
            }
            _ => {}
        }
    }

    pub fn finish(&mut self, f: &mut impl FnMut(&Tick)) {
        self.emit(f);
    }
}

pub fn day_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let day = name.strip_suffix(".log")?.to_string();
            days_of(&day)?;
            Some((day, e.path()))
        })
        .collect();
    v.sort();
    v
}

// Every sample with from <= t <= to, in order, and the events of that period
pub fn read(dir: &Path, from: u64, to: u64, mut f: impl FnMut(&Tick), mut ev: impl FnMut(Event)) {
    let (first, last) = (from as i64 / 86400, to as i64 / 86400);
    let mut r = Reader::new();
    for (day, path) in day_files(dir) {
        let d = days_of(&day).unwrap_or(0);
        // the day before is read too: its state carries into the first samples of the period
        if d < first - 1 || d > last {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let mut keep = |t: &Tick| {
            if t.t >= from && t.t <= to {
                f(t);
            }
        };
        let mut keep_ev = |e: Event| {
            if e.t >= from && e.t <= to {
                ev(e);
            }
        };
        for l in text.lines() {
            r.line(l, &mut keep, &mut keep_ev);
        }
        r.finish(&mut keep);
    }
}

// ---- downsampling ----

#[derive(Default)]
struct Acc {
    row: GroupRow,
    rss_dt: u128,
    seen_ms: u64,
}

#[derive(Default)]
struct Bucket {
    dt: u64,
    m: Machine,
    mem_dt: u128,
    swap_dt: u128,
    groups: BTreeMap<GroupId, Acc>,
    details: BTreeMap<GroupId, DetailAcc>,
    n: u64,
}

#[derive(Default)]
struct DetailAcc {
    d: Detail,
    n: u64,
}

// Rewrites one file in buckets of `step` seconds (mean and peak of memory, sums of the counters)
pub fn downsample(text: &str, step: u64) -> String {
    let mut out = String::new();
    let mut hz = 100;
    let mut events = Vec::new();
    let mut buckets: BTreeMap<u64, Bucket> = BTreeMap::new();
    let mut r = Reader::new();
    let mut f = |t: &Tick| {
        let b = t.t.saturating_sub(1) / step * step + step;
        let Bucket { dt, m, mem_dt, swap_dt, groups, details, n } = buckets.entry(b).or_default();
        let w = t.dt_ms.max(1);
        *dt += t.dt_ms;
        *n += 1;
        let x = &t.machine;
        m.cpu_busy += x.cpu_busy;
        m.cpu_total += x.cpu_total;
        m.psi_cpu += x.psi_cpu;
        m.psi_mem += x.psi_mem;
        m.psi_mem_full += x.psi_mem_full;
        m.psi_io += x.psi_io;
        m.rx += x.rx;
        m.tx += x.tx;
        m.locked_s += x.locked_s;
        m.throttle_ms += x.throttle_ms;
        m.bat_mw += x.bat_mw; // sums of instant values: divided by the count below
        m.temp_c += x.temp_c;
        m.freq_mhz += x.freq_mhz;
        *mem_dt += u128::from(x.mem_kb) * u128::from(w);
        *swap_dt += u128::from(x.swap_kb) * u128::from(w);
        m.mem_kb = m.mem_kb.max(x.mem_kb); // peak, replaced by the mean below
        for (g, row) in &t.groups {
            let a = groups.entry(g.clone()).or_default();
            a.row.cpu += row.cpu;
            a.row.rd += row.rd;
            a.row.wr += row.wr;
            a.row.rx += row.rx;
            a.row.tx += row.tx;
            a.row.focus_s += row.focus_s;
            a.row.bg_cpu += row.bg_cpu;
            a.row.bg_wr += row.bg_wr;
            a.row.procs = a.row.procs.max(row.procs);
            a.row.rss_max = a.row.rss_max.max(row.rss_max.max(row.rss));
            a.rss_dt += u128::from(row.rss) * u128::from(w);
            a.seen_ms += w;
        }
        for (g, d) in &t.detail {
            let a = details.entry(g.clone()).or_default();
            a.d.own += d.own;
            a.d.swap += d.swap;
            a.d.threads = a.d.threads.max(d.threads);
            a.d.fds = a.d.fds.max(d.fds);
            a.d.wake += d.wake;
            a.d.gpu_ms += d.gpu_ms;
            a.n += 1;
        }
    };
    let mut ev = |e: Event| events.push(e);
    for l in text.lines() {
        r.line(l, &mut f, &mut ev);
        if l.starts_with('H') {
            hz = r.hz;
        }
    }
    r.finish(&mut f);
    header(&mut out, hz, step);
    for (b, Bucket { dt, mut m, mem_dt, swap_dt, groups, details, n }) in buckets {
        let n = n.max(1);
        let all_w = u128::from(dt.max(1));
        m.mem_kb = (mem_dt / all_w) as u64;
        m.swap_kb = (swap_dt / all_w) as u64;
        m.bat_mw /= n;
        m.temp_c /= n;
        m.freq_mhz /= n;
        line_t(&mut out, b, dt, true);
        line_m(&mut out, &m);
        for (g, mut a) in groups {
            a.row.rss = (a.rss_dt / u128::from(a.seen_ms.max(1))) as u64;
            if a.row.procs == 0 && !matches!(g.kind, 'u' | 'o') {
                continue; // ended before this bucket
            }
            line_g(&mut out, &g, &a.row, true);
        }
        for (g, a) in details {
            let n = a.n.max(1);
            let d = Detail { own: a.d.own / n, swap: a.d.swap / n, ..a.d };
            line_k(&mut out, &g, &d);
        }
    }
    for e in events {
        line_e(&mut out, e.t, &e.kind, &e.detail);
    }
    out
}

// Raw files older than 2 days become 5-minute buckets, 5-minute files older than 30 days become hourly ones,
// files older than 400 days are removed. Returns the number of files changed.
pub fn compact(dir: &Path, today: i64) -> usize {
    let mut changed = 0;
    for (day, path) in day_files(dir) {
        let age = today - days_of(&day).unwrap_or(today);
        if age > 400 {
            if fs::remove_file(&path).is_ok() {
                changed += 1;
            }
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let step = text.lines().next().and_then(|h| h.split(' ').nth(3)?.parse::<u64>().ok()).unwrap_or(0);
        let want = if age >= 30 {
            3600
        } else if age >= 2 {
            300
        } else {
            0
        };
        if want > step {
            let tmp = path.with_extension("tmp");
            if fs::write(&tmp, downsample(&text, want)).is_ok() && fs::rename(&tmp, &path).is_ok() {
                changed += 1;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gid(name: &str) -> GroupId {
        GroupId { kind: 'a', name: name.into() }
    }

    #[test]
    fn dates() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(1_796_688_000), "2026-12-08");
        assert_eq!(days_of("2026-12-08"), Some(1_796_688_000 / 86400));
        assert_eq!(days_of("2024-02-29").map(|d| day_of(d as u64 * 86400)), Some("2024-02-29".into()));
    }

    fn sample() -> String {
        let mut s = String::new();
        header(&mut s, 100, 0);
        line_t(&mut s, 1000, 30000, true);
        line_m(&mut s, &Machine { cpu_busy: 10, cpu_total: 100, mem_kb: 1000, throttle_ms: 40, ..Default::default() });
        line_g(&mut s, &gid("a"), &GroupRow { cpu: 5, rss: 100, procs: 1, ..Default::default() }, false);
        line_g(&mut s, &gid("b"), &GroupRow { cpu: 1, rss: 50, procs: 2, ..Default::default() }, false);
        line_k(&mut s, &gid("a"), &Detail { own: 80, wake: 7, ..Default::default() });
        line_t(&mut s, 1030, 30000, false);
        line_m(&mut s, &Machine { cpu_busy: 20, cpu_total: 100, mem_kb: 3000, throttle_ms: 2, ..Default::default() });
        line_g(&mut s, &gid("a"), &GroupRow { cpu: 3, rss: 300, procs: 1, ..Default::default() }, false);
        line_g(&mut s, &gid("b"), &GroupRow { procs: 0, ..Default::default() }, false);
        line_e(&mut s, 1030, "end", "a:b");
        line_t(&mut s, 1060, 30000, false);
        s
    }

    #[test]
    fn carries_memory_forward_and_drops_ended_groups() {
        let mut ticks = Vec::new();
        let mut events = Vec::new();
        let mut r = Reader::new();
        let mut f = |t: &Tick| ticks.push(t.clone());
        let mut ev = |e: Event| events.push(e);
        for l in sample().lines() {
            r.line(l, &mut f, &mut ev);
        }
        r.finish(&mut f);
        assert_eq!(ticks.len(), 3);
        assert_eq!(ticks[0].groups[&gid("a")].cpu, 5);
        assert_eq!(ticks[0].detail[&gid("a")].wake, 7);
        assert_eq!(ticks[1].groups[&gid("b")].procs, 0);
        // third sample: a not written, memory carried, no CPU; b gone
        assert_eq!(ticks[2].groups[&gid("a")], GroupRow { rss: 300, rss_max: 300, procs: 1, ..Default::default() });
        assert!(!ticks[2].groups.contains_key(&gid("b")));
        assert!(ticks[2].detail.is_empty());
        assert_eq!(events, vec![Event { t: 1030, kind: "end".into(), detail: "a:b".into() }]);
    }

    #[test]
    fn downsampling_sums_counters_and_keeps_peaks() {
        let d = downsample(&sample(), 300);
        let mut ticks = Vec::new();
        let mut r = Reader::new();
        let mut f = |t: &Tick| ticks.push(t.clone());
        for l in d.lines() {
            r.line(l, &mut f, &mut |_| {});
        }
        r.finish(&mut f);
        assert_eq!(r.step, 300);
        assert_eq!(ticks.len(), 1);
        let t = &ticks[0];
        assert_eq!((t.t, t.dt_ms), (1200, 90000));
        assert_eq!((t.machine.cpu_busy, t.machine.mem_kb, t.machine.throttle_ms), (30, 1333, 42));
        let a = t.groups[&gid("a")];
        assert_eq!((a.cpu, a.rss, a.rss_max), (8, 233, 300));
        assert_eq!(t.groups[&gid("b")].cpu, 1);
        assert_eq!(t.detail[&gid("a")].own, 80);
        assert!(d.contains("E 1030 end a:b"));
    }

    #[test]
    fn buckets_keep_the_background_part() {
        let mut s = String::new();
        header(&mut s, 100, 0);
        for (t, focus_s) in [(930, 0), (960, 30)] {
            line_t(&mut s, t, 30000, false);
            line_m(&mut s, &Machine::default());
            line_g(&mut s, &gid("a"), &GroupRow { cpu: 10, wr: 7, procs: 1, focus_s, ..Default::default() }, false);
        }
        // Twice: 5-minute buckets are themselves gathered into hourly ones
        let d = downsample(&downsample(&s, 300), 3600);
        let mut rows = Vec::new();
        let mut r = Reader::new();
        let mut f = |t: &Tick| rows.push(t.groups[&gid("a")]);
        for l in d.lines() {
            r.line(l, &mut f, &mut |_| {});
        }
        r.finish(&mut f);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].cpu, rows[0].bg_cpu, rows[0].wr, rows[0].bg_wr), (20, 10, 14, 7));
    }
}
