//! The chip drivers (`programmer/cc_unit_driver.cpp`, `cc_253x_254x.cpp`,
//! `cc_251x_111x.cpp`, `cc_243x.cpp` of cc-tool): debug commands over the
//! programmer's bulk endpoints, flash access through the chip's DMA and
//! flash controller.
//!
//! Two defects of cc-tool are not carried over: a flash read crossing a
//! 32 KB bank boundary kept reading in the old bank, and writing the MAC
//! address of a CC243x erased page 0 instead of the last page.

use std::time::{Duration, Instant};

use crate::data::{DataSection, DataSectionStore};
use crate::progress::ProgressWatcher;
use crate::unit::*;
use crate::usb::{LIBUSB_ENDPOINT_OUT, LIBUSB_REQUEST_TYPE_VENDOR, UsbDevice, binary_to_hex};
use crate::{Error, Result, crc16, log_info};

pub const FLASH_EMPTY_BYTE: u8 = 0xFF;
const XDATA_READ_CHUNK_SIZE: usize = 128;
const FLASH_READ_CHUNK_SIZE: usize = 128;
const FLASH_BANK_SIZE: usize = 32 * 1024;
const FCTL_BUSY: u8 = 0x80;
const FCTL_ABORT: u8 = 0x20;
const FCTL_ERASE: u8 = 0x01;
/// How long a poll of a chip register may take before giving up.
const POLL_TIMEOUT: Duration = Duration::from_secs(5);

/// The USB link to the chip: device, endpoints and progress.
pub struct Io {
    pub usb: UsbDevice,
    pub pw: ProgressWatcher,
    pub ep_in: u8,
    pub ep_out: u8,
}

impl Io {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.usb.bulk_write(self.ep_out, data)
    }

    fn read(&mut self, data: &mut [u8]) -> Result<()> {
        self.usb.bulk_read(self.ep_in, data)
    }
}

const fn hi(v: usize) -> u8 {
    (v >> 8) as u8
}

const fn lo(v: usize) -> u8 {
    v as u8
}

/// The chip families.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Cc253x,
    Cc251x,
    Cc243x,
}

pub const UNITS: &[(u32, &str, Family)] = &[
    (0x2530, "CC2530", Family::Cc253x),
    (0x2531, "CC2531", Family::Cc253x),
    (0x2533, "CC2533", Family::Cc253x),
    (0x2540, "CC2540", Family::Cc253x),
    (0x2541, "CC2541", Family::Cc253x),
    (0x2543, "CC2543", Family::Cc253x),
    (0x2544, "CC2544", Family::Cc253x),
    (0x2545, "CC2545", Family::Cc253x),
    (0x2510, "CC2510", Family::Cc251x),
    (0x2511, "CC2511", Family::Cc251x),
    (0x1111, "CC1111", Family::Cc251x),
    (0x1110, "CC1110", Family::Cc251x),
    (0x2430, "CC2430", Family::Cc243x),
    (0x2431, "CC2431", Family::Cc243x),
];

// CC253x/CC254x registers.
const LOCK_DATA_SIZE_253X: usize = 16;
const MAX_PAGE_COUNT_253X: usize = LOCK_DATA_SIZE_253X * 8;
const INFO_PAGE_OFFSET_253X: usize = 0x7800;
const INFO_PAGE_SIZE_253X: usize = 0x800;
const XREG_DBGDATA: usize = 0x6260;
const XREG_FWDATA: usize = 0x6273;
const XREG_FCTL: usize = 0x6270;
const XREG_FADDRL: usize = 0x6271;
const XREG_FADDRH: usize = 0x6272;
const XREG_DMA1CFGL: usize = 0x70D2;
const XREG_DMA1CFGH: usize = 0x70D3;
const XREG_DMAARM: usize = 0x70D6;

pub struct Driver {
    pub family: Family,
    reg: UnitCoreInfo,
    pub unit_info: UnitInfo,
}

impl Driver {
    pub fn new(family: Family) -> Self {
        let reg = match family {
            Family::Cc253x => UnitCoreInfo {
                lock_size: 16,
                flash_word_size: 4,
                write_block_size: 1024,
                verify_block_size: 1024,
                xbank_offset: 0x8000,
                dma0_cfg_offset: 0x0800,
                dma_data_offset: 0x0000,
                memctr: 0x70C7,
                fmap: 0x709F,
                faddrh: XREG_FADDRH as u16,
                faddrl: XREG_FADDRL as u16,
                fctl: XREG_FCTL as u16,
                fwdata: XREG_FWDATA as u16,
                rndh: 0x70BD,
                rndl: 0x70BC,
                dma0_cfgh: 0x70D5,
                dma0_cfgl: 0x70D4,
                dma_arm: XREG_DMAARM as u16,
                dma_req: 0x70D7,
                dma_irq: 0x70D1,
                fctl_write: 0x06,
            },
            Family::Cc251x => UnitCoreInfo {
                lock_size: 1,
                flash_word_size: 2,
                verify_block_size: 512,
                write_block_size: 512,
                xbank_offset: 0,
                dma0_cfg_offset: 0xF000 + 0x0F00,
                dma_data_offset: 0xF000,
                rndh: 0xDFBD,
                rndl: 0xDFBC,
                dma0_cfgh: 0xDFD5,
                dma0_cfgl: 0xDFD4,
                dma_arm: 0xDFD6,
                dma_req: 0xDFD7,
                dma_irq: 0xDFD1,
                fctl: 0xDFAE,
                fwdata: 0xDFAF,
                faddrl: 0xDFAC,
                faddrh: 0xDFAD,
                fctl_write: 0x02,
                ..Default::default()
            },
            Family::Cc243x => UnitCoreInfo {
                lock_size: 1,
                flash_word_size: 4,
                write_block_size: 1024,
                verify_block_size: 1024,
                xbank_offset: 0x8000,
                dma0_cfg_offset: 0x0800,
                dma_data_offset: 0x0000,
                memctr: 0xDFC7,
                fmap: 0xDF9F,
                faddrh: 0xDFAD,
                faddrl: 0xDFAC,
                fctl: 0xDFAE,
                fwdata: 0xDFAF,
                rndh: 0xDFBD,
                rndl: 0xDFBC,
                dma0_cfgh: 0xDFD5,
                dma0_cfgl: 0xDFD4,
                dma_arm: 0xDFD6,
                dma_req: 0xDFD7,
                dma_irq: 0xDFD1,
                fctl_write: 0x02,
            },
        };
        Driver {
            family,
            reg,
            unit_info: UnitInfo::default(),
        }
    }

