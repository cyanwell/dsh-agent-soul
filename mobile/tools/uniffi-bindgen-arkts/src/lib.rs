#![forbid(unsafe_code)]

mod arkts;
mod bindings;
mod cli;

pub use arkts::{GenerateArktsPackageOptions, generate_arkts_package};

pub fn run() -> anyhow::Result<()> {
    cli::run(std::env::args_os())
}
