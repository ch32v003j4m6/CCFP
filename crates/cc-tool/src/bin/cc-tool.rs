//! The cc-tool command line (`application/cc_flasher.cpp`, `cc_base.cpp`):
//! the options and messages of cc-tool 0.26.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cc_tool::hex::{hex_file_load, hex_file_save};
use cc_tool::{
    CcProgrammer, DataSection, DataSectionStore, Error, InterfaceSpeed, OpenResult, VerifyMethod,
    extract_mac_address, mac_address_to_string,
};

const T_RESET: u32 = 0x0001;
const T_ERASE: u32 = 0x0002;
const T_WRITE_FLASH: u32 = 0x0004;
const T_READ_FLASH: u32 = 0x0008;
const T_VERIFY: u32 = 0x0010;
const T_LOCK: u32 = 0x0020;
const T_READ_MAC: u32 = 0x0040;
const T_WRITE_MAC: u32 = 0x0080;
const T_PRESERVE_MAC: u32 = 0x0100;
const T_READ_INFO_PAGE: u32 = 0x0200;
const T_TEST: u32 = 0x0400;

#[derive(Default)]
struct Options {
    tasks: u32,
    log: Option<String>,
    device: Option<(u8, u8)>,
    fast: bool,
    unit_name: String,
    allow_overlapping: bool,
    info_page_target: Option<String>,
    mac: Vec<u8>,
    read_target: Option<String>,
    write_files: Vec<String>,
    verify: VerifyMethodOpt,
    lock: String,
    flash_size: String,
}

#[derive(Default, Clone, Copy)]
enum VerifyMethodOpt {
    #[default]
    Crc,
    Read,
}

struct CliError(String);

fn help() {
    print!(
        "Texas Instruments 8051-based System-On-Chip device programmer
 Version: 0.26

 Command line options:
  -h [ --help ]                  produce help message
  --log arg                      create log of all operations
  -d [ --device ] arg            set programmer device usb address 'bus:device'
  -f [ --fast ]                  set fast debug interface speed (by default:\x20
                                 slow)
  -n [ --name ] arg              specify target name e.g. CC2530 etc.
  --allow-overlapping-records    allow overlapping records in hex files, the\x20
                                 last one wins (by default: they are\x20
                                 disallowed)
  -i [ --read-info-page ] arg    read info pages
  -a [ --read-mac-address ]      read mac address(es)
  -b [ --write-mac-address ] arg write (secondary) mac address
  -p [ --preserve-mac-address ]  preserve (secondary) mac address across\x20
                                 writing
  -r [ --read ] arg              read flash memory
  -e [ --erase ]                 erase flash memory
  -w [ --write ] arg             write flash memory.
  -v [ --verify ] arg            verify flash after write, method '(r)ead' or\x20
                                 '(c)cr' (used by default)
  --reset                        perform target reset
  -t [ --test ]                  search for programmer and target
  -l [ --lock ] arg              specify lock data in hex numbers or by string:
                                 debug[;pages:xx]
  -s [ --flash-size ] arg        specify target flash size in KB

 Supported targets:
   {}\x20

 Supported programmers:
",
        CcProgrammer::supported_unit_names().join(" ")
    );
    for d in cc_tool::SUPPORTED_DEVICES {
        println!(
            "  VID: 0x{:04x} PID: 0x{:04x} Description: {}",
            d.vendor_id, d.product_id, d.description
        );
    }
}

