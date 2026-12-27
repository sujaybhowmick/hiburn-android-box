//! Transfers through the library, because the program itself can only use TFTP's own port.

mod common;

use std::ffi::OsString;
use std::fs;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};

use common::{Fault, Script, SimBox};
use hiburn_android_box::error::Result;
use hiburn_android_box::{cli, run_with_tftp_port};

fn free_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

fn start(port: u16, fault: Fault) -> SimBox {
    SimBox::start(Script {
        startup: None,
        tftp_port: port,
        fault,
        ..Script::default()
    })
}

fn run(device: &SimBox, port: u16, connection: &[&str], action: &[&str]) -> Result<()> {
    let endpoint = device.endpoint();
    let common = [
        "hiburn-android-box",
        "--serial-over-telnet",
        &endpoint,
        "--net-device_ip",
        "127.0.0.1",
        "--net-host_ip_mask",
        "127.0.0.1/8",
    ];
    let args = [&common, connection, action].concat();
    run_with_tftp_port(&cli::parse(args.iter().map(OsString::from)), port)
}

/// An empty folder
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn pattern(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i * 7 % 253) as u8).collect()
}

fn upload(device: &SimBox, port: u16, src: &Path) -> Result<()> {
    let action = ["upload", "--src", src.to_str().unwrap(), "--addr", "32M"];
    run(device, port, &["-n"], &action)
}

fn download(device: &SimBox, port: u16, dst: &Path, size: usize) -> Result<()> {
    let (dst, size) = (dst.to_str().unwrap(), size.to_string());
    let action = [
        "download",
        "--dst",
        dst,
        "--addr",
        "0x2000000",
        "--size",
        &size,
    ];
    run(device, port, &["-n"], &action)
}

#[test]
fn downloaded_data_is_what_was_uploaded() {
    let dir = folder("round-trip");
    let (src, dst) = (dir.join("src.bin"), dir.join("dst.bin"));
    for (size, fault) in [
        (1, Fault::None),
        (1468 * 3, Fault::None), // fills its last block
        (2_000_003, Fault::None),
        (1468 * 9 + 1, Fault::Loss),
    ] {
        let port = free_port();
        let device = start(port, fault);
        let data = pattern(size);
        fs::write(&src, &data).unwrap();
        upload(&device, port, &src).unwrap();
        download(&device, port, &dst, size).unwrap();
        assert!(fs::read(&dst).unwrap() == data, "{size} bytes");
        let network = [
            "setenv ipaddr 127.0.0.1",
            "setenv serverip 127.0.0.1",
            "setenv netmask 255.0.0.0",
        ];
        let up = "tftp 0x2000000 hiburn".to_owned();
        let down = format!("{up} {size:#x}");
        let expected = [&network[..], &[&up], &network, &[&down]].concat();
        assert_eq!(device.commands(), expected);
    }
}

#[test]
fn incomplete_upload_fails() {
    let src = folder("incomplete-upload").join("src.bin");
    fs::write(&src, pattern(5000)).unwrap();
    for (fault, expected) in [
        (Fault::Half, "received 2500 bytes"),
        (Fault::Unconfirmed, "didn't confirm"),
    ] {
        let port = free_port();
        let message = upload(&start(port, fault), port, &src)
            .unwrap_err()
            .to_string();
        for expected in ["src.bin", "5000 bytes", expected] {
            assert!(message.contains(expected), "{message}");
        }
    }
}

#[test]
fn incomplete_download_changes_nothing() {
    let dir = folder("incomplete-download");
    let old = dir.join("old.bin");
    fs::write(&old, "precious").unwrap();
    for dst in [&old, &dir.join("new.bin")] {
        let port = free_port();
        let result = download(&start(port, Fault::Half), port, dst, 5000);
        let message = result.unwrap_err().to_string();
        assert!(message.contains("2500 of 5000 bytes"), "{message}");
    }
    assert_eq!(fs::read(&old).unwrap(), b"precious");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "something is left");
}

#[test]
fn successful_download_replaces_the_file() {
    let dir = folder("replace");
    let (dst, link) = (dir.join("dst.bin"), dir.join("link.bin"));
    fs::write(&dst, "old").unwrap();
    std::os::unix::fs::symlink(&dst, &link).unwrap();
    let port = free_port();
    download(&start(port, Fault::None), port, &link, 9).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), [0; 9]);
    assert!(link.is_symlink());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "something is left");
}

#[test]
fn nothing_is_sent_when_the_server_cannot_start() {
    let dir = folder("no-server");
    let src = dir.join("src.bin");
    fs::write(&src, "x").unwrap();
    let other = UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let device = start(port, Fault::None);
    for result in [
        upload(&device, port, &src),
        download(&device, port, &dir.join("dst.bin"), 9),
    ] {
        let message = result.unwrap_err().to_string();
        assert!(message.contains("already in use"), "{message}");
    }
    assert_eq!(device.commands(), [""; 0]);
}

#[test]
fn upload_to_another_chip_is_refused() {
    let src = folder("other-chip").join("src.bin");
    fs::write(&src, "x").unwrap();
    for (chip, commands) in [("Hi3798Mv100", 4), ("Hi3798Cv200", 0)] {
        let port = free_port();
        let mut script = Script {
            tftp_port: port,
            ..Script::default()
        };
        let log = script.startup.unwrap();
        script.startup = Some(log.replace("Hi3798Mv100", chip));
        let device = SimBox::start(script);
        let action = ["upload", "--src", src.to_str().unwrap(), "--addr", "32M"];
        let power = device.power_command();
        let result = run(&device, port, &["--reset-cmd", &power], &action);
        assert_eq!(result.is_ok(), commands > 0, "{result:?}");
        if let Err(error) = result {
            assert!(error.to_string().contains(chip), "{error}");
        }
        assert_eq!(device.commands().len(), commands);
    }
}
