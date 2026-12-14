// Whole machine: CPU, memory, pressure (PSI), battery, temperature, frequency, screen lock, focused window.
use crate::procs::read_into;
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default, Clone, Copy, Debug)]
pub struct Counters {
    pub cpu_busy: u64,  // ticks, all CPUs
    pub cpu_total: u64, // ticks, all CPUs
    pub psi_cpu: u64,   // µs with some task waiting (some)
    pub psi_mem: u64,
    pub psi_mem_full: u64,
    pub psi_io: u64,
    pub throttle_ms: u64, // time the processor spent slowed down by its own heat
}

pub fn counters(buf: &mut String) -> Counters {
    let mut c = Counters::default();
    if read_into("/proc/stat", buf) {
        let v: Vec<u64> =
            buf.lines().next().unwrap_or("").split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
        if v.len() >= 5 {
            c.cpu_total = v.iter().sum();
            c.cpu_busy = c.cpu_total - v[3] - v[4]; // minus idle and iowait
        }
    }
    let psi = |buf: &mut String, name: &str, line: &str| -> u64 {
        if !read_into(&format!("/proc/pressure/{name}"), buf) {
            return 0;
        }
        buf.lines()
            .find(|l| l.starts_with(line))
            .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("total=")?.parse().ok()))
            .unwrap_or(0)
    };
    c.psi_cpu = psi(buf, "cpu", "some");
    c.psi_mem = psi(buf, "memory", "some");
    c.psi_mem_full = psi(buf, "memory", "full");
    c.psi_io = psi(buf, "io", "some");
    // Intel only: elsewhere the temperature alone tells
    if read_into("/sys/devices/system/cpu/cpu0/thermal_throttle/package_throttle_total_time_ms", buf) {
        c.throttle_ms = buf.trim().parse().unwrap_or(0);
    }
    c
}

// Used memory (like free: total minus available) and used swap, in KiB
pub fn memory(buf: &mut String) -> (u64, u64) {
    if !read_into("/proc/meminfo", buf) {
        return (0, 0);
    }
    let field =
        |k: &str| buf.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    (field("MemTotal:").saturating_sub(field("MemAvailable:")), field("SwapTotal:").saturating_sub(field("SwapFree:")))
}

/// Memory of the computer, in KiB
pub fn memory_total() -> u64 {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

// Sensors found once at start
pub struct Sensors {
    battery: Option<PathBuf>,
    temp: Option<PathBuf>,
    freqs: Vec<PathBuf>,
}

impl Sensors {
    pub fn find() -> Sensors {
        let battery = fs::read_dir("/sys/class/power_supply")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery") && p.join("status").exists());
        // CPU package temperature: coretemp (Intel) / k10temp (AMD), else the x86_pkg_temp thermal zone
        let mut temp = None;
        for h in fs::read_dir("/sys/class/hwmon").into_iter().flatten().flatten().map(|e| e.path()) {
            let name = fs::read_to_string(h.join("name")).unwrap_or_default();
            if matches!(name.trim(), "coretemp" | "k10temp" | "zenpower" | "cpu_thermal") && h.join("temp1_input").exists() {
                temp = Some(h.join("temp1_input"));
                break;
            }
        }
        if temp.is_none() {
            temp = fs::read_dir("/sys/class/thermal")
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .find_map(|z| (fs::read_to_string(z.join("type")).ok()?.trim() == "x86_pkg_temp").then(|| z.join("temp")));
        }
        let mut freqs: Vec<PathBuf> = fs::read_dir("/sys/devices/system/cpu")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("cpufreq/scaling_cur_freq"))
            .filter(|p| p.exists())
            .collect();
        freqs.sort();
        Sensors { battery, temp, freqs }
    }

    // Power drawn from the battery in mW, 0 when it is not discharging
    pub fn battery_mw(&self) -> u64 {
        let Some(b) = &self.battery else { return 0 };
        if fs::read_to_string(b.join("status")).map_or(true, |s| s.trim() != "Discharging") {
            return 0;
        }
        if let Some(uw) = read_u64(&b.join("power_now")) {
            return uw / 1000;
        }
        match (read_u64(&b.join("current_now")), read_u64(&b.join("voltage_now"))) {
            (Some(ua), Some(uv)) => ua * uv / 1_000_000_000, // µA x µV = pW
            _ => 0,
        }
    }

    pub fn temp_c(&self) -> u64 {
        self.temp.as_deref().and_then(read_u64).map_or(0, |m| m / 1000)
    }

    // From here the processor is about to slow itself down: 5 °C under the limit the sensor gives, 100 °C when it gives none
    pub fn hot_c(&self) -> u64 {
        let limit = self.temp.as_deref().and_then(|p| read_u64(&p.with_file_name("temp1_crit"))).map_or(100, |m| m / 1000);
        limit.clamp(85, 110) - 5
    }

    pub fn freq_mhz(&self) -> u64 {
        let v: Vec<u64> = self.freqs.iter().filter_map(|p| read_u64(p)).collect();
        if v.is_empty() { 0 } else { v.iter().sum::<u64>() / v.len() as u64 / 1000 }
    }
}

