use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::RunArgs;
use crate::cache::Cache;
use crate::config::{read_arch, read_qemu_args};
use crate::repo_root;
use crate::resource;

/// 读取当前目标架构
fn qemu_arch() -> Result<String> {
    read_arch(&repo_root())
}

/// 构造 QEMU 命令并登记依赖
fn qemu_tool() -> Result<std::process::Command> {
    cmd!("run", "qemu-system-<arch>", "<arch>" = qemu_arch,)
}

/// 按 shell 规则转义单个参数
fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }

    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte))
    {
        return value.to_string();
    }

    format!("'{}'", value.replace('\'', "'\\''"))
}

/// 打印实际传给 QEMU 的命令
fn print_command(command: &std::process::Command) {
    let mut line = shell_quote(&command.get_program().to_string_lossy());

    for arg in command.get_args() {
        line.push(' ');
        line.push_str(&shell_quote(&arg.to_string_lossy()));
    }

    println!("qemu: {line}");
}

/// 使用给定 ISO 启动 QEMU
pub(crate) fn run(args: &RunArgs, iso: &Path) -> Result<()> {
    let root = repo_root();
    let arch = read_arch(&root)?;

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

    let qemu_args = read_qemu_args(&root, &arch, accel)?;

    if !iso.is_file() {
        bail!("ISO file not found: {}", iso.display());
    }

    let qemu_program = format!("qemu-system-{arch}");
    let mut command = qemu_tool()?;
    command.args(["-smp", &args.smp, "-m", &args.mem]);
    command.args(&qemu_args);

    command.args(["-accel", accel]);

    let ovmf = Cache::new(&root).resource("ovmf");
    let firmware_code = resource::find_ovmf_file(&ovmf.use_dir(), &arch, "code.fd")?;
    let firmware_vars = resource::find_ovmf_file(&ovmf.use_dir(), &arch, "vars.fd")?;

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

    command.args(["-net", "none", "-serial", "stdio"]);

    if args.headless {
        command.args(["-display", "none"]);
    }

    if !args.cmd.is_empty() {
        command.args(&args.cmd);
    }

    print_command(&command);
    let status = command
        .status()
        .with_context(|| format!("failed to run {}", qemu_program))?;

    if !status.success() {
        bail!("qemu exited with {status}");
    }
    Ok(())
}
