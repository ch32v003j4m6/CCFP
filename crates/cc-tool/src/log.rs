//! The operation log (`--log` of cc-tool): every USB transfer and step,
//! written to a file when one is set.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

static LOG: Mutex<Option<File>> = Mutex::new(None);

/// Starts logging into `path` (the file is replaced).
pub fn init_log(path: &Path, command_line: &str) -> std::io::Result<()> {
    let mut f = File::create(path)?;
    writeln!(
        f,
        "cc-tool {}, command line: {command_line}",
        env!("CARGO_PKG_VERSION")
    )?;
    *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    Ok(())
}

pub fn enabled() -> bool {
    LOG.lock().map(|l| l.is_some()).unwrap_or(false)
}

#[doc(hidden)]
pub fn write_line(args: std::fmt::Arguments<'_>) {
    if let Ok(mut guard) = LOG.lock()
        && let Some(f) = guard.as_mut()
    {
        let _ = writeln!(f, "{args}");
    }
}

/// Writes a line into the log when logging is on.
#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        if $crate::log::enabled() {
            $crate::log::write_line(format_args!($($arg)*));
        }
    };
}
