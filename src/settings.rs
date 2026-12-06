//! The settings, kept in `~/.config/cc-flash-programmer/settings.ini`: one
//! section per part (`Main`, `SystemOnChip`, `EbApplicationUsb`,
//! `EbApplicationSerial`, `EbBootloader`, `msp430`). The file of the
//! program's former name (`SmartRFProg/SmartRFProg.ini`) is read until the
//! settings are first saved.

use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn path() -> PathBuf {
    config_dir()
        .join("cc-flash-programmer")
        .join("settings.ini")
}

/// The settings file of the program's former name.
fn old_path() -> PathBuf {
    config_dir().join("SmartRFProg").join("SmartRFProg.ini")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .or_else(|_| std::fs::read_to_string(old_path()))
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Settings::default();
        let mut section = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name.to_string();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                s.sections
                    .entry(section.clone())
                    .or_default()
                    .insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        s
    }

    pub fn format(&self) -> String {
        let mut out = String::new();
        for (name, values) in &self.sections {
            out += &format!("[{name}]\n");
            for (k, v) in values {
                out += &format!("{k}={v}\n");
            }
            out += "\n";
        }
        out
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.format());
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections.get(section)?.get(key).map(String::as_str)
    }

    pub fn int(&self, section: &str, key: &str, default: i64) -> i64 {
        self.get(section, key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }

    pub fn set(&mut self, section: &str, key: &str, value: impl ToString) {
        self.sections
            .entry(section.to_string())
            .or_default()
            .insert(key.to_string(), value.to_string());
    }

    pub fn remove(&mut self, section: &str, key: &str) {
        if let Some(s) = self.sections.get_mut(section) {
            s.remove(key);
        }
    }

    /// `HexFile` and `RecentHexFile0..9` of a section.
    pub fn recent(&self, section: &str) -> Vec<String> {
        (0..10)
            .filter_map(|i| self.get(section, &format!("RecentHexFile{i}")))
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn set_recent(&mut self, section: &str, list: &[String]) {
        for i in 0..10 {
            let key = format!("RecentHexFile{i}");
            match list.get(i) {
                Some(v) => self.set(section, &key, v),
                None => self.remove(section, &key),
            }
        }
    }
}

/// Puts `file` first in a history of at most ten files.
pub fn push_recent(list: &mut Vec<String>, file: &str) {
    if file.is_empty() {
        return;
    }
    list.retain(|f| f != file);
    list.insert(0, file.to_string());
    list.truncate(10);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut s = Settings::default();
        s.set("Main", "FlashMode", 1);
        s.set("SystemOnChip", "HexFile", "/tmp/a b.hex");
        s.set_recent("SystemOnChip", &["x.hex".into(), "y.hex".into()]);
        let t = Settings::parse(&s.format());
        assert_eq!(t, s);
        assert_eq!(t.int("Main", "FlashMode", 0), 1);
        assert_eq!(t.recent("SystemOnChip"), vec!["x.hex", "y.hex"]);
    }

    #[test]
    fn history_keeps_ten_unique() {
        let mut l: Vec<String> = (0..10).map(|i| format!("{i}.hex")).collect();
        push_recent(&mut l, "5.hex");
        assert_eq!(l[0], "5.hex");
        assert_eq!(l.len(), 10);
        push_recent(&mut l, "new.hex");
        assert_eq!(l.len(), 10);
        assert_eq!(l[0], "new.hex");
    }
}