fn parse(args: &[String]) -> Result<Option<Options>, CliError> {
    let mut o = Options::default();
    let mut i = 0;
    let bad = |s: &str| CliError(s.to_string());
    // Options with an optional argument take the next word unless it is
    // another option.
    let value = |i: &mut usize, name: &str| -> Result<String, CliError> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| {
            bad(&format!(
                "the required argument for option '--{name}' is missing"
            ))
        })
    };
    let optional = |i: &mut usize| -> Option<String> {
        match args.get(*i + 1) {
            Some(v) if !v.starts_with('-') => {
                *i += 1;
                Some(v.clone())
            }
            _ => None,
        }
    };
    while i < args.len() {
        let a = args[i].as_str();
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) if a.starts_with("--") => (k, Some(v.to_string())),
            _ => (a, None),
        };
        macro_rules! val {
            ($name:expr) => {
                match inline.clone() {
                    Some(v) => v,
                    None => value(&mut i, $name)?,
                }
            };
        }
        match key {
            "-h" | "--help" => {
                help();
                return Ok(None);
            }
            "--log" => o.log = Some(val!("log")),
            "-d" | "--device" => {
                let v = val!("device");
                let (b, d) = v
                    .split_once(':')
                    .and_then(|(b, d)| Some((b.parse().ok()?, d.parse().ok()?)))
                    .ok_or_else(|| bad("Bad device address format"))?;
                o.device = Some((b, d));
            }
            "-f" | "--fast" => o.fast = true,
            "-n" | "--name" => o.unit_name = val!("name"),
            "--allow-overlapping-records" => o.allow_overlapping = true,
            "-i" | "--read-info-page" => {
                o.tasks |= T_READ_INFO_PAGE;
                o.info_page_target = inline.or_else(|| optional(&mut i));
            }
            "-a" | "--read-mac-address" => o.tasks |= T_READ_MAC,
            "-b" | "--write-mac-address" => {
                let v = val!("write-mac-address");
                o.tasks |= T_WRITE_MAC;
                o.mac = extract_mac_address(&v, 6)
                    .or_else(|| extract_mac_address(&v, 8))
                    .ok_or_else(|| bad(&format!("bad mac address format - {v}")))?;
            }
            "-p" | "--preserve-mac-address" => o.tasks |= T_PRESERVE_MAC,
            "-r" | "--read" => {
                o.tasks |= T_READ_FLASH;
                o.read_target = Some(val!("read"));
            }
            "-e" | "--erase" => o.tasks |= T_ERASE,
            "-w" | "--write" => {
                o.tasks |= T_WRITE_FLASH;
                o.write_files.push(val!("write"));
            }
            "-v" | "--verify" => {
                o.tasks |= T_VERIFY;
                let v = inline.or_else(|| optional(&mut i)).unwrap_or_default();
                o.verify = match v.as_str() {
                    "r" | "read" => VerifyMethodOpt::Read,
                    "c" | "crc" | "" => VerifyMethodOpt::Crc,
                    _ => return Err(bad(&format!("invalid verify method - {v}"))),
                };
            }
            "--reset" => o.tasks |= T_RESET,
            "-t" | "--test" => o.tasks |= T_TEST,
            "-l" | "--lock" => {
                o.tasks |= T_LOCK;
                o.lock = val!("lock");
            }
            "-s" | "--flash-size" => o.flash_size = val!("flash-size"),
            _ => return Err(bad(&format!("unrecognised option '{a}'"))),
        }
        i += 1;
    }
    if o.tasks & T_WRITE_MAC != 0 && o.tasks & T_PRESERVE_MAC != 0 {
        return Err(bad(
            "incompatible options write-mac-address and preserve-mac-address",
        ));
    }
    if o.tasks & T_VERIFY != 0 && o.tasks & T_WRITE_FLASH == 0 {
        return Err(bad("'verify' option is used without write"));
    }
    if !o.flash_size.is_empty() && !matches!(o.flash_size.parse::<u64>(), Ok(n) if n > 0) {
        return Err(bad(&format!("invalid flash size value {}", o.flash_size)));
    }
    Ok(Some(o))
}

/// `file[:type[:offset]]`, type `hex` or `bin` (by the extension otherwise).
fn file_info(spec: &str) -> (String, String, usize) {
    let mut parts = spec.split(':');
    let name = parts.next().unwrap_or_default().to_string();
    let kind = parts.next().map(str::to_string).unwrap_or_else(|| {
        Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .filter(|e| e == "bin")
            .unwrap_or_else(|| "hex".into())
    });
    let offset = parts
        .next()
        .and_then(|o| {
            let o = o.trim_start_matches("0x");
            usize::from_str_radix(o, 16).ok()
        })
        .unwrap_or(0);
    (name, kind, offset)
}

