// Objects exposed to QML (module Fili.Stats): Fili, the environment (live theme, translations, window management, as in
// every fili-* application), and Stats, which reads the files of the collector in a thread and hands them over as JSON.
// Statistics: counters (bytes, ticks, kB, ms) stay far below 2^52, where f64 is exact
#![allow(clippy::cast_precision_loss)]
#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(bool, light, READ, NOTIFY = theme_changed)]
        #[qproperty(QString, accent, READ, NOTIFY = theme_changed)]
        // Counts the changes of the settings files (fili-stats.toml, theme.toml): bindings that read it, and the
        // headless header (Main.qml, onThemeChanged), follow a change made while the window is open
        #[qproperty(i32, settings_rev, cxx_name = "settingsRev", READ, NOTIFY = theme_changed)]
        #[qproperty(bool, key_nav, cxx_name = "keyNav")]
        type Fili = super::FiliRust;

        #[qsignal]
        #[cxx_name = "themeChanged"]
        fn theme_changed(self: Pin<&mut Fili>);
        // Command of `fili-stats ctl` (the menu of the fili-bar, the assistant): number to reply with, verb, argument
        #[qsignal]
        fn command(self: Pin<&mut Fili>, id: i32, verb: &QString, arg: &QString);
        // Answer to a command (see Main.qml, onCommand)
        #[qinvokable]
        fn reply(self: &Fili, id: i32, answer: &QString);

        #[qinvokable]
        #[cxx_name = "themeJson"]
        fn theme_json(self: &Fili) -> QString;
        #[qinvokable]
        fn tr(self: &Fili, text: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "windowControl"]
        fn window_control(self: &Fili) -> bool;
        #[qinvokable]
        #[cxx_name = "windowState"]
        fn window_state(self: &Fili) -> QString;
        #[qinvokable]
        fn header(self: &Fili) -> bool;
        #[qinvokable]
        fn footer(self: &Fili) -> bool;
        #[qinvokable]
        fn attention(self: &Fili) -> bool;
        #[qinvokable]
        #[cxx_name = "windowButtons"]
        fn window_buttons(self: &Fili) -> bool;
        #[qinvokable]
        #[cxx_name = "setWindowButtons"]
        fn set_window_buttons(self: &Fili, on: bool);
        #[qinvokable]
        #[cxx_name = "windowAction"]
        fn window_action(self: &Fili, name: &QString) -> bool;
        // Small interface state kept between two launches, value as text, empty when absent
        #[qinvokable]
        #[cxx_name = "uiState"]
        fn ui_state(self: &Fili, key: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "setUiState"]
        fn set_ui_state(self: &Fili, key: &QString, value: &QString);
        // About card: rows [[label, value]] as JSON
        #[qinvokable]
        #[cxx_name = "aboutRows"]
        fn about_rows(self: &Fili) -> QString;
        #[qinvokable]
        #[cxx_name = "copyText"]
        fn copy_text(self: &Fili, text: &QString);
        // Debug panel (src/logs.rs): the log entries after number `since` as JSON {"seq": last number, "entries": [[level,
        // text], ...]} (level 0 debug, 1 info, 2 warning, 3 error), the file of the log, a way to empty the panel, the file
        // opened by its application, and "Ask Lia": records an incident and asks Lia to look at it (its id, "" on failure)
        #[qinvokable]
        fn logs(self: &Fili, since: i32) -> QString;
        #[qinvokable]
        #[cxx_name = "logFile"]
        fn log_file(self: &Fili) -> QString;
        #[qinvokable]
        #[cxx_name = "clearLogs"]
        fn clear_logs(self: &Fili);
        #[qinvokable]
        #[cxx_name = "openPath"]
        fn open_path(self: &Fili, path: &QString);
        // "Ask Lia" header button: `fili-ai here` shows the small field of Lia scoped to this application; the button
        // shows only where the assistant (`fili-ai-daemon`) is installed
        #[qinvokable]
        #[cxx_name = "askLia"]
        fn ask_lia(self: &Fili);
        #[qinvokable]
        #[cxx_name = "liaAvailable"]
        fn lia_available(self: &Fili) -> bool;
        #[qinvokable]
        #[cxx_name = "reportProblem"]
        fn report_problem(self: &Fili, text: &QString) -> QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        // The period in hand (view.rs, `overview`), "null" until it is read
        #[qproperty(QString, data, READ, NOTIFY = changed)]
        // What the rules say about the last week, "null" until it is read
        #[qproperty(QString, findings, READ, NOTIFY = findings_changed)]
        // The open application: its curves, and its versions once the month is read
        #[qproperty(QString, app, READ, NOTIFY = app_changed)]
        #[qproperty(QString, versions, READ, NOTIFY = app_changed)]
        // The collector: {running, cpu, rss, bytes, days}
        #[qproperty(QString, collector, READ, NOTIFY = changed)]
        #[qproperty(bool, loading, READ, NOTIFY = loading_changed)]
        type Stats = super::StatsRust;

        #[qsignal]
        fn changed(self: Pin<&mut Stats>);
        #[qsignal]
        #[cxx_name = "findingsChanged"]
        fn findings_changed(self: Pin<&mut Stats>);
        #[qsignal]
        #[cxx_name = "appChanged"]
        fn app_changed(self: Pin<&mut Stats>);
        #[qsignal]
        #[cxx_name = "loadingChanged"]
        fn loading_changed(self: Pin<&mut Stats>);

        // Reads a period ("hour", "day", "week", "month"); `all`: the findings too
        #[qinvokable]
        fn load(self: Pin<&mut Stats>, period: &QString, all: bool);
        // Opens the page of an application ("a:firefox"), "" closes it
        #[qinvokable]
        #[cxx_name = "openApp"]
        fn open_app(self: Pin<&mut Stats>, id: &QString);
        // Starts the collector when it does not run
        #[qinvokable]
        #[cxx_name = "startCollector"]
        fn start_collector(self: &Stats);
        #[qinvokable]
        #[cxx_name = "publishContext"]
        fn publish_context(self: &Stats, state: &QString);
    }

    impl cxx_qt::Initialize for Fili {}
    impl cxx_qt::Threading for Fili {}
    impl cxx_qt::Threading for Stats {}
}

