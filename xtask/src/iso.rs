//! ISO 构建和构建缓存

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::cache::Cache;
use crate::download::{hex_lower, sha256_file};
use crate::write;

/// ISO 构建缓存的头部
const CACHE_HEADER: &str = "ShiziOS xtask cache";

/// ISO 构建缓存的格式版本
const CACHE_VERSION: &str = "versions 1";

/// 构造 xorriso 命令并登记依赖
pub(crate) fn xorriso_tool() -> Result<Command> {
    cmd!("make", "xorriso")
}

fn limine_conf_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("limine.conf")
}

fn hash_files(paths: &[&Path]) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    for path in paths {
        let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;

        loop {
            let read = file.read(&mut buffer)?;

            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
    }
    Ok(hex_lower(&hasher.finalize()))
}

/// ISO 构建缓存的输入哈希
struct CacheData {
    /// 内核文件哈希
    kernel: String,

    /// Limine 文件哈希
    limine: String,

    /// limine.conf 哈希
    limine_conf: String,
}

/// 读取 ISO 构建缓存
fn read_cache(path: &Path) -> Option<CacheData> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();

    // 头部或版本不匹配时视为没有缓存
    if lines.next()? != CACHE_HEADER || lines.next()? != CACHE_VERSION {
        return None;
    }

    let mut kernel = None;
    let mut limine = None;
    let mut limine_conf = None;

    // 按行解析缓存的输入哈希
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().to_string();

        match key.trim() {
            "kernel" => kernel = Some(value),
            "limine" => limine = Some(value),
            "limine.conf" => limine_conf = Some(value),
            _ => {}
        }
    }
    Some(CacheData {
        kernel: kernel?,
        limine: limine?,
        limine_conf: limine_conf?,
    })
}

/// 写入 ISO 构建缓存
fn write_cache(path: &Path, data: &CacheData) -> Result<()> {
    write::string(
        path,
        &format!(
            "{CACHE_HEADER}\n{CACHE_VERSION}\nkernel: {}\nlimine: {}\nlimine.conf: {}\n",
            data.kernel, data.limine, data.limine_conf
        ),
    )
    .with_context(|| format!("write {}", path.display()))
}

/// 构建或复用启动 ISO
pub(crate) fn build(
    root: &Path,
    kernel: &Path,
    cd_bin: &Path,
    bootx64: &Path,
    force: bool,
) -> Result<PathBuf> {
    let conf = limine_conf_path();
    let kernel_hash = sha256_file(kernel)?;
    let limine_hash = hash_files(&[cd_bin, bootx64])?;
    let conf_hash = sha256_file(&conf)?;
    let cache = Cache::new(root).build("iso");
    let cache_path = cache.dir().join("build.cache");
    let iso = root.join("build/shizios.iso");

    // 输入哈希和现有 ISO 都匹配时跳过重建
    if !force {
        if let Some(cache) = read_cache(&cache_path) {
            if cache.kernel == kernel_hash
                && cache.limine == limine_hash
                && cache.limine_conf == conf_hash
                && iso.is_file()
            {
                println!("iso: {} (cached)", iso.display());

                return Ok(iso);
            }
        }
    }

    let image = root.join("build/image");

    // 重建镜像目录，并从缓存复制启动文件
    if image.exists() {
        fs::remove_dir_all(&image).with_context(|| format!("remove {}", image.display()))?;
    }
    fs::create_dir_all(image.join("boot/limine"))?;
    fs::create_dir_all(image.join("EFI/BOOT"))?;
    fs::create_dir_all(image.join("shizios"))?;

    fs::copy(&conf, image.join("limine.conf"))
        .with_context(|| format!("copy {}", conf.display()))?;
    fs::copy(kernel, image.join("shizios/kernel.elf"))
        .with_context(|| format!("copy {}", kernel.display()))?;
    fs::copy(cd_bin, image.join("boot/limine/limine-uefi-cd.bin"))
        .with_context(|| format!("copy {}", cd_bin.display()))?;
    fs::copy(bootx64, image.join("EFI/BOOT/BOOTX64.EFI"))
        .with_context(|| format!("copy {}", bootx64.display()))?;

    // 生成 ISO 后再写入新的缓存
    if iso.exists() {
        fs::remove_file(&iso).with_context(|| format!("remove {}", iso.display()))?;
    }
    let status = xorriso_tool()?
        .args([
            "-as",
            "mkisofs",
            "-e",
            "boot/limine/limine-uefi-cd.bin",
            "-no-emul-boot",
        ])
        .arg(&image)
        .arg("-o")
        .arg(&iso)
        .status()
        .context("failed to run xorriso (is it installed?)")?;

    if !status.success() {
        bail!("xorriso failed: {status}");
    }

    write_cache(
        &cache_path,
        &CacheData {
            kernel: kernel_hash,
            limine: limine_hash,
            limine_conf: conf_hash,
        },
    )?;

    let size = fs::metadata(&iso)?.len();
    println!("iso: {} ({} bytes)", iso.display(), size);
    Ok(iso)
}
