//! The state and the logic of the main window: the two modes with their tabs, the device list,
//! the flash image history, the Change and IEEE fields, the actions, the
//! flash lock, the status field and the progress bar.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, PromptLevel, Subscription, Window,
    WindowBounds,
};

use cc_tool::InterfaceSpeed;

use crate::file_dialog;
use crate::i18n::{self, Lang, t, tf};
use crate::settings::{self, Settings};
use crate::text_input::{InputEvent, TextInput};
use crate::udev;
use crate::worker::{self, Action, Change, Device, Job, Lock, Report, SocJob};

/// "What do you want to program?"
pub const MODES: [&str; 2] = ["Program CCxxxx SoC or MSP430", "Program Evaluation Board"];

/// The tabs of the two modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Soc,
    Msp430,
    EbUsb,
    EbSerial,
    EbBootloader,
}

impl Tab {
    pub fn of(mode: usize, index: usize) -> Tab {
        match (mode, index) {
            (0, 1) => Tab::Msp430,
            (0, _) => Tab::Soc,
            (_, 1) => Tab::EbSerial,
            (_, 2) => Tab::EbBootloader,
            _ => Tab::EbUsb,
        }
    }

    /// The registry subkey of the tab.
    pub fn section(self) -> &'static str {
        match self {
            Tab::Soc => "SystemOnChip",
            Tab::Msp430 => "msp430",
            Tab::EbUsb => "EbApplicationUsb",
            Tab::EbSerial => "EbApplicationSerial",
            Tab::EbBootloader => "EbBootloader",
        }
    }
}

pub const SOC_TABS: [&str; 2] = ["System-on-Chip", "MSP430"];
pub const EB_TABS: [&str; 3] = [
    "EB Application (USB)",
    "EB application (serial)",
    "EB bootloader",
];

pub const ACTIONS: [(&str, Action); 6] = [
    ("Erase", Action::Erase),
    ("Erase and program", Action::EraseProgram),
    ("Erase, program and verify", Action::EraseProgramVerify),
    ("Append and verify", Action::AppendVerify),
    ("Verify against hex-file", Action::Verify),
    ("Read flash into hex-file", Action::Read),
];

pub const SPEEDS: [&str; 2] = ["Fast", "Slow"];
pub const BOOT_DEVICES: [&str; 2] = ["SmartRF04EB", "SmartRF05EB"];
/// The IEEE chip type combo of CC243x (the flash address of the address).
pub const IEEE_CHIP_TYPES: [(&str, usize, u32); 3] = [
    ("F-128 (adr: 0x1FFF8)", 0x1FFF8, 128),
    ("F-64 (adr: 0xFFF8)", 0xFFF8, 64),
    ("F-32 (adr: 0x7FF8)", 0x7FF8, 32),
];

/// The write protect combo by chip.
pub fn write_protect_items(chip_id: u32) -> Vec<String> {
    let list: [&'static str; 8] = match chip_id {
        0x1110 | 0x1111 | 0x2510 | 0x2511 => [
            "32 kB - All pages",
            "Upper 24 kB - pages 8-31",
            "Upper 16 kB - pages 16-31",
            "Upper 8 kB - pages 24-31",
            "Upper 4 kB - pages 28-31",
            "Upper 2 kB - pages 30-31",
            "Upper 1 kB - page 31",
            "No upper pages",
        ],
        0x2430 | 0x2431 => [
            "128 kB - All pages",
            "Upper 64 kB - pages 32-63",
            "Upper 32 kB - pages 48-63",
            "Upper 16 kB - pages 56-63",
            "Upper 8 kB - pages 60-63",
            "Upper 4 kB - pages 62-63",
            "Upper 2 kB - page 63",
            "No upper pages",
        ],
        _ => {
            return (0..8)
                .map(|i| tf("Code {} - No chip selected", &[&i]))
                .collect();
        }
    };
    list.iter().map(|s| t(s).to_string()).collect()
}

/// Chips with the page list instead of the combo (and "View Info Page"):
/// the switch tables at 0x40815c and 0x408214.
pub fn page_lock_chip(chip_id: u32) -> bool {
    matches!(
        chip_id,
        0x2530 | 0x2531 | 0x2533 | 0x2534 | 0x2540 | 0x2541 | 0x2543 | 0x2544 | 0x2545
    )
}

/// How the IEEE row looks for a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IeeeKind {
    /// No IEEE address: the Change row.
    None,
    /// CC2430/31: the chip type combo.
    Cc243x,
    /// CC253x/254x: the Location group (Primary/Secondary).
    Cc253x,
}

