//! The command line.

use std::ffi::OsString;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, value_parser};

use crate::actions::{Action, BootIp, BootOptions};
use crate::config::{SETTINGS, Settings, parse_size};
use crate::device;
use crate::transport::serial::SerialSpec;
use crate::transport::telnet::parse_endpoint;

#[derive(Debug, Clone)]
pub enum Endpoint {
    Serial(SerialSpec),
    Telnet(String, u16),
}

#[derive(Debug)]
pub struct Cli {
    pub endpoint: Endpoint,
    pub no_fetch: bool,
    pub reset_cmd: Option<String>,
    pub prompts: Vec<String>,
    pub console_timeout: Duration,
    pub config: Option<PathBuf>,
    /// Settings given on the command line, by their key
    pub settings: Vec<(&'static str, String)>,
    pub verbose: bool,
    pub action: Action,
}

fn parse_prompt(text: &str) -> Result<String, String> {
    match text.trim() {
        "" => Err("must not be empty".into()),
        prompt => Ok(prompt.to_owned()),
    }
}

fn parse_timeout(text: &str) -> Result<Duration, String> {
    text.parse()
        .ok()
        .filter(|seconds| *seconds > 0.0) // also refuses NaN
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .ok_or_else(|| "must be a number of seconds above 0".into())
}

fn command() -> Command {
    let command = Command::new("hiburn-android-box")
        .about("Deploys firmware to Hi3798MV100 set-top boxes through the U-Boot console")
        .infer_long_args(true)
        .subcommand_required(true)
        .disable_help_subcommand(true)
        .subcommand_value_name("ACTION")
        .subcommand_help_heading("Actions")
        .arg(
            Arg::new("serial")
                .long("serial")
                .value_name("PORT[:BAUD[:DPS]]")
                .value_parser(SerialSpec::parse)
                .help("Serial port, by default with 115200 baud and 8N1"),
        )
        .arg(
            Arg::new("telnet")
                .long("serial-over-telnet")
                .value_name("[HOST:]PORT")
                .value_parser(parse_endpoint)
                .help("Serial port shared over the network, by default on localhost"),
        )
        .group(
            ArgGroup::new("connection")
                .args(["serial", "telnet"])
                .required(true),
        )
        .arg(
            Arg::new("no-fetch")
                .short('n')
                .long("no-fetch")
                .action(ArgAction::SetTrue)
                .help(
                    "The box is already at its U-Boot prompt, don't power cycle it. \
                     Without a startup log the chip can't be checked",
                ),
        )
        .arg(
            Arg::new("reset-cmd")
                .long("reset-cmd")
                .value_name("CMD")
                .help("Shell command that power cycles the box, instead of asking you to do it"),
        )
        .arg(
            Arg::new("prompt")
                .long("prompt")
                .value_name("TEXT")
                .action(ArgAction::Append)
                .value_parser(parse_prompt)
                .help("Extra U-Boot prompt to recognise, may be repeated"),
        )
        .arg(
            Arg::new("console-timeout")
                .long("console-timeout")
                .value_name("SECONDS")
                .default_value("60")
                .value_parser(parse_timeout)
                .help("Time limit for reaching the U-Boot prompt"),
        )
        .arg(
            Arg::new("device")
                .long("device")
                .value_name("NAME")
                .default_value(device::NAME)
                .value_parser([device::NAME])
                .hide_possible_values(true)
                .help("Target device, only this one is supported"),
        )
        .arg(
            Arg::new("config")
                .short('C')
                .long("config")
                .value_name("PATH")
                .value_parser(value_parser!(PathBuf))
                .help("Settings file (JSON)"),
        )
        .arg(
            Arg::new("verbose")
                .short('v')
                .long("verbose")
                .action(ArgAction::SetTrue)
                .help("Show the data exchanged with the box"),
        )
        .subcommand(Command::new("printenv").about("Print U-Boot's variables"))
        .subcommand(
            Command::new("ping").about("Check the network between the box and this computer"),
        )
        .subcommand(
            Command::new("upload")
                .about("Copy a file to the box's memory over the network")
                .arg(path_arg("src").required(true).help("File to copy"))
                .arg(
                    size_arg("addr", "ADDR")
                        .help("Address in the box's memory, from 0x01000000 up to 0x3e000000"),
                ),
        )
        .subcommand(
            Command::new("download")
                .about("Copy the box's memory to a file over the network")
                .arg(size_arg("addr", "ADDR").help("Address in the box's memory"))
                .arg(size_arg("size", "SIZE").help("Number of bytes, like 4096, 0x1000 or 4K"))
                .arg(
                    path_arg("dst")
                        .default_value("./dump")
                        .help("File to create or replace"),
                ),
        )
        .subcommand(boot_command())
        // Exists in the Python version, for cameras. Refused with an explanation.
        .subcommand(
            Command::new("download_sf").hide(true).arg(
                Arg::new("ignored")
                    .num_args(0..)
                    .trailing_var_arg(true)
                    .allow_hyphen_values(true),
            ),
        );

    SETTINGS.iter().fold(command, |command, setting| {
        command.arg(
            Arg::new(setting.key)
                .long(setting.option)
                .value_name("V")
                .value_parser(|text: &str| check_setting(setting.key, text))
                // Not a default for clap, because a value from the settings file goes before it
                .help(format!("{} [default: {}]", setting.help, setting.default)),
        )
    })
}

fn boot_command() -> Command {
    let ip = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("IP")
            .value_parser(value_parser!(Ipv4Addr))
            .help(help)
    };
    let word = |name: &'static str, value_name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name(value_name)
            .value_parser(parse_word)
            .help(help)
    };
    let flag = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .action(ArgAction::SetTrue)
            .help(help)
    };
    Command::new("boot")
        .about("Copy a kernel and a root filesystem to the box's memory and start them")
        .arg(path_arg("uimage").required(true).help("Kernel in uImage form"))
        .arg(path_arg("rootfs").required(true).help("Root filesystem image, which stays in memory"))
        .arg(
            size_arg("upload-addr", "ADDR")
                .required(false)
                .help("Where to put the kernel, followed by the root filesystem [default: top of Linux memory]"),
        )
        .arg(
            size_arg("initrd-size", "SIZE")
                .required(false)
                .help("Memory for the root filesystem [default: size of the file]"),
        )
        .arg(flag(
            "ymodem",
            "Use the serial line, which needs no network and no sudo, but about 15 minutes for 10 MB",
        ))
        .arg(flag("no-wait", "Don't show the kernel's output, end right after the start command"))
        .arg(word("bootargs-ip", "VALUE", "Whole value of the kernel's ip= argument"))
        .arg(ip("bootargs-ip-gw", "Gateway [default: this computer]"))
        .arg(word("bootargs-ip-hostname", "NAME", "Host name [default: hi3798mv100]"))
        .arg(ip("bootargs-ip-dns1", "First DNS server [default: this computer]"))
        .arg(ip("bootargs-ip-dns2", "Second DNS server"))
}

