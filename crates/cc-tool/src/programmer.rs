//! The programmer (`programmer/cc_programmer.cpp` of cc-tool): opens the
//! CC Debugger or evaluation board, reads its state and the ID of the
//! connected chip, and runs the chip operations.

use std::time::{Duration, Instant};

use crate::data::DataSectionStore;
use crate::driver::{Driver, Io, UNITS};
use crate::progress::{OnProgress, ProgressWatcher};
use crate::unit::*;
use crate::usb::{LIBUSB_ENDPOINT_OUT, LIBUSB_REQUEST_TYPE_VENDOR, UsbDevice};
use crate::{Error, Result, log_info};

const DEFAULT_TIMEOUT_MS: u64 = 3000;
const MAX_ERASE_TIME: Duration = Duration::from_millis(8000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Ti,
    /// The SmartRF04EB clone (11A0:EB20).
    Chipcon,
}

/// A supported programmer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsbDeviceId {
    pub vendor_id: u16,
    pub product_id: u16,
    pub endpoint_in: u8,
    pub endpoint_out: u8,
    pub description: &'static str,
    pub protocol: Protocol,
}

pub const SUPPORTED_DEVICES: &[UsbDeviceId] = &[
    UsbDeviceId {
        vendor_id: 0x0451,
        product_id: 0x16A2,
        endpoint_in: 0x84,
        endpoint_out: 0x04,
        description: "CC Debugger",
        protocol: Protocol::Ti,
    },
    UsbDeviceId {
        vendor_id: 0x11A0,
        product_id: 0xDB20,
        endpoint_in: 0x84,
        endpoint_out: 0x04,
        description: "SmartRF04 Evaluation Board",
        protocol: Protocol::Ti,
    },
    UsbDeviceId {
        vendor_id: 0x11A0,
        product_id: 0xEB20,
        endpoint_in: 0x82,
        endpoint_out: 0x02,
        description: "SmartRF04 Evaluation Board (Chinese)",
        protocol: Protocol::Chipcon,
    },
    UsbDeviceId {
        vendor_id: 0x0451,
        product_id: 0x16A0,
        endpoint_in: 0x84,
        endpoint_out: 0x04,
        description: "SmartRF05 Evaluation Board",
        protocol: Protocol::Ti,
    },
];

