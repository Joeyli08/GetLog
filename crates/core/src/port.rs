use std::time::Duration;

use serialport::{SerialPort, SerialPortInfo, SerialPortType};

use crate::error::Result;
use crate::models::{PortInfo, PortSettings};

/// 枚举当前可用串口（默认不依赖 libudev，Windows/macOS 免安装）
pub fn list_ports() -> Vec<PortInfo> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    ports.into_iter().map(from_serialport_info).collect()
}

fn from_serialport_info(info: SerialPortInfo) -> PortInfo {
    let mut result = PortInfo {
        name: info.port_name,
        friendly_name: None,
        manufacturer: None,
        serial_number: None,
        vid_pid: None,
        port_type: "Unknown".into(),
    };
    match info.port_type {
        SerialPortType::UsbPort(u) => {
            result.port_type = "USB".into();
            result.manufacturer = u.manufacturer;
            result.serial_number = u.serial_number;
            result.friendly_name = u.product;
            result.vid_pid = format!("{:04x}:{:04x}", u.vid, u.pid).into();
        }
        SerialPortType::BluetoothPort => result.port_type = "Bluetooth".into(),
        SerialPortType::PciPort => result.port_type = "PCI".into(),
        SerialPortType::Unknown => {}
    }
    result
}

pub fn open_serial(settings: &PortSettings, dtr: bool, rts: bool) -> Result<Box<dyn SerialPort>> {
    let mut port = serialport::new(&settings.name, settings.baud_rate)
        .data_bits(settings.data_bits.into())
        .stop_bits(settings.stop_bits.into())
        .parity(settings.parity.into())
        .flow_control(settings.flow_control.into())
        .timeout(Duration::from_millis(settings.timeout_ms.max(1)))
        .open()?;
    let _ = port.write_data_terminal_ready(dtr);
    let _ = port.write_request_to_send(rts);
    Ok(port)
}
