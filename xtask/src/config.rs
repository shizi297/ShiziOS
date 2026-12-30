//! 构建配置读取和更新

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::repo_root;
use crate::write;
use crate::{ConfigArgs, ConfigOther};

/// 单个目标架构的构建配置
pub(crate) struct ArchConfig {
    /// Rust 目标三元组
    pub(crate) triple: String,

    /// 链接脚本路径
    pub(crate) linker: PathBuf,

    /// 额外传给 rustc 的参数
    pub(crate) rustflags: Vec<String>,

    /// QEMU 运行配置
    pub(crate) qemu: Option<QemuConfig>,
}

/// QEMU 运行配置
pub(crate) struct QemuConfig {
    /// QEMU 可执行文件模板
    pub(crate) binary: String,

    /// QEMU machine 类型
    pub(crate) machine: String,

    /// 可选的 CPU 型号
    pub(crate) cpu: Option<String>,

    /// 可选的 RTC 参数
    pub(crate) rtc: Option<String>,
}

pub(crate) fn build_toml_path(root: &Path) -> PathBuf {
    root.join("build.toml")
}

fn arch_config_path(root: &Path, arch: &str) -> PathBuf {
    root.join("kernel/arch").join(arch).join("build.toml")
}

fn available_archs(root: &Path) -> Vec<String> {
    let mut archs = Vec::new();
    let Ok(entries) = fs::read_dir(root.join("kernel/arch")) else {
        return archs;
    };

    for entry in entries.flatten() {
        if entry.path().join("build.toml").is_file() {
            if let Some(name) = entry.file_name().to_str() {
                archs.push(name.to_string());
            }
        }
    }
    archs.sort();
    archs
}

pub(crate) fn read_arch(root: &Path) -> Result<String> {
    let path = build_toml_path(root);
    let text = fs::read_to_string(&path).with_context(|| {
        format!(
            "read {}; run `xtask config --target <arch>`",
            path.display()
        )
    })?;
    let doc: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    doc.get("target")
        .and_then(|target| target.get("arch"))
        .and_then(|arch| arch.as_str())
        .map(str::to_string)
        .with_context(|| format!("{} has no [target].arch", path.display()))
}

pub(crate) fn read_arch_config(root: &Path, arch: &str) -> Result<ArchConfig> {
    let path = arch_config_path(root, arch);
    let text = fs::read_to_string(&path).with_context(|| {
        let available = available_archs(root);
        format!(
            "read {}; available archs: {}",
            path.display(),
            if available.is_empty() {
                "none".to_string()
            } else {
                available.join(", ")
            }
        )
    })?;
    let doc: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;

    let triple = doc
        .get("triple")
        .and_then(|value| value.as_str())
        .with_context(|| format!("{} has no triple", path.display()))?
        .to_string();
    let linker = doc
        .get("linker")
        .and_then(|value| value.as_str())
        .with_context(|| format!("{} has no linker", path.display()))?
        .to_string();
    let rustflags = doc
        .get("rustflags")
        .and_then(|value| value.as_array())
        .with_context(|| format!("{} has no rustflags", path.display()))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_string)
                .with_context(|| format!("{} has a non-string rustflag", path.display()))
        })
        .collect::<Result<Vec<_>>>()?;

    let qemu = doc
        .get("qemu")
        .map(|table| -> Result<QemuConfig> {
            let binary = table
                .get("binary")
                .and_then(|value| value.as_str())
                .with_context(|| format!("{} [qemu] has no binary", path.display()))?
                .to_string();
            let machine = table
                .get("machine")
                .and_then(|value| value.as_str())
                .with_context(|| format!("{} [qemu] has no machine", path.display()))?
                .to_string();
            let cpu = table
                .get("cpu")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let rtc = table
                .get("rtc")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(QemuConfig {
                binary,
                machine,
                cpu,
                rtc,
            })
        })
        .transpose()?;

    Ok(ArchConfig {
        triple,
        linker: PathBuf::from(linker),
        rustflags,
        qemu,
    })
}

/// 读取旧配置中的指定值
fn old_value<'a>(doc: &'a toml::Value, table: &str, key: &str) -> Option<&'a toml::Value> {
    doc.get(table).and_then(|value| value.get(key))
}

