//! A simulated box: its serial console is a telnet endpoint on localhost.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CTRL_C: u8 = 0x03;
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
            interruptible: true,
        }
    }
}

pub struct SimBox {
    port: u16,
    power_file: PathBuf,
    commands: Arc<Mutex<Vec<String>>>,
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
        let mut device = Device {
            script,
            power_file: power_file.clone(),
            commands: commands.clone(),
        };
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nodelay(true).unwrap();
            stream.set_read_timeout(Some(TICK)).unwrap();
            // An error means that the program has ended, which it may do at any time
            let _ = device.run(stream);
        });
        Self {
            port,
            power_file,
            commands,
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
        let reply = self
            .script
            .replies
            .iter()
            .find(|(name, _)| *name == command)
            .map(|(_, reply)| reply.to_string())
            .unwrap_or_else(|| format!("Unknown command '{command}' - try 'help'\r\n"));
        let output = format!("\r\n{reply}{}", self.script.prompt);
        self.commands.lock().unwrap().push(command);
        stream.write_all(output.as_bytes())
    }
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