fn save_read(target: &str, data: &[u8]) -> Result<(), Error> {
    let (name, kind, _) = file_info(target);
    if kind == "bin" {
        std::fs::write(&name, data).map_err(|e| Error::new(format!("{name}: {e}")))
    } else {
        let mut st = DataSectionStore::new();
        st.add_section(DataSection::new(0, data.to_vec()), true);
        hex_file_save(&PathBuf::from(name), &st)
    }
}

fn print_result(ok: bool, timer: Option<Instant>) {
    print!("{}\r", " ".repeat(18));
    match (ok, timer) {
        (true, Some(t)) => println!("  Completed ({:.2} s.)", t.elapsed().as_secs_f64()),
        (true, None) => println!("  Completed"),
        (false, _) => println!("  Failed"),
    }
}

fn split_lock(input: &str) -> Vec<String> {
    input
        .to_lowercase()
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn run(o: &mut Options) -> Result<(), Error> {
    let mut write_data = DataSectionStore::new();
    if o.tasks & T_WRITE_FLASH != 0 {
        if o.tasks & T_ERASE == 0 {
            println!("  Writing flash is not supported without erase");
            std::process::exit(1);
        }
        for f in &o.write_files {
            let (name, kind, offset) = file_info(f);
            if kind == "bin" {
                let data = std::fs::read(&name)
                    .map_err(|_| Error::new(format!("Unable to open file {name}")))?;
                write_data.add_section(DataSection::new(offset, data), true);
            } else {
                let st = hex_file_load(Path::new(&name), false, o.allow_overlapping)?;
                write_data.add_sections(&st, true);
            }
        }
    }

    let mut p = CcProgrammer::new();
    let open = match o.device {
        Some((b, d)) => {
            let r = p.open_at(b, d)?;
            if r == OpenResult::NotSupported {
                println!("  Device at {b:03}:{d:03} not supported");
            }
            r
        }
        None => p.open()?,
    };
    if open != OpenResult::Ok {
        println!("  CC Debugger device not found");
        return Ok(());
    }
    p.set_debug_interface_speed(if o.fast {
        InterfaceSpeed::Fast
    } else {
        InterfaceSpeed::Slow
    })?;
    let info = p.programmer_info().cloned().expect("opened");
    println!("  Programmer: {}", info.name);

    let (unit_name, supported) = p.unit_status();
    if unit_name.is_empty() {
        println!("  No target detected");
        return Ok(());
    }
    println!("  Target: {unit_name}");
    if !supported {
        println!("  Target not supported");
        return Ok(());
    }
    if !o.unit_name.is_empty() && unit_name != o.unit_name.to_uppercase() {
        println!("Specified target {} not found", o.unit_name.to_uppercase());
        return Ok(());
    }
    if !p.unit_connect()? {
        println!("  Unable to communicate with target");
        return Ok(());
    }

    p.do_on_flash_read_progress(Box::new(|done, total| {
        use std::io::Write;
        print!("  Progress: {}%\r", done * 100 / total.max(1));
        let _ = std::io::stdout().flush();
    }));
    p.do_on_flash_write_progress(Box::new(|done, total| {
        use std::io::Write;
        print!("  Progress: {}%\r", done * 100 / total.max(1));
        let _ = std::io::stdout().flush();
    }));

    let result = process_tasks(o, &mut p, &mut write_data);
    let _ = p.unit_close();
    result
}

fn process_tasks(
    o: &mut Options,
    p: &mut CcProgrammer,
    write_data: &mut DataSectionStore,
) -> Result<(), Error> {
    if o.tasks == 0 {
        println!("  No actions specified");
        return Ok(());
    }
    let mut lock_data = Vec::new();
    if o.tasks & T_LOCK != 0 {
        let s = o.lock.trim();
        let hex_only = !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit());
        if hex_only {
            if !s.len().is_multiple_of(2) {
                println!("  Incorrect lock data");
                return Ok(());
            }
            lock_data = (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0))
                .collect();
        } else {
            match p.unit_convert_lock_data(&split_lock(s)) {
                Ok(d) => {
                    lock_data = d;
                    println!(
                        "  Lock data: {}",
                        cc_tool::usb::binary_to_hex(&lock_data, "")
                    );
                }
                Err(e) => {
                    println!("  Error reading lock data: {e}");
                    return Ok(());
                }
            }
        }
        if lock_data.len() != p.unit_lock_data_size()? {
            println!(
                "  Lock data size must be {}B, provided: {}",
                p.unit_lock_data_size()?,
                lock_data.len()
            );
            return Ok(());
        }
    }

    let mut locked = p.unit_locked()?;
    if locked {
        println!("  Target is locked.");
    }
    if o.tasks & T_TEST != 0 {
        let info = p.programmer_info().cloned().expect("opened");
        println!("  Device info: ");
        println!("   Name: {}", info.name);
        println!("   Debugger ID: {}", info.debugger_id);
        println!("   Version: 0x{:04X}", info.fw_version);
        println!("   Revision: 0x{:04X}", info.fw_revision);
        if !locked {
            let u = p.unit_info().clone();
            println!();
            println!("  Target info: ");
            println!("   Name: {}", u.name);
            println!("   Revision: 0x{:02X}", u.revision);
            println!("   Internal ID: 0x{:02X}", u.internal_id);
            println!("   ID: 0x{:04X}", u.id);
            if u.flash_size == 0 {
                println!("   Flash size: n/a");
            } else {
                println!("   Flash size: {} KB", u.flash_size);
            }
            println!("   Flash page size: {}", u.flash_page_size);
            if u.ram_size == 0 {
                println!("   RAM size: n/a");
            } else {
                println!("   RAM size: {} KB", u.ram_size);
            }
            println!("   Lock data size: {} B", p.unit_lock_data_size()?);
        }
    }
    if locked && o.tasks & T_ERASE == 0 {
        println!("  No operations allowed on locked target without erasing");
        return Ok(());
    }
    let erase = |p: &mut CcProgrammer| -> Result<bool, Error> {
        println!("  Erasing flash...");
        print_result(p.unit_erase()?, None);
        p.unit_connect()?;
        p.unit_locked()
    };
    if locked {
        locked = erase(p)?;
        o.tasks &= !T_ERASE;
        if locked {
            println!("  Unit is still locked after erasing");
            return Ok(());
        }
    }

    let u = p.unit_info().clone();
    if !o.flash_size.is_empty() {
        if u.flash_size != 0 {
            println!("  Specified flash size is ignored (read from target instead) ");
        } else {
            let size: u32 = o.flash_size.parse().unwrap_or(0);
            if !u.flash_sizes.contains(&size) {
                let list: Vec<String> = u.flash_sizes.iter().map(|s| s.to_string()).collect();
                print!("  Specified flash size is wrong");
                if !list.is_empty() {
                    print!("; valid values are {}", list.join(", "));
                }
                println!();
                return Ok(());
            }
            p.unit_set_flash_size(size)?;
        }
    }
    let u = p.unit_info().clone();
    let mac_tasks = T_WRITE_MAC | T_READ_MAC | T_PRESERVE_MAC;
    if !u.supports_mac() && o.tasks & mac_tasks != 0 {
        println!("  Target does not support MAC address");
        return Ok(());
    }
    if locked && o.tasks & T_PRESERVE_MAC != 0 {
        println!("  Target is locked. Unable to preserve mac address");
        return Ok(());
    }
    if o.tasks & T_WRITE_MAC != 0 && o.mac.len() != u.mac_address_size as usize {
        println!(
            "  Wrong MAC address length specified, must be {}",
            u.mac_address_size
        );
        return Ok(());
    }
    if o.tasks & mac_tasks != 0 && u.max_flash_size == 0 {
        println!("  Mac address operations are disabled because target flash size is unavailable.");
        println!("  See --flash-size option");
        return Ok(());
    }

    if o.tasks & T_PRESERVE_MAC != 0 {
        o.mac = p.unit_mac_address_read(u.mac_address_count as usize - 1)?;
        println!(
            "  MAC address to preserve: {}",
            mac_address_to_string(&o.mac, ":")
        );
        o.tasks |= T_WRITE_MAC;
    }
    if o.tasks & T_READ_MAC != 0 {
        let mac0 = p.unit_mac_address_read(0)?;
        if u.mac_address_count == 1 {
            println!("  MAC address: {}", mac_address_to_string(&mac0, ":"));
        } else {
            let mac1 = p.unit_mac_address_read(1)?;
            println!(
                "  MAC addresses, primary: {}, secondary: {}",
                mac_address_to_string(&mac0, ":"),
                mac_address_to_string(&mac1, ":")
            );
        }
    }
    if o.tasks & T_READ_INFO_PAGE != 0 {
        if !u.supports_info_page() {
            println!("  Target does not reading Info Page");
        } else {
            println!("  Reading info page...");
            let t = Instant::now();
            let page = p.unit_read_info_page()?;
            print_result(true, Some(t));
            match &o.info_page_target {
                Some(target) if !target.is_empty() => save_read(target, &page)?,
                _ => {
                    println!("  Information page ({} B):", page.len());
                    for chunk in page.chunks(40) {
                        println!("{}", cc_tool::usb::binary_to_hex(chunk, ""));
                    }
                }
            }
        }
    }
    if o.tasks & T_RESET != 0 {
        p.unit_reset()?;
        println!("  Target reset");
    }
    if o.tasks & T_READ_FLASH != 0 {
        println!("  Reading flash ({} KB)...", u.actual_flash_size() / 1024);
        let t = Instant::now();
        let data = p.unit_flash_read()?;
        save_read(o.read_target.as_deref().unwrap_or_default(), &data)?;
        print_result(true, Some(t));
    }
    if o.tasks & T_ERASE != 0 {
        erase(p)?;
    }
    if o.tasks & T_WRITE_FLASH != 0 {
        if o.tasks & T_LOCK != 0 && p.flash_image_embed_lock_data(write_data, &lock_data)? {
            o.tasks &= !T_LOCK;
        }
        if o.tasks & T_WRITE_MAC != 0 && p.flash_image_embed_mac_address(write_data, &o.mac)? {
            o.tasks &= !T_WRITE_MAC;
        }
        let size = u.actual_flash_size();
        if write_data.upper_address() > size {
            println!("  Flash image size exceeding flash physical size, writing canceled...");
            o.tasks &= !(T_VERIFY | T_LOCK);
        } else {
            let n = write_data.actual_size();
            let size = if n < 1024 {
                format!("{n} B")
            } else {
                format!("{:.2} KB", n as f64 / 1024.0)
            };
            println!("  Writing flash ({size})...");
            let t = Instant::now();
            p.unit_flash_write(write_data)?;
            print_result(true, Some(t));
        }
    }
    if o.tasks & T_VERIFY != 0 {
        println!("  Verifying flash...");
        let t = Instant::now();
        let method = match o.verify {
            VerifyMethodOpt::Crc => VerifyMethod::ByCrc,
            VerifyMethodOpt::Read => VerifyMethod::ByRead,
        };
        let ok = p.unit_flash_verify(write_data, method)?;
        print_result(ok, Some(t));
    }
    if o.tasks & (T_WRITE_MAC | T_LOCK) != 0 {
        let mut status = String::new();
        if o.tasks & T_LOCK != 0 {
            status += " lock data";
        }
        if o.tasks & T_WRITE_MAC != 0 {
            if !status.is_empty() {
                status += ", ";
            }
            status += " mac address";
        }
        println!("  Writing {status}...");
        let mac = if o.tasks & T_WRITE_MAC != 0 {
            o.mac.clone()
        } else {
            Vec::new()
        };
        let lock = if o.tasks & T_LOCK != 0 {
            lock_data
        } else {
            Vec::new()
        };
        print_result(p.unit_config_write(&mac, &lock)?, None);
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = match parse(&args) {
        Ok(Some(o)) => o,
        // cc-tool ends with 1 after the help (`execute` returns false).
        Ok(None) => std::process::exit(1),
        Err(CliError(e)) => {
            print!("  Bad command line options");
            if !e.is_empty() {
                print!(" ({e})");
            }
            println!("\n  Try --help for more information");
            std::process::exit(1);
        }
    };
    if let Some(log) = &o.log {
        let _ = cc_tool::log::init_log(Path::new(log), &args.join(" "));
    }
    if let Err(e) = run(&mut o) {
        print!("  Error occurred");
        if !e.0.is_empty() {
            print!(": {e}");
        }
        println!();
        std::process::exit(1);
    }
}
