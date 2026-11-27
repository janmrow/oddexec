#![forbid(unsafe_code)]

#[cfg(not(target_os = "linux"))]
compile_error!("oddexec currently supports Linux");

mod cli;
mod engine;
mod error;
mod model;
mod replay;
mod report;
mod runner;
mod scenarios;
mod workspace;

fn main() -> std::process::ExitCode {
    cli::main().into()
}