/// The programmer as reported by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgrammerInfo {
    pub name: String,
    /// Four hex digits (the `bcdDevice` of the descriptor).
    pub debugger_id: String,
    pub fw_version: u16,
    pub fw_revision: u16,
    pub usb_device: UsbDeviceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenResult {
    Ok,
    NotFound,
    NotSupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceSpeed {
    Slow,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyMethod {
    ByCrc,
    ByRead,
}

fn not_supported() -> Error {
    Error::new("Target not supported")
}

pub struct CcProgrammer {
    io: Io,
    info: Option<ProgrammerInfo>,
    unit_info: UnitInfo,
    driver: Option<Driver>,
}

impl Default for CcProgrammer {
    fn default() -> Self {
        Self::new()
    }
}

impl CcProgrammer {
    pub fn new() -> Self {
        let mut usb = UsbDevice::new();
        usb.set_transfer_timeout(DEFAULT_TIMEOUT_MS);
        CcProgrammer {
            io: Io {
                usb,
                pw: ProgressWatcher::default(),
                ep_in: 0,
                ep_out: 0,
            },
            info: None,
            unit_info: UnitInfo::default(),
            driver: None,
        }
    }

    pub fn supported_unit_names() -> Vec<&'static str> {
        UNITS.iter().map(|u| u.1).collect()
    }

    fn driver(&self) -> Result<&Driver> {
        self.driver.as_ref().ok_or_else(not_supported)
    }

    fn driver_mut(&mut self) -> Result<&mut Driver> {
        self.driver.as_mut().ok_or_else(not_supported)
    }

    /// Opens the first supported programmer.
    pub fn open(&mut self) -> Result<OpenResult> {
        for id in SUPPORTED_DEVICES {
            if self.io.usb.open_by_vid_pid(id.vendor_id, id.product_id)? {
                self.init_device(*id)?;
                return Ok(OpenResult::Ok);
            }
        }
        Ok(OpenResult::NotFound)
    }

    /// Opens the programmer at a bus address.
    pub fn open_at(&mut self, bus: u8, address: u8) -> Result<OpenResult> {
        if !self.io.usb.open_by_address(bus, address)? {
            return Ok(OpenResult::NotFound);
        }
        let d = self.io.usb.device_descriptor()?;
        match SUPPORTED_DEVICES
            .iter()
            .find(|i| i.vendor_id == d.vendor_id && i.product_id == d.product_id)
        {
            Some(id) => {
                self.init_device(*id)?;
                Ok(OpenResult::Ok)
            }
            None => Ok(OpenResult::NotSupported),
        }
    }

    pub fn opened(&self) -> bool {
        self.io.usb.opened()
    }

    pub fn close(&mut self) {
        self.io.usb.close();
    }

    fn init_device(&mut self, id: UsbDeviceId) -> Result<()> {
        if id.protocol == Protocol::Chipcon {
            self.io.usb.reset_device()?;
        }
        self.io.usb.set_configuration(1)?;
        self.io.usb.claim_interface(0)?;
        self.request_device_info(id)
    }

    fn request_device_info(&mut self, id: UsbDeviceId) -> Result<()> {
        let d = self.io.usb.device_descriptor()?;
        let debugger_id = format!("{:02X}{:02X}", d.bcd_device >> 8, d.bcd_device & 0xFF);
        let name = if d.product_index > 0 {
            self.io.usb.string_descriptor_ascii(d.product_index)?
        } else {
            id.description.to_string()
        };
        log_info!("programmer, request device state");
        let mut state = [0u8; 8];
        self.io
            .usb
            .control_read(LIBUSB_REQUEST_TYPE_VENDOR, 0xC0, 0, 0, &mut state)?;
        let info = ProgrammerInfo {
            name,
            debugger_id,
            fw_version: u16::from(state[2]) | (u16::from(state[3]) << 8),
            fw_revision: u16::from(state[4]) | (u16::from(state[5]) << 8),
            usb_device: id,
        };
        self.unit_info = UnitInfo {
            id: u32::from(state[0]) | (u32::from(state[1]) << 8),
            ..Default::default()
        };
        self.driver = None;
        if let Some(&(_, name, family)) = UNITS.iter().find(|u| u.0 == self.unit_info.id) {
            self.unit_info.name = name.to_string();
            self.driver = Some(Driver::new(family));
        } else if self.unit_info.id > 0 {
            self.unit_info.name = format!("CC{:02X}{:02X}", state[1], state[0]);
        }
        self.io.ep_in = id.endpoint_in;
        self.io.ep_out = id.endpoint_out;
        log_info!(
            "device, name: {}, ID: {}, version: {:04X}h, revision: {:04X}h",
            info.name,
            info.debugger_id,
            info.fw_version,
            info.fw_revision
        );
        self.info = Some(info);
        Ok(())
    }

    pub fn programmer_info(&self) -> Option<&ProgrammerInfo> {
        self.info.as_ref()
    }

    /// The chip name (empty without chip) and whether it is supported.
    pub fn unit_status(&self) -> (String, bool) {
        (self.unit_info.name.clone(), self.driver.is_some())
    }

    /// The chip ID the programmer reported (0 without chip).
    pub fn unit_id(&self) -> u32 {
        self.unit_info.id
    }

    pub fn unit_info(&self) -> &UnitInfo {
        &self.unit_info
    }

    pub fn set_debug_interface_speed(&mut self, speed: InterfaceSpeed) -> Result<bool> {
        log_info!("programmer, set debug interface speed {:?}", speed);
        let Some(info) = &self.info else {
            return Ok(false);
        };
        // The Chinese SmartRF04 clone does not implement this request.
        if info.usb_device.protocol == Protocol::Chipcon {
            log_info!("programmer, debug interface speed is fixed by programmer");
            return Ok(true);
        }
        let value = if speed == InterfaceSpeed::Fast { 0 } else { 1 };
        self.io
            .usb
            .control_write(LIBUSB_REQUEST_TYPE_VENDOR, 0xCF, value, 0, &[])?;
        Ok(true)
    }

    pub fn unit_set_flash_size(&mut self, flash_size: u32) -> Result<bool> {
        let ok = self.driver_mut()?.set_flash_size(flash_size);
        if ok {
            self.unit_info.flash_size = flash_size;
        }
        Ok(ok)
    }

    fn enter_debug_mode(&mut self) -> Result<()> {
        log_info!("programmer, enter debug mode");
        self.io.usb.control_write(
            LIBUSB_REQUEST_TYPE_VENDOR | LIBUSB_ENDPOINT_OUT,
            0xC5,
            0,
            0,
            &[],
        )?;
        let info = self
            .info
            .as_ref()
            .ok_or_else(|| Error::new("programmer not opened"))?;
        let size = if info.usb_device.protocol == Protocol::Ti {
            0x30
        } else {
            0x20
        };
        let mut command = vec![b' '; size];
        let name = self.unit_info.name.as_bytes();
        command[..name.len().min(0x10)].copy_from_slice(&name[..name.len().min(0x10)]);
        command[0x10..0x14].copy_from_slice(b"DID:");
        let did = info.debugger_id.as_bytes();
        let n = did.len().min(size - 0x15);
        command[0x15..0x15 + n].copy_from_slice(&did[..n]);
        self.io.usb.control_write(
            LIBUSB_REQUEST_TYPE_VENDOR | LIBUSB_ENDPOINT_OUT,
            0xC8,
            1,
            0,
            &command,
        )
    }

    /// Enters debug mode and identifies the chip. True when the chip
    /// answers (a locked chip answers without its details).
    pub fn unit_connect(&mut self) -> Result<bool> {
        log_info!("programmer, connect target");
        self.enter_debug_mode()?;
        let driver = self.driver.as_ref().ok_or_else(not_supported)?;
        driver.reset(&mut self.io, true)?;
        let status = driver.read_debug_status(&mut self.io)?;
        if status & DEBUG_STATUS_DEBUG_LOCKED != 0 {
            log_info!("programmer, target is locked");
            return Ok(true);
        }
        if status & DEBUG_STATUS_CPU_HALTED == 0 {
            log_info!("programmer, halt failed");
            return Ok(false);
        }
        driver.write_debug_config(
            &mut self.io,
            DEBUG_CONFIG_TIMER_SUSPEND | DEBUG_CONFIG_SOFT_POWER_MODE,
        )?;
        let mut unit = self.unit_info.clone();
        let driver = self.driver.as_mut().ok_or_else(not_supported)?;
        driver.find_unit_info(&mut self.io, &mut unit)?;
        log_info!(
            "target, name: {}, chip ID: {:02X}h, rev. {:02X}h, flash: {}, ram: {}, flags: {:02X}h",
            unit.name,
            unit.internal_id,
            unit.revision,
            unit.flash_size,
            unit.ram_size,
            unit.flags
        );
        self.unit_info = unit;
        Ok(true)
    }

    pub fn unit_close(&mut self) -> Result<()> {
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.reset(&mut self.io, false)
    }

    pub fn unit_reset(&mut self) -> Result<()> {
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.reset(&mut self.io, false)
    }

    pub fn unit_locked(&mut self) -> Result<bool> {
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        Ok(d.read_debug_status(&mut self.io)? & DEBUG_STATUS_DEBUG_LOCKED != 0)
    }

    /// Mass erase; false on timeout.
    pub fn unit_erase(&mut self) -> Result<bool> {
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.erase(&mut self.io)?;
        let start = Instant::now();
        loop {
            if d.erase_check_completed(&mut self.io)? {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(500));
            if start.elapsed() > MAX_ERASE_TIME {
                return Ok(false);
            }
        }
    }

    pub fn unit_read_info_page(&mut self) -> Result<Vec<u8>> {
        self.io.pw.enable(false);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.read_info_page(&mut self.io)
    }

    pub fn unit_mac_address_read(&mut self, index: usize) -> Result<Vec<u8>> {
        self.io.pw.enable(false);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.mac_address_read(&mut self.io, index)
    }

    pub fn unit_config_write(&mut self, mac: &[u8], lock: &[u8]) -> Result<bool> {
        self.io.pw.enable(false);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.config_write(&mut self.io, mac, lock)
    }

    pub fn flash_image_embed_mac_address(
        &self,
        store: &mut DataSectionStore,
        mac: &[u8],
    ) -> Result<bool> {
        Ok(self.driver()?.flash_image_embed_mac_address(store, mac))
    }

    pub fn flash_image_embed_lock_data(
        &self,
        store: &mut DataSectionStore,
        lock: &[u8],
    ) -> Result<bool> {
        Ok(self.driver()?.flash_image_embed_lock_data(store, lock))
    }

    pub fn unit_lock_data_size(&self) -> Result<usize> {
        Ok(self.driver()?.lock_data_size())
    }

    pub fn unit_convert_lock_data(&self, qualifiers: &[String]) -> Result<Vec<u8>> {
        self.driver()?.convert_lock_data(qualifiers)
    }

    /// Reads the whole flash.
    pub fn unit_flash_read(&mut self) -> Result<Vec<u8>> {
        let size = self.unit_info.actual_flash_size();
        self.unit_flash_read_block(0, size, true)
    }

    /// Reads a block of the flash.
    pub fn unit_flash_read_block(
        &mut self,
        offset: usize,
        size: usize,
        progress: bool,
    ) -> Result<Vec<u8>> {
        self.io.pw.enable(progress);
        self.io.pw.read_start(size);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.flash_read_start(&mut self.io)?;
        let mut data = Vec::with_capacity(size);
        d.flash_read_block(&mut self.io, offset, size, &mut data)?;
        d.flash_read_end(&mut self.io)?;
        self.io.pw.read_finish();
        Ok(data)
    }

    pub fn unit_flash_verify(
        &mut self,
        store: &DataSectionStore,
        method: VerifyMethod,
    ) -> Result<bool> {
        log_info!("programmer, verify flash, {:?}", method);
        self.io.pw.enable(true);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        match method {
            VerifyMethod::ByCrc => d.flash_verify_by_crc(&mut self.io, store),
            VerifyMethod::ByRead => d.flash_verify_by_read(&mut self.io, store),
        }
    }

    pub fn unit_flash_write(&mut self, store: &DataSectionStore) -> Result<()> {
        self.io.pw.enable(true);
        let d = self.driver.as_ref().ok_or_else(not_supported)?;
        d.flash_write(&mut self.io, store)
    }

    pub fn do_on_flash_read_progress(&mut self, f: OnProgress) {
        self.io.pw.do_on_read_progress(f);
    }

    pub fn do_on_flash_write_progress(&mut self, f: OnProgress) {
        self.io.pw.do_on_write_progress(f);
    }
}
