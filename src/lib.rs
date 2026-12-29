//! Deploys firmware to Hi3798MV100 set-top boxes through the U-Boot console.

pub mod actions;
pub mod cli;
pub mod config;
pub mod console;
pub mod device;
pub mod error;
pub mod tftp;
pub mod transport;
pub mod ymodem;

use std::process::Command;
use std::time::Instant;

use cli::{Cli, Endpoint};
use config::Settings;
use console::Console;
use error::{Error, Result};
use transport::Transport;
use transport::serial::Serial;
use transport::telnet::Telnet;

pub fn run(cli: &Cli) -> Result<()> {
    run_with_tftp_port(cli, tftp::PORT)
}

/// For tests, which can't use the port that U-Boot expects.
pub fn run_with_tftp_port(cli: &Cli, tftp_port: u16) -> Result<()> {
    let settings = Settings::load(cli.config.as_deref(), &cli.settings)?;
    let job = actions::prepare(&cli.action, &settings, tftp_port)?;
    let transport = connect(&cli.endpoint)?;
    let start = Instant::now();
    let clock = Box::new(move || start.elapsed());
    let mut console = Console::new(transport, clock, &cli.prompts, cli.verbose);
    if cli.no_fetch {
        console.expect_prompt(cli.console_timeout)?;
    } else {
        match &cli.reset_cmd {
            Some(command) => power_cycle(&mut console, || run_reset_command(command))?,
            None => {
                ask_to_switch_off()?;
                power_cycle(&mut console, || {
                    eprintln!("Now switch the box's power ON.");
                    Ok(())
                })?;
            }
        }
        console.interrupt_startup(cli.console_timeout)?;
    }
    actions::run(job, &settings, &mut console)
}

fn connect(endpoint: &Endpoint) -> Result<Box<dyn Transport>> {
    Ok(match endpoint {
        Endpoint::Serial(spec) => Box::new(Serial::open(spec)?),
        Endpoint::Telnet(host, port) => Box::new(Telnet::connect(host, *port)?),
    })
}

/// Input from before the power cycle is dropped, input that arrives during it is kept.
fn power_cycle(console: &mut Console, switch: impl FnOnce() -> Result<()>) -> Result<()> {
    console.discard_input()?;
    switch()
}

fn ask_to_switch_off() -> Result<()> {
    eprintln!("Switch the box's power OFF, then press Enter.");
    match std::io::stdin().read_line(&mut String::new()) {
        Ok(count) if count > 0 => Ok(()),
        _ => Err(Error::new(
            "Nobody can press Enter, because the keyboard input is closed.\n\
             Use --reset-cmd to power cycle the box with a command, or --no-fetch if it is at its prompt.",
        )),
    }
}

fn run_reset_command(command: &str) -> Result<()> {
    let error = |problem: String| Error::new(format!("--reset-cmd '{command}' failed: {problem}."));
    // Only results go to stdout
    let status = Command::new("sh")
        .args(["-c", command])
        .stdout(std::io::stderr())
        .status()
        .map_err(|problem| error(problem.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(error(status.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::transport::fake::{Fake, data};

    #[test]
    fn only_input_from_before_the_power_cycle_is_dropped() {
        let fake = Fake::new([data("old line\r\n")]);
        let mut console = Console::new(Box::new(fake.clone()), fake.clock(), &[], false);
        power_cycle(&mut console, || {
            fake.push([data("CPU: Hi3798Mv100\r\n"), data("fastboot# ")]);
            Ok(())
        })
        .unwrap();
        console.interrupt_startup(Duration::from_secs(5)).unwrap();
        assert_eq!(console.startup_log(), ["CPU: Hi3798Mv100"]);
    }
}
