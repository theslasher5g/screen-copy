//! Parsers for adb output. Input is treated as untrusted: every field is
//! validated, unknown lines are ignored, and nothing panics on malformed data.

use crate::domain::validate::Serial;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    /// Connected and authorized (`device`).
    Connected,
    /// The phone has not yet confirmed "Allow USB debugging".
    Unauthorized,
    /// Authorization dialog is being shown / key exchange in progress.
    Authorizing,
    /// Known to adb but not responding.
    Offline,
    /// Transport is being established.
    Connecting,
    /// Linux: the USB device node is not accessible (udev rules missing).
    NoPermissions,
    /// Bootloader, recovery, sideload, host, …: not usable for mirroring.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    Usb,
    Wifi,
    Emulator,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: Serial,
    pub state: DeviceState,
    pub connection: ConnectionKind,
    pub model: Option<String>,
    pub product: Option<String>,
    pub device: Option<String>,
    pub transport_id: Option<u32>,
}

/// Parses the output of `adb devices -l`.
///
/// ```text
/// List of devices attached
/// 0123456789ABCDEF       device usb:1-4 product:Pong model:A065 device:Pong transport_id:3
/// 192.168.1.20:37123     device product:Pong model:A065 device:Pong transport_id:4
/// 0123456789ABCDEF       no permissions (missing udev rules? user is in the plugdev group); see [http://developer.android.com/tools/device.html] usb:1-4 transport_id:5
/// ```
pub fn parse_devices(output: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        if let Some(dev) = parse_device_line(line) {
            // Ignore duplicates defensively.
            if !devices.iter().any(|d: &AdbDevice| d.serial == dev.serial) {
                devices.push(dev);
            }
        }
    }
    devices
}

fn parse_device_line(line: &str) -> Option<AdbDevice> {
    let (serial_raw, rest) = line.split_once(char::is_whitespace)?;
    let serial = Serial::parse(serial_raw).ok()?;
    let rest = rest.trim_start();

    let (state, attrs) = if let Some(after) = rest.strip_prefix("no permissions") {
        // The free-text explanation may contain spaces; attributes follow it.
        (DeviceState::NoPermissions, after)
    } else {
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let state = match word {
            "device" => DeviceState::Connected,
            "unauthorized" => DeviceState::Unauthorized,
            "authorizing" => DeviceState::Authorizing,
            "offline" => DeviceState::Offline,
            "connecting" => DeviceState::Connecting,
            "bootloader" | "recovery" | "sideload" | "rescue" | "host" | "unknown" => {
                DeviceState::Other
            }
            _ => return None,
        };
        (state, after)
    };

    let mut model = None;
    let mut product = None;
    let mut device = None;
    let mut transport_id = None;
    let mut has_usb = false;
    for token in attrs.split_whitespace() {
        let Some((key, value)) = token.split_once(':') else {
            continue;
        };
        match key {
            "usb" => has_usb = true,
            "model" => model = sanitize_attr(value),
            "product" => product = sanitize_attr(value),
            "device" => device = sanitize_attr(value),
            "transport_id" => transport_id = value.parse::<u32>().ok(),
            _ => {}
        }
    }

    let connection = classify(serial.as_str(), has_usb);
    Some(AdbDevice {
        serial,
        state,
        connection,
        model,
        product,
        device,
        transport_id,
    })
}

fn classify(serial: &str, has_usb: bool) -> ConnectionKind {
    if has_usb {
        ConnectionKind::Usb
    } else if serial.contains("._adb-tls-connect.") || is_host_port(serial) {
        ConnectionKind::Wifi
    } else if serial.starts_with("emulator-") {
        ConnectionKind::Emulator
    } else {
        ConnectionKind::Unknown
    }
}

