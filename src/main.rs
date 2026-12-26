use std::process::ExitCode;

use hiburn_android_box::{cli, run};

fn main() -> ExitCode {
    match run(&cli::parse(std::env::args_os())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}
