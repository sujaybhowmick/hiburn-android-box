//! A simulated box: its serial console is a telnet endpoint on localhost.

// Each test program uses only a part of it.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CTRL_C: u8 = 0x03;
/// Only what is used takes up real memory.
const MEMORY_SIZE: usize = 1 << 30;
const TICK: Duration = Duration::from_millis(5);
const AUTOBOOT: &str = "Press Ctrl+C to stop autoboot";
/// The real box allows no time at all. Unit tests cover that, on a clock that doesn't depend on the computer's load.
const AUTOBOOT_TIME: Duration = Duration::from_secs(2);

pub struct Script {
    /// The box waits for power, prints this and can be interrupted. `None`: it is already at its prompt.
    pub startup: Option<String>,
    pub prompt: &'static str,
    pub replies: Vec<(&'static str, &'static str)>,
    /// How many commands lose their first character on the way
    pub garbled: usize,
    /// Port of the TFTP server that `tftp` commands use
    pub tftp_port: u16,
    pub fault: Fault,
    /// Whether Ctrl+C stops the startup
    pub interruptible: bool,
}

impl Default for Script {
    fn default() -> Self {
        let log = include_str!("../fixtures/hi3798mv100_boot.log");
        Self {
            startup: Some(log.replace('\n', "\r\n")),
            prompt: "fastboot# ",
            replies: vec![(
                "printenv",
                "bootdelay=0\r\nbaudrate=115200\r\n\r\nEnvironment size: 1024/65532 bytes\r\n",
            )],
            garbled: 0,
            tftp_port: 0,
            fault: Fault::None,
            interruptible: true,
        }
    }
}

/// What goes wrong in a transfer
#[derive(Clone, Copy, PartialEq)]
pub enum Fault {
    None,
    /// Some packets get lost, in both directions.
    Loss,
    /// Only half of the data is transferred.
    Half,
    /// The box doesn't say how much it has received.
    Unconfirmed,
}

pub struct SimBox {
    port: u16,
    power_file: PathBuf,
    commands: Arc<Mutex<Vec<String>>>,
    memory: Arc<Mutex<Vec<u8>>>,
}

impl SimBox {
    pub fn start(script: Script) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "power-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let power_file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_file(&power_file);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let memory = Arc::new(Mutex::new(vec![0; MEMORY_SIZE]));
        let mut device = Device {
            script,
            power_file: power_file.clone(),
            commands: commands.clone(),
            memory: memory.clone(),
        };
        thread::spawn(move || {
            // The box stays on between runs of the program
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                stream.set_nodelay(true).unwrap();
                stream.set_read_timeout(Some(TICK)).unwrap();
                // An error means that the program has ended, which it may do at any time
                let _ = device.run(stream);
            }
        });
        Self {
            port,
            power_file,
            commands,
            memory,
        }
    }

    pub fn endpoint(&self) -> String {
        self.port.to_string()
    }

    /// A shell command that turns the box on
    pub fn power_command(&self) -> String {
        format!("touch '{}'", self.power_file.display())
    }

    pub fn power_on(&self) {
        std::fs::write(&self.power_file, "").unwrap();
    }

    pub fn memory(&self, addr: usize, size: usize) -> Vec<u8> {
        self.memory.lock().unwrap()[addr..addr + size].to_vec()
    }

    /// Commands received so far
    pub fn commands(&self) -> Vec<String> {
        self.commands.lock().unwrap().clone()
    }
}

impl Drop for SimBox {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.power_file);
    }
}

struct Device {
    script: Script,
    power_file: PathBuf,
    commands: Arc<Mutex<Vec<String>>>,
    memory: Arc<Mutex<Vec<u8>>>,
}

