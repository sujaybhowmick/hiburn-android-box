//! Settings: one table feeds the command line, the help and the settings file.

use std::net::Ipv4Addr;
use std::path::Path;

use serde_json::Value;

use crate::error::{Error, Result};

pub struct Setting {
    /// Path in the settings file
    pub key: &'static str,
    /// Name on the command line
    pub option: &'static str,
    pub default: &'static str,
    pub help: &'static str,
}

pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "net.device_ip",
        option: "net-device_ip",
        default: "192.168.10.101",
        help: "IP address for the box",
    },
    Setting {
        key: "net.host_ip_mask",
        option: "net-host_ip_mask",
        default: "192.168.10.2/24",
        help: "This computer's IP address and mask length",
    },
    Setting {
        key: "mem.start_addr",
        option: "mem-start_addr",
        default: "0x00000000",
        help: "Start address of RAM",
    },
    Setting {
        key: "mem.alignment",
        option: "mem-alignment",
        default: "64K",
        help: "Alignment of uploaded images in RAM",
    },
    Setting {
        key: "mem.linux_size",
        option: "mem-linux_size",
        default: "512M",
        help: "Amount of RAM for Linux",
    },
    Setting {
        key: "mem.uboot_size",
        option: "mem-uboot_size",
        default: "512K",
        help: "Accepted for compatibility, not used",
    },
    Setting {
        key: "linux_console",
        option: "linux_console",
        default: "ttyAMA0,115200",
        help: "Linux console",
    },
];

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub device_ip: Ipv4Addr,
    pub host_ip: Ipv4Addr,
    pub host_prefix: u8,
    pub start_addr: u64,
    pub alignment: u64,
    pub linux_size: u64,
    pub uboot_size: u64,
    pub linux_console: String,
}

/// Parses `[0x|0o|0b]DIGITS[B|K|M|G]`. After `0x`, a final `b` is a digit.
pub fn parse_size(text: &str) -> std::result::Result<u64, String> {
    let error = || format!("'{text}' is not a size like 4096, 0x1000 or 4K");
    let lower = text.to_ascii_lowercase();
    let (radix, rest) = match lower.get(..2) {
        Some("0x") => (16, &lower[2..]),
        Some("0o") => (8, &lower[2..]),
        Some("0b") if lower.len() > 2 => (2, &lower[2..]),
        _ => (10, &lower[..]),
    };
    let (digits, shift) = match rest.chars().last() {
        Some('k') => (&rest[..rest.len() - 1], 10),
        Some('m') => (&rest[..rest.len() - 1], 20),
        Some('g') => (&rest[..rest.len() - 1], 30),
        Some('b') if radix != 16 => (&rest[..rest.len() - 1], 0),
        _ => (rest, 0),
    };
    // from_str_radix would accept a sign
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(error());
    }
    u64::from_str_radix(digits, radix)
        .ok()
        .and_then(|number| number.checked_mul(1 << shift))
        .ok_or_else(|| format!("'{text}' is too big"))
}

fn parse_ip(text: &str) -> std::result::Result<Ipv4Addr, String> {
    text.parse()
        .map_err(|_| format!("'{text}' is not an IPv4 address"))
}

fn parse_ip_mask(text: &str) -> std::result::Result<(Ipv4Addr, u8), String> {
    let error = || format!("'{text}' is not an address with a mask length, like 192.168.10.2/24");
    let (ip, prefix) = text.split_once('/').ok_or_else(error)?;
    match prefix.parse() {
        Ok(prefix) if prefix <= 32 => Ok((parse_ip(ip)?, prefix)),
        _ => Err(error()),
    }
}

