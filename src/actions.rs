//! What the program can do with the box.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};

use crate::config::Settings;
use crate::console::{Console, check_value};
use crate::device;
use crate::error::{Error, Result};
use crate::tftp::{FILE_NAME, Server, Transfer};

/// 10 bits for each byte, and about 6% for the protocol
const SERIAL_BYTES_PER_MINUTE: usize = 115_200 / 10 * 60 * 94 / 100;

/// Options of `boot`
#[derive(Debug, Clone, PartialEq)]
pub struct BootOptions {
    pub uimage: PathBuf,
    pub rootfs: PathBuf,
    pub upload_addr: Option<u64>,
    pub initrd_size: Option<u64>,
    pub ymodem: bool,
    pub no_wait: bool,
    pub ip: BootIp,
}

/// What the kernel is told about the network
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BootIp {
    /// Replaces everything else
    pub whole: Option<String>,
    pub gateway: Option<Ipv4Addr>,
    pub hostname: Option<String>,
    pub dns1: Option<Ipv4Addr>,
    pub dns2: Option<Ipv4Addr>,
}

/// What the user asked for
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Printenv,
    Ping,
    Upload { src: PathBuf, addr: u64 },
    Download { dst: PathBuf, addr: u64, size: u64 },
    Boot(BootOptions),
    DownloadSf,
}

/// An action that has passed every check that doesn't need the box
pub enum Job {
    Printenv,
    Ping,
    Upload {
        name: String,
        size: u64,
        addr: u64,
        server: Server,
    },
    Download {
        dst: PathBuf,
        addr: u64,
        size: u64,
        server: Server,
    },
    Boot(Box<BootJob>),
}

pub struct BootJob {
    kernel: Image,
    rootfs: Image,
    arguments: String,
    no_wait: bool,
    /// Offers the kernel. `None`: the serial line is used.
    server: Option<Server>,
    tftp_port: u16,
}

struct Image {
    name: String,
    addr: u64,
    data: Vec<u8>,
}

/// Checks the action, reads its files and opens the TFTP port, so that nobody has to switch the box off and on
/// for something that can't work.
pub fn prepare(action: &Action, settings: &Settings, tftp_port: u16) -> Result<Job> {
    let start_server = |transfer| start_server(settings, tftp_port, transfer);
    Ok(match action {
        Action::Printenv => Job::Printenv,
        Action::Ping => Job::Ping,
        Action::Upload { src, addr } => {
            let name = src.display().to_string();
            let data = read_checked(src, *addr)?;
            Job::Upload {
                name,
                size: data.len() as u64,
                addr: *addr,
                server: start_server(Transfer::ToBox(data))?,
            }
        }
        Action::Download { dst, addr, size } => {
            device::check_reads(*addr, *size)?;
            Job::Download {
                dst: check_destination(dst)?,
                addr: *addr,
                size: *size,
                server: start_server(Transfer::FromBox(*size))?,
            }
        }
        Action::Boot(options) => {
            // First with the sizes only, before reading something huge
            Layout::new(
                options,
                settings,
                file_size(&options.uimage)?,
                file_size(&options.rootfs)?,
            )?;
            let kernel = read_file(&options.uimage)?;
            let rootfs = read_file(&options.rootfs)?;
            let layout = Layout::new(options, settings, kernel.len() as u64, rootfs.len() as u64)?;
            let arguments = boot_arguments(settings, &layout, &options.ip);
            check_value("bootargs", &arguments)?;
            let server = if options.ymodem {
                None
            } else {
                Some(start_server(Transfer::ToBox(kernel.clone()))?)
            };
            let image = |path: &Path, addr, data| Image {
                name: path.display().to_string(),
                addr,
                data,
            };
            Job::Boot(Box::new(BootJob {
                kernel: image(&options.uimage, layout.kernel, kernel),
                rootfs: image(&options.rootfs, layout.rootfs, rootfs),
                arguments,
                no_wait: options.no_wait,
                server,
                tftp_port,
            }))
        }
        Action::DownloadSf => {
            return Err(Error::new(
                "This box has no serial flash to download, its storage is an eMMC.",
            ));
        }
    })
}

pub fn run(job: Job, settings: &Settings, console: &mut Console) -> Result<()> {
    match job {
        Job::Printenv => print_result(&console.printenv()?.join("\n")),
        Job::Ping => {
            configure_network(settings, console)?;
            console.ping(settings.host_ip)?;
            print_result("Network is fine")
        }
        Job::Upload {
            name,
            size,
            addr,
            server,
        } => {
            device::check_chip(console.startup_log())?;
            configure_network(settings, console)?;
            upload(console, server, &name, size, addr)?;
            print_result(&format!("Uploaded {size} bytes"))
        }
        Job::Download {
            dst,
            addr,
            size,
            server,
        } => {
            configure_network(settings, console)?;
            eprintln!("Downloading {size} bytes from {addr:#010x}...");
            console.tftp_download(addr, FILE_NAME, size)?;
            let data = server.stop();
            if data.len() as u64 != size {
                return Err(Error::new(format!(
                    "Download failed: received {} of {size} bytes. {} was not changed.",
                    data.len(),
                    dst.display()
                )));
            }
            save(&dst, &data)?;
            print_result(&format!("Downloaded {size} bytes to {}", dst.display()))
        }
        Job::Boot(job) => boot(*job, settings, console),
    }
}

