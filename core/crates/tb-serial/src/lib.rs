//! Cross-platform RS-232 / USB-UART serial port discovery and I/O transport.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::io::{Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};
use tb_core::{
    ErrorCode, Protocol, Result, SerialConfig, SerialFlowControl, SerialParity, SerialStopBits,
    TermBaseError,
};

/// Protocol handled by this transport crate.
pub const PROTOCOL: Protocol = Protocol::Serial;

/// Discovered host serial device descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortDescriptor {
    /// OS device path (e.g. `/dev/cu.usbserial-*`, `/dev/ttyUSB0`, `COM3`).
    pub port_name: String,
    /// Human-readable port classification (`usb`, `pci`, `bluetooth`, `unknown`).
    pub port_type: String,
    /// Optional USB product label.
    pub product: Option<String>,
}

/// Validates serial port parameters before opening an OS serial handle.
pub fn validate_serial_config(config: &SerialConfig) -> Result<()> {
    if config.device_path.trim().is_empty() {
        return Err(TermBaseError::invalid_input("serial device path is empty"));
    }
    if !(5..=8).contains(&config.data_bits) {
        return Err(TermBaseError::invalid_input(
            "serial data_bits must be between 5 and 8",
        ));
    }
    if config.baud_rate == 0 {
        return Err(TermBaseError::invalid_input(
            "serial baud_rate must be non-zero",
        ));
    }
    Ok(())
}

/// Enumerates all available OS RS-232 / USB-UART serial ports.
pub fn list_ports() -> Result<Vec<SerialPortDescriptor>> {
    let ports = serialport::available_ports().map_err(|e| {
        TermBaseError::new(
            ErrorCode::TransportError,
            format!("failed to enumerate serial ports: {e}"),
        )
    })?;
    Ok(ports
        .into_iter()
        .map(|p| {
            let (port_type, product) = match p.port_type {
                SerialPortType::UsbPort(u) => ("usb".to_owned(), u.product),
                SerialPortType::PciPort => ("pci".to_owned(), None),
                SerialPortType::BluetoothPort => ("bluetooth".to_owned(), None),
                SerialPortType::Unknown => ("unknown".to_owned(), None),
            };
            SerialPortDescriptor {
                port_name: p.port_name,
                port_type,
                product,
            }
        })
        .collect())
}

/// Live OS serial port session handle.
pub struct SerialSession {
    port: Box<dyn SerialPort>,
}

impl SerialSession {
    /// Opens a configured OS serial port device.
    pub fn open(config: &SerialConfig, timeout: Duration) -> Result<Self> {
        validate_serial_config(config)?;
        let data_bits = match config.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        };
        let parity = match config.parity {
            SerialParity::None => Parity::None,
            SerialParity::Odd => Parity::Odd,
            SerialParity::Even => Parity::Even,
        };
        let stop_bits = match config.stop_bits {
            SerialStopBits::One | SerialStopBits::OnePointFive => StopBits::One,
            SerialStopBits::Two => StopBits::Two,
        };
        let flow_control = match config.flow_control {
            SerialFlowControl::None => FlowControl::None,
            SerialFlowControl::SoftwareXonXoff => FlowControl::Software,
            SerialFlowControl::HardwareRtsCts => FlowControl::Hardware,
        };
        let port = serialport::new(&config.device_path, config.baud_rate)
            .data_bits(data_bits)
            .parity(parity)
            .stop_bits(stop_bits)
            .flow_control(flow_control)
            .timeout(timeout)
            .open()
            .map_err(|e| {
                TermBaseError::new(
                    ErrorCode::TransportError,
                    format!("failed to open serial port {}: {e}", config.device_path),
                )
            })?;
        Ok(Self { port })
    }

    /// Reads available bytes from the serial port.
    pub fn read_bytes(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.port.read(buf).map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("serial read failed: {e}"),
            )
        })
    }

    /// Writes bytes to the serial port and flushes.
    pub fn write_bytes(&mut self, data: &[u8]) -> Result<()> {
        self.port.write_all(data).map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("serial write failed: {e}"),
            )
        })?;
        self.port.flush().map_err(|e| {
            TermBaseError::new(
                ErrorCode::TransportError,
                format!("serial flush failed: {e}"),
            )
        })
    }
}
