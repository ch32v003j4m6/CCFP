//! USB access through udev. The programmers are opened through libusb
//! (`/dev/bus/usb/BBB/DDD`), which belongs to root unless a udev rule
//! gives access to the user. Without it a connected programmer is not
//! listed. The program looks for such a rule and, when one is missing,
//! installs its own with `pkexec`: the desktop asks for the administrator
//! password. When that is not possible, it shows the commands to run.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use cc_tool::programmer::{SUPPORTED_DEVICES, UsbDeviceId};
use cc_tool::usb::list_bus_devices;

/// The rule file the program installs.
pub const RULE_FILE: &str = "/etc/udev/rules.d/70-cc-flash-programmer.rules";

/// The name of the rule file before the program was renamed: still the
/// program's own rule, replaced on install and deleted on remove.
const OLD_RULE_FILE: &str = "/etc/udev/rules.d/70-smartrf-flash-programmer.rules";

/// The directories udev reads rules from.
const RULE_DIRS: [&str; 5] = [
    "/etc/udev/rules.d",
    "/run/udev/rules.d",
    "/usr/local/lib/udev/rules.d",
    "/usr/lib/udev/rules.d",
    "/lib/udev/rules.d",
];

/// The contents of [`RULE_FILE`]: read and write access for every
/// supported programmer.
pub fn rules() -> String {
    let mut text = String::from("# CC Flash Programmer: USB access to the programmers.\n");
    for d in SUPPORTED_DEVICES {
        text.push_str(&format!(
            "# {}\nSUBSYSTEM==\"usb\", ATTR{{idVendor}}==\"{:04x}\", ATTR{{idProduct}}==\"{:04x}\", MODE=\"0666\", TAG+=\"uaccess\"\n",
            d.description, d.vendor_id, d.product_id
        ));
    }
    text
}

/// The supported programmers that no installed rule gives access to.
pub fn uncovered() -> Vec<&'static UsbDeviceId> {
    let texts = rule_texts();
    SUPPORTED_DEVICES
        .iter()
        .filter(|d| !texts.iter().any(|t| covers(t, d.vendor_id, d.product_id)))
        .collect()
}

/// The supported programmers on the bus that the user cannot open.
pub fn denied() -> Vec<&'static UsbDeviceId> {
    let mut out: Vec<&'static UsbDeviceId> = Vec::new();
    for b in list_bus_devices().unwrap_or_default() {
        let Some(d) = SUPPORTED_DEVICES
            .iter()
            .find(|s| s.vendor_id == b.vendor_id && s.product_id == b.product_id)
        else {
            continue;
        };
        let node = format!("/dev/bus/usb/{:03}/{:03}", b.bus, b.address);
        let open = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&node);
        if matches!(open, Err(e) if e.kind() == ErrorKind::PermissionDenied) && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// True for root, who needs no rule.
pub fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

/// "CC Debugger (0451:16A2)".
pub fn describe(d: &UsbDeviceId) -> String {
    format!(
        "{} ({:04X}:{:04X})",
        d.description, d.vendor_id, d.product_id
    )
}

/// Why [`install`] or [`remove`] failed.
#[derive(Debug, PartialEq, Eq)]
pub enum RootError {
    /// The user closed the password dialog or the password was wrong.
    Cancelled,
    /// No `pkexec` (or no polkit agent): it has to be done by hand.
    Unavailable(String),
    Failed(String),
}

/// Reloads the rules and applies them to the connected programmers.
const APPLY: &str = r#"udevadm control --reload-rules
udevadm trigger --subsystem-match=usb --attr-match=idVendor=0451 || true
udevadm trigger --subsystem-match=usb --attr-match=idVendor=11a0 || true
udevadm settle --timeout=5 || true
"#;

/// The rule file of the program is installed (under its old name too).
pub fn rule_installed() -> bool {
    installed_file().is_some()
}