fn start_server(settings: &Settings, port: u16, transfer: Transfer) -> Result<Server> {
    let address = SocketAddrV4::new(settings.host_ip, port);
    Server::start(address, settings.device_ip, transfer)
}

fn upload(console: &mut Console, server: Server, name: &str, size: u64, addr: u64) -> Result<()> {
    eprintln!("Uploading {name} ({size} bytes) to {addr:#010x}...");
    let reply = console.tftp_upload(addr, FILE_NAME)?;
    server.stop();
    check_received(name, size, &reply)
}

fn upload_over_serial_line(console: &mut Console, image: &Image) -> Result<()> {
    let Image { name, addr, data } = image;
    let size = data.len();
    let minutes = size.div_ceil(SERIAL_BYTES_PER_MINUTE);
    eprintln!(
        "Uploading {name} ({size} bytes) to {addr:#010x}, up to {minutes} min at 115200 baud..."
    );
    let mut shown = 0;
    let reply = console.loady(*addr, data, &mut |count| {
        let percent = (count as u64 * 100 / size as u64) / 5 * 5;
        if percent > shown {
            shown = percent;
            eprintln!("  {percent}%");
        }
    })?;
    check_received(name, size as u64, &reply)
}

fn boot(job: BootJob, settings: &Settings, console: &mut Console) -> Result<()> {
    device::check_chip(console.startup_log())?;
    let (kernel, rootfs) = (job.kernel, job.rootfs);
    if let Some(server) = job.server {
        configure_network(settings, console)?;
        let size = kernel.data.len() as u64;
        upload(console, server, &kernel.name, size, kernel.addr)?;
        let size = rootfs.data.len() as u64;
        let server = start_server(settings, job.tftp_port, Transfer::ToBox(rootfs.data))?;
        upload(console, server, &rootfs.name, size, rootfs.addr)?;
    } else {
        upload_over_serial_line(console, &kernel)?;
        upload_over_serial_line(console, &rootfs)?;
    }
    console.setenv("bootargs", &job.arguments)?;
    if job.no_wait {
        console.bootm_without_waiting(kernel.addr)?;
        return print_result("The start command was sent");
    }

    let mut result = Ok(());
    let mut is_silent = true;
    console.bootm(kernel.addr, &mut |line| {
        if result.is_ok() {
            result = print_result(line);
        }
        is_silent = line.is_empty() && is_silent || line.contains("Starting kernel");
    })?;
    result?;
    if is_silent {
        eprintln!(
            "The kernel was started, but has printed nothing. Check it, and the setting --linux_console."
        );
    } else {
        eprintln!(
            "The kernel is running. Open the serial port with another program, such as picocom, to go on."
        );
    }
    Ok(())
}

fn configure_network(settings: &Settings, console: &mut Console) -> Result<()> {
    console.setenv("ipaddr", &settings.device_ip.to_string())?;
    console.setenv("serverip", &settings.host_ip.to_string())?;
    console.setenv("netmask", &settings.host_netmask().to_string())
}

fn file_error(path: &Path, problem: impl std::fmt::Display) -> Error {
    Error::new(format!("{}: {problem}.", path.display()))
}

/// Reads a file that is going to be written to the box's memory, unless that isn't safe.
fn read_checked(path: &Path, start: u64) -> Result<Vec<u8>> {
    let check = |size| {
        let name = &path.display().to_string();
        device::check_writes(&[device::Write { name, start, size }])
    };
    check(file_size(path)?)?; // before reading something huge
    let data = read_file(path)?;
    check(data.len() as u64)?;
    Ok(data)
}

fn file_size(path: &Path) -> Result<u64> {
    let file = fs::metadata(path).map_err(|error| file_error(path, error))?;
    if !file.is_file() {
        return Err(file_error(path, "this is not a file"));
    }
    Ok(file.len())
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| file_error(path, error))
}

