// Version of the package behind an application, read from the xbps package database (a text file; no process started).
// Two versions of a program can then be compared. A program run from the home folder is a development build: "dev".
use std::{
    collections::BTreeMap,
    env, fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    time::SystemTime,
};

const DB_DIR: &str = "/var/db/xbps";

#[derive(Default)]
pub struct Versions {
    read_at: Option<SystemTime>,
    packages: BTreeMap<String, String>,
}

fn db() -> Option<PathBuf> {
    fs::read_dir(DB_DIR).ok()?.flatten().map(|e| e.path()).find(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.starts_with("pkgdb-") && std::path::Path::new(name).extension().is_some_and(|e| e == "plist")
    })
}

// name-1.2.3_4 -> (name, 1.2.3): the revision is only a rebuild
pub fn split_pkgver(s: &str) -> Option<(&str, &str)> {
    let (name, version) = s.rsplit_once('-')?;
    Some((name, version.split('_').next().unwrap_or(version)))
}

pub fn parse(reader: impl BufRead) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut next = false;
    for l in reader.lines().map_while(Result::ok) {
        let l = l.trim();
        if next
            && let Some(v) = l.strip_prefix("<string>").and_then(|v| v.strip_suffix("</string>"))
            && let Some((name, version)) = split_pkgver(v)
        {
            out.insert(name.to_string(), version.to_string());
        }
        next = l == "<key>pkgver</key>";
    }
    out
}

// The package of a program: its own name, or the longest beginning of it (google-chrome-stable -> google-chrome)
pub fn lookup<'a>(packages: &'a BTreeMap<String, String>, program: &str) -> Option<&'a str> {
    let mut name = program;
    loop {
        if let Some(v) = packages.get(name) {
            return Some(v);
        }
        name = name.rsplit_once('-')?.0;
    }
}

impl Versions {
    pub fn of(&mut self, program: &str, pid: u32) -> Option<String> {
        let home = env::var("HOME").unwrap_or_default();
        if !home.is_empty() && fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|p| p.starts_with(&home)) {
            return Some("dev".into());
        }
        let path = db()?;
        let changed = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.read_at != changed || self.packages.is_empty() {
            self.packages = parse(BufReader::new(fs::File::open(&path).ok()?));
            self.read_at = changed;
        }
        lookup(&self.packages, program).map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_of_a_program() {
        let db = "<key>pkgver</key>\n<string>google-chrome-158.0.1_1</string>\n<array>\n<string>cmd:x-9_1</string>\n\
                  <key>pkgver</key>\n<string>fili-im-0.13.1_21</string>";
        let p = parse(db.as_bytes());
        assert_eq!(p.len(), 2);
        assert_eq!(lookup(&p, "google-chrome-stable"), Some("158.0.1"));
        assert_eq!(lookup(&p, "fili-im-daemon"), Some("0.13.1"));
        assert_eq!(lookup(&p, "niri"), None);
    }
}
