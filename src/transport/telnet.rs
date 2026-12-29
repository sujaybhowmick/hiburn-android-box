//! A serial port shared over the network with the telnet protocol.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use super::Transport;
use crate::error::{Error, Result};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const DISCARD_MAX_TIME: Duration = Duration::from_millis(200);
/// The system refuses a timeout of zero
const MIN_TIMEOUT: Duration = Duration::from_millis(1);

/// Starts every telnet command. As data it is doubled.
const IAC: u8 = 0xff;
const DONT: u8 = 0xfe;
const DO: u8 = 0xfd;
const WONT: u8 = 0xfc;
const WILL: u8 = 0xfb;
const SUBNEGOTIATION: u8 = 0xfa;
const SUBNEGOTIATION_END: u8 = 0xf0;

/// Parses `[HOST:]PORT`.
pub fn parse_endpoint(text: &str) -> std::result::Result<(String, u16), String> {
    let (host, port) = text.split_once(':').unwrap_or(("localhost", text));
    match port.parse() {
        Ok(port) if port != 0 && !host.is_empty() => Ok((host.to_owned(), port)),
        _ => Err(format!("'{text}' is not [HOST:]PORT")),
    }
}

/// What the next received byte belongs to
#[derive(Clone, Copy)]
enum State {
    Data,
    Command,
    Option(u8),
    Subnegotiation,
    SubnegotiationCommand,
}

pub struct Telnet {
    stream: TcpStream,
    state: State,
}

impl Telnet {
    pub fn connect(host: &str, port: u16) -> Result<Self> {
        let error = |error| Error::new(format!("Can't connect to {host}:{port}: {error}."));
        let mut last_error = ErrorKind::NotFound.into();
        for address in (host, port).to_socket_addrs().map_err(error)? {
            match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(stream) => {
                    stream.set_nodelay(true).map_err(error)?;
                    stream
                        .set_write_timeout(Some(WRITE_TIMEOUT))
                        .map_err(error)?;
                    return Ok(Self {
                        stream,
                        state: State::Data,
                    });
                }
                Err(error) => last_error = error,
            }
        }
        Err(error(last_error))
    }

    /// Moves the data to the start of `buf` and returns its size. All options are refused.
    fn decode(&mut self, buf: &mut [u8]) -> Result<usize> {
        let mut size = 0;
        let mut answer = Vec::new();
        for i in 0..buf.len() {
            let byte = buf[i];
            self.state = match (self.state, byte) {
                (State::Data, IAC) => State::Command,
                (State::Data, _) | (State::Command, IAC) => {
                    buf[size] = byte;
                    size += 1;
                    State::Data
                }
                (State::Command, WILL | WONT | DO | DONT) => State::Option(byte),
                (State::Command, SUBNEGOTIATION) => State::Subnegotiation,
                (State::Command, _) => State::Data,
                (State::Option(request), option) => {
                    match request {
                        WILL => answer.extend([IAC, DONT, option]),
                        DO => answer.extend([IAC, WONT, option]),
                        _ => {} // nothing was turned on, so there is nothing to confirm
                    }
                    State::Data
                }
                (State::Subnegotiation, IAC) => State::SubnegotiationCommand,
                (State::SubnegotiationCommand, SUBNEGOTIATION_END) => State::Data,
                (State::Subnegotiation | State::SubnegotiationCommand, _) => State::Subnegotiation,
            };
        }
        if !answer.is_empty() {
            self.send(&answer)?;
        }
        Ok(size)
    }

    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.stream.write_all(bytes).map_err(connection_error)
    }
}

fn connection_error(error: std::io::Error) -> Error {
    Error::new(format!(
        "The connection to the serial port failed: {error}."
    ))
}