use std::{
    path::PathBuf,
    pin::Pin,
    process::{Command, Stdio},
    sync::Arc,
};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{context, i18n, names::Names, theme, view, window};
use fili_stats::{collect, report, store};

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

fn state_dir() -> PathBuf {
    PathBuf::from(std::env::var("XDG_STATE_HOME").unwrap_or_else(|_| format!("{}/.local/state", home()))).join("filigrane")
}

fn ui_file() -> PathBuf {
    state_dir().join("fili-stats-ui")
}

// `key=value` lines: reading of a key
fn ui_get(text: &str, key: &str) -> String {
    text.lines().find_map(|l| l.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.trim().to_string())).unwrap_or_default()
}

// The same text with the key set (or removed when the value is empty)
fn ui_set(text: &str, key: &str, value: &str) -> String {
    let clean = |s: &str| s.replace(['\n', '\r'], " ");
    let (key, value) = (clean(key).replace('=', "-"), clean(value));
    let mut lines: Vec<String> =
        text.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k != key)).map(String::from).collect();
    if !value.trim().is_empty() {
        lines.push(format!("{key}={}", value.trim()));
    }
    lines.sort();
    if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" }
}

fn ui_store(key: &str, value: &str) {
    let path = ui_file();
    let text = ui_set(&std::fs::read_to_string(&path).unwrap_or_default(), key, value);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

// State of fili-theme ("light" or "dark"), like FiliTheme.qml of the fili-shell
fn read_light() -> bool {
    std::fs::read_to_string(state_dir().join("theme")).is_ok_and(|t| t.trim() == "light")
}

fn read_accent() -> String {
    std::fs::read_to_string(state_dir().join("accent")).map_or_else(|_| "default".into(), |t| t.trim().to_string())
}

pub fn args() -> Vec<String> {
    std::env::args().skip(1).collect()
}

/// Waits for changes in a directory (inotify, blocked on read: nothing wakes up while nothing changes) and calls `then`
/// until it returns false.
fn watch_dir(dir: PathBuf, then: impl Fn() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        let Some(mut events) = crate::sys::inotify(&dir, libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE) else {
            return;
        };
        let mut buf = [0u8; 4096];
        while matches!(std::io::Read::read(&mut events, &mut buf), Ok(n) if n > 0) && then() {}
    });
}

#[derive(Default)]
pub struct FiliRust {
    light: bool,
    accent: QString,
    settings_rev: i32,
    key_nav: bool,
}