    fn is_small_253x(&self) -> bool {
        matches!(self.unit_info.id, 0x2543..=0x2545)
    }

    pub fn lock_data_size(&self) -> usize {
        self.reg.lock_size
    }

    pub fn set_flash_size(&mut self, flash_size: u32) -> bool {
        if self.unit_info.flash_size == 0 && self.unit_info.flash_sizes.contains(&flash_size) {
            self.unit_info.flash_size = flash_size;
            return true;
        }
        false
    }

    // ---- basic debug commands -------------------------------------------

    pub fn reset(&self, io: &mut Io, debug_mode: bool) -> Result<()> {
        log_info!("programmer, reset target, debug mode: {}", debug_mode as u8);
        io.usb.control_write(
            LIBUSB_REQUEST_TYPE_VENDOR | LIBUSB_ENDPOINT_OUT,
            0xC9,
            0,
            u16::from(debug_mode),
            &[],
        )
    }

    pub fn read_debug_status(&self, io: &mut Io) -> Result<u8> {
        log_info!("programmer, read debug status");
        io.write(&[0x1F, DEBUG_COMMAND_READ_STATUS])?;
        let mut s = [0u8];
        io.read(&mut s)?;
        log_info!("programmer, debug status, {:02X}h", s[0]);
        Ok(s[0])
    }

    pub fn read_debug_config(&self, io: &mut Io) -> Result<u8> {
        io.write(&[0x1F, DEBUG_COMMAND_RD_CONFIG])?;
        let mut c = [0u8];
        io.read(&mut c)?;
        Ok(c[0])
    }

    pub fn write_debug_config(&self, io: &mut Io, config: u8) -> Result<()> {
        log_info!("programmer, write debug config, {:02X}h", config);
        io.write(&[0x4C, DEBUG_COMMAND_WR_CONFIG, config])
    }

    pub fn read_xdata(&self, io: &mut Io, address: usize, count: usize) -> Result<Vec<u8>> {
        log_info!(
            "programmer, read xdata memory at {:04X}h, count: {}",
            address,
            count
        );
        const HEADER: [u8; 20] = [
            0x40, 0x55, 0x00, 0x72, 0x56, 0xE5, 0x92, 0xBE, 0x57, 0x75, 0x92, 0x00, 0x74, 0x56,
            0xE5, 0x83, 0x76, 0x56, 0xE5, 0x82,
        ];
        const FOOTER: [u8; 10] = [0xD4, 0x57, 0x90, 0xC2, 0x57, 0x75, 0x92, 0x90, 0x56, 0x74];
        let mut command = HEADER.to_vec();
        command.extend_from_slice(&[0xBE, 0x57, 0x90, hi(address), lo(address)]);
        for i in 0..count {
            let last = i == count - 1 || (i + 1) % 64 == 0;
            command.extend_from_slice(&[if last { 0x4F } else { 0x4E }, 0x55, 0xE0]);
            command.extend_from_slice(&[0x5E, 0x55, 0xA3]);
        }
        command.extend_from_slice(&FOOTER);
        io.write(&command)?;
        let mut data = vec![0u8; count];
        io.read(&mut data)?;
        log_info!(
            "programmer, read xdata memory, data: {}",
            binary_to_hex(&data, " ")
        );
        Ok(data)
    }

    fn read_xdata_byte(&self, io: &mut Io, address: usize) -> Result<u8> {
        Ok(self.read_xdata(io, address, 1)?[0])
    }

