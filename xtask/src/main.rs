use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};

mod config;
#[macro_use]
mod deps;
mod build;
mod download;
mod iso;
mod qemu;

use deps::{ConfigScope, MakeScope, RunScope};

#[derive(Parser)]
#[command(name = "xtask", about = "ShiziOS build and run helper")]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Subcommand)]
enum CliCommand {
    /// Build the boot image
    Make(MakeArgs),
    /// Run the kernel in QEMU
    Run(RunArgs),
    /// Update build.toml
    Config(ConfigArgs),
    /// Update cached build resources
    Update(UpdateArgs),
    /// List tool dependencies
    Deps,
}

#[derive(Args)]
struct MakeArgs {
    /// Build target
    #[arg(value_enum)]
    target: MakeTarget,
    /// Force rebuilding the boot ISO
    #[arg(long)]
    force: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum MakeTarget {
    Kernel,
    Boot,
}

#[derive(Args)]
struct RunArgs {
    /// Number of CPUs
    #[arg(long, default_value = "2")]
    smp: String,
    /// Guest memory size
    #[arg(long, default_value = "2G")]
    mem: String,
    /// Force KVM
    #[arg(long)]
    kvm: bool,
    /// Use an existing ISO instead of building
    #[arg(long)]
    iso: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

#[derive(Args)]
struct ConfigArgs {
    /// Target architecture
    #[arg(long)]
    target: Option<String>,
    /// Number of kmsg slots
    #[arg(long)]
    kmsg_slots: Option<usize>,
    /// Maximum kmsg payload size
    #[arg(long)]
    kmsg_payload: Option<usize>,
    /// Enable kaomoji
    #[arg(long)]
    log_kaomoji: Option<bool>,
    /// Enable playful log text
    #[arg(long)]
    log_flavor: Option<bool>,
    /// Maximum enabled log level
    #[arg(long, value_enum)]
    log_maxlevel: Option<LogLevel>,
}

#[derive(Clone, Copy, ValueEnum)]
enum UpdateTarget {
    Limine,
    Ovmf,
}

#[derive(Args)]
struct UpdateArgs {
    /// Resource to update
    #[arg(value_enum)]
    target: Option<UpdateTarget>,
    /// Use a download proxy; without a value, use https://cdn.gh-proxy.org/
    #[arg(
        long,
        value_name = "URL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "https://cdn.gh-proxy.org/"
    )]
    proxy: Option<String>,
    /// Network timeout in seconds
    #[arg(
        long,
        value_name = "SECONDS",
        require_equals = true,
        default_value_t = 300
    )]
    timeout: u64,
    /// Force download and replace the cache
    #[arg(long)]
    force: bool,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        CliCommand::Make(args) => match args.target {
            MakeTarget::Kernel => {
                if args.force {
                    bail!("--force is only valid for `make boot`");
                }
                let root = repo_root();
                let arch = config::read_arch(&root)?;
                let arch_config = config::read_arch_config(&root, &arch)?;
                let kernel = build::build_kernel::<MakeScope>(&root, &arch_config)?;
                println!("kernel: {}", kernel.display());
                Ok(())
            }
            MakeTarget::Boot => {
                build::boot::<MakeScope>(args.force)?;
                Ok(())
            }
        },
        CliCommand::Run(args) => {
            let iso = match &args.iso {
                Some(path) => path.clone(),
                None => build::boot::<RunScope>(false)?,
            };
            qemu::run::<RunScope>(&args, &iso)
        }
        CliCommand::Config(args) => config::run::<ConfigScope>(args),
        CliCommand::Update(args) => download::update(
            &repo_root(),
            args.target,
            download::UpdateOptions {
                proxy: args.proxy,
                timeout: Duration::from_secs(args.timeout),
                force: args.force,
            },
        ),
        CliCommand::Deps => show_dependencies(),
    }
}

fn show_dependencies() -> Result<()> {
    let root = repo_root();
    let arch = config::read_arch(&root)?;
    let config = config::read_arch_config(&root, &arch)?;
    let qemu = config
        .qemu
        .as_ref()
        .with_context(|| format!("arch {arch} has no [qemu] configuration"))?;
    let template = qemu.binary.clone();
    build::register_make::<MakeScope>();
    qemu::register_run::<RunScope>(&template, &arch);
    deps::print_all();
    Ok(())
}

pub(crate) fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask manifest should be inside the repository")
        .to_path_buf()
}