impl cxx_qt::Initialize for qobject::Fili {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().light = read_light();
        self.as_mut().rust_mut().accent = QString::from(&read_accent());
        // The settings directory (fili-stats.toml, theme.toml written by `fili-theme font|header` or by hand)
        let qt = self.qt_thread();
        if let Some(dir) = theme::path().parent() {
            watch_dir(dir.to_path_buf(), move || {
                qt.queue(|mut f| {
                    let rev = f.settings_rev.wrapping_add(1);
                    f.as_mut().rust_mut().settings_rev = rev;
                    f.as_mut().theme_changed();
                })
                .is_ok()
            });
        }
        // The state directory (light or dark, accent)
        let qt = self.qt_thread();
        watch_dir(state_dir(), move || {
            let (light, accent) = (read_light(), read_accent());
            qt.queue(move |mut f| {
                if f.light != light || f.accent.to_string() != accent {
                    f.as_mut().rust_mut().light = light;
                    f.as_mut().rust_mut().accent = QString::from(&accent);
                    f.as_mut().theme_changed();
                }
            })
            .is_ok()
        });
        // Commands from `fili-stats ctl`
        let qt = self.qt_thread();
        crate::ctl::serve(move |id, verb, arg| {
            let _ = qt.queue(move |mut f| f.as_mut().command(id, &QString::from(&verb), &QString::from(&arg)));
        });
    }
}

// QML invokables: cxx-qt exposes them as methods of the object, used or not
#[expect(clippy::unused_self)]
impl qobject::Fili {
    pub fn reply(&self, id: i32, answer: &QString) {
        crate::ctl::reply(id, &answer.to_string());
    }

    pub fn theme_json(&self) -> QString {
        QString::from(&theme::theme_json())
    }

    pub fn tr(&self, text: &QString) -> QString {
        QString::from(i18n::tr(&text.to_string()))
    }

    pub fn window_control(&self) -> bool {
        window::available()
    }

    pub fn window_state(&self) -> QString {
        QString::from(&window::state())
    }

    // Header of the window (toolbar): false = headless (settings and --no-header)
    pub fn header(&self) -> bool {
        theme::window_part("header", &args())
    }

    // Header and footer take the accent colour while the app needs the user (settings, --attention / --no-attention)
    pub fn attention(&self) -> bool {
        theme::window_part("attention", &args())
    }

    // Footer (status bar): false = hidden until it has something to say (settings and --no-footer)
    pub fn footer(&self) -> bool {
        theme::window_part("footer", &args())
    }

    pub fn window_buttons(&self) -> bool {
        ui_get(&std::fs::read_to_string(ui_file()).unwrap_or_default(), "window_buttons") != "0"
    }

    pub fn set_window_buttons(&self, on: bool) {
        ui_store("window_buttons", if on { "1" } else { "0" });
    }

    pub fn window_action(&self, name: &QString) -> bool {
        window::run(&name.to_string())
    }

    pub fn ui_state(&self, key: &QString) -> QString {
        QString::from(&ui_get(&std::fs::read_to_string(ui_file()).unwrap_or_default(), &key.to_string()))
    }

    pub fn set_ui_state(&self, key: &QString, value: &QString) {
        ui_store(&key.to_string(), &value.to_string());
    }

    pub fn about_rows(&self) -> QString {
        let version = option_env!("FILI_STATS_GIT").map(str::to_string).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        let rows = serde_json::json!([
            [i18n::tr("Also known as"), "fili-stats"],
            [i18n::tr("Part of"), "Filigrane"],
            [i18n::tr("Version"), version],
            [i18n::tr("Measures"), store::dir().display().to_string()],
        ]);
        QString::from(&rows.to_string())
    }

    pub fn logs(&self, since: i32) -> QString {
        let (seq, entries) = crate::logs::since(u64::from(since.max(0).unsigned_abs()));
        QString::from(&serde_json::json!({ "seq": seq, "entries": entries }).to_string())
    }

    pub fn log_file(&self) -> QString {
        QString::from(&crate::logs::path().display().to_string())
    }

    pub fn clear_logs(&self) {
        crate::logs::clear();
    }

    pub fn open_path(&self, path: &QString) {
        let _ = std::process::Command::new("xdg-open")
            .arg(path.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    pub fn ask_lia(&self) {
        let child = std::process::Command::new("fili-ai")
            .arg("here")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            std::thread::spawn(move || child.wait());
        }
    }

    pub fn lia_available(&self) -> bool {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("fili-ai-daemon").is_file()))
    }

    pub fn report_problem(&self, text: &QString) -> QString {
        let said = text.to_string();
        let message = if said.trim().is_empty() { "Problem reported from the Debug panel".to_string() } else { said };
        QString::from(&crate::logs::incident("manual", &message, true).unwrap_or_default())
    }

    pub fn copy_text(&self, text: &QString) {
        use std::io::Write;
        if let Ok(mut c) = std::process::Command::new("wl-copy")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            && let Some(mut stdin) = c.stdin.take()
        {
            let _ = stdin.write_all(text.to_string().as_bytes());
        }
    }
}