    pub fn write_xdata(&self, io: &mut Io, address: usize, data: &[u8]) -> Result<()> {
        log_info!(
            "programmer, write xdata memory at {:04X}h, count: {}",
            address,
            data.len()
        );
        const HEADER: [u8; 20] = [
            0x40, 0x55, 0x00, 0x72, 0x56, 0xE5, 0x92, 0xBE, 0x57, 0x75, 0x92, 0x00, 0x74, 0x56,
            0xE5, 0x83, 0x76, 0x56, 0xE5, 0x82,
        ];
        const FOOTER: [u8; 10] = [0xD4, 0x57, 0x90, 0xC2, 0x57, 0x75, 0x92, 0x90, 0x56, 0x74];
        let mut command = HEADER.to_vec();
        command.extend_from_slice(&[0xBE, 0x57, 0x90, hi(address), lo(address)]);
        for &b in data {
            command.extend_from_slice(&[0x8E, 0x56, 0x74, b]);
            command.extend_from_slice(&[0x5E, 0x55, 0xF0]);
            command.extend_from_slice(&[0x5E, 0x55, 0xA3]);
        }
        command.extend_from_slice(&FOOTER);
        io.write(&command)
    }

    fn write_xdata_byte(&self, io: &mut Io, address: u16, value: u8) -> Result<()> {
        self.write_xdata(io, usize::from(address), &[value])
    }

    /// Polls `address` until `done(value)`; an error after `POLL_TIMEOUT`.
    fn poll(&self, io: &mut Io, address: u16, done: impl Fn(u8) -> bool) -> Result<u8> {
        let start = Instant::now();
        loop {
            let v = self.read_xdata_byte(io, usize::from(address))?;
            if done(v) {
                return Ok(v);
            }
            if start.elapsed() > POLL_TIMEOUT {
                return Err(Error::new(format!(
                    "target does not respond (register {address:04X}h)"
                )));
            }
        }
    }

    fn select_info_page_flash(&self, io: &mut Io, select: bool) -> Result<()> {
        let mut config = self.read_debug_config(io)?;
        if select {
            config |= DEBUG_CONFIG_SEL_FLASH_INFO_PAGE;
        } else {
            config &= !DEBUG_CONFIG_SEL_FLASH_INFO_PAGE;
        }
        self.write_debug_config(io, config)
    }

    // ---- chip identification --------------------------------------------

    pub fn find_unit_info(&mut self, io: &mut Io, unit: &mut UnitInfo) -> Result<()> {
        match self.family {
            Family::Cc253x => {
                let small = matches!(unit.id, 0x2543..=0x2545);
                unit.flags = SUPPORT_INFO_PAGE;
                let sfr = self.read_xdata(io, 0x6276, 2)?;
                if sfr[0] & 0x08 != 0 {
                    unit.flags |= SUPPORT_USB;
                }
                unit.ram_size = u32::from(sfr[1] & 0x07) + 1;
                let flash_size_id = (sfr[0] >> 4) & 0x07;
                unit.flash_size = match flash_size_id {
                    0x01 => 32,
                    0x02 => 64,
                    0x03 if unit.id == 0x2533 => 96,
                    0x03 => 128,
                    0x04 => 256,
                    _ => 0,
                };
                if small {
                    if flash_size_id == 0x01 {
                        unit.flash_size = 18;
                    }
                    if flash_size_id == 0x07 {
                        unit.flash_size = 32;
                    }
                }
                unit.flash_sizes = vec![16, 32, 64, 96, 128, 256];
                if !small {
                    unit.flash_page_size = if unit.id == 0x2533 { 1 } else { 2 };
                    unit.max_flash_size = if unit.id == 0x2533 { 96 } else { 256 };
                    unit.flags |= SUPPORT_MAC_ADDRESS;
                    unit.mac_address_count = 2;
                    unit.mac_address_size = if unit.id == 0x2540 || unit.id == 0x2541 {
                        6
                    } else {
                        8
                    };
                } else {
                    unit.flash_page_size = 1;
                    unit.max_flash_size = 32;
                    self.reg.write_block_size = 512;
                    self.reg.verify_block_size = 512;
                    self.reg.dma0_cfg_offset = 0x0200;
                }
                unit.revision = self.read_xdata(io, 0x6249, 1)?[0];
                unit.internal_id = self.read_xdata(io, 0x624A, 1)?[0];
            }
            Family::Cc251x => {
                unit.max_flash_size = 32;
                unit.flash_page_size = 1;
                unit.flags = SUPPORT_INFO_PAGE;
                let sfr = self.read_xdata(io, 0xDF36, 2)?;
                unit.revision = sfr[0];
                unit.internal_id = sfr[1];
                unit.flash_sizes = vec![8, 16, 32];
            }
            Family::Cc243x => {
                unit.flags = SUPPORT_MAC_ADDRESS;
                unit.max_flash_size = 128;
                unit.flash_page_size = 2;
                unit.mac_address_count = 1;
                unit.mac_address_size = 8;
                unit.flash_sizes = vec![32, 64, 128];
                let sfr = self.read_xdata(io, 0xDF60, 2)?;
                unit.revision = sfr[0];
                unit.internal_id = sfr[1];
            }
        }
        self.unit_info = unit.clone();
        Ok(())
    }

    // ---- erase ------------------------------------------------------------

    pub fn erase(&self, io: &mut Io) -> Result<()> {
        log_info!("programmer, erase");
        io.write(&[0x1C, DEBUG_COMMAND_CHIP_ERASE])
    }

    pub fn erase_check_completed(&self, io: &mut Io) -> Result<bool> {
        let status = self.read_debug_status(io)?;
        Ok(match self.family {
            Family::Cc253x => status & DEBUG_STATUS_CHIP_ERASE_BUSY == 0,
            // CHIP_ERASE_DONE on the older chips.
            Family::Cc251x | Family::Cc243x => status & DEBUG_STATUS_CHIP_ERASE_BUSY != 0,
        })
    }