impl Device {
    fn run(&mut self, mut stream: TcpStream) -> std::io::Result<()> {
        if let Some(log) = self.script.startup.take() {
            while !self.power_file.exists() {
                read_some(&mut stream)?;
            }
            let end = log.find(AUTOBOOT).map(|start| start + AUTOBOOT.len());
            let (before, after) = log.split_at(end.unwrap_or(log.len()));
            stream.write_all(before.as_bytes())?;
            if !self.script.interruptible || !wait_for_ctrl_c(&mut stream)? {
                stream.write_all(after.as_bytes())?;
                loop {
                    read_some(&mut stream)?; // the operating system is running
                }
            }
            stream.write_all(b"\r\n")?;
            stream.write_all(self.script.prompt.as_bytes())?;
        }

        let mut line = Vec::new();
        loop {
            for byte in read_some(&mut stream)? {
                match byte {
                    CTRL_C => {
                        line.clear();
                        stream.write_all(b"<INTERRUPT>\r\n")?;
                        stream.write_all(self.script.prompt.as_bytes())?;
                    }
                    b'\n' => {
                        let command = String::from_utf8(std::mem::take(&mut line)).unwrap();
                        self.answer(&mut stream, command)?;
                    }
                    _ if line.is_empty() && self.script.garbled > 0 => {
                        self.script.garbled -= 1;
                    }
                    _ => {
                        line.push(byte);
                        stream.write_all(&[byte])?;
                    }
                }
            }
        }
    }

    fn answer(&mut self, stream: &mut TcpStream, command: String) -> std::io::Result<()> {
        self.commands.lock().unwrap().push(command.clone());
        let known = self
            .script
            .replies
            .iter()
            .find(|(name, _)| *name == command);
        let words: Vec<_> = command.split(' ').collect();
        let reply = match (known, &words[..]) {
            (Some((_, reply)), _) => reply.to_string(),
            (_, ["setenv", _, _, ..]) => String::new(),
            (_, ["tftp", addr, name]) => self.tftp(parse_hex(addr), name, None),
            (_, ["tftp", addr, name, size]) => {
                self.tftp(parse_hex(addr), name, Some(parse_hex(size)))
            }
            (_, ["loady", addr]) => self.loady(stream, parse_hex(addr))?,
            (_, ["bootm", addr]) => {
                let addr = parse_hex(addr);
                let magic = self.memory.lock().unwrap()[addr..addr + 4].to_vec();
                if magic == UIMAGE_MAGIC {
                    stream.write_all(KERNEL_OUTPUT.as_bytes())?;
                    loop {
                        read_some(stream)?; // Linux is running
                    }
                }
                "Wrong Image Format for bootm command\r\n".into()
            }
            _ => format!("Unknown command '{command}' - try 'help'\r\n"),
        };
        let output = format!("\r\n{reply}{}", self.script.prompt);
        stream.write_all(output.as_bytes())
    }
}

impl Device {
    /// Behaves like the client in the box, see `net/tftp.c` in its SDK. With a size, it sends its memory.
    fn tftp(&mut self, addr: usize, name: &str, size: Option<usize>) -> String {
        let fault = self.script.fault;
        let opcode = if size.is_some() { 2 } else { 1 };
        let mut request = vec![0, opcode];
        request.extend(format!("{name}\0octet\0timeout\x005\0blksize\x00{BLOCK_SIZE}\0").bytes());
        let mut link = Link::new(self.script.tftp_port, fault == Fault::Loss);
        let result = match size {
            Some(size) => {
                let size = if fault == Fault::Half { size / 2 } else { size };
                let data = self.memory.lock().unwrap()[addr..addr + size].to_vec();
                link.send_file(request, &data).map(|()| size)
            }
            None => link.receive_file(request).map(|file| {
                let size = if fault == Fault::Half {
                    file.len() / 2
                } else {
                    file.len()
                };
                self.store(addr, &file[..size]);
                size
            }),
        };
        let progress = "Using eth0 device\r\nLoading: *\x08#\t[ Connected ]\r\n";
        match result {
            Err(problem) => format!("{progress}\r\nTFTP error: {problem}\r\n"),
            Ok(_) if fault == Fault::Unconfirmed => format!("{progress}\r\ndone\r\n"),
            Ok(count) => {
                format!("{progress}\r\ndone\r\nBytes transferred = {count} ({count:x} hex)\r\n")
            }
        }
    }
}

/// What a kernel file starts with
pub const UIMAGE_MAGIC: [u8; 4] = [0x27, 0x05, 0x19, 0x56];
pub const KERNEL_OUTPUT: &str = "\r\n## Booting kernel from Legacy Image\r\n\r\nStarting kernel ...\r\n\r\n\
    [    0.000000] Linux version 4.4.35\r\n";