/// The program's rule file that exists, the current name first.
pub fn installed_file() -> Option<&'static str> {
    [RULE_FILE, OLD_RULE_FILE]
        .into_iter()
        .find(|f| Path::new(f).is_file())
}

/// Writes [`RULE_FILE`] as root through `pkexec`, reloads the rules and
/// applies them to the connected devices. Blocks until the user answers
/// the password dialog.
pub fn install() -> Result<(), RootError> {
    // `$1` the rules, `$2` the file, `$3` the file under its old name.
    let script =
        format!("set -e\nprintf '%s' \"$1\" > \"$2\"\nchmod 0644 \"$2\"\nrm -f \"$3\"\n{APPLY}");
    as_root(&script, &[&rules(), RULE_FILE, OLD_RULE_FILE])?;
    if Path::new(RULE_FILE).is_file() {
        Ok(())
    } else {
        Err(RootError::Failed(format!("{RULE_FILE} was not written")))
    }
}

/// Deletes [`RULE_FILE`] as root through `pkexec` and applies the rules
/// again: the programmers go back to root only (an open ACL of the
/// session may stay until a programmer is plugged in again).
pub fn remove() -> Result<(), RootError> {
    // `$1` the file, `$2` the file under its old name.
    let script = format!("set -e\nrm -f \"$1\" \"$2\"\n{APPLY}");
    as_root(&script, &[RULE_FILE, OLD_RULE_FILE])?;
    if rule_installed() {
        Err(RootError::Failed(format!("{RULE_FILE} was not deleted")))
    } else {
        Ok(())
    }
}

/// Runs a shell script as root through `pkexec` (the desktop asks for the
/// administrator password).
fn as_root(script: &str, args: &[&str]) -> Result<(), RootError> {
    let out = Command::new("pkexec")
        .args(["/bin/sh", "-c", script, "sh"])
        .args(args)
        .output()
        .map_err(|e| RootError::Unavailable(format!("pkexec: {e}")))?;
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    match out.status.code() {
        Some(0) => Ok(()),
        // 126: the dialog was dismissed; 127: not authorized or no agent.
        Some(126) => Err(RootError::Cancelled),
        Some(127) if stderr.is_empty() || stderr.contains("Not authorized") => {
            Err(RootError::Cancelled)
        }
        Some(127) => Err(RootError::Unavailable(stderr)),
        _ => Err(RootError::Failed(if stderr.is_empty() {
            format!("pkexec ended with {}", out.status)
        } else {
            stderr
        })),
    }
}

/// The commands that install the rule by hand in a terminal.
pub fn manual_commands() -> String {
    format!(
        "sudo tee {RULE_FILE} > /dev/null <<'EOF'\n{}EOF\nsudo udevadm control --reload-rules\nsudo udevadm trigger --subsystem-match=usb\n",
        rules()
    )
}

/// The commands that remove the rule by hand in a terminal.
pub fn manual_remove_commands() -> String {
    format!(
        "sudo rm -f {}\nsudo udevadm control --reload-rules\nsudo udevadm trigger --subsystem-match=usb\n",
        installed_file().unwrap_or(RULE_FILE)
    )
}

/// The text of every rule file udev reads.
fn rule_texts() -> Vec<String> {
    let mut out = Vec::new();
    for dir in RULE_DIRS {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "rules")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                out.push(text);
            }
        }
    }
    out
}

/// True when a rule of `text` gives access (a mode, a group or `uaccess`)
/// to the device: it matches the vendor and either the product or any
/// product.
fn covers(text: &str, vendor: u16, product: u16) -> bool {
    let vendor = format!("{vendor:04x}");
    let product = format!("{product:04x}");
    let mut logical = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(head) = line.strip_suffix('\\') {
            logical.push_str(head);
            logical.push(' ');
            continue;
        }
        logical.push_str(line);
        let rule = std::mem::take(&mut logical).to_ascii_lowercase();
        if rule.starts_with('#') {
            continue;
        }
        let grants = rule.contains("mode=")
            || rule.contains("mode:=")
            || rule.contains("group=")
            || rule.contains("group:=")
            || rule.contains("uaccess");
        if !grants {
            continue;
        }
        let vendor_ok = matches_value(&rule, "idvendor", &vendor) == Some(true);
        let product_ok = matches_value(&rule, "idproduct", &product).unwrap_or(true);
        if vendor_ok && product_ok {
            return true;
        }
    }
    false
}

