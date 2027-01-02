//! 构建配置读取和更新

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::repo_root;
use crate::write;
use crate::{ConfigArgs, ConfigOther};

/// 内核构建 profile
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum BuildProfile {
    /// 调试构建
    Debug,

    /// 发布构建
    Release,
}

impl BuildProfile {
    /// 返回配置文件和命令行使用的名称
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }

    /// 解析构建 profile 名称
    fn parse(value: &str) -> Result<Self> {
        match value {
            "debug" => Ok(Self::Debug),
            "release" => Ok(Self::Release),
            _ => bail!("build profile must be debug or release"),
        }
    }
}

/// 单个目标架构的构建配置
pub(crate) struct ArchConfig {
    /// Rust 目标三元组
    pub(crate) triple: String,

    /// 链接脚本路径
    pub(crate) linker: PathBuf,

    /// 额外传给 rustc 的参数
    pub(crate) rustflags: Vec<String>,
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

/// 读取根目录配置中的内核构建 profile，默认使用 debug
pub(crate) fn read_profile(root: &Path) -> Result<BuildProfile> {
    let path = build_toml_path(root);
    let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let doc: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let Some(value) = doc.get("build").and_then(|build| build.get("profile")) else {
        return Ok(BuildProfile::Debug);
    };
    let value = value
        .as_str()
        .with_context(|| format!("{} [build].profile must be a string", path.display()))?;

    BuildProfile::parse(value)
        .with_context(|| format!("{} [build].profile is invalid", path.display()))
}

pub(crate) fn read_arch_config(
    root: &Path,
    arch: &str,
    profile: BuildProfile,
) -> Result<ArchConfig> {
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

    let base = doc
        .get("base")
        .and_then(|value| value.as_table())
        .with_context(|| format!("{} has no [base] table", path.display()))?;
    let triple = base
        .get("triple")
        .and_then(|value| value.as_str())
        .with_context(|| format!("{} has no [base].triple", path.display()))?
        .to_string();
    let linker = base
        .get("linker")
        .and_then(|value| value.as_str())
        .with_context(|| format!("{} has no [base].linker", path.display()))?
        .to_string();

    let read_rustflags = |section: &str| -> Result<Vec<String>> {
        doc.get(section)
            .and_then(|value| value.get("rustflags"))
            .and_then(|value| value.as_array())
            .with_context(|| format!("{} has no [{section}].rustflags", path.display()))?
            .iter()
            .map(|value| {
                value.as_str().map(str::to_string).with_context(|| {
                    format!("{} [{section}].rustflags has a non-string", path.display())
                })
            })
            .collect()
    };
    let mut rustflags = read_rustflags("base")?;
    rustflags.extend(read_rustflags(profile.as_str())?);

    Ok(ArchConfig {
        triple,
        linker: PathBuf::from(linker),
        rustflags,
    })
}

/// 读取根目录 qemu.toml 中指定架构和加速器的 QEMU 参数
pub(crate) fn read_qemu_args(root: &Path, arch: &str, accel: &str) -> Result<Vec<String>> {
    let path = root.join("qemu.toml");
    let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let doc: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let table = doc
        .get(arch)
        .and_then(|value| value.as_table())
        .with_context(|| format!("{} has no [{arch}] table", path.display()))?;
    let base = table
        .get("base")
        .and_then(|value| value.as_table())
        .with_context(|| format!("{} has no [{arch}.base] table", path.display()))?;
    let specific = table
        .get(accel)
        .and_then(|value| value.as_table())
        .with_context(|| format!("{} has no [{arch}.{accel}] table", path.display()))?;
    let mut merged = base.clone();

    for (key, value) in specific {
        merged.insert(key.clone(), value.clone());
    }

    let mut args = Vec::new();

    for (key, value) in &merged {
        let value = value
            .as_str()
            .with_context(|| format!("{} [{arch}].{key} must be a string", path.display()))?;
        args.push(format!("-{key}"));
        args.push(value.to_string());
    }

    Ok(args)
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
    let profile = args.profile;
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

    let selected_profile = profile.unwrap_or(read_profile(&root)?);

    read_arch_config(&root, &arch, selected_profile)?;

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
    let profile = match profile {
        Some(profile) => profile,
        None => old_string("build", "profile")
            .map(|value| BuildProfile::parse(&value))
            .transpose()?
            .unwrap_or(BuildProfile::Debug),
    };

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

    let profile_name = profile.as_str();

    write::string(
        &path,
        &format!(
            "[target]\narch = \"{arch}\"\n\n[build]\nprofile = \"{profile_name}\"\n\n[kmsg]\nslots = {slots}\npayload = {payload}\n\n[log]\nkaomoji = {kaomoji}\nflavor = {flavor}\nmaxlevel = \"{level}\"\n"
        ),
    )
    .with_context(|| format!("write {}", path.display()))?;

    println!("arch = {arch}");
    println!("profile = {profile_name}");
    println!("kmsg slots = {slots}");
    println!("kmsg payload = {payload}");
    println!("kmsg buffer = {total} bytes");
    println!("kaomoji = {kaomoji}");
    println!("flavor = {flavor}");
    println!("maxlevel = {level}");
    Ok(())
}