    /// Erases the page at byte offset `page_offset`; false when aborted.
    fn erase_page(&self, io: &mut Io, page_offset: usize) -> Result<bool> {
        let word = page_offset / self.reg.flash_word_size;
        self.write_xdata_byte(io, self.reg.faddrl, 0)?;
        self.write_xdata_byte(io, self.reg.faddrh, hi(word))?;
        self.write_xdata_byte(io, self.reg.fctl, FCTL_ERASE)?;
        let reg = self.poll(io, self.reg.fctl, |v| v & FCTL_BUSY == 0)?;
        Ok(reg & FCTL_ABORT == 0)
    }

    // ---- flash read -------------------------------------------------------

    pub fn flash_read_start(&self, io: &mut Io) -> Result<()> {
        let mut byte = [0u8];
        io.usb
            .control_read(LIBUSB_REQUEST_TYPE_VENDOR, 0xC6, 0, 0, &mut byte)?;
        const HEADER: [u8; 28] = [
            0x40, 0x55, 0x00, 0x72, 0x56, 0xE5, 0xD0, 0x74, 0x56, 0xE5, 0x92, 0xBE, 0x57, 0x75,
            0x92, 0x00, 0x76, 0x56, 0xE5, 0x83, 0x78, 0x56, 0xE5, 0x82, 0x7A, 0x56, 0xE5, 0x9F,
        ];
        io.write(&HEADER)
    }

    pub fn flash_read_end(&self, io: &mut Io) -> Result<()> {
        const COMMAND: [u8; 18] = [
            0xCA, 0x57, 0x75, 0x9F, 0xD6, 0x57, 0x90, 0xC4, 0x57, 0x75, 0x92, 0xC2, 0x57, 0x75,
            0xD0, 0x90, 0x56, 0x74,
        ];
        io.write(&COMMAND)
    }

    fn read_proc(count: usize) -> Vec<u8> {
        let mut proc = Vec::with_capacity(count * 9);
        for i in 0..count {
            proc.extend_from_slice(&[0x5E, 0x55, 0xE4]);
            let last = (i + 1) % 64 == 0 || i == count - 1;
            proc.extend_from_slice(&[if last { 0x4F } else { 0x4E }, 0x55, 0x93]);
            proc.extend_from_slice(&[0x5E, 0x55, 0xA3]);
        }
        proc
    }

    /// Reads `size` bytes of the 16-bit code space at `address` (no bank
    /// change), appended to `data`.
    fn flash_read_near(
        &self,
        io: &mut Io,
        address: usize,
        size: usize,
        data: &mut Vec<u8>,
    ) -> Result<()> {
        io.write(&[0xBE, 0x57, 0x90, hi(address), lo(address)])?;
        let mut offset = data.len();
        data.resize(offset + size, FLASH_EMPTY_BYTE);
        let full = Self::read_proc(FLASH_READ_CHUNK_SIZE);
        for _ in 0..size / FLASH_READ_CHUNK_SIZE {
            io.write(&full)?;
            io.read(&mut data[offset..offset + FLASH_READ_CHUNK_SIZE])?;
            offset += FLASH_READ_CHUNK_SIZE;
            io.pw.read_progress(FLASH_READ_CHUNK_SIZE);
        }
        let rest = size % FLASH_READ_CHUNK_SIZE;
        if rest != 0 {
            io.write(&Self::read_proc(rest))?;
            io.read(&mut data[offset..offset + rest])?;
            io.pw.read_progress(rest);
        }
        Ok(())
    }

    /// Reads any block of a banked flash.
    fn flash_read_banked(
        &self,
        io: &mut Io,
        mut offset: usize,
        mut size: usize,
        data: &mut Vec<u8>,
    ) -> Result<()> {
        let mut bank = usize::MAX;
        while size > 0 {
            let bank_offset = offset % FLASH_BANK_SIZE;
            let count = size.min(FLASH_BANK_SIZE - bank_offset);
            let this_bank = offset / FLASH_BANK_SIZE;
            if bank != this_bank {
                bank = this_bank;
                self.write_xdata_byte(io, self.reg.fmap, bank as u8)?;
            }
            self.flash_read_near(
                io,
                bank_offset + usize::from(self.reg.xbank_offset),
                count,
                data,
            )?;
            size -= count;
            offset += count;
        }
        Ok(())
    }

    /// Reads a flash block (between `flash_read_start` and `flash_read_end`).
    pub fn flash_read_block(
        &self,
        io: &mut Io,
        offset: usize,
        size: usize,
        data: &mut Vec<u8>,
    ) -> Result<()> {
        match self.family {
            Family::Cc251x => self.flash_read_near(io, offset, size, data),
            Family::Cc253x | Family::Cc243x => self.flash_read_banked(io, offset, size, data),
        }
    }

    // ---- verify -----------------------------------------------------------

    pub fn flash_verify_by_read(&self, io: &mut Io, store: &DataSectionStore) -> Result<bool> {
        let mut result = true;
        io.pw.read_start(store.actual_size());
        self.flash_read_start(io)?;
        for s in store.sections() {
            let mut data = Vec::with_capacity(s.size());
            self.flash_read_block(io, s.address, s.size(), &mut data)?;
            if data != s.data {
                result = false;
                break;
            }
        }
        self.flash_read_end(io)?;
        io.pw.read_finish();
        Ok(result)
    }

