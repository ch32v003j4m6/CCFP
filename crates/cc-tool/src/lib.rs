//! cc-tool in Rust: programming of Texas Instruments 8051-based Systems on
//! Chip (CC243x, CC251x/CC111x, CC253x/CC254x) through a CC Debugger, a
//! SmartRF04EB (also the Chinese clone 11A0:EB20) or a SmartRF05EB.
//!
//! A port of cc-tool 0.26 by George Stark (GPL v2) with the patch for the
//! SmartRF04 clone that has no "debug interface speed" request.

pub mod data;
pub mod hex;
pub mod log;
pub mod programmer;
pub mod progress;
pub mod unit;
pub mod usb;

mod driver;

pub use data::{DataSection, DataSectionStore};
pub use programmer::{
    CcProgrammer, InterfaceSpeed, OpenResult, ProgrammerInfo, SUPPORTED_DEVICES, UsbDeviceId,
    VerifyMethod,
};
pub use unit::UnitInfo;

/// An error with the message cc-tool would print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// CRC-16 of the flash verification (`boost::crc_optimal<16, 0x8005,
/// 0xFFFF, 0, false, false>`), the CRC the chip's RNDL/RNDH unit computes.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// MAC address as text, most significant byte first, separated by `sep`
/// (the bytes are stored least significant first).
pub fn mac_address_to_string(mac: &[u8], sep: &str) -> String {
    mac.iter()
        .rev()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(sep)
}

/// Parses `xx:xx:...` (`length` bytes, most significant first) into the
/// stored order (least significant first).
pub fn extract_mac_address(text: &str, length: usize) -> Option<Vec<u8>> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != length {
        return None;
    }
    let mut out = Vec::with_capacity(length);
    for p in parts.iter().rev() {
        if p.len() != 2 || !p.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        out.push(u8::from_str_radix(p, 16).ok()?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_check_value() {
        // CRC-16/CMS check value.
        assert_eq!(crc16(b"123456789"), 0xAEE7);
    }

    #[test]
    fn mac_text() {
        let mac = extract_mac_address("00:12:4B:00:01:14:38:C3", 8).unwrap();
        assert_eq!(mac[0], 0xC3);
        assert_eq!(mac_address_to_string(&mac, ":"), "00:12:4B:00:01:14:38:C3");
        assert!(extract_mac_address("00:12", 6).is_none());
    }
}
