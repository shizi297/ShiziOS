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
    /// 构建启动镜像
    #[command(about = "Build the boot image")]
    Make(MakeArgs),
    /// 在 QEMU 中运行内核
    #[command(about = "Run the kernel in QEMU")]
    Run(RunArgs),
    /// 更新 build.toml
    #[command(about = "Update build.toml")]
    Config(ConfigArgs),
    /// 更新缓存的构建资源
    #[command(about = "Update cached build resources")]
    Update(UpdateArgs),
    /// 列出工具依赖
    #[command(about = "List tool dependencies")]
    Deps,
}

#[derive(Args)]
struct MakeArgs {
    /// 构建目标
    #[arg(value_enum, help = "Build target")]
    target: MakeTarget,
    /// 强制重新生成启动 ISO
    #[arg(long, help = "Force rebuilding the boot ISO")]
    force: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum MakeTarget {
    Kernel,
    Boot,
}

#[derive(Args)]
struct RunArgs {
    /// CPU 数量
    #[arg(long, default_value = "2", help = "Number of CPUs")]
    smp: String,
    /// 客户机内存大小
    #[arg(long, default_value = "2G", help = "Guest memory size")]
    mem: String,
    /// 强制使用 KVM
    #[arg(long, help = "Force KVM")]
    kvm: bool,
    /// 强制使用 TCG
    #[arg(long, conflicts_with = "kvm", help = "Force TCG")]
    tcg: bool,
    /// 额外传递给 QEMU 的参数
    #[arg(
        long,
        value_name = "ARGS",
        allow_hyphen_values = true,
        help = "Extra arguments passed to QEMU"
    )]
    cmd: Option<String>,
    /// 使用已有 ISO
    #[arg(long, help = "Use an existing ISO")]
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
    /// 目标架构
    #[arg(long, help = "Target architecture")]
    target: Option<String>,
    /// kmsg 槽位数量
    #[arg(long, help = "Number of kmsg slots")]
    kmsg_slots: Option<usize>,
    /// kmsg 负载最大大小
    #[arg(long, help = "Maximum kmsg payload size")]
    kmsg_payload: Option<usize>,
    /// 启用颜文字
    #[arg(long, help = "Enable kaomoji")]
    log_kaomoji: Option<bool>,
    /// 启用俏皮日志文本
    #[arg(long, help = "Enable playful log text")]
    log_flavor: Option<bool>,
    /// 启用的最高日志级别
    #[arg(long, value_enum, help = "Maximum enabled log level")]
    log_maxlevel: Option<LogLevel>,
}

#[derive(Clone, Copy, ValueEnum)]
enum UpdateTarget {
    Limine,
    Ovmf,
}

#[derive(Args)]
struct UpdateArgs {
    /// 要更新的资源
    #[arg(value_enum, help = "Resource to update")]
    target: Option<UpdateTarget>,
    /// 使用下载代理
    ///
    /// 未指定值时使用 https://cdn.gh-proxy.org/
    #[arg(
        long,
        value_name = "URL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "https://cdn.gh-proxy.org/",
        help = "Use a download proxy",
        long_help = "Use a download proxy\n\nWithout a value, use https://cdn.gh-proxy.org/"
    )]
    proxy: Option<String>,
    /// 网络超时时间，单位为秒
    #[arg(
        long,
        value_name = "SECONDS",
        require_equals = true,
        default_value_t = 300,
        help = "Network timeout in seconds"
    )]
    timeout: u64,
    /// 强制下载并替换缓存
    #[arg(long, help = "Force download and replace the cache")]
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