/// `Some(true)` when the rule tests `key=="value"` (`ATTR{key}`,
/// `ATTRS{key}` or `ENV{ID_…}` spelling, `*` and `?` globs, `|`
/// alternatives), `Some(false)` when it tests another value, `None` when
/// it does not test the key.
fn matches_value(rule: &str, key: &str, value: &str) -> Option<bool> {
    let mut found = None;
    let mut rest = rule;
    while let Some(at) = rest.find(key) {
        let after = rest[at + key.len()..].trim_start_matches('}').trim_start();
        rest = &rest[at + key.len()..];
        let Some(after) = after.strip_prefix("==") else {
            continue;
        };
        let Some(quoted) = after.trim_start().strip_prefix('"') else {
            continue;
        };
        let Some(end) = quoted.find('"') else {
            continue;
        };
        let ok = quoted[..end].split('|').any(|p| glob(p.trim(), value));
        found = Some(found.unwrap_or(false) || ok);
    }
    found
}

/// `*` and `?` patterns.
fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some(b'*'), _) => go(&p[1..], t) || (!t.is_empty() && go(p, &t[1..])),
            (Some(b'?'), Some(_)) => go(&p[1..], &t[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &t[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_covers_its_device() {
        let rule = r#"SUBSYSTEM=="usb", ATTR{idVendor}=="11a0", ATTR{idProduct}=="eb20", MODE="0666", TAG+="uaccess""#;
        assert!(covers(rule, 0x11A0, 0xEB20));
        assert!(!covers(rule, 0x11A0, 0xDB20));
        assert!(!covers(rule, 0x0451, 0x16A2));
    }

    #[test]
    fn vendor_only_and_globs() {
        let any = r#"SUBSYSTEMS=="usb", ATTRS{idVendor}=="0451", GROUP="plugdev""#;
        assert!(covers(any, 0x0451, 0x16A0));
        let glob = r#"ATTRS{idVendor}=="0451", ATTRS{idProduct}=="16a?|ffff", MODE="660""#;
        assert!(covers(glob, 0x0451, 0x16A2));
        assert!(!covers(glob, 0x11A0, 0xEB20));
    }

    #[test]
    fn rules_without_access_or_commented_do_not_count() {
        let ignore =
            r#"ATTRS{idVendor}=="0451", ATTRS{idProduct}=="16a2", ENV{ID_MM_DEVICE_IGNORE}="1""#;
        assert!(!covers(ignore, 0x0451, 0x16A2));
        let commented = r#"# ATTR{idVendor}=="0451", ATTR{idProduct}=="16a2", MODE="0666""#;
        assert!(!covers(commented, 0x0451, 0x16A2));
        let continued = "ATTR{idVendor}==\"0451\", \\\n  ATTR{idProduct}==\"16a2\", MODE=\"0666\"";
        assert!(covers(continued, 0x0451, 0x16A2));
    }

    #[test]
    fn own_rules_cover_every_programmer() {
        let text = rules();
        for d in SUPPORTED_DEVICES {
            assert!(
                covers(&text, d.vendor_id, d.product_id),
                "{}",
                d.description
            );
        }
    }

    /// What this system has: `cargo test system_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn system_report() {
        let uncovered: Vec<String> = uncovered().into_iter().map(describe).collect();
        let denied: Vec<String> = denied().into_iter().map(describe).collect();
        println!(
            "root: {}\nuncovered: {uncovered:?}\ndenied: {denied:?}",
            is_root()
        );
    }
}
