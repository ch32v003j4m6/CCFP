//! Target chip description (`programmer/cc_unit_info.*`).

/// Flags of `UnitInfo::flags`.
pub const SUPPORT_USB: u32 = 0x01;
pub const SUPPORT_MAC_ADDRESS: u32 = 0x02;
pub const SUPPORT_INFO_PAGE: u32 = 0x04;

/// What the programmer knows about the connected chip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitInfo {
    /// The ID the programmer reports, e.g. 0x2530.
    pub id: u32,
    /// Like `CC2530`.
    pub name: String,
    /// Read from the chip.
    pub internal_id: u8,
    pub revision: u8,
    pub flags: u32,
    /// In KB; 0 when the chip does not tell.
    pub flash_size: u32,
    pub max_flash_size: u32,
    /// Possible flash sizes in KB.
    pub flash_sizes: Vec<u32>,
    pub ram_size: u32,
    pub mac_address_count: u32,
    pub mac_address_size: u32,
    /// In KB.
    pub flash_page_size: u32,
}

impl UnitInfo {
    /// The flash size in bytes (the maximum when the size is unknown).
    pub fn actual_flash_size(&self) -> usize {
        1024 * if self.flash_size != 0 {
            self.flash_size
        } else {
            self.max_flash_size
        } as usize
    }

    pub fn supports_mac(&self) -> bool {
        self.flags & SUPPORT_MAC_ADDRESS != 0
    }

    pub fn supports_info_page(&self) -> bool {
        self.flags & SUPPORT_INFO_PAGE != 0
    }
}

/// Register addresses and block sizes of a chip family.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnitCoreInfo {
    pub lock_size: usize,
    pub flash_word_size: usize,
    pub verify_block_size: usize,
    pub write_block_size: usize,
    pub xbank_offset: u16,
    pub dma0_cfg_offset: u16,
    pub dma_data_offset: u16,
    pub memctr: u16,
    pub fmap: u16,
    pub rndl: u16,
    pub rndh: u16,
    pub fctl: u16,
    pub fwdata: u16,
    pub faddrl: u16,
    pub faddrh: u16,
    pub dma0_cfgl: u16,
    pub dma0_cfgh: u16,
    pub dma_arm: u16,
    pub dma_req: u16,
    pub dma_irq: u16,
    pub fctl_write: u8,
}

/// Debug status bits.
pub const DEBUG_STATUS_DEBUG_LOCKED: u8 = 0x04;
pub const DEBUG_STATUS_CPU_HALTED: u8 = 0x20;
pub const DEBUG_STATUS_CHIP_ERASE_BUSY: u8 = 0x80;

/// Debug configuration bits.
pub const DEBUG_CONFIG_SEL_FLASH_INFO_PAGE: u8 = 0x01;
pub const DEBUG_CONFIG_TIMER_SUSPEND: u8 = 0x02;
pub const DEBUG_CONFIG_SOFT_POWER_MODE: u8 = 0x20;

/// Debug commands.
pub const DEBUG_COMMAND_CHIP_ERASE: u8 = 0x14;
pub const DEBUG_COMMAND_WR_CONFIG: u8 = 0x1D;
pub const DEBUG_COMMAND_RD_CONFIG: u8 = 0x24;
pub const DEBUG_COMMAND_READ_STATUS: u8 = 0x34;
