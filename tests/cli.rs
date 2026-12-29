//! Runs the real program.

mod common;

use std::fs::Permissions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use hiburn_android_box::actions::{Action, BootIp, BootOptions};
use hiburn_android_box::cli::{self, Cli, Endpoint};

use common::{Script, SimBox, UIMAGE_MAGIC};

fn hiburn(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hiburn-android-box"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// A localhost port where nobody listens
fn free_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port().to_string()
}

#[test]
fn help_shows_options_with_defaults() {
    let output = hiburn(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = stdout(&output);
    for expected in [
        "--serial ",
        "--serial-over-telnet ",
        "-n, --no-fetch",
        "--reset-cmd ",
        "--prompt ",
        "--console-timeout ",
        "[default: 60]",
        "--device ",
        "[default: hi3798mv100]",
        "-C, --config ",
        "-v, --verbose",
        "--net-device_ip ",
        "[default: 192.168.10.101]",
        "--net-host_ip_mask ",
        "[default: 192.168.10.2/24]",
        "--mem-start_addr ",
        "[default: 0x00000000]",
        "--mem-alignment ",
        "[default: 64K]",
        "--mem-linux_size ",
        "[default: 512M]",
        "--mem-uboot_size ",
        "[default: 512K]",
        "--linux_console ",
        "[default: ttyAMA0,115200]",
        "the chip can't be checked",
        "printenv",
    ] {
        assert!(help.contains(expected), "{expected:?} is missing:\n{help}");
    }
}

#[test]
fn wrong_usage_has_status_2() {
    let connection = ["--serial", "/nonexistent/tty"];
    for (args, expected) in [
        (vec!["printenv"], "--serial"),
        (
            vec!["--serial", "a", "--serial-over-telnet", "1", "printenv"],
            "cannot be used with",
        ),
        (connection.to_vec(), "Usage"),
        (
            [&connection[..], &["--device", "camera", "printenv"]].concat(),
            "hi3798mv100",
        ),
        (
            [&connection[..], &["--prompt", " ", "printenv"]].concat(),
            "must not be empty",
        ),
        (
            [&connection[..], &["--console-timeout", "0", "printenv"]].concat(),
            "above 0",
        ),
        (
            [&connection[..], &["--console-timeout", "nan", "printenv"]].concat(),
            "above 0",
        ),
        (
            [&connection[..], &["--net-device_ip", "box", "printenv"]].concat(),
            "--net-device_ip",
        ),
        (vec!["--serial", "t:1:8X1", "printenv"], "--serial"),
    ] {
        let output = hiburn(&args);
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {message}");
        assert!(message.contains(expected), "{args:?}: {message}");
        assert_eq!(stdout(&output), "");
    }
}

#[test]
fn failures_have_status_1_and_go_to_stderr() {
    let port = free_port();
    let endpoint = format!("127.0.0.1:{port}");
    for args in [
        ["--serial-over-telnet", &endpoint, "printenv"],
        // Shortened, as Python's parser allows
        ["--serial-o", &endpoint, "printenv"],
    ] {
        let output = hiburn(&args);
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{message}");
        assert!(message.starts_with("Error: "), "{message}");
        assert!(message.contains(&endpoint), "{message}");
        assert_eq!(stdout(&output), "");
    }
}

#[test]
fn settings_file_is_checked_before_connecting() {
    let output = hiburn(&[
        "-C",
        "/nonexistent/hiburn.json",
        "--serial",
        "/nonexistent/tty",
        "printenv",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("/nonexistent/hiburn.json"));
}

const VARIABLES: &str = "bootdelay=0\nbaudrate=115200\n\nEnvironment size: 1024/65532 bytes\n";

#[test]
fn printenv_after_reset_command() {
    let device = SimBox::start(Script::default());
    let reset = format!("echo noise; {}", device.power_command());
    let output = hiburn(&[
        "--serial-over-telnet",
        &device.endpoint(),
        "--reset-cmd",
        &reset,
        "printenv",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
    assert_eq!(device.commands(), ["printenv"]);
}

#[test]
fn printenv_after_the_user_switches_the_power() {
    let device = SimBox::start(Script::default());
    let mut program = Command::new(env!("CARGO_BIN_EXE_hiburn-android-box"))
        .args(["--serial-over-telnet", &device.endpoint(), "printenv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut messages = BufReader::new(program.stderr.take().unwrap()).lines();
    let asked = messages.next().unwrap().unwrap();
    assert!(asked.contains("OFF") && asked.contains("Enter"), "{asked}");
    program.stdin.take().unwrap().write_all(b"\n").unwrap();
    let asked = messages.next().unwrap().unwrap();
    assert!(asked.contains("ON"), "{asked}");
    device.power_on();

    let mut variables = String::new();
    let mut output = program.stdout.take().unwrap();
    output.read_to_string(&mut variables).unwrap();
    assert_eq!(program.wait().unwrap().code(), Some(0));
    assert_eq!(variables, VARIABLES);
}

#[test]
fn printenv_without_power_cycle() {
    let device = SimBox::start(Script {
        startup: None,
        ..Script::default()
    });
    let output = hiburn(&["--serial-over-telnet", &device.endpoint(), "-n", "printenv"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
    assert_eq!(device.commands(), ["printenv"]);
}

#[test]
fn printenv_when_a_character_gets_lost() {
    let device = SimBox::start(Script {
        garbled: 1,
        ..Script::default()
    });
    let output = hiburn(&[
        "--serial-over-telnet",
        &device.endpoint(),
        "--reset-cmd",
        &device.power_command(),
        "printenv",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
    assert_eq!(device.commands(), ["printenv"], "a garbled one was run");
}

#[test]
fn printenv_with_an_extra_prompt() {
    let device = SimBox::start(Script {
        prompt: "myboard> ",
        ..Script::default()
    });
    let output = hiburn(&[
        "--serial-over-telnet",
        &device.endpoint(),
        "--reset-cmd",
        &device.power_command(),
        "--prompt",
        "other$",
        "--prompt",
        "myboard> ",
        "printenv",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
}

#[test]
fn power_cycle_problems() {
    for (args, expected) in [
        (vec![], vec!["--reset-cmd", "--no-fetch"]), // the keyboard input is closed
        (vec!["--reset-cmd", "exit 3"], vec!["exit 3", "status: 3"]),
    ] {
        let device = SimBox::start(Script::default());
        let endpoint = device.endpoint();
        let args = [
            &["--serial-over-telnet", endpoint.as_str()],
            &args[..],
            &["printenv"],
        ]
        .concat();
        let output = hiburn(&args);
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{message}");
        let message = message.split("Error: ").nth(1).unwrap_or_default();
        for expected in expected {
            assert!(message.contains(expected), "{message}");
        }
    }
}

const PING_COMMANDS: [&str; 4] = [
    "setenv ipaddr 10.1.2.3",
    "setenv serverip 10.1.0.9",
    "setenv netmask 255.255.0.0",
    "ping 10.1.0.9",
];

fn box_that_answers_ping(answer: &'static str) -> SimBox {
    let mut replies: Vec<_> = PING_COMMANDS.map(|command| (command, "")).to_vec();
    replies[3].1 = answer;
    SimBox::start(Script {
        startup: None,
        replies,
        ..Script::default()
    })
}

#[test]
fn ping_sets_up_the_network_and_reports_the_answer() {
    for (answer, status) in [
        ("host 10.1.0.9 is alive\r\n", 0),
        ("ping failed; host 10.1.0.9 is not alive\r\n", 1),
    ] {
        let device = box_that_answers_ping(answer);
        let output = hiburn(&[
            "--serial-over-telnet",
            &device.endpoint(),
            "--no-fetch",
            "--net-device_ip",
            "10.1.2.3",
            "--net-host_ip_mask",
            "10.1.0.9/16",
            "ping",
        ]);
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(status), "{message}");
        let expected = ["Network is fine\n", ""][status as usize];
        assert_eq!(stdout(&output), expected);
        assert_eq!(message.contains("is not alive"), status == 1, "{message}");
        assert_eq!(device.commands(), PING_COMMANDS);
    }
}

#[test]
fn make_runs_ping() {
    let device = box_that_answers_ping("host 10.1.0.9 is alive\r\n");
    let telnet = format!("TELNET={}", device.endpoint());
    let args = "ARGS=--net-device_ip 10.1.2.3 --net-host_ip_mask 10.1.0.9/16";
    let output = make(&["ping", &telnet, "NO_FETCH=1", args]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Network is fine\n");
}

/// Runs an action that has to be refused before the connection is opened, and returns the error.
fn refusal(action: &[&str]) -> String {
    let output = hiburn(&[&["--serial", "/nonexistent/tty"], action].concat());
    let message = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{message}");
    assert!(!message.contains("/nonexistent/tty"), "{message}");
    assert_eq!(stdout(&output), "");
    message
}

#[test]
fn unsafe_transfers_are_refused_before_connecting() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let dir = env!("CARGO_MANIFEST_DIR");
    let upload = |src, addr| refusal(&["upload", "--src", src, "--addr", addr]);
    let message = upload(file, "0x00C00000");
    assert!(message.contains("Cargo.toml") && message.contains("0x01000000"));
    assert!(upload(file, "0x02000001").contains("multiple of 64"));
    assert!(upload("/nonexistent/a.img", "32M").contains("/nonexistent/a.img"));
    assert!(upload(dir, "32M").contains("not a file"));
    assert!(upload("/dev/zero", "32M").contains("not a file"));

    let download =
        |dst, addr, size| refusal(&["download", "--dst", dst, "--addr", addr, "--size", size]);
    assert!(download("a.out", "32M", "0").contains("size"));
    assert!(download("a.out", "32M", "4G").contains("size"));
    assert!(download("/nonexistent/a.out", "32M", "1").contains("/nonexistent"));
    assert!(download(dir, "32M", "1").contains("not a file"));
    assert!(download("/dev/null", "32M", "1").contains("not a file"));
}

#[test]
fn unsafe_boots_are_refused_before_connecting() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let boot = |options: &[&str]| {
        refusal(&[&["boot", "--uimage", file, "--rootfs", file], options].concat())
    };
    assert!(boot(&["--upload-addr", "0x00C00000"]).contains("0x01000000"));
    assert!(boot(&["--initrd-size", "600M"]).contains("fit"));
    assert!(boot(&["--initrd-size", "0"]).contains("--initrd-size"));
    let missing = ["boot", "--uimage", "/nonexistent/k", "--rootfs", file];
    assert!(refusal(&missing).contains("/nonexistent/k"));
}

#[test]
fn boot_options_are_checked() {
    for (options, expected) in [
        (vec![], "--uimage"),
        (
            vec!["--uimage", "a", "--rootfs", "b", "--bootargs-ip-gw", "x"],
            "--bootargs-ip-gw",
        ),
        (
            vec![
                "--uimage",
                "a",
                "--rootfs",
                "b",
                "--bootargs-ip-hostname",
                "a b",
            ],
            "hostname",
        ),
        (
            vec!["--uimage", "a", "--rootfs", "b", "--bootargs-ip", ""],
            "--bootargs-ip",
        ),
    ] {
        let output = hiburn(&[&["--serial", "/nonexistent/tty", "boot"], &options[..]].concat());
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
    }
}

/// The real program needs no TFTP port for this, so it can do all of it.
#[test]
fn boot_over_the_serial_line_shows_the_kernel() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (kernel, rootfs) = (dir.join("cli-uImage"), dir.join("cli-rootfs"));
    std::fs::write(&kernel, [&UIMAGE_MAGIC[..], &[0xFF; 3000]].concat()).unwrap();
    std::fs::write(&rootfs, "root").unwrap();
    let device = SimBox::start(Script::default());
    let output = make(&[
        "boot",
        &format!("TELNET={}", device.endpoint()),
        &format!("RESET_CMD={}", device.power_command()),
        &format!("UIMAGE={}", kernel.display()),
        &format!("ROOTFS={}", rootfs.display()),
        "YMODEM=1",
        "BOOT_ARGS=--upload-addr 32M --bootargs-ip-hostname sim",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("Linux version 4.4.35"),
        "{}",
        stdout(&output)
    );
    assert!(stderr(&output).contains("100%"), "{}", stderr(&output));
    let commands = device.commands();
    assert!(commands[2].contains(":sim::off:"), "{commands:?}");
    assert_eq!(commands[3], "bootm 0x2000000");
}

#[test]
fn serial_flash_is_refused() {
    for args in [vec![], vec!["--size", "8M", "x"], vec!["-n"]] {
        let message = refusal(&[&["download_sf"], &args[..]].concat());
        assert!(message.contains("no serial flash"), "{message}");
        assert!(message.contains("eMMC"), "{message}");
    }
}

#[test]
fn make_passes_the_options_of_transfers() {
    let serial = "SERIAL=/nonexistent/tty";
    let output = make(&["upload", serial, "SRC=/nonexistent/it's a.img", "ADDR=32M"]);
    assert!(stderr(&output).contains("/nonexistent/it's a.img"));
    let output = make(&[
        "download",
        serial,
        "DST=/nonexistent/a b",
        "ADDR=32M",
        "SIZE=1K",
    ]);
    assert!(
        stderr(&output).contains("/nonexistent"),
        "{}",
        stderr(&output)
    );
    // Without them, the program names what is missing
    for (target, option) in [("upload", "--src"), ("download", "--size")] {
        let output = make(&[target, serial]);
        assert!(stderr(&output).contains(option), "{}", stderr(&output));
    }
}

/// Runs `printenv` with a limit of one second and returns the error.
fn console_failure(device: &SimBox, args: &[&str]) -> String {
    let start = Instant::now();
    let endpoint = device.endpoint();
    let common = ["--serial-over-telnet", &endpoint, "--console-timeout", "1"];
    let output = hiburn(&[&common, args, &["printenv"]].concat());
    let message = stderr(&output);
    assert!(start.elapsed() < Duration::from_secs(6), "{message}");
    assert_eq!(output.status.code(), Some(1), "{message}");
    assert_eq!(stdout(&output), "");
    assert_eq!(device.commands(), [""; 0]);
    let (_, error) = message.split_once("Error: ").expect(&message);
    error.to_owned()
}

#[test]
fn silent_box_is_explained() {
    let device = SimBox::start(Script::default());
    let message = console_failure(&device, &["--reset-cmd", "true"]);
    assert!(message.contains("Nothing received"), "{message}");
}

#[test]
fn unknown_prompt_is_explained() {
    let device = SimBox::start(Script {
        prompt: "myboard> ",
        ..Script::default()
    });
    let message = console_failure(&device, &["--reset-cmd", &device.power_command()]);
    assert!(message.contains("--prompt"), "{message}");
    assert!(message.contains("myboard> "), "{message}");
}

#[test]
fn started_system_is_explained() {
    let device = SimBox::start(Script {
        interruptible: false,
        ..Script::default()
    });
    let message = console_failure(&device, &["--reset-cmd", &device.power_command()]);
    assert!(message.contains("not interrupted"), "{message}");
}

#[test]
fn running_android_is_explained() {
    let device = SimBox::start(Script {
        startup: None,
        prompt: "root@Hi3798MV100:/ # ",
        ..Script::default()
    });
    let message = console_failure(&device, &["--no-fetch"]);
    assert!(message.contains("Android or Linux"), "{message}");
    assert!(message.contains("without --no-fetch"), "{message}");
}

/// Runs the Makefile with the program that is being tested, without building anything.
fn make(args: &[&str]) -> Output {
    let program = format!("BIN={}", env!("CARGO_BIN_EXE_hiburn-android-box"));
    Command::new("make")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_remove("MAKEFLAGS")
        .args([&["CARGO=true", program.as_str()], args].concat())
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn make_runs_printenv() {
    let device = SimBox::start(Script::default());
    let telnet = format!("TELNET={}", device.endpoint());
    // Quotes and spaces have to survive
    let reset = format!("RESET_CMD=echo \"it's on\"; {}", device.power_command());
    let output = make(&["printenv", &telnet, &reset]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
    assert!(stderr(&output).contains("it's on"));
}

#[test]
fn make_passes_other_options() {
    let device = SimBox::start(Script {
        startup: None,
        prompt: "myboard> ",
        ..Script::default()
    });
    let telnet = format!("TELNET={}", device.endpoint());
    let args = "ARGS=--verbose --prompt 'myboard>'";
    let output = make(&["printenv", &telnet, "NO_FETCH=1", args]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), VARIABLES);
    assert!(stderr(&output).contains(">> printenv"));
}

#[test]
fn make_uses_the_serial_port_and_reports_failures() {
    let output = make(&["printenv", "SERIAL=/nonexistent/tty"]);
    assert_ne!(output.status.code(), Some(0));
    assert!(stderr(&output).contains("Error: Can't open serial port /nonexistent/tty"));
}

#[test]
fn make_has_a_target_for_every_action() {
    let help = stdout(&hiburn(&["--help"]));
    let actions = help.split_once("Actions:").unwrap().1;
    let actions = actions.split_once("Options:").unwrap().0;
    let output = make(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let targets = stdout(&output);
    for name in actions.lines().filter_map(|l| l.split_whitespace().next()) {
        let line = format!("make {name} ");
        assert!(targets.contains(&line), "no {name} in:\n{targets}");
    }
}

#[test]
fn make_switches_turn_on_and_off() {
    // A `sudo` that only shows what it was asked to run
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-sudo");
    std::fs::create_dir_all(&dir).unwrap();
    let sudo = dir.join("sudo");
    std::fs::write(&sudo, "#!/bin/sh\necho \"sudo $*\"\n").unwrap();
    std::fs::set_permissions(&sudo, Permissions::from_mode(0o755)).unwrap();
    let path = format!("PATH={}:{}", dir.display(), env!("PATH"));

    let program = env!("CARGO_BIN_EXE_hiburn-android-box");
    let serial = "SERIAL=/nonexistent/tty";
    for (switches, options) in [
        (vec!["SUDO=1"], ""),
        (vec!["SUDO=1", "NO_FETCH=0"], ""),
        (vec!["SUDO=1", "NO_FETCH=1"], " --no-fetch"),
    ] {
        let output = make(&[&["printenv", serial, &path], &switches[..]].concat());
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let expected = format!("sudo {program} --serial /nonexistent/tty{options} printenv\n");
        assert_eq!(stdout(&output), expected);
    }
    for switch in ["SUDO=0", "SUDO="] {
        let output = make(&["printenv", serial, &path, switch]);
        assert_eq!(stdout(&output), "", "{switch}");
        assert!(stderr(&output).contains("Can't open serial port"));
    }
}

#[test]
fn make_explains_missing_cargo() {
    let output = make(&["printenv", "CARGO=/nonexistent/cargo"]);
    assert_ne!(output.status.code(), Some(0));
    let message = stderr(&output);
    assert!(message.contains("make printenv SUDO=1"), "{message}");
}

/// Commands for this box from the README and quickstart of the Python version, without `sudo` and the variable `$H`.
/// They are only parsed, because the port they name may belong to a real box.
#[test]
fn commands_of_the_python_version_are_accepted() {
    let parse = |command: &str| -> Cli {
        let cli = cli::parse(command.split(' ').map(Into::into));
        let Endpoint::Serial(port) = &cli.endpoint else {
            panic!("{command}");
        };
        assert!(format!("{port:?}").contains("/dev/ttyUSB0"), "{port:?}");
        cli
    };
    let is_plain = |cli: &Cli| !cli.no_fetch && !cli.verbose;

    let cli = parse("hiburn --serial /dev/ttyUSB0:115200 --device hi3798mv100 printenv");
    assert!(is_plain(&cli) && cli.action == Action::Printenv);
    let cli = parse("hiburn --serial /dev/ttyUSB0:115200 printenv");
    assert!(is_plain(&cli) && cli.action == Action::Printenv);
    let cli = parse("hiburn -v --serial /dev/ttyUSB0:115200 printenv");
    assert!(cli.verbose && cli.action == Action::Printenv);

    let h = "hiburn --device hi3798mv100 --serial /dev/ttyUSB0:115200";
    let cli = parse(&format!("{h} ping"));
    assert!(is_plain(&cli) && cli.action == Action::Ping);
    let cli = parse(&format!(
        "{h} --no-fetch upload --src /tmp/t.bin --addr 0x02000000"
    ));
    let upload = Action::Upload {
        src: "/tmp/t.bin".into(),
        addr: 0x0200_0000,
    };
    assert!(cli.no_fetch && cli.action == upload);
    let cli = parse(&format!(
        "{h} --no-fetch download --dst /tmp/t.out --addr 0x02000000 --size 10M"
    ));
    let download = Action::Download {
        dst: "/tmp/t.out".into(),
        addr: 0x0200_0000,
        size: 10 << 20,
    };
    assert!(cli.no_fetch && cli.action == download);
    let cli = parse(&format!("{h} boot --uimage uImage --rootfs rootfs.img"));
    let boot = Action::Boot(BootOptions {
        uimage: "uImage".into(),
        rootfs: "rootfs.img".into(),
        upload_addr: None,
        initrd_size: None,
        ymodem: false,
        no_wait: false,
        ip: BootIp::default(),
    });
    assert!(is_plain(&cli) && cli.action == boot);
}
