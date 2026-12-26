//! What the program can do with the box.

use std::io::Write;

use crate::config::Settings;
use crate::console::Console;
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Printenv,
    Ping,
}

pub fn run(action: &Action, settings: &Settings, console: &mut Console) -> Result<()> {
    match action {
        Action::Printenv => print_result(&console.printenv()?.join("\n")),
        Action::Ping => {
            configure_network(settings, console)?;
            console.ping(settings.host_ip)?;
            print_result("Network is fine")
        }
    }
}

fn configure_network(settings: &Settings, console: &mut Console) -> Result<()> {
    console.setenv("ipaddr", &settings.device_ip.to_string())?;
    console.setenv("serverip", &settings.host_ip.to_string())?;
    console.setenv("netmask", &settings.host_netmask().to_string())
}

/// Only results go to stdout.
fn print_result(text: &str) -> Result<()> {
    writeln!(std::io::stdout(), "{text}")
        .map_err(|error| Error::new(format!("Can't print the result: {error}.")))
}