    fn calc_block_crc(&self, io: &mut Io) -> Result<u16> {
        self.write_xdata_byte(io, self.reg.rndl, 0xFF)?;
        self.write_xdata_byte(io, self.reg.rndl, 0xFF)?;
        self.write_xdata_byte(io, self.reg.dma_arm, 0x01)?;
        self.write_xdata_byte(io, self.reg.dma_req, 0x01)?;
        self.poll(io, self.reg.dma_irq, |v| v & 0x01 != 0)?;
        let x = self.read_xdata(io, usize::from(self.reg.rndl), 2)?;
        Ok(u16::from(x[0]) | (u16::from(x[1]) << 8))
    }

    pub fn flash_verify_by_crc(&self, io: &mut Io, store: &DataSectionStore) -> Result<bool> {
        let r = self.reg;
        let mut desc = [
            hi(usize::from(r.xbank_offset)),
            lo(usize::from(r.xbank_offset)),
            hi(usize::from(r.rndh)),
            lo(usize::from(r.rndh)),
            hi(r.verify_block_size),
            lo(r.verify_block_size),
            0x20,
            0x42,
        ];
        self.write_xdata_byte(io, r.dma_arm, 0x00)?;
        self.write_xdata_byte(io, r.dma0_cfgl, lo(usize::from(r.dma0_cfg_offset)))?;
        self.write_xdata_byte(io, r.dma0_cfgh, hi(usize::from(r.dma0_cfg_offset)))?;
        let mut bank = usize::MAX;
        io.pw.read_start(store.actual_size());
        for s in store.sections() {
            let mut offset = s.address;
            let mut total = s.size();
            let mut bank_offset = offset % FLASH_BANK_SIZE;
            while total > 0 {
                let mut count = total.min(r.verify_block_size);
                let bank0 = offset / FLASH_BANK_SIZE;
                let bank1 = (offset + count) / FLASH_BANK_SIZE;
                if bank0 != bank1 {
                    count = FLASH_BANK_SIZE - (offset % FLASH_BANK_SIZE);
                }
                if bank != bank0 {
                    bank = bank0;
                    if r.memctr != 0 {
                        self.write_xdata_byte(io, r.memctr, bank as u8)?;
                    }
                    bank_offset = offset % FLASH_BANK_SIZE;
                }
                let src = bank_offset + usize::from(r.xbank_offset);
                desc[0] = hi(src);
                desc[1] = lo(src);
                desc[4] = hi(count);
                desc[5] = lo(count);
                self.write_xdata(io, usize::from(r.dma0_cfg_offset), &desc)?;
                let start = s.size() - total;
                let expected = crc16(&s.data[start..start + count]);
                if self.calc_block_crc(io)? != expected {
                    return Ok(false);
                }
                total -= count;
                offset += count;
                bank_offset += count;
                io.pw.read_progress(count);
            }
        }
        io.pw.read_finish();
        Ok(true)
    }

    // ---- write ------------------------------------------------------------

    fn empty_block(data: &[u8]) -> bool {
        data.iter().all(|&b| b == FLASH_EMPTY_BYTE)
    }

    /// Programming through one DMA channel, block by block.
    fn write_flash_slow(&self, io: &mut Io, store: &DataSectionStore) -> Result<()> {
        let r = self.reg;
        let block = r.write_block_size;
        let desc = [
            hi(usize::from(r.dma_data_offset)),
            lo(usize::from(r.dma_data_offset)),
            hi(usize::from(r.fwdata)),
            lo(usize::from(r.fwdata)),
            hi(block),
            lo(block),
            18,
            0x42,
        ];
        self.write_xdata(io, usize::from(r.dma0_cfg_offset), &desc)?;
        self.write_xdata_byte(io, r.dma0_cfgl, lo(usize::from(r.dma0_cfg_offset)))?;
        self.write_xdata_byte(io, r.dma0_cfgh, hi(usize::from(r.dma0_cfg_offset)))?;
        let mut faddr = usize::MAX;
        let mut data = store.create_image(FLASH_EMPTY_BYTE);
        data.resize(
            store.upper_address().div_ceil(block) * block,
            FLASH_EMPTY_BYTE,
        );
        io.pw.write_start(data.len());
        for i in 0..data.len() / block {
            io.pw.write_progress(block);
            let offset = block * i;
            if Self::empty_block(&data[offset..offset + block]) {
                continue;
            }
            let next = offset / r.flash_word_size;
            if next != faddr {
                self.write_xdata_byte(io, r.faddrl, lo(next))?;
                self.write_xdata_byte(io, r.faddrh, hi(next))?;
                faddr = next + block / r.flash_word_size;
            }
            self.write_xdata(
                io,
                usize::from(r.dma_data_offset),
                &data[offset..offset + block],
            )?;
            self.write_xdata_byte(io, r.dma_arm, 0x01)?;
            self.write_xdata_byte(io, r.fctl, r.fctl_write)?;
            self.poll(io, r.fctl, |v| v & FCTL_BUSY == 0)?;
        }
        io.pw.write_finish();
        Ok(())
    }