impl Settings {
    /// Later sources win: defaults, then the file, then the command line.
    pub fn load(file: Option<&Path>, args: &[(&'static str, String)]) -> Result<Self> {
        let mut settings = Self::default();
        if let Some(path) = file {
            settings
                .apply_file(path)
                .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
        }
        for (key, value) in args {
            settings
                .set(key, value)
                .map_err(|error| Error::new(format!("{key}: {error}")))?;
        }
        Ok(settings)
    }

    /// Checks and stores one value.
    pub fn set(&mut self, key: &str, text: &str) -> std::result::Result<(), String> {
        match key {
            "net.device_ip" => self.device_ip = parse_ip(text)?,
            "net.host_ip_mask" => (self.host_ip, self.host_prefix) = parse_ip_mask(text)?,
            "mem.start_addr" => self.start_addr = parse_size(text)?,
            "mem.alignment" => {
                self.alignment = match parse_size(text)? {
                    0 => return Err("must be above 0".into()),
                    size => size,
                }
            }
            "mem.linux_size" => self.linux_size = parse_size(text)?,
            "mem.uboot_size" => self.uboot_size = parse_size(text)?,
            "linux_console" => self.linux_console = text.to_owned(),
            _ => return Err("unknown setting".into()),
        }
        Ok(())
    }

    fn apply_file(&mut self, path: &Path) -> std::result::Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
        let json = serde_json::from_str(&text).map_err(|error| format!("syntax error: {error}"))?;
        match json {
            Value::Object(_) => self.apply_json("", &json),
            _ => Err("settings must be an object, not a list or a single value".into()),
        }
    }

    fn apply_json(&mut self, key: &str, value: &Value) -> std::result::Result<(), String> {
        let result = match value {
            Value::Object(group) => {
                for (name, value) in group {
                    let key = match key {
                        "" => name.clone(),
                        _ => format!("{key}.{name}"),
                    };
                    self.apply_json(&key, value)?;
                }
                return Ok(());
            }
            Value::String(text) => self.set(key, text),
            Value::Number(number) => self.set(key, &number.to_string()),
            _ => Err("a text or a number is needed".into()),
        };
        result.map_err(|error| format!("{key}: {error}"))
    }

    pub fn host_netmask(&self) -> Ipv4Addr {
        let host_bits = 32 - u32::from(self.host_prefix);
        Ipv4Addr::from(u32::MAX.checked_shl(host_bits).unwrap_or(0))
    }
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            device_ip: Ipv4Addr::UNSPECIFIED,
            host_ip: Ipv4Addr::UNSPECIFIED,
            host_prefix: 0,
            start_addr: 0,
            alignment: 1,
            linux_size: 0,
            uboot_size: 0,
            linux_console: String::new(),
        };
        for setting in SETTINGS {
            settings
                .set(setting.key, setting.default)
                .expect("defaults are valid");
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_json(name: &str, json: &str, args: &[(&'static str, String)]) -> Result<Settings> {
        let path =
            std::env::temp_dir().join(format!("hiburn-config-{}-{name}", std::process::id()));
        std::fs::write(&path, json).unwrap();
        let settings = Settings::load(Some(&path), args);
        std::fs::remove_file(&path).unwrap();
        settings
    }

    #[test]
    fn sizes() {
        for (text, expected) in [
            ("0", 0),
            ("512", 512),
            ("12b", 12),
            ("64K", 64 << 10),
            ("10m", 10 << 20),
            ("1G", 1 << 30),
            ("0x01000000", 0x0100_0000),
            ("0X10k", 16 << 10),
            ("0x1b", 27),
            ("0b11", 3),
            ("0o17", 15),
        ] {
            assert_eq!(parse_size(text), Ok(expected), "{text}");
        }
    }

    #[test]
    fn wrong_sizes() {
        for text in [
            "",
            "K",
            "0x",
            "-1",
            "+1",
            "1.5M",
            "12T",
            "0b12",
            "1 K",
            "99999999999999999999",
            "17179869184G",
            "é",
        ] {
            assert!(parse_size(text).is_err(), "{text}");
        }
    }

    #[test]
    fn defaults_suit_the_box() {
        let settings = Settings::load(None, &[]).unwrap();
        assert_eq!(settings.device_ip, Ipv4Addr::new(192, 168, 10, 101));
        assert_eq!(settings.host_ip, Ipv4Addr::new(192, 168, 10, 2));
        assert_eq!(settings.host_netmask(), Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(settings.start_addr, 0);
        assert_eq!(settings.alignment, 0x10000);
        assert_eq!(settings.linux_size, 512 << 20);
        assert_eq!(settings.uboot_size, 512 << 10);
        assert_eq!(settings.linux_console, "ttyAMA0,115200");
        assert_eq!(SETTINGS.len(), 7);
    }

    #[test]
    fn command_line_wins_over_file_and_file_over_defaults() {
        let json = r#"{"net": {"device_ip": "10.0.0.5"}, "mem": {"linux_size": "256M", "alignment": 4096}}"#;
        let args = [("mem.linux_size", "128M".to_owned())];
        let settings = load_json("precedence", json, &args).unwrap();
        assert_eq!(settings.linux_size, 128 << 20);
        assert_eq!(settings.device_ip, Ipv4Addr::new(10, 0, 0, 5));
        assert_eq!(settings.alignment, 4096);
        assert_eq!(settings.host_ip, Ipv4Addr::new(192, 168, 10, 2));
    }

    #[test]
    fn wrong_files_are_errors() {
        for (name, json, expected) in [
            ("unknown", r#"{"mem": {"size": "1M"}}"#, "mem.size"),
            ("top", r#"{"speed": 1}"#, "speed"),
            ("type", r#"{"net": {"device_ip": true}}"#, "net.device_ip"),
            ("group", r#"{"net": "10.0.0.5"}"#, "net"),
            ("value", r#"{"net": {"device_ip": "box"}}"#, "net.device_ip"),
            ("zero", r#"{"mem": {"alignment": 0}}"#, "mem.alignment"),
            ("syntax", r#"{"mem": "#, "syntax"),
            ("list", "[]", "list"),
        ] {
            let message = load_json(name, json, &[]).unwrap_err().to_string();
            assert!(message.contains(expected), "{name}: {message}");
        }
        let missing = Settings::load(Some(Path::new("/nonexistent/hiburn.json")), &[]);
        let message = missing.unwrap_err().to_string();
        assert!(message.contains("/nonexistent/hiburn.json"), "{message}");
    }

    #[test]
    fn netmask_limits() {
        for (value, mask) in [
            ("10.0.0.1/0", Ipv4Addr::new(0, 0, 0, 0)),
            ("10.0.0.1/32", Ipv4Addr::new(255, 255, 255, 255)),
            ("10.0.0.1/20", Ipv4Addr::new(255, 255, 240, 0)),
        ] {
            let args = [("net.host_ip_mask", value.to_owned())];
            assert_eq!(Settings::load(None, &args).unwrap().host_netmask(), mask);
        }
        for value in ["10.0.0.1/33", "10.0.0.1/", "10.0.0/8"] {
            let args = [("net.host_ip_mask", value.to_owned())];
            assert!(Settings::load(None, &args).is_err(), "{value}");
        }
    }
}