pub fn ieee_kind(chip_id: u32) -> IeeeKind {
    match chip_id {
        0x2430 | 0x2431 => IeeeKind::Cc243x,
        0x2530 | 0x2531 | 0x2533 | 0x2540 | 0x2541 => IeeeKind::Cc253x,
        _ => IeeeKind::None,
    }
}

/// The status field: its colour and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Normal,
    Error,
}

/// The dialogs over the main window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    InfoPage,
}

/// The text fields of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    FlashImage,
    ChangeAddress,
    ChangeBytes,
    Ieee,
    LockPages,
    IdNumber,
}

pub struct Prog {
    pub focus: FocusHandle,
    pub settings: Settings,
    pub mode: usize,
    pub soc_tab: usize,
    pub eb_tab: usize,
    pub devices: Vec<Device>,
    /// The selected device (bus, address) of the list.
    pub selected: Option<(u8, u8)>,
    pub speed: usize,
    pub serial_port: usize,
    pub boot_device: usize,
    pub recent: Vec<String>,
    pub change_on: bool,
    pub retain_ieee: bool,
    pub ieee_location: usize,
    pub ieee_chip_type: usize,
    pub action: usize,
    pub write_protect: usize,
    pub boot_block: bool,
    pub debug_lock: bool,
    pub auto_increment: bool,
    pub status: String,
    pub status_kind: StatusKind,
    pub progress: f32,
    pub busy: bool,
    pub open: Option<&'static str>,
    pub dialog: Option<Dialog>,
    pub info_page: Option<Vec<u8>>,
    pub title_drag: bool,
    /// The context menu of the IEEE field, at a window position.
    pub ieee_menu: Option<gpui::Point<gpui::Pixels>>,
    /// The udev rule was offered in this session.
    udev_asked: bool,
    /// The connected programmers that cannot be opened (no USB access).
    pub no_access_list: Vec<String>,
    /// The language menu of the title bar is open.
    pub lang_menu: bool,
    /// The main menu of the title bar (the USB access rule) is open.
    pub main_menu: bool,
    pub flash_image: Entity<TextInput>,
    pub change_address: Entity<TextInput>,
    pub change_bytes: Entity<TextInput>,
    pub ieee: Entity<TextInput>,
    pub lock_pages: Entity<TextInput>,
    pub id_number: Entity<TextInput>,
    worker: worker::Worker,
    /// The job in progress, to finish it (auto increment, info page).
    job_kind: Option<JobKind>,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Perform,
    ReadIeee,
    WriteIeee,
    InfoPage,
}

fn hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit()
}

fn hex_or_space(c: char) -> bool {
    c.is_ascii_hexdigit() || c == ' '
}

fn page_list_char(c: char) -> bool {
    c.is_ascii_digit() || c == ',' || c == '-' || c == ' '
}

/// Hex bytes separated by spaces (`12 F4 30`); pairs without spaces too.
pub fn parse_hex_bytes(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        if word.len() % 2 != 0 {
            if word.len() == 1 {
                out.push(u8::from_str_radix(word, 16).ok()?);
                continue;
            }
            return None;
        }
        for i in (0..word.len()).step_by(2) {
            out.push(u8::from_str_radix(word.get(i..i + 2)?, 16).ok()?);
        }
    }
    Some(out)
}