impl Transport for Telnet {
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline
                .saturating_duration_since(Instant::now())
                .max(MIN_TIMEOUT);
            self.stream
                .set_read_timeout(Some(left))
                .map_err(connection_error)?;
            match self.stream.read(buf) {
                Ok(0) => return Err(Error::new("The connection to the serial port was closed.")),
                Ok(count) => {
                    let size = self.decode(&mut buf[..count])?;
                    if size > 0 {
                        return Ok(size);
                    }
                }
                Err(error) => match error.kind() {
                    ErrorKind::WouldBlock | ErrorKind::TimedOut => return Ok(0),
                    ErrorKind::Interrupted => {}
                    _ => return Err(connection_error(error)),
                },
            }
            if Instant::now() >= deadline {
                return Ok(0);
            }
        }
    }

    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        let mut encoded = Vec::with_capacity(data.len());
        for &byte in data {
            encoded.push(byte);
            if byte == IAC {
                encoded.push(IAC);
            }
        }
        self.send(&encoded)
    }

    fn discard_input(&mut self) -> Result<()> {
        let deadline = Instant::now() + DISCARD_MAX_TIME;
        while self.read(&mut [0; 1024], MIN_TIMEOUT)? > 0 && Instant::now() < deadline {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(5);
    const SHORT: Duration = Duration::from_millis(30);

    fn pair() -> (Telnet, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let telnet = Telnet::connect("localhost", port).unwrap();
        let server = listener.accept().unwrap().0;
        server.set_nodelay(true).unwrap();
        server.set_read_timeout(Some(LONG)).unwrap();
        (telnet, server)
    }

    fn read_exactly(telnet: &mut Telnet, count: usize) -> Vec<u8> {
        let mut received = Vec::new();
        while received.len() < count {
            let mut buf = [0; 64];
            let n = telnet.read(&mut buf, LONG).unwrap();
            assert!(n > 0, "only {received:?}");
            received.extend(&buf[..n]);
        }
        received
    }

    #[test]
    fn endpoints() {
        assert_eq!(parse_endpoint("4000"), Ok(("localhost".into(), 4000)));
        assert_eq!(parse_endpoint("lab:4000"), Ok(("lab".into(), 4000)));
        for text in ["", "lab", "lab:", ":4000", "a:b:1", "70000", "0"] {
            assert!(parse_endpoint(text).is_err(), "{text}");
        }
    }

    #[test]
    fn data_byte_ff_is_doubled_on_the_wire() {
        let (mut telnet, mut server) = pair();
        telnet.write_all(b"\x00\x03\xff\xffA").unwrap();
        let mut wire = [0; 7];
        server.read_exact(&mut wire).unwrap();
        assert_eq!(&wire, b"\x00\x03\xff\xff\xff\xffA");
        server.write_all(b"\x00\xff\xffB").unwrap();
        assert_eq!(read_exactly(&mut telnet, 3), b"\x00\xffB");
    }

    #[test]
    fn data_byte_ff_split_between_reads() {
        let (mut telnet, mut server) = pair();
        server.write_all(b"A\xff").unwrap();
        assert_eq!(read_exactly(&mut telnet, 1), b"A");
        assert_eq!(telnet.read(&mut [0; 8], SHORT).unwrap(), 0);
        server.write_all(b"\xffB").unwrap();
        assert_eq!(read_exactly(&mut telnet, 2), b"\xffB");
    }

    #[test]
    fn options_are_refused_and_removed() {
        let (mut telnet, mut server) = pair();
        // WILL ECHO, DO LINEMODE, a subnegotiation, WONT, DONT and NOP
        server
            .write_all(b"a\xff\xfb\x01b\xff\xfd\x22c\xff\xfa\x18\x01x\xff\xff\xff\xf0d\xff\xfc\x05\xff\xfe\x05\xff\xf1e")
            .unwrap();
        assert_eq!(read_exactly(&mut telnet, 5), b"abcde");
        let mut wire = [0; 6];
        server.read_exact(&mut wire).unwrap();
        assert_eq!(&wire, b"\xff\xfe\x01\xff\xfc\x22");
        server.set_read_timeout(Some(SHORT)).unwrap();
        assert!(server.read(&mut wire).is_err(), "answered WONT or DONT");
    }

    #[test]
    fn silence_ends_with_the_timeout() {
        let (mut telnet, _server) = pair();
        let start = Instant::now();
        assert_eq!(telnet.read(&mut [0; 8], SHORT).unwrap(), 0);
        assert!(start.elapsed() >= SHORT && start.elapsed() < LONG);
    }

    #[test]
    fn closed_connection_is_an_error() {
        let (mut telnet, server) = pair();
        drop(server);
        let message = telnet.read(&mut [0; 8], LONG).unwrap_err().to_string();
        assert!(message.contains("closed"), "{message}");
    }

    #[test]
    fn nobody_listens() {
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let message = Telnet::connect("127.0.0.1", port).err().unwrap();
        let message = message.to_string();
        assert!(message.contains(&format!("127.0.0.1:{port}")), "{message}");
    }

    #[test]
    fn discarding_input() {
        let (mut telnet, mut server) = pair();
        server.write_all(b"old").unwrap();
        assert_eq!(read_exactly(&mut telnet, 3), b"old");
        server.write_all(b"older").unwrap();
        std::thread::sleep(SHORT);
        telnet.discard_input().unwrap();
        server.write_all(b"new").unwrap();
        assert_eq!(read_exactly(&mut telnet, 3), b"new");
    }
}
