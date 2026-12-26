use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::RunArgs;
use crate::build;
use crate::config::read_arch;
use crate::deps::{ToolScope, expand_template};
use crate::download;
use crate::repo_root;

pub(crate) fn qemu_tool<M: ToolScope>(template: &str, arch: &str) -> std::process::Command {
    cmd!(template, arch)
}

pub(crate) fn register_run<M: ToolScope>(qemu_template: &str, arch: &str) {
    build::register_make::<M>();
    let _ = qemu_tool::<M>(qemu_template, arch);
}

pub(crate) fn run<M: ToolScope>(args: &RunArgs, iso: &Path) -> Result<()> {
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

    let qemu_program = expand_template(&qemu.binary, &arch);
    let mut command = qemu_tool::<M>(&qemu.binary, &arch);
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

    let (firmware_code, firmware_vars) = download::ovmf_files(&root)?;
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

    if let Some(cmd) = &args.cmd {
        command.args(cmd.split_whitespace());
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
