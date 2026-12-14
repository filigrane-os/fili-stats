// Sismographe (fili-stats): resource history of every application and service (README.md).
// fili-stats [--no-header ...] | ctl ...            the window, or a command to it: fili-stats-window, next to this program
// fili-stats run                      the collector (started by niri, one per user)
// fili-stats top [--since 1d] [--by cpu|bg|mem|peak|disk|write|net|wake|gpu|focus] [--kind a|s|t|k|c|u|o] [-n 20] [--json]
// fili-stats series NAME|machine METRIC [--since 1d] [--step 5m]      JSON points
// fili-stats events [--since 1d] [--json]                              start, end, sleep, version, collector
// fili-stats findings [--since 1w] [--json]                            what looks wrong (rules of analysis.rs)
// fili-stats report [--since 1w] [--json]                              top consumers, change since the period before, findings
// fili-stats glance                                                    the last hour as JSON (the panel of the fili-bar)
// fili-stats compare APP [VERSION...] [--json]                         the versions of an application side by side
// fili-stats release APP                                               weight of the last version, a README table line
// fili-stats check                                                     warnings become incidents (the collector runs it)
// fili-stats status [--json]                                           collector cost and data size
// fili-stats compact                                                   downsample old files now
// fili-stats fast                                                      5 s samples for the next minute
// fili-stats traffic on|off|show                                       the traffic counter in the kernel (on, off: root, at boot)
use fili_stats::{collect, insight, report, store, traffic};
use std::os::unix::process::CommandExt;
use std::{env, fs, process};

const USAGE: &str = "usage: fili-stats [--no-header] [--no-footer]     open the window
       fili-stats ctl [--pid PID] action NAME [ARG] | state | actions
       fili-stats run | top [--since 1d] [--by cpu|bg|mem|peak|disk|write|net|wake|gpu|focus] [--kind a|s|t|k|c|u|o] [-n N] [--json]
       | series NAME|machine METRIC [--since 1d] [--step 5m] | events [--since 1d] [--json] | findings [--since 1w] [--json]
       | report [--since 1w] [--json] | glance | compare APP [VERSION...] [--json] | release APP | check | status [--json] | compact | fast
       | traffic on|off|show
group metrics:   cpu bg-cpu rss read write rx tx procs focus own swap threads fds wake gpu
machine metrics: cpu mem swap psi-cpu psi-mem psi-mem-full psi-io rx tx battery temp freq throttle locked";

fn main() {
    // `fili-stats top | head` ends quietly: Rust ignores SIGPIPE, and println! then panics. SIGCHLD: the collector ignores
    // it and `check` inherits that, but the fili-incident it starts has to wait for its own children
    // SAFETY: default dispositions, before any thread
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::signal(libc::SIGCHLD, libc::SIG_DFL);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    let code = match args.first().map(String::as_str) {
        None | Some("ctl") => window(&args),
        Some("-V" | "--version") => {
            println!("fili-stats {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("run") => collect::run(),
        Some("top") => report::top(rest),
        Some("series") => report::series(rest),
        Some("events") => report::events(rest),
        Some("findings") => insight::findings(rest),
        Some("report") => insight::report(rest),
        Some("glance") => insight::glance(),
        Some("compare") => insight::compare(rest),
        Some("release") => insight::release(rest),
        Some("check") => insight::check(),
        Some("status") => report::status(rest),
        Some("traffic") => traffic::command(rest),
        Some("compact") => {
            let n = store::compact(&store::dir(), collect::now() as i64 / 86400);
            println!("{n} file(s) downsampled or removed");
            0
        }
        Some("fast") => {
            let dir = store::dir();
            let ok = fs::create_dir_all(&dir).and_then(|_| fs::write(dir.join("fast"), b"")).is_ok();
            if ok { 0 } else { 1 }
        }
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            0
        }
        Some(a) if a.starts_with("--") => window(&args),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    process::exit(code);
}

// The window is another program: this one never loads Qt, the collector runs all day. Only returns on failure
fn window(args: &[String]) -> i32 {
    let here = env::current_exe().ok().map(|p| p.with_file_name("fili-stats-window")).filter(|p| p.exists());
    let e = process::Command::new(here.unwrap_or_else(|| "fili-stats-window".into())).args(args).exec();
    eprintln!("fili-stats: cannot open the window (fili-stats-window): {e}");
    1
}
