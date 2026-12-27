//! A TFTP server for one transfer, made for the client in the box's U-Boot (`net/tftp.c` in its SDK).

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

/// U-Boot always uses this port.
pub const PORT: u16 = 69;
/// The only file that the server knows
pub const FILE_NAME: &str = "hiburn";

const READ_REQUEST: u8 = 1;
const WRITE_REQUEST: u8 = 2;
const DATA: u8 = 3;
const ACK: u8 = 4;
const ERROR: u8 = 5;
const OPTION_REPLY: u8 = 6;

const NOT_FOUND: u8 = 1;
const DENIED: u8 = 2;

const DEFAULT_BLOCK_SIZE: usize = 512;
const MIN_BLOCK_SIZE: usize = 8;
/// What fits into one Ethernet frame
const MAX_BLOCK_SIZE: usize = 1468;
const REPEAT_TIME: Duration = Duration::from_secs(1);
/// How long a request to stop may go unnoticed
const POLL_TIME: Duration = Duration::from_millis(20);

pub enum Transfer {
    ToBox(Vec<u8>),
    /// At most this many bytes are accepted.
    FromBox(u64),
}

/// Runs until it is stopped or dropped.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Vec<u8>>>,
}

impl Server {
    /// The port is open when this returns. Only `device` gets answers.
    pub fn start(address: SocketAddrV4, device: Ipv4Addr, transfer: Transfer) -> Result<Self> {
        let open = || {
            let socket = UdpSocket::bind(address)?;
            socket.set_read_timeout(Some(POLL_TIME))?;
            let port = socket.local_addr()?.port();
            Ok((socket, port))
        };
        let (socket, port) = open().map_err(|error| {
            let reason = explain(&error, address);
            Error::new(format!("Can't start the TFTP server: {reason}"))
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        let mut worker = Worker {
            socket,
            device,
            transfer,
            received: Vec::new(),
            session: None,
        };
        let is_stopped = stop.clone();
        let thread = thread::spawn(move || {
            while !is_stopped.load(Ordering::Relaxed) {
                worker.step();
            }
            worker.received
        });
        Ok(Self {
            port,
            stop,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns what the box has sent.
    pub fn stop(mut self) -> Vec<u8> {
        self.finish()
    }

    fn finish(&mut self) -> Vec<u8> {
        self.stop.store(true, Ordering::Relaxed);
        let thread = self.thread.take();
        thread
            .and_then(|thread| thread.join().ok())
            .unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.finish();
    }
}

fn explain(error: &std::io::Error, address: SocketAddrV4) -> String {
    let (ip, port) = (address.ip(), address.port());
    match error.kind() {
        ErrorKind::AddrInUse => format!(
            "port {port} is already in use.\n\
             Stop the other TFTP server first, for example: sudo systemctl stop tftpd-hpa"
        ),
        ErrorKind::AddrNotAvailable => format!(
            "this computer doesn't have the address {ip}.\n\
             Give it to the network port that the box is connected to, or pass another one with --net-host_ip_mask."
        ),
        ErrorKind::PermissionDenied => format!(
            "no permission to use port {port}.\n\
             Run the program with sudo, or add SUDO=1 to the make command."
        ),
        _ => format!("{error}."),
    }
}

/// One request of the box and what follows it
struct Session {
    peer: SocketAddr,
    block_size: usize,
    /// Number of the last block sent or received. Only its lower 16 bits are exchanged.
    block: u64,
    last_packet: Vec<u8>,
    sent: Instant,
    /// Whether the last packet is sent again after a while. Never because the box repeats something, or both
    /// sides would send everything twice from then on.
    is_repeated: bool,
    /// All data has been exchanged.
    is_done: bool,
}

struct Worker {
    socket: UdpSocket,
    device: Ipv4Addr,
    transfer: Transfer,
    received: Vec<u8>,
    session: Option<Session>,
}

impl Worker {
    fn step(&mut self) {
        let mut buf = [0; 2048];
        match self.socket.recv_from(&mut buf) {
            Ok((count, peer)) if peer.ip() == IpAddr::V4(self.device) => {
                self.handle(&buf[..count], peer);
            }
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => thread::sleep(POLL_TIME), // for example while the box has no link
        }
        if let Some(session) = &mut self.session
            && session.is_repeated
            && session.sent.elapsed() >= REPEAT_TIME
        {
            session.sent = Instant::now();
            let _ = self.socket.send_to(&session.last_packet, session.peer);
        }
    }

    fn handle(&mut self, packet: &[u8], peer: SocketAddr) {
        match packet {
            [0, opcode @ (READ_REQUEST | WRITE_REQUEST), request @ ..] => {
                self.start_session(*opcode, request, peer);
            }
            [0, ACK, high, low, ..] => {
                self.acknowledged(u16::from_be_bytes([*high, *low]), peer);
            }
            [0, DATA, high, low, data @ ..] => {
                self.receive_block(u16::from_be_bytes([*high, *low]), data, peer);
            }
            _ => {}
        }
    }

    fn start_session(&mut self, opcode: u8, request: &[u8], peer: SocketAddr) {
        let mut fields = request.split(|byte| *byte == 0);
        let is_known = fields.next() == Some(FILE_NAME.as_bytes());
        match (opcode, &self.transfer) {
            (READ_REQUEST, Transfer::ToBox(_)) if is_known => {}
            (WRITE_REQUEST, Transfer::FromBox(_)) if is_known => {}
            (READ_REQUEST, _) => return self.refuse(peer, NOT_FOUND, "File not found"),
            _ => return self.refuse(peer, DENIED, "Not expected"),
        }
        let block_size = find_block_size(fields.skip(1)); // the first one is the mode
        self.received.clear();
        self.session = Some(Session {
            peer,
            block_size: block_size.unwrap_or(DEFAULT_BLOCK_SIZE),
            block: 0,
            last_packet: Vec::new(),
            sent: Instant::now(),
            is_repeated: false,
            is_done: false,
        });
        // The answer isn't repeated: when it gets lost, the box asks again. A second one would make the box
        // stop sending its data.
        if let Some(size) = block_size {
            let reply = format!("blksize\0{size}\0");
            self.send([&[0, OPTION_REPLY], reply.as_bytes()].concat(), false);
        } else if opcode == READ_REQUEST {
            self.send_next_block();
        } else {
            self.send(vec![0, ACK, 0, 0], false);
        }
    }

    /// The box has received a block, or the option reply, which counts as block 0.
    fn acknowledged(&mut self, number: u16, peer: SocketAddr) {
        let Transfer::ToBox(file) = &self.transfer else {
            return;
        };
        let size = file.len();
        let Some(session) = self.session(number, 0, peer) else {
            return;
        };
        if session.block * session.block_size as u64 > size as u64 {
            session.is_done = true; // the last block wasn't full
            session.is_repeated = false;
        } else {
            self.send_next_block();
        }
    }

    fn send_next_block(&mut self) {
        let (Transfer::ToBox(file), Some(session)) = (&self.transfer, &mut self.session) else {
            return;
        };
        let start = file.len().min(session.block as usize * session.block_size);
        let end = file.len().min(start + session.block_size);
        session.block += 1;
        let packet = [&numbered(DATA, session.block), &file[start..end]].concat();
        self.send(packet, true);
    }

    fn receive_block(&mut self, number: u16, data: &[u8], peer: SocketAddr) {
        let Transfer::FromBox(limit) = self.transfer else {
            return;
        };
        let received = self.received.len() as u64;
        let Some(session) = self.session(number, 1, peer) else {
            return;
        };
        if data.len() > session.block_size {
            return;
        }
        if received + data.len() as u64 > limit {
            return self.refuse(peer, DENIED, "More data than expected");
        }
        session.block += 1;
        session.is_done = data.len() < session.block_size;
        let packet = numbered(ACK, session.block).to_vec();
        self.received.extend_from_slice(data);
        self.send(packet, true); // also the last one, because it may get lost
    }

    /// The session, if this is the block that it waits for: `step` after its last one
    fn session(&mut self, number: u16, step: u64, peer: SocketAddr) -> Option<&mut Session> {
        self.session.as_mut().filter(|session| {
            !session.is_done && session.peer == peer && (session.block + step) as u16 == number
        })
    }

    fn send(&mut self, packet: Vec<u8>, is_repeated: bool) {
        if let Some(session) = &mut self.session {
            // A failure is the same as a lost packet
            let _ = self.socket.send_to(&packet, session.peer);
            session.last_packet = packet;
            session.sent = Instant::now();
            session.is_repeated = is_repeated;
        }
    }

    fn refuse(&mut self, peer: SocketAddr, code: u8, reason: &str) {
        self.session = None;
        let packet = [&[0, ERROR, 0, code], reason.as_bytes(), &[0]].concat();
        let _ = self.socket.send_to(&packet, peer);
    }
}

/// The start of a packet with a block number
fn numbered(opcode: u8, block: u64) -> [u8; 4] {
    let [high, low] = (block as u16).to_be_bytes();
    [0, opcode, high, low]
}

/// Finds the wanted block size among names and values. Other options are left out of the reply, which refuses them.
fn find_block_size<'a>(mut options: impl Iterator<Item = &'a [u8]>) -> Option<usize> {
    while let (Some(name), Some(value)) = (options.next(), options.next()) {
        if name.eq_ignore_ascii_case(b"blksize") {
            let size: usize = std::str::from_utf8(value).ok()?.parse().ok()?;
            return (size >= MIN_BLOCK_SIZE).then_some(size.min(MAX_BLOCK_SIZE));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    use super::*;

    const HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;
    const OPTIONS: &str = "octet\0timeout\x005\0blksize\x001468\0";

    fn start(transfer: Transfer) -> Server {
        Server::start(SocketAddrV4::new(HOST, 0), HOST, transfer).unwrap()
    }

    struct Client(UdpSocket);

    impl Client {
        fn new(server: &Server) -> Self {
            Self::with_address(server, HOST)
        }

        fn with_address(server: &Server, address: Ipv4Addr) -> Self {
            let socket = UdpSocket::bind((address, 0)).unwrap();
            socket.connect((HOST, server.port())).unwrap();
            Self(socket)
        }

        fn send(&self, opcode: u8, rest: impl AsRef<[u8]>) {
            let packet = [&[0, opcode], rest.as_ref()].concat();
            self.0.send(&packet).unwrap();
        }

        fn ack(&self, block: u16) {
            self.send(4, block.to_be_bytes());
        }

        fn data(&self, block: u16, data: &[u8]) {
            self.send(3, [&block.to_be_bytes(), data].concat());
        }

        fn receive_within(&self, limit: Duration) -> Option<Vec<u8>> {
            self.0.set_read_timeout(Some(limit)).unwrap();
            let mut buf = [0; 2000];
            let count = self.0.recv(&mut buf).ok()?;
            Some(buf[..count].to_vec())
        }

        fn receive(&self) -> Vec<u8> {
            self.receive_within(Duration::from_secs(5))
                .expect("an answer")
        }

        fn expect_nothing(&self) {
            assert_eq!(self.receive_within(Duration::from_millis(200)), None);
        }
    }

    fn ack(block: u16) -> Vec<u8> {
        [&[0, 4], &block.to_be_bytes()[..]].concat()
    }

    fn data(block: u16, data: &[u8]) -> Vec<u8> {
        [&[0, 3], &block.to_be_bytes()[..], data].concat()
    }

    /// Reads the whole file as the box does.
    fn fetch(client: &Client, block_size: usize) -> Vec<u8> {
        let mut file = Vec::new();
        for block in 1u64.. {
            let packet = client.receive();
            assert_eq!(packet[..4], data(block as u16, b""));
            client.ack(block as u16);
            file.extend_from_slice(&packet[4..]);
            if packet.len() < block_size + 4 {
                break;
            }
        }
        file
    }

    fn send_file(client: &Client, file: &[u8], block_size: usize) {
        for block in 1u64.. {
            let start = (block as usize - 1) * block_size;
            let part = &file[start..file.len().min(start + block_size)];
            client.data(block as u16, part);
            assert_eq!(client.receive(), ack(block as u16));
            if part.len() < block_size {
                break;
            }
        }
    }

    fn pattern(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn upload_with_the_options_of_the_box() {
        // The second one needs an extra empty block
        for size in [1, 1468 * 2, 1468 * 2 + 5] {
            let file = pattern(size);
            let server = start(Transfer::ToBox(file.clone()));
            let client = Client::new(&server);
            client.send(1, format!("{FILE_NAME}\0{OPTIONS}"));
            assert_eq!(client.receive(), b"\0\x06blksize\x001468\0");
            client.ack(0);
            assert_eq!(fetch(&client, 1468), file);
            client.expect_nothing();
        }
    }

    #[test]
    fn download_with_the_options_of_the_box() {
        for size in [1, 1468 * 2, 1468 * 2 + 5] {
            let file = pattern(size);
            let server = start(Transfer::FromBox(size as u64));
            let client = Client::new(&server);
            client.send(2, format!("{FILE_NAME}\0{OPTIONS}"));
            assert_eq!(client.receive(), b"\0\x06blksize\x001468\0");
            send_file(&client, &file, 1468);
            assert_eq!(server.stop(), file);
        }
    }

    #[test]
    fn clients_without_options() {
        let file = pattern(700);
        let server = start(Transfer::ToBox(file.clone()));
        let client = Client::new(&server);
        client.send(1, format!("{FILE_NAME}\0octet\0"));
        assert_eq!(fetch(&client, 512), file);

        let server = start(Transfer::FromBox(700));
        let client = Client::new(&server);
        client.send(2, format!("{FILE_NAME}\0octet\0"));
        assert_eq!(client.receive(), ack(0));
        send_file(&client, &file, 512);
        assert_eq!(server.stop(), file);
    }

    #[test]
    fn block_numbers_start_over_after_65535() {
        let file = pattern(8 * 65540 + 3);
        let request = format!("{FILE_NAME}\0octet\0blksize\08\0");
        let server = start(Transfer::ToBox(file.clone()));
        let client = Client::new(&server);
        client.send(1, &request);
        client.receive();
        client.ack(0);
        assert!(fetch(&client, 8) == file);

        let server = start(Transfer::FromBox(file.len() as u64));
        let client = Client::new(&server);
        client.send(2, &request);
        client.receive();
        send_file(&client, &file, 8);
        assert!(server.stop() == file);
    }

    #[test]
    fn only_a_timeout_makes_it_send_again() {
        let server = start(Transfer::ToBox(pattern(3000)));
        let client = Client::new(&server);
        client.send(1, format!("{FILE_NAME}\0{OPTIONS}"));
        client.receive();
        client.ack(0);
        let first = client.receive();
        let start_time = Instant::now();
        client.ack(0);
        client.expect_nothing();
        assert_eq!(client.receive(), first);
        assert!(start_time.elapsed() > Duration::from_millis(900));
        client.ack(1);
        assert_eq!(client.receive()[..4], data(2, b""));

        let server = start(Transfer::FromBox(3000));
        let client = Client::new(&server);
        client.send(2, format!("{FILE_NAME}\0{OPTIONS}"));
        client.receive();
        client.data(1, &[1; 1468]);
        assert_eq!(client.receive(), ack(1));
        client.data(1, &[1; 1468]);
        client.expect_nothing();
        assert_eq!(client.receive(), ack(1));
        client.data(2, b"end");
        assert_eq!(client.receive(), ack(2));
        assert_eq!(client.receive(), ack(2), "the last one may get lost too");
        assert_eq!(server.stop(), [&[1; 1468], &b"end"[..]].concat());
    }

    #[test]
    fn option_reply_is_never_repeated_by_itself() {
        // A second one makes the box stop sending. It asks again if the first one got lost.
        for (opcode, transfer) in [(1, Transfer::ToBox(pattern(9))), (2, Transfer::FromBox(9))] {
            let server = start(transfer);
            let client = Client::new(&server);
            let request = format!("{FILE_NAME}\0{OPTIONS}");
            client.send(opcode, &request);
            let reply = client.receive();
            assert_eq!(client.receive_within(Duration::from_millis(1500)), None);
            client.send(opcode, &request);
            assert_eq!(client.receive(), reply);
        }
    }

    #[test]
    fn a_new_request_starts_over() {
        let server = start(Transfer::FromBox(5));
        for text in ["wrong", "right"] {
            let client = Client::new(&server);
            client.send(2, format!("{FILE_NAME}\0{OPTIONS}"));
            client.receive();
            send_file(&client, text.as_bytes(), 1468);
        }
        assert_eq!(server.stop(), b"right");
    }

    #[test]
    fn unexpected_requests_are_refused() {
        for (transfer, opcode, name, code) in [
            (Transfer::ToBox(vec![1]), 1, "/etc/passwd", 1),
            (Transfer::ToBox(vec![1]), 2, FILE_NAME, 2),
            (Transfer::FromBox(1), 1, FILE_NAME, 1),
            (Transfer::FromBox(1), 2, "other", 2),
        ] {
            let server = start(transfer);
            let client = Client::new(&server);
            client.send(opcode, format!("{name}\0{OPTIONS}"));
            let reply = client.receive();
            assert_eq!(reply[..4], [0, 5, 0, code], "{name}");
            assert_eq!(reply.last(), Some(&0));
        }
    }

    #[test]
    fn nonsense_is_ignored() {
        let server = start(Transfer::ToBox(vec![7]));
        let client = Client::new(&server);
        for packet in [
            &b""[..],
            b"\0",
            b"\0\x01",
            b"\0\x04",
            b"\0\x04\0\0",
            b"\0\x03\0",
        ] {
            client.0.send(packet).unwrap();
        }
        while client.receive_within(Duration::from_millis(200)).is_some() {}
        client.send(1, format!("{FILE_NAME}\0{OPTIONS}"));
        client.receive();
        client.ack(0);
        assert_eq!(fetch(&client, 1468), [7]);
    }

    #[test]
    fn other_computers_are_ignored() {
        let server = start(Transfer::ToBox(vec![1]));
        let client = Client::with_address(&server, Ipv4Addr::new(127, 0, 0, 2));
        client.send(1, format!("{FILE_NAME}\0{OPTIONS}"));
        client.expect_nothing();
    }

    #[test]
    fn too_much_data_is_refused() {
        let server = start(Transfer::FromBox(3));
        let client = Client::new(&server);
        client.send(2, format!("{FILE_NAME}\0{OPTIONS}"));
        client.receive();
        client.data(1, b"four");
        assert_eq!(client.receive()[..4], [0, 5, 0, 2]);
        assert_eq!(server.stop(), b"");
    }

    #[test]
    fn stops_at_once_and_frees_the_port() {
        let server = start(Transfer::FromBox(1));
        let address = SocketAddrV4::new(HOST, server.port());
        let start_time = Instant::now();
        server.stop();
        assert!(start_time.elapsed() < Duration::from_millis(300));
        drop(Server::start(address, HOST, Transfer::FromBox(1)).unwrap());
        UdpSocket::bind(address).unwrap();
    }

    #[test]
    fn start_failures_are_explained() {
        let other = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        // 192.0.2.1 is reserved for documentation, so no computer has it
        let missing = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 0);
        for (address, expected) in [
            (SocketAddrV4::new(HOST, port), vec!["in use", "tftpd-hpa"]),
            (missing, vec!["192.0.2.1", "--net-host_ip_mask"]),
        ] {
            let error = Server::start(address, HOST, Transfer::FromBox(1)).err();
            let message = error.unwrap().to_string();
            for expected in expected {
                assert!(message.contains(expected), "{message}");
            }
        }
        let address = SocketAddrV4::new(HOST, PORT);
        let message = explain(&ErrorKind::PermissionDenied.into(), address);
        assert!(message.contains("SUDO=1") && message.contains("port 69"));
        let message = explain(&ErrorKind::OutOfMemory.into(), address);
        assert!(message.contains("memory"), "{message}");
    }
}