    /// CC253x/CC254x programming with two buffers, fed by the debug
    /// interface's burst write.
    fn write_flash_253x(&self, io: &mut Io, store: &DataSectionStore) -> Result<()> {
        const ADDR_BUF0: usize = 0x0000;
        const ADDR_BUF1: usize = 0x0400;
        const ADDR_DMA_DESC: usize = 0x0800;
        const CH_DBG_TO_BUF0: u8 = 0x02;
        const CH_DBG_TO_BUF1: u8 = 0x04;
        const CH_BUF0_TO_FLASH: u8 = 0x08;
        const CH_BUF1_TO_FLASH: u8 = 0x10;
        const BLOCK: usize = 1024;
        let desc: [u8; 32] = [
            hi(XREG_DBGDATA),
            lo(XREG_DBGDATA),
            hi(ADDR_BUF0),
            lo(ADDR_BUF0),
            hi(BLOCK),
            lo(BLOCK),
            31,
            0x11,
            hi(XREG_DBGDATA),
            lo(XREG_DBGDATA),
            hi(ADDR_BUF1),
            lo(ADDR_BUF1),
            hi(BLOCK),
            lo(BLOCK),
            31,
            0x11,
            hi(ADDR_BUF0),
            lo(ADDR_BUF0),
            hi(XREG_FWDATA),
            lo(XREG_FWDATA),
            hi(BLOCK),
            lo(BLOCK),
            18,
            0x42,
            hi(ADDR_BUF1),
            lo(ADDR_BUF1),
            hi(XREG_FWDATA),
            lo(XREG_FWDATA),
            hi(BLOCK),
            lo(BLOCK),
            18,
            0x42,
        ];
        self.write_xdata(io, ADDR_DMA_DESC, &desc)?;
        self.write_xdata(io, XREG_DMA1CFGL, &[lo(ADDR_DMA_DESC)])?;
        self.write_xdata(io, XREG_DMA1CFGH, &[hi(ADDR_DMA_DESC)])?;
        self.write_xdata(io, XREG_FADDRL, &[0])?;
        self.write_xdata(io, XREG_FADDRH, &[0])?;
        let mut data = store.create_image(FLASH_EMPTY_BYTE);
        data.resize(
            store.upper_address().div_ceil(BLOCK) * BLOCK,
            FLASH_EMPTY_BYTE,
        );
        io.pw.write_start(data.len());
        for i in 0..data.len() / BLOCK {
            let (dbg_arm, flash_arm) = if i & 1 == 0 {
                (CH_DBG_TO_BUF0, CH_BUF0_TO_FLASH)
            } else {
                (CH_DBG_TO_BUF1, CH_BUF1_TO_FLASH)
            };
            self.write_xdata(io, XREG_DMAARM, &[dbg_arm])?;
            let mut command = Vec::with_capacity(BLOCK + 3);
            command.extend_from_slice(&[0xEE, 0x84, 0x00]);
            command.extend_from_slice(&data[i * BLOCK..(i + 1) * BLOCK]);
            io.write(&command)?;
            self.poll(io, XREG_FCTL as u16, |v| v & 0x80 == 0)?;
            self.write_xdata(io, XREG_DMAARM, &[flash_arm])?;
            self.write_xdata(io, XREG_FCTL, &[0x06])?;
            io.pw.write_progress(BLOCK);
        }
        self.poll(io, XREG_FCTL as u16, |v| v & FCTL_BUSY == 0)?;
        io.pw.write_finish();
        Ok(())
    }

    pub fn flash_write(&self, io: &mut Io, store: &DataSectionStore) -> Result<()> {
        match self.family {
            Family::Cc253x if !self.is_small_253x() => self.write_flash_253x(io, store),
            _ => self.write_flash_slow(io, store),
        }
    }

    // ---- info page, MAC address, lock data -----------------------------------

    pub fn read_info_page(&self, io: &mut Io) -> Result<Vec<u8>> {
        if self.family != Family::Cc253x {
            return Ok(Vec::new());
        }
        log_info!("programmer, read info page");
        let mut page = Vec::with_capacity(INFO_PAGE_SIZE_253X);
        let mut address = INFO_PAGE_OFFSET_253X;
        let mut total = INFO_PAGE_SIZE_253X;
        while total > 0 {
            let count = XDATA_READ_CHUNK_SIZE.min(total);
            page.extend(self.read_xdata(io, address, count)?);
            total -= count;
            address += count;
        }
        Ok(page)
    }

    fn check(&self, ok: bool, line: u32) -> Result<()> {
        if ok {
            Ok(())
        } else {
            Err(Error::new(format!("internal error at driver.rs:{line}")))
        }
    }

    fn mac_address_offset_253x(&self) -> usize {
        (self.unit_info.flash_size as usize * 1024)
            .saturating_sub(LOCK_DATA_SIZE_253X + self.unit_info.mac_address_size as usize)
    }

    fn lock_data_offset_253x(&self) -> usize {
        (self.unit_info.flash_size as usize * 1024).saturating_sub(LOCK_DATA_SIZE_253X)
    }