/// Part of the kernel's arguments, which are separated by spaces
fn parse_word(text: &str) -> Result<String, String> {
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic()) {
        Ok(text.to_owned())
    } else {
        Err("must be one word of plain characters".into())
    }
}

fn path_arg(name: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name("FILE")
        .value_parser(value_parser!(PathBuf))
}

fn size_arg(name: &'static str, value_name: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name(value_name)
        .required(true)
        .value_parser(parse_size)
}

fn check_setting(key: &str, text: &str) -> Result<String, String> {
    Settings::default().set(key, text).map(|()| text.to_owned())
}

/// Ends the program with status 2 if the usage is wrong.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Cli {
    let mut matches = command().get_matches_from(args);
    let endpoint = match matches.remove_one("serial") {
        Some(spec) => Endpoint::Serial(spec),
        None => {
            let (host, port) = matches.remove_one("telnet").expect("one is required");
            Endpoint::Telnet(host, port)
        }
    };
    let settings = SETTINGS
        .iter()
        .filter_map(|setting| Some((setting.key, matches.remove_one(setting.key)?)))
        .collect();
    let (name, options) = matches.remove_subcommand().expect("required");
    Cli {
        endpoint,
        no_fetch: matches.get_flag("no-fetch"),
        reset_cmd: matches.remove_one("reset-cmd"),
        prompts: matches
            .remove_many("prompt")
            .map(Iterator::collect)
            .unwrap_or_default(),
        console_timeout: matches
            .remove_one("console-timeout")
            .expect("has a default"),
        config: matches.remove_one("config"),
        settings,
        verbose: matches.get_flag("verbose"),
        action: parse_action(&name, options),
    }
}

fn parse_action(name: &str, mut options: ArgMatches) -> Action {
    match name {
        "printenv" => Action::Printenv,
        "ping" => Action::Ping,
        "upload" => Action::Upload {
            src: options.remove_one("src").expect("required"),
            addr: options.remove_one("addr").expect("required"),
        },
        "download" => Action::Download {
            dst: options.remove_one("dst").expect("has a default"),
            addr: options.remove_one("addr").expect("required"),
            size: options.remove_one("size").expect("required"),
        },
        "boot" => Action::Boot(BootOptions {
            uimage: options.remove_one("uimage").expect("required"),
            rootfs: options.remove_one("rootfs").expect("required"),
            upload_addr: options.remove_one("upload-addr"),
            initrd_size: options.remove_one("initrd-size"),
            ymodem: options.get_flag("ymodem"),
            no_wait: options.get_flag("no-wait"),
            ip: BootIp {
                whole: options.remove_one("bootargs-ip"),
                gateway: options.remove_one("bootargs-ip-gw"),
                hostname: options.remove_one("bootargs-ip-hostname"),
                dns1: options.remove_one("bootargs-ip-dns1"),
                dns2: options.remove_one("bootargs-ip-dns2"),
            },
        }),
        "download_sf" => Action::DownloadSf,
        _ => unreachable!("clap accepts only declared actions"),
    }
}