pub struct StatsRust {
    data: QString,
    findings: QString,
    app: QString,
    versions: QString,
    collector: QString,
    loading: bool,
    // Asked while a period was being read: read next
    next: Option<(String, bool)>,
    view: Option<Arc<view::Data>>,
    names: Option<Arc<Names>>,
    slots: view::Slots,
    open: String,
}

impl Default for StatsRust {
    fn default() -> Self {
        let null = || QString::from("null");
        Self {
            data: null(),
            findings: null(),
            app: null(),
            versions: null(),
            collector: null(),
            loading: false,
            next: None,
            view: None,
            names: None,
            slots: Default::default(),
            open: String::new(),
        }
    }
}

fn collector() -> String {
    let s = report::read_status(&store::dir());
    serde_json::json!({ "running": s.pid.is_some(), "cpu": s.cpu_pct, "rss": s.rss_kb, "bytes": s.bytes, "days": s.days.len() })
        .to_string()
}

// QML invokables: cxx-qt exposes them as methods of the object, used or not
#[expect(clippy::unused_self)]
impl qobject::Stats {
    pub fn load(mut self: Pin<&mut Self>, period: &QString, all: bool) {
        let period = period.to_string();
        if self.loading {
            let all = all || self.next.as_ref().is_some_and(|n| n.1);
            self.as_mut().rust_mut().next = Some((period, all));
            return;
        }
        self.as_mut().rust_mut().loading = true;
        self.as_mut().loading_changed();
        // The thread works on its own copy of the slots (a few ids) and hands it back; the names are shared (Arc)
        let mut slots = self.slots.clone();
        let names = self.names.clone();
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let dir = store::dir();
            if period == "hour" {
                // One sample every 5 seconds for the next minute
                let _ = std::fs::write(dir.join("fast"), b"");
            }
            report::request_flush(&dir);
            let names = names.unwrap_or_else(|| Arc::new(Names::load()));
            let now = collect::now();
            let data = Arc::new(view::load(&dir, now, view::period(&period)));
            let text = data.overview(&mut slots, &names).to_string();
            let status = collector();
            // Arc clones: the names and the data stay with the window after this thread ends
            let (kept, shown) = (names.clone(), data.clone());
            let _ = qt.queue(move |mut s| {
                let app = if s.open.is_empty() { None } else { Some(shown.app(&s.open, &kept).to_string()) };
                {
                    let mut r = s.as_mut().rust_mut();
                    r.data = QString::from(&text);
                    r.collector = QString::from(&status);
                    r.slots = slots;
                    r.view = Some(shown);
                    r.names = Some(kept);
                }
                s.as_mut().changed();
                if let Some(app) = app {
                    s.as_mut().rust_mut().app = QString::from(&app);
                    s.as_mut().app_changed();
                }
            });
            let found = all.then(|| view::findings(&dir, now, &names).to_string());
            let _ = qt.queue(move |mut s| {
                if let Some(found) = found {
                    s.as_mut().rust_mut().findings = QString::from(&found);
                    s.as_mut().findings_changed();
                }
                s.as_mut().rust_mut().loading = false;
                s.as_mut().loading_changed();
                if let Some((period, all)) = s.as_mut().rust_mut().next.take() {
                    s.load(&QString::from(&period), all);
                }
            });
        });
    }

    pub fn open_app(mut self: Pin<&mut Self>, id: &QString) {
        let id = id.to_string();
        let page = match (&self.view, &self.names) {
            (Some(v), Some(n)) if !id.is_empty() => v.app(&id, n).to_string(),
            _ => "null".into(),
        };
        {
            let mut r = self.as_mut().rust_mut();
            r.open.clone_from(&id);
            r.app = QString::from(&page);
            r.versions = QString::from("null");
        }
        self.as_mut().app_changed();
        if id.is_empty() {
            return;
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let list = view::versions(&store::dir(), collect::now(), &id).to_string();
            let _ = qt.queue(move |mut s| {
                if s.open == id {
                    s.as_mut().rust_mut().versions = QString::from(&list);
                    s.app_changed();
                }
            });
        });
    }

    pub fn start_collector(&self) {
        // Its own session: it outlives the window
        let child = Command::new("setsid")
            .args(["--fork", "fili-stats", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            std::thread::spawn(move || child.wait());
        }
    }

    pub fn publish_context(&self, state: &QString) {
        context::publish(&state.to_string());
    }
}