    /// Index 0: primary (information page), 1: secondary (end of flash).
    pub fn mac_address_read(&self, io: &mut Io, index: usize) -> Result<Vec<u8>> {
        let size = self.unit_info.mac_address_size as usize;
        match self.family {
            Family::Cc253x => {
                self.check(self.unit_info.supports_mac(), line!())?;
                log_info!("programmer, read mac address {}", index);
                if index == 0 {
                    let offset = if matches!(self.unit_info.id, 0x2540 | 0x2541) {
                        0x780E
                    } else {
                        0x780C
                    };
                    self.read_xdata(io, offset, size)
                } else {
                    self.check(self.unit_info.flash_size != 0, line!())?;
                    let mut mac = Vec::new();
                    self.flash_read_start(io)?;
                    self.flash_read_block(io, self.mac_address_offset_253x(), size, &mut mac)?;
                    self.flash_read_end(io)?;
                    Ok(mac)
                }
            }
            Family::Cc243x => self.read_xdata(io, 0xDF43, size),
            Family::Cc251x => Ok(Vec::new()),
        }
    }

    pub fn flash_image_embed_mac_address(&self, store: &mut DataSectionStore, mac: &[u8]) -> bool {
        let u = &self.unit_info;
        match self.family {
            Family::Cc253x => {
                if !u.supports_mac() {
                    return false;
                }
                store.add_section(DataSection::new(self.mac_address_offset_253x(), mac), true);
                true
            }
            Family::Cc243x => {
                if u.flash_size == 0 {
                    return false;
                }
                let at = u.flash_size as usize * 1024 - u.mac_address_size as usize;
                store.add_section(DataSection::new(at, mac), true);
                true
            }
            Family::Cc251x => false,
        }
    }

    pub fn flash_image_embed_lock_data(&self, store: &mut DataSectionStore, lock: &[u8]) -> bool {
        match self.family {
            Family::Cc253x => {
                store.add_section(DataSection::new(self.lock_data_offset_253x(), lock), true);
                true
            }
            _ => false,
        }
    }

    fn write_lock_to_info_page(&self, io: &mut Io, lock_byte: u8) -> Result<()> {
        self.select_info_page_flash(io, true)?;
        let mut store = DataSectionStore::new();
        store.add_section(DataSection::new(0, vec![0xFF, lock_byte]), true);
        self.write_flash_slow(io, &store)?;
        self.select_info_page_flash(io, false)
    }

    /// Writes (and verifies) the lock data and/or the MAC address; an
    /// empty field is not written.
    pub fn config_write(&self, io: &mut Io, mac: &[u8], lock: &[u8]) -> Result<bool> {
        match self.family {
            Family::Cc253x => {
                if mac.is_empty() && lock.is_empty() {
                    return Ok(true);
                }
                let u = &self.unit_info;
                self.check(u.flash_size != 0, line!())?;
                let page_size = u.flash_page_size as usize * 1024;
                let page_offset = u.flash_size as usize * 1024 - page_size;
                let mut block = Vec::new();
                self.flash_read_banked(io, page_offset, page_size, &mut block)?;
                if !Self::empty_block(&block) {
                    self.erase_page(io, page_offset)?;
                }
                if !mac.is_empty() {
                    self.check(mac.len() == u.mac_address_size as usize, line!())?;
                    self.check(u.supports_mac(), line!())?;
                    let at = self.mac_address_offset_253x() - page_offset;
                    block[at..at + mac.len()].copy_from_slice(mac);
                }
                if !lock.is_empty() {
                    self.check(lock.len() == LOCK_DATA_SIZE_253X, line!())?;
                    let at = self.lock_data_offset_253x() - page_offset;
                    block[at..at + LOCK_DATA_SIZE_253X].copy_from_slice(lock);
                }
                let mut store = DataSectionStore::new();
                store.add_section(DataSection::new(page_offset, block.clone()), true);
                self.write_flash_slow(io, &store)?;
                let mut check = Vec::new();
                self.flash_read_banked(io, page_offset, page_size, &mut check)?;
                Ok(check == block)
            }
            Family::Cc251x => {
                if let Some(&b) = lock.first() {
                    self.write_lock_to_info_page(io, b)?;
                }
                Ok(true)
            }
            Family::Cc243x => {
                if let Some(&b) = lock.first() {
                    self.write_lock_to_info_page(io, b)?;
                }
                if mac.is_empty() {
                    return Ok(true);
                }
                let u = &self.unit_info;
                if u.flash_size == 0 {
                    return Err(Error::new(
                        "unable to determine flash size. Writing mac is unsupported",
                    ));
                }
                self.check(mac.len() == u.mac_address_size as usize, line!())?;
                let page_size = u.flash_page_size as usize * 1024;
                let page_offset = u.flash_size as usize * 1024 - page_size;
                let mut block = Vec::new();
                self.flash_read_start(io)?;
                self.flash_read_banked(io, page_offset, page_size, &mut block)?;
                self.flash_read_end(io)?;
                if !Self::empty_block(&block) {
                    self.erase_page(io, page_offset)?;
                }
                let at = u.flash_size as usize * 1024 - mac.len() - page_offset;
                block[at..at + mac.len()].copy_from_slice(mac);
                let mut store = DataSectionStore::new();
                store.add_section(DataSection::new(page_offset, block.clone()), true);
                self.write_flash_slow(io, &store)?;
                let mut check = Vec::new();
                self.flash_read_start(io)?;
                self.flash_read_banked(io, page_offset, page_size, &mut check)?;
                self.flash_read_end(io)?;
                Ok(check == block)
            }
        }
    }