fn is_host_port(serial: &str) -> bool {
    match serial.rsplit_once(':') {
        Some((host, port)) => {
            !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// Device attributes from adb are restricted to a safe charset and length;
/// adb itself already replaces spaces with underscores.
fn sanitize_attr(value: &str) -> Option<String> {
    let ok = !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    ok.then(|| value.to_owned())
}

/// Version information from `adb version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbVersion {
    /// Protocol version, e.g. `1.0.41`.
    pub protocol: (u32, u32, u32),
    /// Platform-tools version, e.g. `37.0.1` (absent in very old adb).
    pub platform_tools: Option<(u32, u32, u32)>,
}

/// Parses `adb version`:
///
/// ```text
/// Android Debug Bridge version 1.0.41
/// Version 37.0.1-15733141
/// Installed as /usr/lib/…/adb
/// ```
pub fn parse_adb_version(output: &str) -> Option<AdbVersion> {
    let mut protocol = None;
    let mut platform_tools = None;
    for line in output.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("Android Debug Bridge version ") {
            protocol = parse_triple(v);
        } else if let Some(v) = line.strip_prefix("Version ") {
            let v = v.split(['-', ' ']).next().unwrap_or("");
            platform_tools = parse_triple(v);
        }
    }
    Some(AdbVersion {
        protocol: protocol?,
        platform_tools,
    })
}

pub fn parse_triple(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim().split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    let c = it.next().map_or(Some(0), |c| c.parse().ok())?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
* daemon not running; starting now at tcp:5037
* daemon started successfully
List of devices attached
0123456789ABCDEF       device usb:1-4 product:Pong model:A065 device:Pong transport_id:3
192.168.1.20:37123     device product:Pong model:A065 device:Pong transport_id:4
adb-0123456789ABCDEF-AbCdEf._adb-tls-connect._tcp device product:Pong model:A065 device:Pong transport_id:5
FEDCBA9876543210       unauthorized usb:1-2 transport_id:6
192.168.1.21:5555      offline transport_id:7
emulator-5554          device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64 device:emu64x transport_id:8

";

    #[test]
    fn parses_all_device_kinds() {
        let d = parse_devices(SAMPLE);
        assert_eq!(d.len(), 6);

        assert_eq!(d[0].serial.as_str(), "0123456789ABCDEF");
        assert_eq!(d[0].state, DeviceState::Connected);
        assert_eq!(d[0].connection, ConnectionKind::Usb);
        assert_eq!(d[0].model.as_deref(), Some("A065"));
        assert_eq!(d[0].transport_id, Some(3));

        assert_eq!(d[1].connection, ConnectionKind::Wifi);
        assert_eq!(d[2].connection, ConnectionKind::Wifi);

        assert_eq!(d[3].state, DeviceState::Unauthorized);
        assert_eq!(d[3].model, None);

        assert_eq!(d[4].state, DeviceState::Offline);
        assert_eq!(d[4].connection, ConnectionKind::Wifi);

        assert_eq!(d[5].connection, ConnectionKind::Emulator);
    }

    #[test]
    fn parses_no_permissions_with_free_text() {
        let out = "List of devices attached\n\
            0123456789ABCDEF       no permissions (missing udev rules? user is in the plugdev group); see [http://developer.android.com/tools/device.html] usb:1-4 transport_id:5\n";
        let d = parse_devices(out);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].state, DeviceState::NoPermissions);
        assert_eq!(d[0].connection, ConnectionKind::Usb);
        assert_eq!(d[0].transport_id, Some(5));
    }

    #[test]
    fn parses_short_format_without_attributes() {
        let d = parse_devices("List of devices attached\nABC123\tdevice\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].state, DeviceState::Connected);
        assert_eq!(d[0].connection, ConnectionKind::Unknown);
    }

    #[test]
    fn empty_list() {
        assert!(parse_devices("List of devices attached\n\n").is_empty());
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn ignores_malicious_or_garbage_lines() {
        let out = "List of devices attached\n\
            --evil device usb:1\n\
            a;b device\n\
            ABC weirdstate\n\
            ABC\n\
            GOOD device model:<script>alert(1)</script> product:ok_1\n";
        let d = parse_devices(out);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].serial.as_str(), "GOOD");
        assert_eq!(d[0].model, None, "unsafe attribute must be dropped");
        assert_eq!(d[0].product.as_deref(), Some("ok_1"));
    }

    #[test]
    fn deduplicates() {
        let d = parse_devices("A device\nA device\n");
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn handles_crlf() {
        let d = parse_devices("List of devices attached\r\nABC\tdevice usb:1-1\r\n\r\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].connection, ConnectionKind::Usb);
    }

    #[test]
    fn parses_adb_version() {
        let v = parse_adb_version(
            "Android Debug Bridge version 1.0.41\nVersion 37.0.1-15733141\nInstalled as /x/adb\nRunning on Linux\n",
        );
        assert_eq!(
            v,
            Some(AdbVersion {
                protocol: (1, 0, 41),
                platform_tools: Some((37, 0, 1))
            })
        );
    }

    #[test]
    fn parses_old_adb_version() {
        let v = parse_adb_version("Android Debug Bridge version 1.0.39\nRevision abc\n");
        assert_eq!(
            v.map(|v| (v.protocol, v.platform_tools)),
            Some(((1, 0, 39), None))
        );
        assert_eq!(parse_adb_version("garbage"), None);
    }

    #[test]
    fn triple_parsing() {
        assert_eq!(parse_triple("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_triple("5.0"), Some((5, 0, 0)));
        assert_eq!(parse_triple("1.2.3.4"), None);
        assert_eq!(parse_triple("x.1"), None);
    }
}
