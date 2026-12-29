//! A local serial port.

use std::io::ErrorKind;
use std::time::Duration;

use serial2::{CharSize, FlowControl, Parity, SerialPort, Settings, StopBits};

use super::Transport;
use crate::error::{Error, Result};

const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialSpec {
    pub port: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: char,
    pub stop_bits: u8,
}

impl SerialSpec {
    /// Parses `PORT[:BAUD[:DPS]]`, where DPS is data bits, parity and stop bits, like `8N1`.
    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let error = || format!("'{text}' is not PORT[:BAUD[:DPS]], like /dev/ttyUSB0:115200:8N1");
        let mut parts = text.split(':');
        let port = parts.next().unwrap_or_default();
        let baud = parts.next().filter(|baud| !baud.is_empty());
        let dps = parts.next().filter(|dps| !dps.is_empty()).unwrap_or("8N1");
        if port.is_empty() || parts.next().is_some() {
            return Err(error());
        }

        let baud = match baud.map_or(Ok(115_200), str::parse) {
            Ok(baud) if baud > 0 => baud,
            _ => return Err(error()),
        };
        let mut chars = dps.chars();
        let data_bits = match chars.next().and_then(|c| c.to_digit(10)) {
            Some(bits @ 5..=8) => bits as u8,
            _ => return Err(error()),
        };
        let parity = match chars.next().map(|c| c.to_ascii_uppercase()) {
            Some(parity @ ('N' | 'E' | 'O')) => parity,
            _ => return Err(error()),
        };
        let stop_bits = match chars.as_str() {
            "1" => 1,
            "2" => 2,
            _ => return Err(format!("{}, with 1 or 2 stop bits", error())),
        };
        Ok(Self {
            port: port.to_owned(),
            baud,
            data_bits,
            parity,
            stop_bits,
        })
    }

    fn apply(&self, settings: &mut Settings) -> std::io::Result<()> {
        settings.set_raw();
        settings.set_baud_rate(self.baud)?;
        settings.set_char_size(match self.data_bits {
            5 => CharSize::Bits5,
            6 => CharSize::Bits6,
            7 => CharSize::Bits7,
            _ => CharSize::Bits8,
        });
        settings.set_parity(match self.parity {
            'E' => Parity::Even,
            'O' => Parity::Odd,
            _ => Parity::None,
        });
        settings.set_stop_bits(match self.stop_bits {
            2 => StopBits::Two,
            _ => StopBits::One,
        });
        settings.set_flow_control(FlowControl::None);
        Ok(())
    }
}

pub struct Serial {
    port: SerialPort,
}

impl Serial {
    pub fn open(spec: &SerialSpec) -> Result<Self> {
        let open = || {
            let mut port = SerialPort::open(&spec.port, |mut settings: Settings| {
                spec.apply(&mut settings)?;
                Ok(settings)
            })?;
            port.set_write_timeout(WRITE_TIMEOUT)?;
            Ok(port)
        };
        match open() {
            Ok(port) => Ok(Self { port }),
            Err(error) => Err(explain_open_error(&spec.port, &error)),
        }
    }
}

fn explain_open_error(port: &str, error: &std::io::Error) -> Error {
    let hint = match error.kind() {
        ErrorKind::PermissionDenied => {
            "\nJoin the group that owns it, then log out and back in: sudo usermod -aG dialout $USER"
        }
        _ => "",
    };
    Error::new(format!("Can't open serial port {port}: {error}.{hint}"))
}

fn port_error(error: std::io::Error) -> Error {
    Error::new(format!("The serial port failed: {error}."))
}