/// Returns the path to write to, which is another one if `path` is a symbolic link.
fn check_destination(path: &Path) -> Result<PathBuf> {
    match fs::metadata(path) {
        Ok(file) if file.is_file() => {
            fs::canonicalize(path).map_err(|error| file_error(path, error))
        }
        // Must not be replaced, for example /dev/null
        Ok(_) => Err(file_error(path, "this is not a file")),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let folder = folder_of(path);
            if folder.is_dir() {
                Ok(path.to_owned())
            } else {
                Err(file_error(folder, "there is no such folder"))
            }
        }
        Err(error) => Err(file_error(path, error)),
    }
}

fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// Never leaves an incomplete file at `path`.
fn save(path: &Path, data: &[u8]) -> Result<()> {
    let part = folder_of(path).join(format!(".hiburn-{}.part", std::process::id()));
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut file| {
            let result = file.write_all(data).and_then(|()| fs::rename(&part, path));
            if result.is_err() {
                let _ = fs::remove_file(&part);
            }
            result
        });
    result.map_err(|error| file_error(path, format!("can't save the download: {error}")))
}

/// Makes sure that U-Boot has received the whole file.
fn check_received(name: &str, size: u64, reply: &[String]) -> Result<()> {
    let received = reply.iter().rev().find_map(|line| {
        let count = if line.contains("## Total Size") {
            line.rsplit_once('=')?.1 // the first number is hexadecimal
        } else {
            line.split_once("Bytes transferred =")?.1
        };
        count.split_whitespace().next()?.parse::<u64>().ok()
    });
    let problem = match received {
        Some(count) if count == size => return Ok(()),
        Some(count) => format!("the box received {count} bytes"),
        None => "the box didn't confirm it".to_owned(),
    };
    Err(Error::new(format!(
        "Upload of {name} ({size} bytes) failed: {problem}."
    )))
}

/// Only results go to stdout.
fn print_result(text: &str) -> Result<()> {
    writeln!(std::io::stdout(), "{text}")
        .map_err(|error| Error::new(format!("Can't print the result: {error}.")))
}

/// Where the images go in the box's memory
struct Layout {
    kernel: u64,
    rootfs: u64,
    initrd_size: u64,
}

impl Layout {
    fn new(
        options: &BootOptions,
        settings: &Settings,
        kernel_size: u64,
        rootfs_size: u64,
    ) -> Result<Self> {
        let initrd_size = options.initrd_size.unwrap_or(rootfs_size);
        if options.initrd_size == Some(0) {
            return Err(Error::new("--initrd-size must be above 0."));
        }
        let addresses = match options.upload_addr {
            Some(addr) => place_from(addr, settings.alignment, kernel_size),
            None => place_below_the_top(settings, kernel_size, initrd_size),
        };
        let Some((kernel, rootfs)) = addresses else {
            return Err(Error::new(format!(
                "The kernel ({kernel_size} bytes) and the root filesystem ({initrd_size} bytes) don't fit into \
                 the memory for Linux ({} bytes, see --mem-linux_size).",
                settings.linux_size
            )));
        };
        device::check_writes(&[
            device::Write {
                name: &options.uimage.display().to_string(),
                start: kernel,
                size: kernel_size,
            },
            device::Write {
                name: &options.rootfs.display().to_string(),
                start: rootfs,
                // The whole file is uploaded, even if Linux gets less
                size: rootfs_size.max(if rootfs_size == 0 { 0 } else { initrd_size }),
            },
        ])?;
        Ok(Self {
            kernel,
            rootfs,
            initrd_size,
        })
    }
}

/// Returns the addresses of the kernel and of the root filesystem.
fn place_from(addr: u64, alignment: u64, kernel_size: u64) -> Option<(u64, u64)> {
    let kernel = addr.checked_next_multiple_of(alignment)?;
    let rootfs = kernel.checked_add(kernel_size)?;
    Some((kernel, rootfs.checked_next_multiple_of(alignment)?))
}

fn place_below_the_top(
    settings: &Settings,
    kernel_size: u64,
    initrd_size: u64,
) -> Option<(u64, u64)> {
    let below = |end: u64, size| {
        let addr = end.checked_sub(size)?;
        Some(addr - addr % settings.alignment)
    };
    let end = settings.start_addr.checked_add(settings.linux_size)?;
    let rootfs = below(end, initrd_size)?;
    Some((below(rootfs, kernel_size)?, rootfs))
}

