use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::cache::Cache;
use crate::config::{ArchConfig, BuildProfile, read_arch, read_arch_config, read_profile};
use crate::iso;
use crate::repo_root;

/// 构造 cargo 命令并登记依赖
pub(crate) fn cargo_tool() -> Result<Command> {
    cmd!("make", "cargo")
}

/// 构建内核和启动 ISO
pub(crate) fn boot(force: bool) -> Result<PathBuf> {
    let root = repo_root();
    let arch = read_arch(&root)?;
    let profile = read_profile(&root)?;
    let config = read_arch_config(&root, &arch, profile)?;
    println!("target: {arch} ({})", config.triple);

    // 先构建内核，再从缓存中取 Limine 启动文件
    let kernel = build_kernel(&root, &config)?;
    println!("kernel: {}", kernel.display());

    let limine = Cache::new(&root).resource("limine");
    let cd_bin = limine
        .use_dir()
        .join("limine-binary")
        .join("limine-uefi-cd.bin");
    let bootx64 = limine.use_dir().join("limine-binary").join("BOOTX64.EFI");
    if !cd_bin.is_file() || !bootx64.is_file() {
        bail!("Limine cache missing; run `cargo xtask update limine` first");
    }

    iso::build(&root, &kernel, &cd_bin, &bootx64, force)
}

/// 构建目标架构的内核二进制
pub(crate) fn build_kernel(root: &Path, config: &ArchConfig) -> Result<PathBuf> {
    let dir = root.join("kernel");
    let profile = read_profile(root)?;

    if !dir.exists() {
        bail!("kernel workspace not found: {}", dir.display());
    }

    let linker = root.join(&config.linker);

    if !linker.is_file() {
        bail!("linker script not found: {}", linker.display());
    }

    // 将 linker 脚本和路径重映射参数传入 rustc
    let mut rustflags = config.rustflags.clone();
    rustflags.push("-C".to_string());
    rustflags.push(format!("link-arg=-T{}", linker.display()));
    rustflags.push(format!("--remap-path-prefix={}=src/", root.display()));

    let mut cargo_args = vec![
        "build",
        "--message-format=json-render-diagnostics",
        "--target",
        config.triple.as_str(),
    ];

    if matches!(profile, BuildProfile::Release) {
        cargo_args.push("--release");
    }

    let output = cargo_tool()?
        .current_dir(&dir)
        .env_remove("RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags.join("\x1f"))
        .args(&cargo_args)
        .stderr(Stdio::inherit())
        .output()
        .context("failed to run cargo")?;

    if !output.status.success() {
        bail!("cargo build failed: {}", output.status);
    }

    // 从 cargo 的 JSON 输出中收集所有二进制产物
    let mut binaries = Vec::new();

    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };

        if msg["reason"] != "compiler-artifact" {
            continue;
        }
        let is_bin = msg["target"]["kind"]
            .as_array()
            .map(|kinds| kinds.iter().any(|kind| kind == "bin"))
            .unwrap_or(false);

        if !is_bin {
            continue;
        }

        if let Some(executable) = msg["executable"].as_str() {
            binaries.push(PathBuf::from(executable));
        }
    }

    match binaries.len() {
        0 => bail!("no kernel binary produced (does the kernel workspace have a bin target yet?)"),
        1 => Ok(binaries.remove(0)),
        _ => bail!("multiple binaries produced, cannot choose: {binaries:?}"),
    }
}