impl Transport for Serial {
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        self.port.set_read_timeout(timeout).map_err(port_error)?;
        loop {
            match self.port.read(buf) {
                Ok(0) => return Err(Error::new("The serial port was disconnected.")),
                Ok(count) => return Ok(count),
                Err(error) => match error.kind() {
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => return Ok(0),
                    ErrorKind::Interrupted => {}
                    _ => return Err(port_error(error)),
                },
            }
        }
    }

    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.port.write_all(data).map_err(port_error)
    }

    fn discard_input(&mut self) -> Result<()> {
        self.port.discard_input_buffer().map_err(port_error)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Error as IoError, ErrorKind};

    use super::*;

    const LONG: Duration = Duration::from_secs(5);
    const SHORT: Duration = Duration::from_millis(30);

    fn spec(port: &str, baud: u32, data_bits: u8, parity: char, stop_bits: u8) -> SerialSpec {
        SerialSpec {
            port: port.into(),
            baud,
            data_bits,
            parity,
            stop_bits,
        }
    }

    fn pair() -> (Serial, SerialPort) {
        let (ours, mut device) = SerialPort::pair().unwrap();
        device.set_read_timeout(LONG).unwrap();
        (Serial { port: ours }, device)
    }

    #[test]
    fn specs() {
        for (text, expected) in [
            ("/dev/ttyUSB0", spec("/dev/ttyUSB0", 115_200, 8, 'N', 1)),
            ("/dev/ttyUSB0:9600", spec("/dev/ttyUSB0", 9600, 8, 'N', 1)),
            ("tty:9600:7E2", spec("tty", 9600, 7, 'E', 2)),
            ("tty::8o1", spec("tty", 115_200, 8, 'O', 1)),
        ] {
            assert_eq!(SerialSpec::parse(text), Ok(expected), "{text}");
        }
        for text in [
            "",
            ":9600",
            "t:x",
            "t:0",
            "t:1:8N",
            "t:1:9N1",
            "t:1:8X1",
            "t:1:8N3",
            "t:1:8N1:x",
            "t:1:é",
        ] {
            assert!(SerialSpec::parse(text).is_err(), "{text}");
        }
        let message = SerialSpec::parse("tty:9600:8N1.5").unwrap_err();
        assert!(message.contains("1 or 2 stop bits"), "{message}");
    }

    #[test]
    fn bytes_pass_unchanged() {
        let (mut serial, device) = pair();
        let all: Vec<u8> = (0..=255).collect();
        serial.write_all(&all).unwrap();
        let mut received = [0; 256];
        device.read_exact(&mut received).unwrap();
        assert_eq!(received[..], all);

        device.write_all(b"\x00\x03\xff\r\n").unwrap();
        let mut buf = [0; 16];
        let mut count = 0;
        while count < 5 {
            count += serial.read(&mut buf[count..], LONG).unwrap();
        }
        assert_eq!(&buf[..count], b"\x00\x03\xff\r\n");
    }

    #[test]
    fn silence_ends_with_the_timeout() {
        let (mut serial, _device) = pair();
        assert_eq!(serial.read(&mut [0; 8], SHORT).unwrap(), 0);
    }

    #[test]
    fn discarding_input() {
        let (mut serial, device) = pair();
        device.write_all(b"old").unwrap();
        std::thread::sleep(SHORT);
        serial.discard_input().unwrap();
        assert_eq!(serial.read(&mut [0; 8], SHORT).unwrap(), 0);
    }

    #[test]
    fn errors_name_the_port_and_the_remedy() {
        let denied = explain_open_error("/dev/ttyUSB7", &ErrorKind::PermissionDenied.into());
        let denied = denied.to_string();
        assert!(
            denied.contains("/dev/ttyUSB7") && denied.contains("dialout"),
            "{denied}"
        );
        let other = explain_open_error("/dev/ttyUSB7", &IoError::other("broken")).to_string();
        assert!(
            other.contains("broken") && !other.contains("dialout"),
            "{other}"
        );

        let missing = SerialSpec::parse("/nonexistent/tty").unwrap();
        let message = Serial::open(&missing).err().unwrap().to_string();
        assert!(message.contains("/nonexistent/tty"), "{message}");
    }
}
