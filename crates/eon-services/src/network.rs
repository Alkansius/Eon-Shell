//! Network interface and Wi-Fi signal strength telemetry via sysfs & procfs.

use std::fs;
use std::path::Path;

/// Active network transport type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkKind {
    Wifi,
    Ethernet,
    Disconnected,
}

/// Snapshot of network connectivity and signal bars (`0..=4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkStatus {
    pub connected: bool,
    pub kind: NetworkKind,
    pub signal_bars: u8,
}

impl Default for NetworkStatus {
    fn default() -> Self {
        Self {
            connected: false,
            kind: NetworkKind::Disconnected,
            signal_bars: 0,
        }
    }
}

/// Reads `/sys/class/net` and `/proc/net/wireless` without spawning subprocesses.
pub fn read_network() -> NetworkStatus {
    let net_dir = Path::new("/sys/class/net");
    let Ok(entries) = fs::read_dir(net_dir) else {
        return NetworkStatus::default();
    };

    let mut has_ethernet_up = false;
    let mut has_wifi_up = false;
    let mut wifi_ifaces = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "lo" || name.starts_with("docker") || name.starts_with("veth") {
            continue;
        }
        let path = entry.path();
        let oper = fs::read_to_string(path.join("operstate"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if oper != "up" {
            continue;
        }
        if path.join("wireless").exists() || name.starts_with("wl") {
            has_wifi_up = true;
            wifi_ifaces.push(name);
        } else {
            has_ethernet_up = true;
        }
    }

    if has_wifi_up {
        let bars = read_wifi_bars(&wifi_ifaces).unwrap_or(3);
        return NetworkStatus {
            connected: true,
            kind: NetworkKind::Wifi,
            signal_bars: bars,
        };
    }

    if has_ethernet_up {
        return NetworkStatus {
            connected: true,
            kind: NetworkKind::Ethernet,
            signal_bars: 4,
        };
    }

    NetworkStatus::default()
}

fn read_wifi_bars(ifaces: &[String]) -> Option<u8> {
    let raw = fs::read_to_string("/proc/net/wireless").ok()?;
    parse_wireless_bars(&raw, ifaces)
}

pub(crate) fn parse_wireless_bars(raw: &str, ifaces: &[String]) -> Option<u8> {
    for line in raw.lines().skip(2) {
        let Some((iface_part, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_part.trim();
        if !ifaces.is_empty() && !ifaces.iter().any(|w| w == iface) {
            continue;
        }
        let mut cols = rest.split_whitespace();
        let _status = cols.next()?;
        let link_str = cols.next()?.trim_end_matches('.');
        if let Ok(link) = link_str.parse::<f32>() {
            // Typical Linux wext link quality scales from 0..=70.
            let ratio = (link / 70.0).clamp(0.0, 1.0);
            let bars = if ratio >= 0.75 {
                4
            } else if ratio >= 0.50 {
                3
            } else if ratio >= 0.25 {
                2
            } else if ratio > 0.0 {
                1
            } else {
                0
            };
            return Some(bars);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_net_wireless_quality() {
        let sample = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
wlp0s20f3: 0000   54.  -56.  -256        0      0      0      0      0        0
";
        let bars = parse_wireless_bars(sample, &["wlp0s20f3".to_string()]);
        assert_eq!(bars, Some(4));
    }
}
