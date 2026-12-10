use crate::arkts::{GenerateArktsPackageOptions, generate_arkts_package};
use anyhow::Result;
use camino::Utf8PathBuf;
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;

#[derive(Debug, Parser)]
#[command(name = "uniffi-bindgen-arkts")]
#[command(about = "Generate ArkTS bindings for UniFFI cdylibs")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Generate(GenerateArgs),
}

#[derive(Debug, Args)]
struct GenerateArgs {
    #[arg(value_name = "LIB_SOURCE")]
    lib_source: Utf8PathBuf,

    #[arg(long, value_name = "Cargo.toml")]
    manifest_path: Option<Utf8PathBuf>,

    #[arg(long, value_name = "CRATE_NAME")]
    crate_name: Option<String>,

    #[arg(long, value_name = "OUT_DIR")]
    out_dir: Utf8PathBuf,

    #[arg(long, value_name = "PACKAGE_NAME")]
    package_name: Option<String>,

    #[arg(long, value_name = "MODULE_NAME")]
    module_name: Option<String>,

    #[arg(long)]
    manual_load: bool,

    #[arg(long)]
    no_stage_library: bool,

    #[arg(long, default_value = "arm64-v8a")]
    abi: String,
}

pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<()> {
    match Cli::parse_from(args).command {
        Command::Generate(args) => generate_arkts_package(GenerateArktsPackageOptions {
            lib_source: args.lib_source,
            manifest_path: args.manifest_path,
            crate_name: args.crate_name,
            out_dir: args.out_dir,
            package_name: args.package_name,
            module_name: args.module_name,
            manual_load: args.manual_load,
            stage_library: !args.no_stage_library,
            abi: args.abi,
        }),
    }
}
