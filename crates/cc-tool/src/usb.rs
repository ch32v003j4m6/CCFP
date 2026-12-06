//! USB access of the programmers (`usb/usb_device.cpp` of cc-tool): open by
//! VID/PID or bus address, vendor control requests and bulk transfers with a
//! timeout. Errors carry the texts of cc-tool ("libusb_bulk_transfer (in)
//! failed, Operation timed out").

use std::time::Duration;

use rusb::{DeviceHandle, GlobalContext, UsbContext};

use crate::{Error, Result, log_info};

pub const LIBUSB_ENDPOINT_IN: u8 = 0x80;
pub const LIBUSB_ENDPOINT_OUT: u8 = 0x00;
pub const LIBUSB_REQUEST_TYPE_VENDOR: u8 = 0x40;

/// The texts of `libusb_error_string` in cc-tool.
fn libusb_error_string(e: &rusb::Error) -> &'static str {
    use rusb::Error::*;
    match e {
        Io => "Input/output error",
        InvalidParam => "Invalid parameter",
        Access => "Access denied (insufficient permissions)",
        NoDevice => "No such device (it may have been disconnected)",
        NotFound => "Entity not found",
        Busy => "Resource busy",
        Timeout => "Operation timed out",
        Overflow => "Overflow",
        Pipe => "Pipe error",
        Interrupted => "System call interrupted (perhaps due to signal)",
        NoMem => "Insufficient memory",
        NotSupported => "Operation not supported or unimplemented on this platform",
        BadDescriptor | Other => "Other error",
    }
}

fn on_error(context: &str, e: rusb::Error) -> Error {
    Error::new(format!("{context} failed, {}", libusb_error_string(&e)))
}

fn on_timeout_error(context: &str, total: usize, transferred: usize) -> Error {
    Error::new(format!(
        "{context} timeout, transferred {transferred} from {total}"
    ))
}

/// Hex dump with a separator (`binary_to_hex`).
pub fn binary_to_hex(data: &[u8], separator: &str) -> String {
    data.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(separator)
}

/// The fields of the USB device descriptor the programmer uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub vendor_id: u16,
    pub product_id: u16,
    /// `bcdDevice`, raw (the debugger ID of TI's tools is its hex digits).
    pub bcd_device: u16,
    pub product_index: u8,
}

/// A device of the bus, as listed without opening it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusDevice {
    pub bus: u8,
    pub address: u8,
    pub vendor_id: u16,
    pub product_id: u16,
}

/// All devices on the bus with their VID/PID (no device is opened).
pub fn list_bus_devices() -> Result<Vec<BusDevice>> {
    let devices = GlobalContext::default()
        .devices()
        .map_err(|e| on_error("libusb_get_device_list", e))?;
    Ok(devices
        .iter()
        .filter_map(|d| {
            let desc = d.device_descriptor().ok()?;
            Some(BusDevice {
                bus: d.bus_number(),
                address: d.address(),
                vendor_id: desc.vendor_id(),
                product_id: desc.product_id(),
            })
        })
        .collect())
}

/// One opened USB device.
pub struct UsbDevice {
    handle: Option<DeviceHandle<GlobalContext>>,
    timeout: Duration,
    claimed: Option<u8>,
}

impl Default for UsbDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl UsbDevice {
    pub fn new() -> Self {
        UsbDevice {
            handle: None,
            timeout: Duration::from_millis(3000),
            claimed: None,
        }
    }

    pub fn set_transfer_timeout(&mut self, timeout_ms: u64) {
        log_info!("usb, set timeout {} ms", timeout_ms);
        self.timeout = Duration::from_millis(timeout_ms);
    }

    pub fn opened(&self) -> bool {
        self.handle.is_some()
    }

    pub fn close(&mut self) {
        if let (Some(h), Some(i)) = (self.handle.as_mut(), self.claimed.take()) {
            let _ = h.release_interface(i);
        }
        self.handle = None;
    }

    fn handle(&mut self) -> Result<&mut DeviceHandle<GlobalContext>> {
        self.handle
            .as_mut()
            .ok_or_else(|| Error::new("try using not-opened device failed, Other error"))
    }