/// The box's receiver for `loady`, see `common/xyzModem.c` in its SDK
struct Ymodem<'a> {
    stream: &'a mut TcpStream,
    pending: VecDeque<u8>,
}

enum Received {
    Block(u8, Vec<u8>),
    End,
    Nothing,
}

impl Ymodem<'_> {
    /// A byte, or nothing after a while (2 seconds on the real box)
    fn byte(&mut self) -> std::io::Result<Option<u8>> {
        let deadline = Instant::now() + Duration::from_millis(400);
        while self.pending.is_empty() && Instant::now() < deadline {
            self.pending.extend(read_some(self.stream)?);
        }
        let byte = self.pending.pop_front();
        if byte == Some(0xFF) {
            return self.byte_after_ff(); // telnet doubles it
        }
        Ok(byte)
    }

    fn byte_after_ff(&mut self) -> std::io::Result<Option<u8>> {
        while self.pending.is_empty() {
            self.pending.extend(read_some(self.stream)?);
        }
        assert_eq!(self.pending.pop_front(), Some(0xFF));
        Ok(Some(0xFF))
    }

    fn receive(&mut self) -> std::io::Result<Received> {
        let size = loop {
            match self.byte()? {
                None => return Ok(Received::Nothing),
                Some(1) => break 128,
                Some(2) => break 1024,
                Some(4) => return Ok(Received::End),
                Some(_) => {}
            }
        };
        let mut packet = Vec::new();
        for _ in 0..size + 4 {
            match self.byte()? {
                Some(byte) => packet.push(byte),
                None => return Ok(Received::Nothing),
            }
        }
        assert_eq!(packet[0] ^ packet[1], 0xFF);
        Ok(Received::Block(packet[0], packet[2..size + 2].to_vec()))
    }

    /// Returns the file. The header's length cuts off the padding.
    fn receive_file(&mut self, is_lossy: bool) -> std::io::Result<Vec<u8>> {
        self.stream.write_all(b"C")?;
        let header = loop {
            match self.receive()? {
                Received::Block(0, header) => break header,
                _ => self.stream.write_all(b"C")?,
            }
        };
        self.stream.write_all(&[ACK])?;
        let size = header.split(|byte| *byte == 0).nth(1).unwrap();
        let size: usize = String::from_utf8(size.to_vec()).unwrap().parse().unwrap();

        let mut file = Vec::new();
        let mut next = 1u8;
        let mut is_first_try = is_lossy;
        loop {
            match self.receive()? {
                Received::Block(number, _)
                    if number == next && std::mem::take(&mut is_first_try) =>
                {
                    self.stream.write_all(b"C")?; // damaged
                }
                Received::Block(number, data) if number == next => {
                    file.extend(data);
                    next = next.wrapping_add(1);
                    self.stream.write_all(&[ACK])?;
                }
                Received::Block(number, _) if number == next.wrapping_sub(1) => {
                    self.stream.write_all(&[ACK])?;
                }
                Received::End => break,
                _ => self.stream.write_all(b"C")?,
            }
        }
        self.stream.write_all(&[ACK, ACK, b'C'])?;
        assert!(
            matches!(self.receive()?, Received::Block(0, _)),
            "no closing header"
        );
        self.stream.write_all(&[ACK])?;
        file.truncate(size);
        Ok(file)
    }
}

const ACK: u8 = 6;

impl Device {
    fn store(&mut self, addr: usize, data: &[u8]) {
        self.memory.lock().unwrap()[addr..addr + data.len()].copy_from_slice(data);
    }

    fn loady(&mut self, stream: &mut TcpStream, addr: usize) -> std::io::Result<String> {
        // The address may contain a C, which is also the signal to start
        let text = format!(
            "\r\n## Ready for binary (ymodem) download to 0x{addr:08X} at 115200 bps...\r\n"
        );
        stream.write_all(text.as_bytes())?;
        let mut link = Ymodem {
            stream,
            pending: VecDeque::new(),
        };
        let mut file = link.receive_file(self.script.fault == Fault::Loss)?;
        if self.script.fault == Fault::Half {
            file.truncate(file.len() / 2);
        }
        self.store(addr, &file);
        let count = file.len();
        Ok(match self.script.fault {
            Fault::Unconfirmed => "xyzModem - CRC mode\r\n".into(),
            _ => format!(
                "xyzModem - CRC mode\r\n## Total Size      = 0x{count:08x} = {count} Bytes\r\n"
            ),
        })
    }
}

