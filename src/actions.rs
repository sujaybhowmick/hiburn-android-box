//! What the program can do with the box.

use std::io::Write;

use crate::console::Console;
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Printenv,
}

pub fn run(action: &Action, console: &mut Console) -> Result<()> {
    match action {
        Action::Printenv => print_result(&console.printenv()?.join("\n")),
    }
}

/// Only results go to stdout.
fn print_result(text: &str) -> Result<()> {
    writeln!(std::io::stdout(), "{text}")
        .map_err(|error| Error::new(format!("Can't print the result: {error}.")))
}
