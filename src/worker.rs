//! The hardware thread: finds the programmers (the device list, read again
//! when the USB bus changes) and runs the actions of "Perform actions",
//! "Read IEEE", "Write IEEE" and the Information Page with the embedded
//! cc-tool. It reports through a channel the view polls.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use crate::i18n::{t, tf};
use cc_tool::hex::{hex_file_load, hex_file_save};
use cc_tool::programmer::Protocol;
use cc_tool::usb::list_bus_devices;
use cc_tool::{
    CcProgrammer, DataSection, DataSectionStore, InterfaceSpeed, OpenResult, SUPPORTED_DEVICES,
    VerifyMethod,
};

/// One programmer of the device list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub bus: u8,
    pub address: u8,
    /// "EB ID": four hex digits.
    pub eb_id: String,
    /// "Chip type": `CC2530` or `N/A`.
    pub chip: String,
    pub chip_id: u32,
    /// "EB type": `CC Debugger`, `SmartRF04EB`, `SmartRF05EB`.
    pub eb_type: String,
    pub fw_id: u16,
    pub fw_rev: u16,
    /// The chip is known to cc-tool.
    pub supported: bool,
    /// A SmartRF04EB clone without a chip: looked at again from time to
    /// time, as it does not tell when a chip is connected.
    pub recheck: bool,
}

impl Device {
    pub fn has_chip(&self) -> bool {
        self.chip_id != 0
    }
}

/// The EB type of a programmer by USB ID.
pub fn eb_type(vendor_id: u16, product_id: u16) -> &'static str {
    match (vendor_id, product_id) {
        (0x0451, 0x16A2) => "CC Debugger",
        (0x0451, 0x16A0) => "SmartRF05EB",
        (0x11A0, 0xDB20) | (0x11A0, 0xEB20) => "SmartRF04EB",
        _ => "Unknown",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Erase,
    EraseProgram,
    EraseProgramVerify,
    AppendVerify,
    Verify,
    Read,
}

impl Action {
    /// The action flags (erase 0x1, program 0x4,
    /// verify 0x8, CRC 0x10, read 0x20).
    fn flags(self) -> u32 {
        match self {
            Action::Erase => 0x1,
            Action::EraseProgram => 0x5,
            Action::EraseProgramVerify => 0xD,
            Action::AppendVerify => 0xC,
            Action::Verify => 0x8,
            Action::Read => 0x20,
        }
    }
}