    /// Lock data from qualifiers such as `debug`, `boot`, `flash:16` (one
    /// byte, CC251x/CC111x/CC243x) or `debug`, `pages:1,4-126` (16 bytes,
    /// CC253x/CC254x).
    pub fn convert_lock_data(&self, qualifiers: &[String]) -> Result<Vec<u8>> {
        match self.family {
            Family::Cc253x => convert_lock_data_253x(qualifiers),
            Family::Cc251x => convert_lock_data_std(qualifiers, &[0, 1, 2, 4, 8, 16, 24, 32]),
            Family::Cc243x => convert_lock_data_std(qualifiers, &[0, 2, 4, 8, 16, 32, 64, 128]),
        }
    }
}

/// Lock byte of CC251x/CC111x/CC243x: bit 0 debug lock (0 = locked),
/// bits 1-3 lock size code, bit 4 boot block lock (0 = locked).
pub fn convert_lock_data_std(qualifiers: &[String], lock_sizes: &[u32]) -> Result<Vec<u8>> {
    let mut data = 0x1Fu8;
    for item in qualifiers {
        match item.as_str() {
            "debug" => data &= !1,
            "boot" => data &= !0x10,
            "flash" | "pages" => data &= !0x0E,
            s if s.starts_with("flash:") => {
                let arg = &s["flash:".len()..];
                let size: u32 = arg
                    .parse()
                    .map_err(|_| Error::new("incorrect flash size value"))?;
                let index = lock_sizes
                    .iter()
                    .position(|&v| v == size)
                    .ok_or_else(|| Error::new(format!("target unsupport flash size {arg}")))?;
                data &= !(7 << 1);
                data |= (!(index as u8) & 0x07) << 1;
            }
            s => return Err(Error::new(format!("unknown lock qualifyer: {s}"))),
        }
    }
    Ok(vec![data])
}

/// Page list like `1,4-126` into flags per page.
pub fn read_range(input: &str, min: usize, max: usize) -> Result<Vec<bool>> {
    let mut range = Vec::new();
    for item in input.split(',') {
        let item = item.trim();
        let (r1, r2) = if let Ok(n) = item.parse::<usize>() {
            (n, n)
        } else {
            let (a, b) = item
                .split_once('-')
                .ok_or_else(|| Error::new("read_range: incorrect input"))?;
            let a: usize = a
                .trim()
                .parse()
                .map_err(|_| Error::new("read_range: incorrect input"))?;
            let b: usize = b
                .trim()
                .parse()
                .map_err(|_| Error::new("read_range: incorrect input"))?;
            (a.min(b), a.max(b))
        };
        if r2 > max || r1 < min {
            return Err(Error::new("read_range: value is out of range"));
        }
        if range.len() <= r2 {
            range.resize(r2 + 1, false);
        }
        for v in &mut range[r1..=r2] {
            *v = true;
        }
    }
    Ok(range)
}

/// 16 lock bytes of CC253x/CC254x: one bit per page (0 = write protected),
/// bit 7 of the last byte is the debug lock.
pub fn convert_lock_data_253x(qualifiers: &[String]) -> Result<Vec<u8>> {
    let mut data = vec![0xFFu8; LOCK_DATA_SIZE_253X];
    for s in qualifiers {
        if s == "debug" {
            data[LOCK_DATA_SIZE_253X - 1] &= !0x80;
        } else if s == "pages" || s == "flash" {
            let bit = data[LOCK_DATA_SIZE_253X - 1] & 0x80;
            data.fill(0xFF);
            data[LOCK_DATA_SIZE_253X - 1] &= !0x80 | bit;
        } else if let Some(arg) = s.strip_prefix("pages:") {
            let pages = read_range(arg, 0, MAX_PAGE_COUNT_253X - 1)?;
            for (i, _) in pages.iter().enumerate().filter(|(_, p)| **p) {
                data[i / 8] &= !(1 << (i % 8));
            }
        } else {
            return Err(Error::new(format!("unknown lock qualifyer: {s}")));
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn std_lock_byte() {
        let sizes = [0, 1, 2, 4, 8, 16, 24, 32];
        assert_eq!(convert_lock_data_std(&q(&[]), &sizes).unwrap(), vec![0x1F]);
        assert_eq!(
            convert_lock_data_std(&q(&["debug", "boot"]), &sizes).unwrap(),
            vec![0x0E]
        );
        // 32 KB (all pages) is code 0.
        assert_eq!(
            convert_lock_data_std(&q(&["flash:32"]), &sizes).unwrap(),
            vec![0x11]
        );
        // No upper pages is code 7.
        assert_eq!(
            convert_lock_data_std(&q(&["flash:0"]), &sizes).unwrap(),
            vec![0x1F]
        );
        assert!(convert_lock_data_std(&q(&["flash:3"]), &sizes).is_err());
    }

    #[test]
    fn pages_253x() {
        let d = convert_lock_data_253x(&q(&["pages:1,4-6", "debug"])).unwrap();
        assert_eq!(d[0], !(0b0111_0010u8));
        assert_eq!(d[15], 0x7F);
        assert!(convert_lock_data_253x(&q(&["pages:128"])).is_err());
        assert!(read_range("1,x", 0, 127).is_err());
    }
}
