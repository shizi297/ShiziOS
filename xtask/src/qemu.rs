use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::RunArgs;
use crate::cache::Cache;
use crate::config::{read_arch, read_arch_config};
use crate::deps::{Binding, render_template};
use crate::repo_root;
use crate::resource;

/// QEMU 命令模板的架构占位符绑定
static QEMU_BINDINGS: &[Binding] = &[Binding {
    name: "<arch>",
    resolve: qemu_arch,
}];

/// 读取当前目标架构
fn qemu_arch() -> Result<String> {
    read_arch(&repo_root())
}

/// 从架构配置生成当前 QEMU 可执行文件名
fn qemu_current() -> Result<String> {
    let root = repo_root();
    let arch = read_arch(&root)?;
    let config = read_arch_config(&root, &arch)?;
    let qemu = config
        .qemu
        .as_ref()
        .with_context(|| format!("arch {arch} has no [qemu] configuration"))?;
    render_template(&qemu.binary, QEMU_BINDINGS)
}

/// 构造 QEMU 命令并登记依赖
fn qemu_tool() -> Result<std::process::Command> {
    cmd!(
        "run",
        "qemu-system-<arch>",
        "<arch>" = qemu_arch,
        current = qemu_current,
    )
}

/// 使用给定 ISO 启动 QEMU
pub(crate) fn run(args: &RunArgs, iso: &Path) -> Result<()> {
    let root = repo_root();
    let arch = read_arch(&root)?;
    let config = crate::config::read_arch_config(&root, &arch)?;
    let qemu = config
        .qemu
        .as_ref()
        .with_context(|| format!("arch {arch} has no [qemu] configuration"))?;

    let accel = if args.tcg {
        "tcg"
    } else if args.kvm {
        if std::env::consts::ARCH != arch {
            bail!("--kvm requires host architecture to match target architecture ({arch})");
        }

        if !Path::new("/dev/kvm").exists() {
            bail!("--kvm requested but /dev/kvm is not available");
        }
        "kvm"
    } else if std::env::consts::ARCH == arch && Path::new("/dev/kvm").exists() {
        "kvm"
    } else {
        "tcg"
    };

    if !iso.is_file() {
        bail!("ISO file not found: {}", iso.display());
    }

    // 程序名和参数都来自架构配置
    let qemu_program = qemu_current()?;
    let mut command = qemu_tool()?;
    command.args([
        "-machine",
        &qemu.machine,
        "-smp",
        &args.smp,
        "-m",
        &args.mem,
    ]);

    if let Some(cpu) = &qemu.cpu {
        command.args(["-cpu", cpu]);
    }

    command.args(["-accel", accel]);

    if let Some(rtc) = &qemu.rtc {
        command.args(["-rtc", rtc]);
    }

    let ovmf = Cache::new(&root).resource("ovmf");
    let firmware_code = resource::find_x64_file(&ovmf.use_dir(), "code.fd")
        .context("OVMF cache missing; run `cargo xtask update ovmf` first")?;
    let firmware_vars = resource::find_x64_file(&ovmf.use_dir(), "vars.fd")
        .context("OVMF cache missing; run `cargo xtask update ovmf` first")?;

    // QEMU 使用可写的 vars 副本，原始缓存文件保持不变
    let vars_dir = root.join("build/qemu");
    fs::create_dir_all(&vars_dir)?;
    let writable_vars = vars_dir.join("OVMF_VARS.fd");
    fs::copy(&firmware_vars, &writable_vars).with_context(|| {
        format!(
            "copy {} to {}",
            firmware_vars.display(),
            writable_vars.display()
        )
    })?;
    command.arg("-drive").arg(format!(
        "if=pflash,format=raw,readonly=on,file={}",
        firmware_code.display()
    ));
    command.arg("-drive").arg(format!(
        "if=pflash,format=raw,file={}",
        writable_vars.display()
    ));
    command
        .arg("-drive")
        .arg(format!("file={},media=cdrom", iso.display()));

    command.args([
        "-net",
        "none",
        "-serial",
        "stdio",
        "-display",
        "none",
        "-no-reboot",
    ]);

    if !args.cmd.is_empty() {
        command.args(&args.cmd);
    }

    println!(
        "qemu: {} -smp {} -m {} -accel {}",
        qemu_program, args.smp, args.mem, accel
    );
    let status = command
        .status()
        .with_context(|| format!("failed to run {}", qemu_program))?;

    if !status.success() {
        bail!("qemu exited with {status}");
    }
    Ok(())
}