/// The lock options of the "Flash lock" box.
#[derive(Clone, Debug, Default)]
pub struct Lock {
    /// Index of the write protect combo (CC111x/251x/243x LSIZE code).
    pub code: u8,
    /// Page list of the CC253x/254x edit field (`1,4-126`).
    pub pages: String,
    pub boot_block: bool,
    pub debug: bool,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub address: usize,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SocJob {
    pub device: Device,
    pub speed: InterfaceSpeed,
    pub action: Action,
    pub file: PathBuf,
    pub change: Option<Change>,
    /// Retain the IEEE address (secondary location for CC253x).
    pub retain_ieee: bool,
    pub ieee_location: usize,
    pub lock: Lock,
}

#[derive(Clone, Debug)]
pub enum Job {
    Soc(SocJob),
    /// Location index: CC253x 0 primary / 1 secondary; CC243x the flash
    /// address of the chip type combo.
    ReadIeee {
        device: Device,
        speed: InterfaceSpeed,
        location: usize,
        address: Option<usize>,
    },
    WriteIeee {
        device: Device,
        speed: InterfaceSpeed,
        location: usize,
        flash_kb: Option<u32>,
        mac: Vec<u8>,
    },
    ReadInfoPage {
        device: Device,
        speed: InterfaceSpeed,
    },
    /// Reads the programmers again (after the udev rule was installed).
    Rescan,
}

#[derive(Clone, Debug)]
pub enum Report {
    Devices(Vec<Device>),
    /// A status text: (text, error).
    Status(String, bool),
    /// Progress 0..=1.
    Progress(f32),
    /// The IEEE address, most significant byte first.
    Ieee(Vec<u8>),
    InfoPage(Vec<u8>),
    /// Connected programmers the user may not open (no udev rule):
    /// "SmartRF04EB (11A0:EB20)".
    NoAccess(Vec<String>),
    /// The job finished.
    Done,
}

pub struct Worker {
    pub jobs: Sender<Job>,
    pub reports: Receiver<Report>,
}

/// Starts the thread.
pub fn start() -> Worker {
    let (jobs, job_rx) = channel::<Job>();
    let (tx, reports) = channel::<Report>();
    std::thread::Builder::new()
        .name("hardware".into())
        .spawn(move || run(job_rx, tx))
        .expect("thread");
    Worker { jobs, reports }
}

/// How often a SmartRF04EB clone without a chip is looked at again.
const RECHECK: Duration = Duration::from_secs(3);

fn run(jobs: Receiver<Job>, tx: Sender<Report>) {
    let mut known: Option<Vec<(u8, u8)>> = None;
    let mut last_scan = Instant::now() - Duration::from_secs(10);
    let mut devices: Vec<Device> = Vec::new();
    let mut last_recheck = Instant::now();
    loop {
        match jobs.try_recv() {
            Ok(Job::Rescan) => {
                known = None;
                last_scan = Instant::now() - Duration::from_secs(10);
                continue;
            }
            Ok(job) => {
                run_job(job, &tx);
                // The chip may have changed (erased, locked): look again.
                known = None;
                let _ = tx.send(Report::Done);
                continue;
            }
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        if last_scan.elapsed() >= Duration::from_millis(1000) {
            last_scan = Instant::now();
            let present: Vec<(u8, u8)> = list_bus_devices()
                .unwrap_or_default()
                .into_iter()
                .filter(|d| {
                    SUPPORTED_DEVICES
                        .iter()
                        .any(|s| s.vendor_id == d.vendor_id && s.product_id == d.product_id)
                })
                .map(|d| (d.bus, d.address))
                .collect();
            if known.as_ref() != Some(&present) {
                devices = present.iter().filter_map(|&(b, a)| query(b, a)).collect();
                last_recheck = Instant::now();
                let denied = if devices.len() < present.len() {
                    crate::udev::denied()
                        .into_iter()
                        .map(crate::udev::describe)
                        .collect()
                } else {
                    Vec::new()
                };
                known = Some(present);
                if tx.send(Report::Devices(devices.clone())).is_err() {
                    return;
                }
                if !denied.is_empty() && tx.send(Report::NoAccess(denied)).is_err() {
                    return;
                }
            }
        }
        if known.is_some() && last_recheck.elapsed() >= RECHECK && devices.iter().any(|d| d.recheck)
        {
            last_recheck = Instant::now();
            let mut changed = false;
            for d in devices.iter_mut().filter(|d| d.recheck) {
                if let Some(new) = query(d.bus, d.address)
                    && new != *d
                {
                    *d = new;
                    changed = true;
                }
            }
            if changed && tx.send(Report::Devices(devices.clone())).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Reads the state of one programmer (and the ID of its chip).
fn query(bus: u8, address: u8) -> Option<Device> {
    let mut p = CcProgrammer::new();
    if p.open_at(bus, address).ok()? != OpenResult::Ok {
        return None;
    }
    let info = p.programmer_info()?.clone();
    let (mut name, mut supported) = p.unit_status();
    let mut chip_id = p.unit_id();
    // The SmartRF04EB clone reports a CC2530 whether a chip is connected or
    // not: ask the chip itself (debug mode and its status, then let it run).
    let clone = info.usb_device.protocol == Protocol::Chipcon;
    if clone && chip_id != 0 {
        let answers = matches!(p.unit_connect(), Ok(true));
        let _ = p.unit_close();
        if answers {
            (name, supported) = p.unit_status();
            chip_id = p.unit_id();
        } else {
            (name, supported, chip_id) = (String::new(), false, 0);
        }
    }
    p.close();
    Some(Device {
        bus,
        address,
        eb_id: info.debugger_id,
        chip: if name.is_empty() { "N/A".into() } else { name },
        chip_id,
        eb_type: eb_type(info.usb_device.vendor_id, info.usb_device.product_id).into(),
        fw_id: info.fw_version,
        fw_rev: info.fw_revision,
        supported,
        recheck: clone && chip_id == 0,
    })
}

/// A failure of the job: the status text.
struct Fail(String);

impl From<cc_tool::Error> for Fail {
    fn from(e: cc_tool::Error) -> Self {
        Fail(e.0)
    }
}

type Step<T> = std::result::Result<T, Fail>;

struct Session<'a> {
    p: CcProgrammer,
    tx: &'a Sender<Report>,
    device: Device,
}

impl Session<'_> {
    fn status(&self, text: &str) {
        let _ = self.tx.send(Report::Status(text.into(), false));
    }

    fn comm(&self) -> Fail {
        Fail(tf("Communication error with {}", &[&self.device.eb_type]))
    }
}

/// Opens the programmer, halts the chip and identifies it.
fn connect<'a>(
    tx: &'a Sender<Report>,
    device: &Device,
    speed: InterfaceSpeed,
) -> Step<Session<'a>> {
    let mut p = CcProgrammer::new();
    let tx2 = tx.clone();
    p.do_on_flash_read_progress(Box::new(move |d, t| {
        let _ = tx2.send(Report::Progress(d as f32 / t.max(1) as f32));
    }));
    let tx3 = tx.clone();
    p.do_on_flash_write_progress(Box::new(move |d, t| {
        let _ = tx3.send(Report::Progress(d as f32 / t.max(1) as f32));
    }));
    let opened = p.open_at(device.bus, device.address);
    if !matches!(opened, Ok(OpenResult::Ok)) {
        return Err(Fail(
            t("Could not access the hardware (it is possibly in use by other application)").into(),
        ));
    }
    let (name, supported) = p.unit_status();
    if name.is_empty() {
        return Err(Fail(t("No System-on-Chip was detected").into()));
    }
    if !supported {
        return Err(Fail(t("Unsupported chip type").into()));
    }
    let s = Session {
        p,
        tx,
        device: device.clone(),
    };
    let mut s = s;
    s.p.set_debug_interface_speed(speed).map_err(|_| s.comm())?;
    match s.p.unit_connect() {
        Ok(true) => Ok(s),
        _ => Err(s.comm()),
    }
}

fn run_job(job: Job, tx: &Sender<Report>) {
    let _ = tx.send(Report::Progress(0.));
    let result = match job {
        Job::Soc(job) => soc(&job, tx),
        Job::ReadIeee {
            device,
            speed,
            location,
            address,
        } => read_ieee(tx, &device, speed, location, address),
        Job::WriteIeee {
            device,
            speed,
            location,
            flash_kb,
            mac,
        } => write_ieee(tx, &device, speed, location, flash_kb, &mac),
        Job::ReadInfoPage { device, speed } => (|| {
            let mut s = connect(tx, &device, speed)?;
            if s.p.unit_locked().map_err(|_| s.comm())? {
                return Err(Fail(
                    t("Debug interface locked! (Erase chip to unlock it)").into(),
                ));
            }
            let page = s.p.unit_read_info_page().map_err(|_| s.comm())?;
            let _ = s.p.unit_close();
            let _ = tx.send(Report::InfoPage(page));
            Ok(String::new())
        })(),
        Job::Rescan => Ok(String::new()),
    };
    match result {
        Ok(text) if text.is_empty() => {}
        Ok(text) => {
            let _ = tx.send(Report::Status(text, false));
        }
        Err(Fail(text)) => {
            let _ = tx.send(Report::Status(text, true));
        }
    }
}

fn read_ieee(
    tx: &Sender<Report>,
    device: &Device,
    speed: InterfaceSpeed,
    location: usize,
    address: Option<usize>,
) -> Step<String> {
    let _ = tx.send(Report::Status(
        t("Reading IEEE MAC address...").into(),
        false,
    ));
    let mut s = connect(tx, device, speed)?;
    if s.p.unit_locked().map_err(|_| s.comm())? {
        return Err(Fail(
            t("Debug interface locked! (Erase chip to unlock it)").into(),
        ));
    }
    let mac = match address {
        // CC243x: the address of the chip type combo.
        Some(at) => s.p.unit_flash_read_block(at, 8, false),
        None => {
            if location == 1 && s.p.unit_info().flash_size == 0 {
                return Err(Fail(t("Reading of IEEE MAC address failed").into()));
            }
            s.p.unit_mac_address_read(location)
        }
    }
    .map_err(|_| Fail(t("Reading of IEEE MAC address failed").into()))?;
    let _ = s.p.unit_close();
    // Shown most significant byte first.
    let mut shown = mac;
    shown.reverse();
    let _ = tx.send(Report::Ieee(shown));
    Ok(t("IEEE MAC address read successfully").into())
}

fn write_ieee(
    tx: &Sender<Report>,
    device: &Device,
    speed: InterfaceSpeed,
    location: usize,
    flash_kb: Option<u32>,
    mac_msb_first: &[u8],
) -> Step<String> {
    let _ = tx.send(Report::Status(t("Writing IEEE address...").into(), false));
    let mut s = connect(tx, device, speed)?;
    let is_253x = (0x2530..0x2600).contains(&s.p.unit_id());
    if is_253x && location == 0 {
        return Err(Fail(
            t("Cannot update IEEE MAC address in read-only memory").into(),
        ));
    }
    if s.p.unit_locked().map_err(|_| s.comm())? {
        return Err(Fail(
            t("Debug interface locked! (Erase chip to unlock it)").into(),
        ));
    }
    if let Some(kb) = flash_kb
        && s.p.unit_info().flash_size == 0
    {
        let _ = s.p.unit_set_flash_size(kb);
    }
    let mut mac = mac_msb_first.to_vec();
    mac.reverse();
    let ok = s.p.unit_config_write(&mac, &[]).unwrap_or(false);
    let _ = s.p.unit_close();
    if ok {
        Ok(t("IEEE MAC address written successfully to chip").into())
    } else {
        Err(Fail(t("IEEE MAC address update failed").into()))
    }
}

/// The lock data of the chip for the options, `None` when nothing is
/// locked.
fn lock_data(p: &CcProgrammer, lock: &Lock) -> Step<Option<Vec<u8>>> {
    let is_253x = (0x2530..0x2600).contains(&p.unit_id());
    if is_253x {
        let mut q = Vec::new();
        let pages = lock.pages.trim();
        if !pages.is_empty() {
            q.push(format!("pages:{pages}"));
        }
        if lock.debug {
            q.push("debug".to_string());
        }
        if q.is_empty() {
            return Ok(None);
        }
        let data = p
            .unit_convert_lock_data(&q)
            .map_err(|e| Fail(tf("Writing lock bits failed ({})", &[&e.0])))?;
        Ok(Some(data))
    } else {
        let byte =
            (u8::from(!lock.boot_block) << 4) | ((lock.code & 7) << 1) | u8::from(!lock.debug);
        if byte == 0x1F {
            return Ok(None);
        }
        Ok(Some(vec![byte]))
    }
}

/// "Perform actions" on the System-on-Chip tab.
fn soc(job: &SocJob, tx: &Sender<Report>) -> Step<String> {
    let mut flags = job.action.flags();
    let mut done = 0u32;

    // The flash image is read before the hardware is touched.
    let mut image = DataSectionStore::new();
    if flags & (0x4 | 0x8) != 0 {
        let name = job.file.to_string_lossy();
        if !name.to_lowercase().ends_with(".hex") {
            return Err(Fail(t("Unknown file format - use Intel HEX (.hex)").into()));
        }
        image = hex_file_load(&job.file, false, true)
            .map_err(|_| Fail(t("Could not open HEX file").into()))?;
        if let Some(c) = &job.change {
            image.add_section(DataSection::new(c.address, c.bytes.clone()), true);
        }
    }

    let mut s = connect(tx, &job.device, job.speed)?;
    let chip_id = s.p.unit_id();
    let is_253x = (0x2530..0x2600).contains(&chip_id);
    // The pagewise CRC check of CC253x/254x (DMA), bytewise otherwise.
    if is_253x && flags & 0x8 != 0 {
        flags |= 0x10;
    }
    let mut locked = s.p.unit_locked().map_err(|_| s.comm())?;
    let flash_bytes = s.p.unit_info().actual_flash_size();

    if flags & 0x4 != 0 && image.upper_address() > flash_bytes && flash_bytes > 0 {
        return Err(Fail(tf(
            "HEX file content at address 0x{} exceeds chip's {} kB flash size",
            &[
                &format!("{:X}", image.upper_address() - 1),
                &(flash_bytes / 1024),
            ],
        )));
    }

    // Retain the IEEE address (it is read before the chip is erased).
    let mut retained: Option<Vec<u8>> = None;
    if job.retain_ieee && flags & 0x4 != 0 && s.p.unit_info().supports_mac() {
        if locked {
            return Err(Fail(
                t("Chip is locked! Not able to read IEEE address. (Uncheck the \"Retain IEEE address\" option.)")
                    .into(),
            ));
        }
        s.status(t("Retaining IEEE MAC address from chip..."));
        let index = if is_253x { 1 } else { job.ieee_location };
        let mac =
            s.p.unit_mac_address_read(index)
                .map_err(|_| Fail(t("Reading of IEEE MAC address failed").into()))?;
        retained = Some(mac);
    }

    if flags & 0x1 != 0 {
        s.status(t("Erasing entire flash..."));
        if !s.p.unit_erase().map_err(|_| s.comm())? {
            return Err(Fail(t("Flash erase failed").into()));
        }
        s.p.unit_connect().map_err(|_| s.comm())?;
        locked = s.p.unit_locked().map_err(|_| s.comm())?;
        flags &= !0x1;
        done |= 0x1;
    }
    if locked {
        return Err(Fail(
            t("Debug interface locked! (Erase chip to unlock it)").into(),
        ));
    }

    let lock = if flags & 0x4 != 0 {
        lock_data(&s.p, &job.lock)?
    } else {
        None
    };

    if flags & 0x4 != 0 {
        if let Some(mac) = &retained {
            s.status(t("Modifying flash image with IEEE MAC addr..."));
            if !s
                .p
                .flash_image_embed_mac_address(&mut image, mac)
                .unwrap_or(false)
            {
                return Err(Fail(t("Modification of flash image failed").into()));
            }
        }
        s.status(t("Programming flash..."));
        if s.p.unit_flash_write(&image).is_err() {
            return Err(Fail(t("Flash programming failed").into()));
        }
        flags &= !0x4;
        done |= 0x4;
    }

    if flags & 0x8 != 0 {
        let crc = flags & 0x10 != 0;
        s.status(t(if crc {
            "Verifying flash (pagewise CRC check)..."
        } else {
            "Verifying flash (bytewise check)..."
        }));
        let method = if crc {
            VerifyMethod::ByCrc
        } else {
            VerifyMethod::ByRead
        };
        // The verification compares what was written (with the retained
        // address) against the chip.
        let ok =
            s.p.unit_flash_verify(&image, method)
                .map_err(|_| s.comm())?;
        if !ok {
            return Err(Fail(t("Flash verification failed").into()));
        }
        flags &= !(0x8 | 0x10);
        done |= 0x8 | if crc { 0x10 } else { 0 };
    }

    if let Some(lock) = lock {
        s.status(t(
            if job.lock.debug && job.lock.pages.trim().is_empty() && job.lock.code == 7 {
                "Locking Debug Commands..."
            } else {
                "Locking flash..."
            },
        ));
        if !s.p.unit_config_write(&[], &lock).unwrap_or(false) {
            return Err(Fail(t("Writing lock bits failed").into()));
        }
    }

    if flags & 0x20 != 0 {
        s.status(t("Reading flash..."));
        let data =
            s.p.unit_flash_read()
                .map_err(|_| Fail(t("Flash read failed").into()))?;
        let mut store = DataSectionStore::new();
        store.add_section(DataSection::new(0, data), true);
        hex_file_save(&job.file, &store)
            .map_err(|_| Fail(t("Could not write to HEX file").into()))?;
        flags &= !0x20;
        done |= 0x20;
    }
    let _ = s.p.unit_close();
    let _ = tx.send(Report::Progress(1.));
    final_message(done, flags)
}

/// The closing message by the performed actions (table at 0x417980).
fn final_message(done: u32, remaining: u32) -> Step<String> {
    if remaining != 0 {
        return Err(Fail(tf(
            "Some actions were not performed (remaining flags=0x{})",
            &[&format!("{remaining:X}")],
        )));
    }
    let text = match done {
        0 => "No actions performed",
        0x1 => "Chip erased OK",
        0x4 => "Programming of chip OK",
        0x5 => "Erase and program OK",
        0x8 => "Verify against file OK",
        0xC => "Append and verify OK",
        0xD => "Erase, program and verify OK",
        0x18 => "Verify (CRC) against file OK",
        0x1C => "Program and verify (CRC) OK",
        0x1D => "Erase, program and verify (CRC) OK",
        0x20 => "Flash read OK",
        other => {
            return Err(Fail(tf(
                "Some actions were not performed (remaining flags=0x{})",
                &[&format!("{other:X}")],
            )));
        }
    };
    Ok(t(text).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_follow_the_flag_table() {
        let ok = |d| final_message(d, 0).ok().unwrap();
        assert_eq!(ok(0x1), "Chip erased OK");
        assert_eq!(ok(0x1D), "Erase, program and verify (CRC) OK");
        assert_eq!(ok(0xD), "Erase, program and verify OK");
        assert_eq!(ok(0x20), "Flash read OK");
        assert!(final_message(0x5, 0x8).is_err());
    }

    #[test]
    fn action_flags() {
        assert_eq!(Action::EraseProgramVerify.flags(), 0xD);
        assert_eq!(Action::AppendVerify.flags(), 0xC);
    }

    #[test]
    fn eb_types() {
        assert_eq!(eb_type(0x0451, 0x16A2), "CC Debugger");
        assert_eq!(eb_type(0x11A0, 0xEB20), "SmartRF04EB");
    }
}
