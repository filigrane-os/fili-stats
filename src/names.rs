//! The names people know: `google-chrome-stable` is "Google Chrome" in its launcher.

use crate::i18n;
use std::{collections::HashMap, fs, path::PathBuf};

/// Program name in lower case -> display name
pub struct Names(HashMap<String, String>);

#[derive(Default, Debug, PartialEq)]
struct Entry {
    name: String,
    program: String,
    class: String,
}

/// The fields used here. `None` for an entry that is hidden or starts a program with arguments of its own (a web application
/// of a browser must not give its name to the browser).
fn parse(text: &str, lang: &str) -> Option<Entry> {
    let (mut e, mut local, mut inside) = (Entry::default(), None, false);
    let mut plain = true;
    let key = format!("Name[{lang}]");
    for l in text.lines() {
        if l.starts_with('[') {
            inside = l.trim() == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = l.split_once('=').filter(|_| inside) else { continue };
        match k.trim() {
            "Name" => e.name = v.trim().into(),
            k if k == key => local = Some(v.trim().to_string()),
            "StartupWMClass" => e.class = v.trim().to_lowercase(),
            "Exec" => {
                let mut words = v.split_whitespace().skip_while(|w| *w == "env" || w.contains('='));
                let program = words.next().unwrap_or("").trim_matches('"');
                e.program = program.rsplit('/').next().unwrap_or("").to_lowercase();
                plain = words.all(|w| w.starts_with('%'));
            }
            _ => {}
        }
    }
    if !plain {
        e.program.clear();
    }
    e.name = local.unwrap_or(e.name);
    (!e.name.is_empty()).then_some(e)
}

impl Names {
    pub fn load() -> Names {
        let mut map = HashMap::new();
        let mut weak = HashMap::new();
        for dir in i18n::data_dirs().into_iter().map(|d: PathBuf| d.join("applications")) {
            for f in fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
                if f.extension().is_none_or(|x| x != "desktop") {
                    continue;
                }
                let Some(e) = fs::read_to_string(&f).ok().and_then(|t| parse(&t, &i18n::lang())) else { continue };
                let stem = f.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
                if !e.program.is_empty() {
                    map.entry(e.program).or_insert_with(|| e.name.clone());
                    if !e.class.is_empty() {
                        weak.entry(e.class).or_insert_with(|| e.name.clone());
                    }
                    weak.entry(stem).or_insert(e.name);
                }
            }
        }
        for (k, v) in weak {
            map.entry(k).or_insert(v);
        }
        Names(map)
    }

    #[cfg(test)]
    pub fn none() -> Names {
        Names(HashMap::new())
    }

    /// Name of a program, or the program itself. The parts of an application (`fili-mail-daemon`) keep their own name: they
    /// are separate lines.
    pub fn of(&self, program: &str) -> String {
        let p = program.to_lowercase();
        let p = p.strip_suffix("-window").unwrap_or(&p);
        self.0.get(p).cloned().unwrap_or_else(|| program.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_application_does_not_rename_the_browser() {
        let web = parse("[Desktop Entry]\nName=Mail\nExec=/opt/chrome --app-id=x\n", "en").unwrap();
        assert_eq!(web.program, "");
        let e = parse("[Desktop Entry]\nName=Chrome\nName[fr]=Le Chrome\nExec=env A=1 /opt/chrome %U\n[Other]\nName=No\n", "fr");
        assert_eq!(e, Some(Entry { name: "Le Chrome".into(), program: "chrome".into(), class: String::new() }));
    }

    #[test]
    fn the_window_has_the_name_of_the_application() {
        let n = Names([("fili-stats".to_string(), "Sismographe".to_string())].into());
        assert_eq!(n.of("fili-stats-window"), "Sismographe");
        assert_eq!(n.of("rustc"), "rustc");
    }
}
