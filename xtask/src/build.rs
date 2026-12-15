use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::config::{ArchConfig, read_arch, read_arch_config};
use crate::deps::ToolScope;
use crate::download;
use crate::iso;
use crate::repo_root;

pub(crate) fn cargo_tool<M: ToolScope>() -> Command {
    cmd!("cargo")
}

pub(crate) fn register_make<M: ToolScope>() {
    let _ = cargo_tool::<M>();
    let _ = iso::xorriso_tool::<M>();
}

pub(crate) fn boot<M: ToolScope>(force: bool) -> Result<PathBuf> {
    let root = repo_root();
    let arch = read_arch(&root)?;
    let config = read_arch_config(&root, &arch)?;
    println!("target: {arch} ({})", config.triple);

    let kernel = build_kernel::<M>(&root, &config)?;
    println!("kernel: {}", kernel.display());

    let limine = download::limine_files(&root)?;
    iso::build::<M>(&root, &kernel, &limine, force)
}

pub(crate) fn build_kernel<M: ToolScope>(
    root: &Path,
    config: &ArchConfig,
) -> Result<PathBuf> {
    let dir = root.join("kernel");
    if !dir.exists() {
        bail!("kernel workspace not found: {}", dir.display());
    }

    let linker = root.join(&config.linker);
    if !linker.is_file() {
        bail!("linker script not found: {}", linker.display());
    }

    let mut rustflags = config.rustflags.clone();
    rustflags.push("-C".to_string());
    rustflags.push(format!("link-arg=-T{}", linker.display()));
    rustflags.push(format!("--remap-path-prefix={}=src/", root.display()));

    let output = cargo_tool::<M>()
        .current_dir(&dir)
        .env_remove("RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags.join("\x1f"))
        .args([
            "build",
            "--message-format=json-render-diagnostics",
            "--target",
            &config.triple,
        ])
        .stderr(Stdio::inherit())
        .output()
        .context("failed to run cargo")?;

    if !output.status.success() {
        bail!("cargo build failed: {}", output.status);
    }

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