// Screen locked: fili-lock (pid file of the `lock` script) or swaylock running
pub fn locked(swaylock: bool) -> bool {
    if swaylock {
        return true;
    }
    let run = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    fs::read_to_string(format!("{run}/fili-lock.pid"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists())
}

// pid of the focused window, through the niri socket (no process started)
pub fn focused_pid() -> Option<u32> {
    let path = env::var("NIRI_SOCKET").ok()?;
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    s.write_all(b"\"FocusedWindow\"\n").ok()?;
    let mut reply = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                reply.extend_from_slice(&chunk[..n]);
                if reply.ends_with(b"\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    json_u32(&String::from_utf8_lossy(&reply), "\"pid\":")
}

fn json_u32(s: &str, key: &str) -> Option<u32> {
    let i = s.find(key)? + key.len();
    let digits: String = s[i..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

// Seconds spent suspended since boot: BOOTTIME counts them, MONOTONIC does not
pub fn suspended_s() -> u64 {
    let clock = |id| {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: valid pointer to a local timespec
        unsafe { libc::clock_gettime(id, &mut ts) };
        ts.tv_sec as u64
    };
    clock(libc::CLOCK_BOOTTIME).saturating_sub(clock(libc::CLOCK_MONOTONIC))
}

// CPU time offered between two samples, in ticks. The kernel restarts the idle counters of the cores it stopped for a
// suspend, so the total can go back: the elapsed time of the cores replaces it, else the computer looks fully busy.
pub fn cpu_total(before: u64, after: u64, dt_ms: u64) -> u64 {
    // SAFETY: sysconf has no precondition
    let (hz, cpus) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK), libc::sysconf(libc::_SC_NPROCESSORS_ONLN)) };
    offered(before, after, dt_ms * hz.max(1) as u64 * cpus.max(1) as u64 / 1000)
}

fn offered(before: u64, after: u64, nominal: u64) -> u64 {
    let counted = after.saturating_sub(before);
    if counted < nominal / 10 * 9 { nominal } else { counted }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_window_pid() {
        let r = r#"{"Ok":{"FocusedWindow":{"id":12,"title":"x","app_id":"fili-file","pid": 4242,"workspace_id":1}}}"#;
        assert_eq!(json_u32(r, "\"pid\":"), Some(4242));
        assert_eq!(json_u32(r#"{"Ok":{"FocusedWindow":null}}"#, "\"pid\":"), None);
    }

    #[test]
    fn cpu_total_after_a_suspend() {
        assert_eq!(offered(1000, 24_666, 24_000), 23_666);
        assert_eq!(offered(900_000, 400_000, 24_000), 24_000); // went back
        assert_eq!(offered(1000, 5000, 24_000), 24_000); // one core restarted
    }
}
