use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::deps::ToolScope;
use crate::download::{LimineFiles, hex_lower, sha256_file};

const CACHE_HEADER: &str = "ShiziOS xtask cache";
const CACHE_VERSION: &str = "versions 1";

pub(crate) fn xorriso_tool<M: ToolScope>() -> Command {
    cmd!("xorriso")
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

struct CacheData {
    kernel: String,
    limine: String,
    limine_conf: String,
}

fn read_cache(path: &Path) -> Option<CacheData> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();

    if lines.next()? != CACHE_HEADER || lines.next()? != CACHE_VERSION {
        return None;
    }

    let mut kernel = None;
    let mut limine = None;
    let mut limine_conf = None;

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

fn write_cache(path: &Path, data: &CacheData) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("cache.tmp");
    fs::write(
        &temp,
        format!(
            "{CACHE_HEADER}\n{CACHE_VERSION}\nkernel: {}\nlimine: {}\nlimine.conf: {}\n",
            data.kernel, data.limine, data.limine_conf
        ),
    )
    .with_context(|| format!("write {}", temp.display()))?;

    if path.exists() {
        fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
    }
    fs::rename(&temp, path).with_context(|| format!("rename {}", path.display()))?;
    Ok(())
}

pub(crate) fn build<M: ToolScope>(
    root: &Path,
    kernel: &Path,
    limine: &LimineFiles,
    force: bool,
) -> Result<PathBuf> {
    let conf = limine_conf_path();
    let kernel_hash = sha256_file(kernel)?;
    let limine_hash = hash_files(&[&limine.cd_bin, &limine.bootx64])?;
    let conf_hash = sha256_file(&conf)?;
    let cache_path = root.join("build/cache/build.cache");
    let iso = root.join("build/shizios.iso");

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
    fs::copy(&limine.cd_bin, image.join("boot/limine/limine-uefi-cd.bin"))
        .with_context(|| format!("copy {}", limine.cd_bin.display()))?;
    fs::copy(&limine.bootx64, image.join("EFI/BOOT/BOOTX64.EFI"))
        .with_context(|| format!("copy {}", limine.bootx64.display()))?;

    if iso.exists() {
        fs::remove_file(&iso).with_context(|| format!("remove {}", iso.display()))?;
    }
    let status = xorriso_tool::<M>()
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
