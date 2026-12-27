//! What the program can do with the box.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};

use crate::config::Settings;
use crate::console::Console;
use crate::device;
use crate::error::{Error, Result};
use crate::tftp::{FILE_NAME, Server, Transfer};

/// What the user asked for
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Printenv,
    Ping,
    Upload { src: PathBuf, addr: u64 },
    Download { dst: PathBuf, addr: u64, size: u64 },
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
}

/// Checks the action, reads its files and opens the TFTP port, so that nobody has to switch the box off and on
/// for something that can't work.
pub fn prepare(action: &Action, settings: &Settings, tftp_port: u16) -> Result<Job> {
    let start_server = |transfer| {
        let address = SocketAddrV4::new(settings.host_ip, tftp_port);
        Server::start(address, settings.device_ip, transfer)
    };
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
            eprintln!("Uploading {name} ({size} bytes) to {addr:#010x}...");
            let reply = console.tftp_upload(addr, FILE_NAME)?;
            server.stop();
            check_received(&name, size, &reply)?;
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
    }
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
    let file = fs::metadata(path).map_err(|error| file_error(path, error))?;
    if !file.is_file() {
        return Err(file_error(path, "this is not a file"));
    }
    check(file.len())?; // before reading something huge
    let data = fs::read(path).map_err(|error| file_error(path, error))?;
    check(data.len() as u64)?;
    Ok(data)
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
        let (_, rest) = line.split_once("Bytes transferred = ")?;
        rest.split_whitespace().next()?.parse::<u64>().ok()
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