/// 读取旧配置并按 `--other` 策略更新 build.toml
pub(crate) fn run(args: ConfigArgs) -> Result<()> {
    let root = repo_root();
    let requested = args.target;
    let kmsg_slots = args.kmsg_slots;
    let kmsg_payload = args.kmsg_payload;
    let kaomoji = args.log_kaomoji;
    let flavor = args.log_flavor;
    let level = args.log_maxlevel.map(|level| level.as_str().to_string());
    let path = build_toml_path(&root);

    // 读取旧配置，供 --other=keep 和 target 回退使用
    let old_doc = fs::read_to_string(&path)
        .ok()
        .and_then(|text| toml::from_str::<toml::Value>(&text).ok());
    let keep = matches!(args.other, ConfigOther::Keep);

    // 显式 target 优先，否则读取旧配置中的架构
    let arch = match requested {
        Some(arch) => arch,
        None => old_doc
            .as_ref()
            .and_then(|doc| old_value(doc, "target", "arch"))
            .and_then(|arch| arch.as_str())
            .map(str::to_string)
            .with_context(|| {
                let available = available_archs(&root);
                format!(
                    "no architecture selected; pass --target <arch>; available: {}",
                    if available.is_empty() {
                        "none".to_string()
                    } else {
                        available.join(", ")
                    }
                )
            })?,
    };

    read_arch_config(&root, &arch)?;

    // keep 模式按字段读取旧值，default 模式返回空值
    let old_usize = |table: &str, key: &str| -> Option<usize> {
        if !keep {
            return None;
        }
        old_doc
            .as_ref()
            .and_then(|doc| old_value(doc, table, key))
            .and_then(|value| value.as_integer())
            .and_then(|value| usize::try_from(value).ok())
    };
    let old_bool = |table: &str, key: &str| -> Option<bool> {
        if !keep {
            return None;
        }
        old_doc
            .as_ref()
            .and_then(|doc| old_value(doc, table, key))
            .and_then(|value| value.as_bool())
    };
    let old_string = |table: &str, key: &str| -> Option<String> {
        if !keep {
            return None;
        }
        old_doc
            .as_ref()
            .and_then(|doc| old_value(doc, table, key))
            .and_then(|value| value.as_str())
            .map(str::to_string)
    };

    // 显式参数优先，其次是旧配置，最后是默认值
    let slots = kmsg_slots
        .or_else(|| old_usize("kmsg", "slots"))
        .unwrap_or(256);
    let payload = kmsg_payload
        .or_else(|| old_usize("kmsg", "payload"))
        .unwrap_or(1024);
    let kaomoji = kaomoji
        .or_else(|| old_bool("log", "kaomoji"))
        .unwrap_or(true);
    let flavor = flavor.or_else(|| old_bool("log", "flavor")).unwrap_or(true);
    let level = level
        .or_else(|| old_string("log", "maxlevel"))
        .unwrap_or_else(|| "info".to_string());

    if !matches!(
        level.as_str(),
        "error" | "warn" | "info" | "debug" | "trace"
    ) {
        bail!("level must be error, warn, info, debug, or trace");
    }

    if slots == 0 || !slots.is_power_of_two() {
        bail!("kmsg slots must be a nonzero power of two");
    }
    let total = slots
        .checked_mul(32 + payload)
        .context("kmsg buffer size overflow")?;

    if payload == 0 {
        bail!("kmsg payload must be nonzero");
    }

    write::string(
        &path,
        &format!(
            "[target]\narch = \"{arch}\"\n\n[kmsg]\nslots = {slots}\npayload = {payload}\n\n[log]\nkaomoji = {kaomoji}\nflavor = {flavor}\nmaxlevel = \"{level}\"\n"
        ),
    )
    .with_context(|| format!("write {}", path.display()))?;

    println!("arch = {arch}");
    println!("kmsg slots = {slots}");
    println!("kmsg payload = {payload}");
    println!("kmsg buffer = {total} bytes");
    println!("kaomoji = {kaomoji}");
    println!("flavor = {flavor}");
    println!("maxlevel = {level}");
    Ok(())
}