fn boot_arguments(settings: &Settings, layout: &Layout, ip: &BootIp) -> String {
    let host = settings.host_ip;
    let ip = ip.whole.clone().unwrap_or_else(|| {
        format!(
            "{}:{host}:{}:{}:{}::off:{}:{}:",
            settings.device_ip,
            ip.gateway.unwrap_or(host),
            settings.host_netmask(),
            ip.hostname.as_deref().unwrap_or(device::NAME),
            ip.dns1.unwrap_or(host),
            ip.dns2.map(|dns| dns.to_string()).unwrap_or_default(),
        )
    });
    format!(
        "mem={} console={} ip={ip} root=/dev/ram0 ro initrd={:#x},{}",
        settings.linux_size, settings.linux_console, layout.rootfs, layout.initrd_size
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn options() -> BootOptions {
        BootOptions {
            uimage: "kernel.img".into(),
            rootfs: "rootfs.img".into(),
            upload_addr: None,
            initrd_size: None,
            ymodem: false,
            no_wait: false,
            ip: BootIp::default(),
        }
    }

    fn layout(change: impl Fn(&mut BootOptions), sizes: (u64, u64)) -> Result<Layout> {
        let mut options = options();
        change(&mut options);
        Layout::new(&options, &Settings::default(), sizes.0, sizes.1)
    }

    fn addresses(change: impl Fn(&mut BootOptions), sizes: (u64, u64)) -> (u64, u64, u64) {
        let layout = layout(change, sizes).unwrap();
        (layout.kernel, layout.rootfs, layout.initrd_size)
    }

    #[test]
    fn images_go_to_the_top_of_linux_memory() {
        let sizes = (3 * MB + 1, 5 * MB + 1);
        let rootfs = 512 * MB - 5 * MB - 0x10000;
        let kernel = rootfs - 3 * MB - 0x10000;
        assert_eq!(addresses(|_| {}, sizes), (kernel, rootfs, sizes.1));
        // More room for the root filesystem
        let larger = |options: &mut BootOptions| options.initrd_size = Some(8 * MB);
        let expected = (504 * MB - 3 * MB - 0x10000, 504 * MB, 8 * MB);
        assert_eq!(addresses(larger, sizes), expected);
        let smaller = |options: &mut BootOptions| options.initrd_size = Some(MB);
        let expected = (511 * MB - 3 * MB - 0x10000, 511 * MB, MB);
        assert_eq!(addresses(smaller, sizes), expected);
    }

    #[test]
    fn images_go_to_a_chosen_address() {
        let at = |options: &mut BootOptions| options.upload_addr = Some(0x0800_0001);
        let sizes = (MB + 1, 5);
        assert_eq!(addresses(at, sizes), (0x0801_0000, 0x0812_0000, 5));
    }

    #[test]
    fn images_that_do_not_fit() {
        for (kernel, rootfs) in [
            (10 * MB, 512 * MB),
            (10 * MB, 600 * MB),
            (500 * MB, 10 * MB),
            (10 * MB, 490 * MB), // reaches the bootloader
            (u64::MAX, 1),
            (1, u64::MAX),
        ] {
            assert!(layout(|_| {}, (kernel, rootfs)).is_err(), "{rootfs}");
        }
        for addr in [0, 0x00C0_0000, 0x3DFF_0000, u64::MAX] {
            let at = |options: &mut BootOptions| options.upload_addr = Some(addr);
            assert!(layout(at, (MB, MB)).is_err(), "{addr:#x}");
        }
        let zero = |options: &mut BootOptions| options.initrd_size = Some(0);
        assert!(layout(zero, (MB, MB)).is_err());
        // The whole file is uploaded, whatever the size for Linux is
        let small = |options: &mut BootOptions| {
            options.upload_addr = Some(0x3DC0_0000);
            options.initrd_size = Some(1);
        };
        let message = layout(small, (MB, 4 * MB)).err().unwrap().to_string();
        assert!(message.contains("rootfs.img"), "{message}");
    }

    #[test]
    fn kernel_arguments() {
        let settings = Settings::default();
        let layout = Layout {
            kernel: 1,
            rootfs: 0x1FF0_0000,
            initrd_size: 1234,
        };
        let start = "mem=536870912 console=ttyAMA0,115200 ip=";
        let end = " root=/dev/ram0 ro initrd=0x1ff00000,1234";
        let ip = "192.168.10.101:192.168.10.2:192.168.10.2:255.255.255.0:hi3798mv100::off:192.168.10.2::";
        let args = boot_arguments(&settings, &layout, &BootIp::default());
        assert_eq!(args, format!("{start}{ip}{end}"));

        let parts = BootIp {
            whole: None,
            gateway: Some("10.0.0.1".parse().unwrap()),
            hostname: Some("box".into()),
            dns1: Some("10.0.0.2".parse().unwrap()),
            dns2: Some("10.0.0.3".parse().unwrap()),
        };
        let ip = "192.168.10.101:192.168.10.2:10.0.0.1:255.255.255.0:box::off:10.0.0.2:10.0.0.3:";
        let args = boot_arguments(&settings, &layout, &parts);
        assert_eq!(args, format!("{start}{ip}{end}"));

        let whole = BootIp {
            whole: Some("dhcp".into()),
            ..parts
        };
        let args = boot_arguments(&settings, &layout, &whole);
        assert_eq!(args, format!("{start}dhcp{end}"));
    }
}