/// The IEEE field: eight bytes, most significant first (`%.2X %.2X ...`).
pub fn format_ieee(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Prog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = Settings::load();
        // The language of the last run, or the system's at the first one.
        i18n::set_lang(
            s.get("Main", "Language")
                .and_then(Lang::from_code)
                .unwrap_or_else(Lang::from_env),
        );
        let mode = s.int("Main", "FlashMode", 0).clamp(0, 1) as usize;
        let tab = s.int("Main", "TabSelection", 0).max(0) as usize;
        let field =
            |cx: &mut Context<Self>, text: &str, f: Option<fn(char) -> bool>, max: usize| {
                cx.new(|cx| {
                    let t = TextInput::new(text.to_string(), cx).with_max_len(max);
                    match f {
                        Some(f) => t.with_filter(f),
                        None => t,
                    }
                })
            };
        let flash_image = cx.new(|cx| TextInput::new("", cx).with_bare());
        let change_address = field(cx, "", Some(hex_digit), 5);
        let change_bytes = field(cx, "", Some(hex_or_space), 0);
        let ieee = field(cx, "", Some(hex_or_space), 23);
        let lock_pages = field(cx, "", Some(page_list_char), 0);
        let id_number = field(cx, "0000", Some(|c: char| c.is_ascii_digit()), 4);
        let mut subs = Vec::new();
        subs.push(
            cx.subscribe(&change_bytes, |this: &mut Self, _, ev: &InputEvent, cx| {
                if *ev == InputEvent::Changed {
                    this.change_bytes
                        .update(cx, |t, cx| t.set_marked(false, cx));
                    cx.notify();
                }
            }),
        );
        subs.push(cx.subscribe(
            &change_address,
            |this: &mut Self, _, ev: &InputEvent, cx| {
                if *ev == InputEvent::Changed {
                    this.change_address
                        .update(cx, |t, cx| t.set_marked(false, cx));
                }
            },
        ));
        subs.push(
            cx.subscribe(&ieee, |this: &mut Self, _, ev: &InputEvent, cx| {
                if *ev == InputEvent::Changed {
                    this.ieee.update(cx, |t, cx| t.set_marked(false, cx));
                }
            }),
        );
        let focus = cx.focus_handle();
        let mut this = Prog {
            focus: focus.clone(),
            settings: s,
            mode,
            soc_tab: if mode == 0 { tab.min(1) } else { 0 },
            eb_tab: if mode == 1 { tab.min(2) } else { 0 },
            devices: Vec::new(),
            selected: None,
            speed: 0,
            serial_port: 0,
            boot_device: 0,
            recent: Vec::new(),
            change_on: false,
            retain_ieee: false,
            ieee_location: 0,
            ieee_chip_type: 0,
            action: 2,
            write_protect: 7,
            boot_block: false,
            debug_lock: false,
            auto_increment: false,
            status: String::new(),
            status_kind: StatusKind::Normal,
            no_access_list: Vec::new(),
            progress: 0.,
            busy: false,
            open: None,
            dialog: None,
            info_page: None,
            title_drag: false,
            ieee_menu: None,
            udev_asked: false,
            lang_menu: false,
            main_menu: false,
            flash_image,
            change_address,
            change_bytes,
            ieee,
            lock_pages,
            id_number,
            worker: worker::start(),
            job_kind: None,
            _subs: subs,
        };
        this.load_tab(cx);
        this.language_texts(cx);
        window.focus(&focus, cx);
        // Light or dark like the system (the portal's colour scheme), also
        // when it changes while the program runs.
        crate::theme::set_appearance(window.appearance());
        let sub = cx.observe_window_appearance(window, |_, window, cx| {
            if crate::theme::set_appearance(window.appearance()) {
                crate::theme::read_accent();
                window.refresh();
                cx.notify();
            }
        });
        this._subs.push(sub);
        // The reports of the hardware thread.
        cx.spawn_in(window, async move |this, cx| {
            // USB access first: without a udev rule no programmer is listed.
            let _ = this.update_in(cx, |this, window, cx| this.check_udev(window, cx));
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.poll(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            if let Some(this) = weak.upgrade() {
                let bounds = window.window_bounds();
                this.update(cx, |this, cx| this.save(Some(bounds), cx));
            }
            true
        });
        this
    }

    pub fn tab(&self) -> Tab {
        Tab::of(
            self.mode,
            if self.mode == 0 {
                self.soc_tab
            } else {
                self.eb_tab
            },
        )
    }

    fn tab_index(&self) -> usize {
        if self.mode == 0 {
            self.soc_tab
        } else {
            self.eb_tab
        }
    }

    pub fn text(&self, f: Field, cx: &App) -> String {
        self.input(f).read(cx).text().to_string()
    }

    pub fn input(&self, f: Field) -> &Entity<TextInput> {
        match f {
            Field::FlashImage => &self.flash_image,
            Field::ChangeAddress => &self.change_address,
            Field::ChangeBytes => &self.change_bytes,
            Field::Ieee => &self.ieee,
            Field::LockPages => &self.lock_pages,
            Field::IdNumber => &self.id_number,
        }
    }

    fn set_text(&self, f: Field, text: &str, cx: &mut Context<Self>) {
        self.input(f)
            .update(cx, |t, cx| t.set_text(text.to_string(), cx));
    }

    // ---- settings ------------------------------------------------------

    /// Loads the values of the current tab's subkey.
    fn load_tab(&mut self, cx: &mut Context<Self>) {
        let sec = self.tab().section();
        let s = &self.settings;
        self.recent = s.recent(sec);
        let file = s.get(sec, "HexFile").unwrap_or_default().to_string();
        self.speed = s.int(sec, "InterfaceSpeed", 0).clamp(0, 1) as usize;
        self.serial_port = s.int(sec, "ComPort", 0).clamp(0, 29) as usize;
        self.boot_device = s.int(sec, "device", 0).clamp(0, 1) as usize;
        self.action = s.int(sec, "Actions", 2).clamp(0, 5) as usize;
        self.change_on = s.int(sec, "Change", 0) != 0;
        self.retain_ieee = s.int(sec, "retainIEEEAddress", 0) != 0;
        self.ieee_chip_type = s.int(sec, "IeeeChpType", 0).clamp(0, 2) as usize;
        self.ieee_location = s.int(sec, "IeeeAddressWrite", 0).clamp(0, 1) as usize;
        self.write_protect = s.int(sec, "WriteProtectSection", 7).clamp(0, 7) as usize;
        self.boot_block = s.int(sec, "WriteProtectBootBlock", 0) != 0;
        self.debug_lock = s.int(sec, "BlockDebugCommands", 0) != 0;
        self.auto_increment = s.int(sec, "AutoIncrementIdNumber", 0) != 0;
        let change_address = s.get(sec, "ChangeAddress").unwrap_or_default().to_string();
        let change_bytes = s
            .get(sec, "ChangeByteArray")
            .unwrap_or_default()
            .to_string();
        let ieee = s.get(sec, "IeeeAddress").unwrap_or_default().to_string();
        let pages = s
            .get(sec, "WriteProtectPages")
            .unwrap_or_default()
            .to_string();
        let id = format!("{:04}", s.int(sec, "IdNumber", 0).clamp(0, 9999));
        self.set_text(Field::FlashImage, &file, cx);
        self.set_text(Field::ChangeAddress, &change_address, cx);
        self.set_text(Field::ChangeBytes, &change_bytes, cx);
        self.set_text(Field::Ieee, &ieee, cx);
        self.set_text(Field::LockPages, &pages, cx);
        self.set_text(Field::IdNumber, &id, cx);
        self.sync_enabled(cx);
    }

    /// Keeps the values of the current tab in its subkey.
    fn store_tab(&mut self, cx: &App) {
        let sec = self.tab().section();
        let file = self.text(Field::FlashImage, cx);
        let change_address = self.text(Field::ChangeAddress, cx);
        let change_bytes = self.text(Field::ChangeBytes, cx);
        let ieee = self.text(Field::Ieee, cx);
        let pages = self.text(Field::LockPages, cx);
        let id: i64 = self.text(Field::IdNumber, cx).parse().unwrap_or(0);
        let s = &mut self.settings;
        s.set(sec, "HexFile", &file);
        s.set_recent(sec, &self.recent);
        s.set(sec, "InterfaceSpeed", self.speed);
        s.set(sec, "ComPort", self.serial_port);
        s.set(sec, "device", self.boot_device);
        s.set(sec, "Actions", self.action);
        s.set(sec, "Change", u8::from(self.change_on));
        s.set(sec, "ChangeAddress", change_address);
        s.set(sec, "ChangeByteArray", change_bytes);
        s.set(sec, "retainIEEEAddress", u8::from(self.retain_ieee));
        s.set(sec, "IeeeAddress", ieee);
        s.set(sec, "IeeeChpType", self.ieee_chip_type);
        s.set(sec, "IeeeAddressWrite", self.ieee_location);
        s.set(sec, "WriteProtectSection", self.write_protect);
        s.set(sec, "WriteProtectPages", pages);
        s.set(sec, "WriteProtectBootBlock", u8::from(self.boot_block));
        s.set(sec, "BlockDebugCommands", u8::from(self.debug_lock));
        s.set(sec, "IdNumber", id);
        s.set(sec, "AutoIncrementIdNumber", u8::from(self.auto_increment));
    }

    pub fn save(&mut self, bounds: Option<WindowBounds>, cx: &App) {
        self.store_tab(cx);
        self.settings.set("Main", "FlashMode", self.mode);
        self.settings.set("Main", "TabSelection", self.tab_index());
        if let Some(WindowBounds::Windowed(b)) = bounds {
            self.settings
                .set("Main", "WindowWidth", f32::from(b.size.width).round());
            self.settings
                .set("Main", "WindowHeight", f32::from(b.size.height).round());
        }
        self.settings.save();
    }

    // ---- mode, tab -----------------------------------------------------

    pub fn set_mode(&mut self, mode: usize, cx: &mut Context<Self>) {
        if mode == self.mode {
            return;
        }
        self.store_tab(cx);
        self.mode = mode;
        self.selected = None;
        self.select_first();
        self.clear_status();
        self.load_tab(cx);
        cx.notify();
    }

    /// The first board of the list is selected when none is.
    fn select_first(&mut self) {
        if self.selected_device().is_none() {
            self.selected = self.listed().first().map(|d| (d.bus, d.address));
        }
    }

    pub fn set_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == self.tab_index() {
            return;
        }
        self.store_tab(cx);
        if self.mode == 0 {
            self.soc_tab = index;
        } else {
            self.eb_tab = index;
        }
        self.selected = None;
        self.select_first();
        self.clear_status();
        self.load_tab(cx);
        cx.notify();
    }

    fn clear_status(&mut self) {
        self.status.clear();
        self.status_kind = StatusKind::Normal;
        self.progress = 0.;
    }

    // ---- devices -------------------------------------------------------

    /// The rows of the device list of the current tab: on the
    /// System-on-Chip tab the boards with a chip.
    pub fn listed(&self) -> Vec<&Device> {
        match self.tab() {
            Tab::Soc => self.devices.iter().filter(|d| d.has_chip()).collect(),
            Tab::EbUsb | Tab::EbBootloader => self.devices.iter().collect(),
            Tab::Msp430 | Tab::EbSerial => Vec::new(),
        }
    }

    pub fn selected_device(&self) -> Option<&Device> {
        let (b, a) = self.selected?;
        self.listed()
            .into_iter()
            .find(|d| d.bus == b && d.address == a)
    }

    pub fn chip_id(&self) -> u32 {
        self.selected_device().map(|d| d.chip_id).unwrap_or(0)
    }

    pub fn select_device(&mut self, d: (u8, u8), cx: &mut Context<Self>) {
        self.selected = Some(d);
        self.open = None;
        self.sync_enabled(cx);
        cx.notify();
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Ok(r) = self.worker.reports.try_recv() {
            changed = true;
            match r {
                Report::Devices(list) => {
                    self.devices = list;
                    // A NoAccess report follows when some are denied.
                    self.no_access_list.clear();
                    self.select_first();
                    self.sync_enabled(cx);
                }
                Report::Status(text, error) => {
                    self.status = text;
                    self.status_kind = if error {
                        StatusKind::Error
                    } else {
                        StatusKind::Normal
                    };
                }
                Report::Progress(p) => self.progress = p,
                Report::Ieee(bytes) => self.set_text(Field::Ieee, &format_ieee(&bytes), cx),
                Report::InfoPage(page) => self.info_page = Some(page),
                Report::NoAccess(devices) => self.no_access(devices, window, cx),
                Report::Done => self.finish_job(cx),
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn finish_job(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        let kind = self.job_kind.take();
        if kind == Some(JobKind::Perform)
            && self.status_kind == StatusKind::Normal
            && self.auto_increment
            && matches!(self.tab(), Tab::EbBootloader | Tab::EbSerial)
        {
            let id: u32 = self.text(Field::IdNumber, cx).parse().unwrap_or(0);
            self.set_text(Field::IdNumber, &format!("{:04}", (id + 1) % 10000), cx);
        }
        self.store_tab(cx);
        self.settings.save();
    }

    /// The change of fields that depend on the chip.
    fn sync_enabled(&mut self, cx: &mut Context<Self>) {
        let change_on = self.change_on;
        self.change_address
            .update(cx, |t, cx| t.set_disabled(!change_on, cx));
        self.change_bytes
            .update(cx, |t, cx| t.set_disabled(!change_on, cx));
        let read_only = self.tab() == Tab::Soc && self.action == 5;
        let _ = read_only;
    }

    pub fn set_change(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change_on = on;
        if !on {
            self.change_address
                .update(cx, |t, cx| t.set_marked(false, cx));
            self.change_bytes
                .update(cx, |t, cx| t.set_marked(false, cx));
        }
        self.sync_enabled(cx);
        cx.notify();
    }

    /// The byte count of the Change field.
    pub fn change_count(&self, cx: &App) -> usize {
        parse_hex_bytes(&self.text(Field::ChangeBytes, cx))
            .map(|b| b.len())
            .unwrap_or(0)
    }

    /// Which actions the tab allows (E-006, E-007: the EB tabs cannot
    /// erase only, append or read).
    pub fn action_enabled(&self, index: usize) -> bool {
        match self.tab() {
            Tab::Soc => true,
            Tab::Msp430 => index <= 2,
            Tab::EbUsb | Tab::EbSerial | Tab::EbBootloader => matches!(index, 1 | 2 | 4),
        }
    }

    // ---- flash image ---------------------------------------------------

    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = file_dialog::Parent::of(window);
        let current = self.text(Field::FlashImage, cx);
        let folder = Path::new(&current)
            .parent()
            .filter(|d| d.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        cx.spawn_in(window, async move |this, cx| {
            let result = file_dialog::pick(parent, t("Open"), t("Open"), false, folder.as_deref()).await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Some(path)) => {
                    this.set_text(Field::FlashImage, &path.to_string_lossy(), cx);
                    cx.notify();
                }
                Ok(None) => {}
                Err(e) => {
                    let text = tf(
                        "The file dialog could not be opened: {}\n\nThe file name can be typed into the \"Flash image\" field.",
                        &[&e],
                    );
                    drop(window.prompt(PromptLevel::Critical, &text, None, &[t("OK")], cx));
                }
            });
        })
        .detach();
    }

    pub fn pick_recent(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(f) = self.recent.get(index).cloned() {
            self.set_text(Field::FlashImage, &f, cx);
        }
        self.open = None;
        cx.notify();
    }

    fn remember_file(&mut self, file: &str) {
        settings::push_recent(&mut self.recent, file);
    }

    // ---- actions -------------------------------------------------------

    fn error(&mut self, text: &str) {
        self.status = text.to_string();
        self.status_kind = StatusKind::Error;
    }

    fn speed(&self) -> InterfaceSpeed {
        if self.speed == 0 {
            InterfaceSpeed::Fast
        } else {
            InterfaceSpeed::Slow
        }
    }

    fn send(&mut self, job: Job, kind: JobKind) {
        self.busy = true;
        self.job_kind = Some(kind);
        self.progress = 0.;
        let _ = self.worker.jobs.send(job);
    }

    /// The Change field, `Err` when its values are wrong (they are marked).
    fn change(&mut self, cx: &mut Context<Self>) -> Result<Option<Change>, ()> {
        if !self.change_on || ieee_kind(self.chip_id()) != IeeeKind::None {
            return Ok(None);
        }
        let address = usize::from_str_radix(self.text(Field::ChangeAddress, cx).trim(), 16).ok();
        let bytes = parse_hex_bytes(&self.text(Field::ChangeBytes, cx)).filter(|b| !b.is_empty());
        self.change_address
            .update(cx, |t, cx| t.set_marked(address.is_none(), cx));
        self.change_bytes
            .update(cx, |t, cx| t.set_marked(bytes.is_none(), cx));
        match (address, bytes) {
            (Some(address), Some(bytes)) => Ok(Some(Change { address, bytes })),
            _ => Err(()),
        }
    }

    /// "Perform actions".
    pub fn perform(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.open = None;
        self.clear_status();
        let tab = self.tab();
        // The serial back ends (the EB application over a
        // COM port, the SmartRF04EB bootloader through the Silicon Labs
        // EC2 adapter) are not in cc-tool.
        if tab == Tab::EbSerial || (tab == Tab::EbBootloader && self.boot_device == 0) {
            self.error(&tf(
                "COM{} : serial programming is not supported by the cc-tool back end",
                &[&(self.serial_port + 1)],
            ));
            cx.notify();
            return;
        }
        let Some(device) = self.selected_device().cloned() else {
            self.error(t("No device selected"));
            cx.notify();
            return;
        };
        if tab == Tab::EbUsb {
            // The EB application is programmed through the board's own USB
            // bootloader, which cc-tool does not speak.
            self.error(&tf(
                "Programming of the {} application over USB is not supported",
                &[&device.eb_type],
            ));
            cx.notify();
            let _ = window;
            return;
        }
        let action = ACTIONS[self.action].1;
        let file = self.text(Field::FlashImage, cx).trim().to_string();
        if action != Action::Erase && file.is_empty() {
            self.error(t("Could not open HEX file"));
            cx.notify();
            return;
        }
        let change = match self.change(cx) {
            Ok(c) => c,
            Err(()) => {
                self.error(t("Change parameters are wrong (see marked fields)"));
                cx.notify();
                return;
            }
        };
        if action != Action::Erase {
            self.remember_file(&file);
        }
        let job = SocJob {
            device,
            speed: self.speed(),
            action,
            file: PathBuf::from(&file),
            change,
            retain_ieee: self.retain_ieee && ieee_kind(self.chip_id()) != IeeeKind::None,
            ieee_location: self.ieee_location,
            lock: Lock {
                code: self.write_protect as u8,
                pages: if page_lock_chip(self.chip_id()) {
                    self.text(Field::LockPages, cx)
                } else {
                    String::new()
                },
                boot_block: self.boot_block && !page_lock_chip(self.chip_id()),
                debug: self.debug_lock,
            },
        };
        self.send(Job::Soc(job), JobKind::Perform);
        cx.notify();
    }

    pub fn read_ieee(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.clear_status();
        let Some(device) = self.selected_device().cloned() else {
            self.error(t("No device selected"));
            cx.notify();
            return;
        };
        let kind = ieee_kind(device.chip_id);
        let address = (kind == IeeeKind::Cc243x).then(|| IEEE_CHIP_TYPES[self.ieee_chip_type].1);
        self.send(
            Job::ReadIeee {
                device,
                speed: self.speed(),
                location: self.ieee_location,
                address,
            },
            JobKind::ReadIeee,
        );
        cx.notify();
    }

    pub fn write_ieee(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.clear_status();
        let Some(device) = self.selected_device().cloned() else {
            self.error(t("No device selected"));
            cx.notify();
            return;
        };
        let mac = parse_hex_bytes(&self.text(Field::Ieee, cx)).filter(|m| m.len() == 8);
        let Some(mac) = mac else {
            self.ieee.update(cx, |t, cx| t.set_marked(true, cx));
            self.error(t("IEEE MAC address update failed"));
            cx.notify();
            return;
        };
        let kind = ieee_kind(device.chip_id);
        let flash_kb = (kind == IeeeKind::Cc243x).then(|| IEEE_CHIP_TYPES[self.ieee_chip_type].2);
        self.send(
            Job::WriteIeee {
                device,
                speed: self.speed(),
                location: self.ieee_location,
                flash_kb,
                mac,
            },
            JobKind::WriteIeee,
        );
        cx.notify();
    }

    pub fn open_info_page(&mut self, cx: &mut Context<Self>) {
        self.dialog = Some(Dialog::InfoPage);
        self.info_page = None;
        cx.notify();
    }

    pub fn read_info_page(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(device) = self.selected_device().cloned() else {
            self.error(t("No device selected"));
            cx.notify();
            return;
        };
        self.send(
            Job::ReadInfoPage {
                device,
                speed: self.speed(),
            },
            JobKind::InfoPage,
        );
        cx.notify();
    }

    /// The Information Page "Write": asks before clearing
    /// bit 0; writing the page is not in the cc-tool back end.
    pub fn write_info_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.info_page.clone() else {
            return;
        };
        let not_supported =
            t("Writing the Information Page is not supported by the cc-tool programmer back end.");
        if page.first().is_some_and(|b| b & 1 == 0) {
            let rx = window.prompt(
                PromptLevel::Warning,
                t("Are you sure you want to disable erase or write to the Information Page?\nWhen this bit (bit 0) is cleared, it will be impossible to change the Information Page after next reset."),
                None,
                &[t("Yes"), t("No")],
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if rx.await == Ok(0) {
                    let _ = this.update_in(cx, |_, window, cx| {
                        drop(window.prompt(PromptLevel::Info, not_supported, None, &[t("OK")], cx));
                    });
                }
            })
            .detach();
        } else {
            drop(window.prompt(PromptLevel::Info, not_supported, None, &[t("OK")], cx));
        }
    }

    // ---- language --------------------------------------------------------

    /// Switches the language of the interface and keeps it for the next run.
    pub fn set_language(&mut self, lang: Lang, cx: &mut Context<Self>) {
        i18n::set_lang(lang);
        self.settings.set("Main", "Language", lang.code());
        self.settings.save();
        self.lang_menu = false;
        self.open = None;
        self.language_texts(cx);
        cx.notify();
    }

    /// The texts the fields keep themselves: the example of the page list.
    fn language_texts(&mut self, cx: &mut Context<Self>) {
        let example = t("e.g. 0-3, 120-126");
        self.lock_pages
            .update(cx, |f, cx| f.set_placeholder(example, cx));
    }

    // ---- USB access (udev) ---------------------------------------------

    /// At start: offers the udev rule when no rule gives access to one of
    /// the programmers.
    fn check_udev(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if udev::is_root() {
            return;
        }
        let missing: Vec<String> = udev::uncovered().into_iter().map(udev::describe).collect();
        if !missing.is_empty() {
            self.offer_udev(
                t("No udev rule gives this user access to:"),
                &missing,
                window,
                cx,
            );
        }
    }

    /// Connected programmers that cannot be opened: offers the rule once,
    /// later only says so in the status field.
    fn no_access(&mut self, devices: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.no_access_list = devices.clone();
        if self.busy {
            return;
        }
        if self.udev_asked {
            self.status = tf(
                "No USB access to {} (udev rule missing)",
                &[&devices.join(", ")],
            );
            self.status_kind = StatusKind::Error;
        } else {
            self.offer_udev(
                t("These programmers are connected but cannot be opened:"),
                &devices,
                window,
                cx,
            );
        }
    }

    fn offer_udev(
        &mut self,
        intro: &str,
        devices: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.udev_asked = true;
        let list: String = devices.iter().map(|d| format!("\n    • {d}")).collect();
        let detail = tf(
            "{}\n\nWithout it a connected programmer is not listed. Install the rule {}? The system asks for the administrator password.",
            &[&format!("{intro}{list}"), &udev::RULE_FILE],
        );
        let rx = window.prompt(
            PromptLevel::Warning,
            t("USB access to the programmers is not set up"),
            Some(&detail),
            &[t("Install"), t("Not now")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if rx.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| this.install_udev(window, cx));
            }
        })
        .detach();
    }

    /// Installs the rule through pkexec (in the background: it waits for
    /// the password) and lists the programmers again.
    pub fn install_udev(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.udev_asked = true;
        self.main_menu = false;
        self.status = t("Installing the udev rule...").into();
        self.status_kind = StatusKind::Normal;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { udev::install() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.status = t("The udev rule is installed").into();
                        this.status_kind = StatusKind::Normal;
                        let _ = this.worker.jobs.send(Job::Rescan);
                        drop(window.prompt(
                            PromptLevel::Info,
                            t("USB access to the programmers is set up"),
                            Some(&tf(
                                "The rule {} is installed. If a programmer is still not listed, plug it in again.",
                                &[&udev::RULE_FILE],
                            )),
                            &[t("OK")],
                            cx,
                        ));
                    }
                    Err(e) => this.root_failed(
                        e,
                        t("The udev rule was not installed"),
                        "The udev rule could not be installed:\n{}",
                        "Install it in a terminal with these commands:\n\n{}",
                        udev::manual_commands(),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks, then removes the rule through pkexec and lists the
    /// programmers again.
    pub fn remove_udev(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.main_menu = false;
        let rx = window.prompt(
            PromptLevel::Warning,
            t("Remove the USB access rule?"),
            Some(&tf(
                "The file {} will be deleted. Then the programmers can only be opened by root. The system asks for the administrator password.",
                &[&udev::installed_file().unwrap_or(udev::RULE_FILE)],
            )),
            &[t("Remove"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if rx.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                // Removed on purpose: no offer to install it again.
                this.udev_asked = true;
                this.status = t("Removing the udev rule...").into();
                this.status_kind = StatusKind::Normal;
                cx.notify();
            });
            let result = cx
                .background_executor()
                .spawn(async { udev::remove() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.status = t("The udev rule is removed").into();
                        this.status_kind = StatusKind::Normal;
                        let _ = this.worker.jobs.send(Job::Rescan);
                    }
                    Err(e) => this.root_failed(
                        e,
                        t("The udev rule was not removed"),
                        "The udev rule could not be removed:\n{}",
                        "Remove it in a terminal with these commands:\n\n{}",
                        udev::manual_remove_commands(),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A failed pkexec run: the status, and unless the user cancelled, a
    /// message with the error and the commands to run by hand (the `{}`
    /// of `message` and of `how`), which the user can copy.
    #[allow(clippy::too_many_arguments)]
    fn root_failed(
        &mut self,
        error: udev::RootError,
        status: &str,
        message: &'static str,
        how: &'static str,
        commands: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = status.into();
        let e = match error {
            udev::RootError::Cancelled => {
                self.status_kind = StatusKind::Normal;
                return;
            }
            udev::RootError::Unavailable(e) | udev::RootError::Failed(e) => e,
        };
        self.status_kind = StatusKind::Error;
        let rx = window.prompt(
            PromptLevel::Critical,
            &tf(message, &[&e]),
            Some(&tf(how, &[&commands])),
            &[t("Copy commands"), t("OK")],
            cx,
        );
        cx.spawn_in(window, async move |_, cx| {
            if rx.await == Ok(0) {
                let _ = cx.update(|_, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(commands))
                });
            }
        })
        .detach();
    }

    pub fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(Some(window.window_bounds()), cx);
        cx.quit();
    }
}

impl Focusable for Prog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The saved size of the window.
pub fn saved_size() -> Option<(f32, f32)> {
    let s = Settings::load();
    let w = s.get("Main", "WindowWidth")?.parse().ok()?;
    let h = s.get("Main", "WindowHeight")?.parse().ok()?;
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_bytes() {
        assert_eq!(parse_hex_bytes("12 F4 30"), Some(vec![0x12, 0xF4, 0x30]));
        assert_eq!(parse_hex_bytes("12F430"), Some(vec![0x12, 0xF4, 0x30]));
        assert_eq!(parse_hex_bytes("1 2"), Some(vec![1, 2]));
        assert_eq!(parse_hex_bytes("123"), None);
        assert_eq!(parse_hex_bytes(""), Some(vec![]));
    }

    #[test]
    fn ieee_text() {
        assert_eq!(
            format_ieee(&[0x00, 0x12, 0x4B, 0, 1, 0x14, 0x38, 0xC3]),
            "00 12 4B 00 01 14 38 C3"
        );
    }

    #[test]
    fn lock_lists() {
        assert_eq!(write_protect_items(0x2510)[0], "32 kB - All pages");
        assert_eq!(write_protect_items(0x2430)[7], "No upper pages");
        assert_eq!(write_protect_items(0)[7], "Code 7 - No chip selected");
        assert!(page_lock_chip(0x2530));
        assert!(!page_lock_chip(0x2510));
    }

    #[test]
    fn tabs() {
        assert_eq!(Tab::of(0, 0).section(), "SystemOnChip");
        assert_eq!(Tab::of(1, 2).section(), "EbBootloader");
    }
}