const BLOCK_SIZE: usize = 1468;

/// The box's side of a transfer
struct Link {
    socket: UdpSocket,
    last_sent: Vec<u8>,
    is_lossy: bool,
    packets: usize,
}

impl Link {
    fn new(port: u16, is_lossy: bool) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(("127.0.0.1", port)).unwrap();
        // 5 seconds on the real box
        let timeout = Some(Duration::from_millis(300));
        socket.set_read_timeout(timeout).unwrap();
        Self {
            socket,
            last_sent: Vec::new(),
            is_lossy,
            packets: 0,
        }
    }

    fn is_lost(&mut self) -> bool {
        self.packets += 1;
        // Requests, option replies, data and acknowledgements
        self.is_lossy && [1, 3, 8, 13].contains(&self.packets)
    }

    fn send(&mut self, packet: Vec<u8>) {
        if !self.is_lost() {
            let _ = self.socket.send(&packet);
        }
        self.last_sent = packet;
    }

    /// Returns the opcode, the block number and the data.
    fn receive(&mut self) -> Result<(u8, u16, Vec<u8>), String> {
        let mut buf = [0; 2000];
        for _ in 0..30 {
            match self.socket.recv(&mut buf) {
                Ok(_) if self.is_lost() => {}
                Ok(count) => {
                    let number = u16::from_be_bytes([buf[2], buf[3]]);
                    let data = buf[4..count].to_vec();
                    return match buf[1] {
                        5 => Err(format!("'{}' ({number})", String::from_utf8_lossy(&data))),
                        opcode => Ok((opcode, number, data)),
                    };
                }
                Err(_) => {
                    let packet = self.last_sent.clone();
                    self.send(packet);
                }
            }
        }
        Err("no answer".into())
    }

    fn receive_file(&mut self, request: Vec<u8>) -> Result<Vec<u8>, String> {
        let mut file = Vec::new();
        let mut block = 0u16;
        self.send(request);
        loop {
            match self.receive()? {
                (6, ..) if block > 0 => return Err("repeated option reply".into()),
                (6, ..) => self.send(vec![0, 4, 0, 0]),
                // The same block again is ignored, not acknowledged
                (3, number, data) if number == block.wrapping_add(1) => {
                    block = number;
                    file.extend_from_slice(&data);
                    let [high, low] = number.to_be_bytes();
                    self.send(vec![0, 4, high, low]);
                    if data.len() < BLOCK_SIZE {
                        return Ok(file);
                    }
                }
                _ => {}
            }
        }
    }

    fn send_file(&mut self, request: Vec<u8>, file: &[u8]) -> Result<(), String> {
        let mut is_connected = false;
        self.send(request);
        loop {
            // Every acknowledgement makes it send the block after that one, also a repeated one
            let block = match self.receive()? {
                (6, ..) if is_connected => return Err("repeated option reply".into()),
                (6, ..) => 0,
                (4, number, _) => number as usize,
                _ => continue,
            };
            is_connected = true;
            let start = block * BLOCK_SIZE;
            if start > file.len() {
                return Ok(());
            }
            let [high, low] = (block as u16 + 1).to_be_bytes();
            let end = file.len().min(start + BLOCK_SIZE);
            self.send([&[0, 3, high, low], &file[start..end]].concat());
        }
    }
}

fn parse_hex(text: &str) -> usize {
    usize::from_str_radix(text.strip_prefix("0x").unwrap(), 16).unwrap()
}

/// Returns nothing when there is a pause.
fn read_some(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut buf = [0; 4096];
    match stream.read(&mut buf) {
        Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
        Ok(count) => Ok(buf[..count].to_vec()),
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

fn wait_for_ctrl_c(stream: &mut TcpStream) -> std::io::Result<bool> {
    let deadline = Instant::now() + AUTOBOOT_TIME;
    while Instant::now() < deadline {
        if read_some(stream)?.contains(&CTRL_C) {
            return Ok(true);
        }
    }
    Ok(false)
}