    /// Opens the first device with the IDs; false when there is none.
    pub fn open_by_vid_pid(&mut self, vendor_id: u16, product_id: u16) -> Result<bool> {
        self.close();
        let devices = GlobalContext::default()
            .devices()
            .map_err(|e| on_error("libusb_get_device_list", e))?;
        for d in devices.iter() {
            let Ok(desc) = d.device_descriptor() else {
                continue;
            };
            if desc.vendor_id() == vendor_id && desc.product_id() == product_id {
                let h = d.open().map_err(|e| on_error("libusb_open", e))?;
                self.handle = Some(h);
                log_info!(
                    "usb, open device, VID: {:04X}h, PID: {:04X}h",
                    vendor_id,
                    product_id
                );
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Opens the device at a bus address; false when there is none.
    pub fn open_by_address(&mut self, bus: u8, address: u8) -> Result<bool> {
        self.close();
        let devices = GlobalContext::default()
            .devices()
            .map_err(|e| on_error("libusb_get_device_list", e))?;
        for d in devices.iter() {
            if d.bus_number() == bus && d.address() == address {
                let h = d.open().map_err(|e| on_error("libusb_open", e))?;
                self.handle = Some(h);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The device descriptor, read from the device (raw `bcdDevice`).
    pub fn device_descriptor(&mut self) -> Result<DeviceDescriptor> {
        let timeout = self.timeout;
        let h = self.handle()?;
        let mut raw = [0u8; 18];
        // GET_DESCRIPTOR (device).
        let n = h
            .read_control(0x80, 0x06, 0x0100, 0, &mut raw, timeout)
            .map_err(|e| on_error("Failed to get device descriptor", e))?;
        if n < 18 {
            // Fall back to the cached descriptor of libusb.
            let d = h
                .device()
                .device_descriptor()
                .map_err(|e| on_error("Failed to get device descriptor", e))?;
            let v = d.device_version();
            return Ok(DeviceDescriptor {
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
                bcd_device: (u16::from(v.major()) << 8)
                    | (u16::from(v.minor()) << 4)
                    | u16::from(v.sub_minor()),
                product_index: d.product_string_index().unwrap_or(0),
            });
        }
        Ok(DeviceDescriptor {
            vendor_id: u16::from_le_bytes([raw[8], raw[9]]),
            product_id: u16::from_le_bytes([raw[10], raw[11]]),
            bcd_device: u16::from_le_bytes([raw[12], raw[13]]),
            product_index: raw[15],
        })
    }

    pub fn string_descriptor_ascii(&mut self, index: u8) -> Result<String> {
        let h = self.handle()?;
        let s = h
            .read_string_descriptor_ascii(index)
            .map_err(|e| on_error(&format!("Failed to get string descriptor {index}"), e))?;
        log_info!("usb, get string descriptor {}, data: {}", index, s);
        Ok(s)
    }

    pub fn reset_device(&mut self) -> Result<()> {
        let h = self.handle()?;
        // cc-tool ignores the result of libusb_reset_device.
        let _ = h.reset();
        Ok(())
    }

    pub fn set_configuration(&mut self, configuration: u8) -> Result<()> {
        log_info!("usb, set configuration {}", configuration);
        let h = self.handle()?;
        h.set_active_configuration(configuration)
            .map_err(|e| on_error("set_configuration", e))
    }

    pub fn claim_interface(&mut self, interface: u8) -> Result<()> {
        log_info!("usb, claim interface {}", interface);
        let h = self.handle()?;
        h.claim_interface(interface)
            .map_err(|e| on_error("claim_interface", e))?;
        self.claimed = Some(interface);
        Ok(())
    }

    pub fn bulk_read(&mut self, endpoint: u8, data: &mut [u8]) -> Result<()> {
        let timeout = self.timeout;
        let h = self.handle()?;
        let count = data.len();
        let r = h.read_bulk(endpoint | LIBUSB_ENDPOINT_IN, data, timeout);
        match r {
            Ok(n) => {
                log_info!(
                    "usb, bulk read, count {}: data: {}",
                    count,
                    binary_to_hex(&data[..n], " ")
                );
                if n != count {
                    return Err(on_timeout_error("libusb_bulk_transfer (in)", count, n));
                }
                Ok(())
            }
            Err(e) => Err(on_error("libusb_bulk_transfer (in)", e)),
        }
    }

    pub fn bulk_write(&mut self, endpoint: u8, data: &[u8]) -> Result<()> {
        log_info!(
            "usb, bulk write, count: {}, data: {}",
            data.len(),
            binary_to_hex(data, " ")
        );
        let timeout = self.timeout;
        let h = self.handle()?;
        match h.write_bulk(endpoint | LIBUSB_ENDPOINT_OUT, data, timeout) {
            Ok(n) if n == data.len() => Ok(()),
            Ok(n) => Err(on_timeout_error(
                "libusb_bulk_transfer (out)",
                data.len(),
                n,
            )),
            Err(e) => Err(on_error("libusb_bulk_transfer (out)", e)),
        }
    }

    pub fn control_write(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
    ) -> Result<()> {
        let request_type = request_type | LIBUSB_ENDPOINT_OUT;
        log_info!(
            "usb, control write, request_type: {:02X}h, request: {:02X}h, value: {:04X}h, index: {:04X}h, count: {}",
            request_type,
            request,
            value,
            index,
            data.len()
        );
        let timeout = self.timeout;
        let h = self.handle()?;
        match h.write_control(request_type, request, value, index, data, timeout) {
            Ok(n) if data.is_empty() || n == data.len() => Ok(()),
            Ok(n) => Err(on_timeout_error(
                "libusb_control_transfer (out)",
                data.len(),
                n,
            )),
            Err(e) => Err(on_error("libusb_control_transfer (out)", e)),
        }
    }

    pub fn control_read(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &mut [u8],
    ) -> Result<()> {
        let request_type = request_type | LIBUSB_ENDPOINT_IN;
        log_info!(
            "usb, control read, request_type: {:02X}h, request: {:02X}h, value: {:04X}h, index: {:04X}h, count: {}",
            request_type,
            request,
            value,
            index,
            data.len()
        );
        let timeout = self.timeout;
        let h = self.handle()?;
        let count = data.len();
        match h.read_control(request_type, request, value, index, data, timeout) {
            Ok(n) if count == 0 || n == count => {
                log_info!("usb, control read, data: {}", binary_to_hex(data, " "));
                Ok(())
            }
            Ok(n) => Err(on_timeout_error("libusb_control_transfer (in)", count, n)),
            Err(e) => Err(on_error("libusb_control_transfer (in)", e)),
        }
    }
}

impl Drop for UsbDevice {
    fn drop(&mut self) {
        self.close();
    }
}
