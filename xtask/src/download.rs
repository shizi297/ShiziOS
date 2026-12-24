use std::fs;
use std::io::{self, Cursor, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ovmf_prebuilt::Source;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::UpdateTarget;

const LIMINE_RELEASE_URL: &str =
    "https://api.github.com/repos/Limine-Bootloader/Limine/releases/latest";
const LIMINE_USER_AGENT: &str = "shizios-xtask";
const OVMF_RELEASE_BASE: &str = "https://github.com/rust-osdev/ovmf-prebuilt/releases/download";

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut out = String::with_capacity(bytes.len() * 2);

    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }

    out
}

#[derive(Clone)]
pub(crate) struct UpdateOptions {
    pub(crate) proxy: Option<String>,
    pub(crate) timeout: Duration,
    pub(crate) force: bool,
}

struct Progress {
    label: String,
    total: Option<u64>,
    done: u64,
    enabled: bool,
    last_percent: u64,
}

impl Progress {
    fn new(label: &str, total: Option<u64>) -> Self {
        Self {
            label: label.to_string(),
            total,
            done: 0,
            enabled: io::stderr().is_terminal(),
            last_percent: 0,
        }
    }

    fn advance(&mut self, bytes: u64) {
        self.done += bytes;

        if !self.enabled {
            return;
        }
        let percent = self
            .total
            .map(|total| self.done.saturating_mul(100) / total.max(1))
            .unwrap_or(0);

        if percent != self.last_percent || self.total.is_none() {
            self.last_percent = percent;

            match self.total {
                Some(total) => eprint!(
                    "\r  {} [{}] {:.1}/{} MiB",
                    self.label,
                    "#".repeat((percent / 5) as usize),
                    self.done as f64 / (1024.0 * 1024.0),
                    format_size(total)
                ),
                None => eprint!(
                    "\r  {} {:.1} MiB",
                    self.label,
                    self.done as f64 / (1024.0 * 1024.0)
                ),
            }
            let _ = io::stderr().flush();
        }
    }

    fn finish(&self) {
        if self.enabled {
            eprintln!();
        }
    }
}

fn format_size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);

    if mib >= 1.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{} KiB", (bytes + 1023) / 1024)
    }
}

struct Downloader {
    client: ureq::Agent,
    proxy: Option<String>,
}

pub(crate) struct LimineFiles {
    pub(crate) cd_bin: PathBuf,
    pub(crate) bootx64: PathBuf,
}

impl Downloader {
    fn new(options: &UpdateOptions) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(LIMINE_USER_AGENT)
            .timeout_global(Some(options.timeout))
            .build();
        let client = ureq::Agent::new_with_config(config);
        Self {
            client,
            proxy: options.proxy.clone(),
        }
    }

    fn get_json(&self, url: &str) -> Result<Value> {
        let mut response = self
            .client
            .get(url)
            .call()
            .with_context(|| format!("GitHub API request failed: {url}"))?;
        let body = response
            .body_mut()
            .read_to_string()
            .context("GitHub API response could not be read")?;
        serde_json::from_str(&body).context("GitHub API returned invalid JSON")
    }

    fn download(&self, url: &str, dest: &Path, label: &str) -> Result<()> {
        let url = match &self.proxy {
            Some(proxy) => format!("{}/{}", proxy.trim_end_matches('/'), url),
            None => url.to_string(),
        };
        let response = self
            .client
            .get(&url)
            .call()
            .with_context(|| format!("download failed: {url}"))?;
        let total = response
            .headers()
            .get("Content-Length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        let mut reader = response.into_body().into_reader();
        let partial = dest.with_extension("part");
        let mut file =
            fs::File::create(&partial).with_context(|| format!("create {}", partial.display()))?;
        let mut progress = Progress::new(label, total);
        let mut buffer = [0u8; 64 * 1024];
        let download_result = (|| -> Result<()> {
            loop {
                let read = reader.read(&mut buffer)?;

                if read == 0 {
                    break;
                }
                file.write_all(&buffer[..read])?;
                progress.advance(read as u64);
            }
            file.flush()?;
            Ok(())
        })();
        progress.finish();

        if let Err(err) = download_result {
            let _ = fs::remove_file(&partial);

            return Err(err);
        }
        fs::rename(&partial, dest)
            .with_context(|| format!("rename {} to {}", partial.display(), dest.display()))?;
        Ok(())
    }
}

pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let read = file.read(&mut buffer)?;

        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn cache_path(root: &Path, name: &str) -> PathBuf {
    root.join("build/cache").join(name)
}

pub(crate) fn update(
    root: &Path,
    target: Option<UpdateTarget>,
    options: UpdateOptions,
) -> Result<()> {
    match target {
        Some(UpdateTarget::Limine) => update_limine(root, &options),
        Some(UpdateTarget::Ovmf) => update_ovmf(root, &options),
        None => {
            let mut failed = false;

            if let Err(err) = update_limine(root, &options) {
                eprintln!("error: {err:#}");
                failed = true;
            }

            if let Err(err) = update_ovmf(root, &options) {
                eprintln!("error: {err:#}");
                failed = true;
            }

            if failed {
                bail!("some resources failed to update");
            }
            Ok(())
        }
    }
}

fn update_limine(root: &Path, options: &UpdateOptions) -> Result<()> {
    println!("Updating limine...");
    let downloader = Downloader::new(options);
    let release = downloader.get_json(LIMINE_RELEASE_URL)?;
    let tag = release["tag_name"]
        .as_str()
        .context("release has no tag_name")?
        .to_string();
    let asset = release["assets"]
        .as_array()
        .context("release has no assets")?
        .iter()
        .find(|asset| {
            asset["name"]
                .as_str()
                .map(|name| name.starts_with("limine-binary") && name.ends_with(".zip"))
                .unwrap_or(false)
        })
        .context("release has no limine-binary*.zip asset")?;
    let url = asset["browser_download_url"]
        .as_str()
        .context("asset has no browser_download_url")?
        .to_string();
    let digest = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("asset has no sha256 digest")?
        .to_string();

    let cache = cache_path(root, "limine");
    fs::create_dir_all(&cache)?;
    let tag_path = cache.join("tag");
    let sha_path = cache.join("sha256");
    let zip_path = cache.join("limine-binary.zip");
    let cd_bin = cache.join("limine-uefi-cd.bin");
    let bootx64 = cache.join("BOOTX64.EFI");
    let cached = fs::read_to_string(&tag_path)
        .ok()
        .is_some_and(|cached_tag| cached_tag.trim() == tag)
        && fs::read_to_string(&sha_path)
            .ok()
            .is_some_and(|cached_sha| cached_sha.trim() == digest)
        && cd_bin.is_file()
        && bootx64.is_file();

    println!("  Checking cache...");

    if cached && !options.force {
        println!("  Hit limine {tag} (up to date)");

        return Ok(());
    }

    println!("  Get limine {tag}");
    let zip_tmp = cache.join("limine-binary.zip.new");
    let cd_tmp = cache.join("limine-uefi-cd.bin.new");
    let bootx64_tmp = cache.join("BOOTX64.EFI.new");
    let _ = fs::remove_file(&zip_tmp);
    let _ = fs::remove_file(&cd_tmp);
    let _ = fs::remove_file(&bootx64_tmp);
    downloader.download(&url, &zip_tmp, "limine")?;

    println!("  Verifying limine...");
    let actual = sha256_file(&zip_tmp)?;

    if actual != digest {
        let _ = fs::remove_file(&zip_tmp);
        bail!("limine checksum mismatch: expected {digest}, got {actual}");
    }

    println!("  Unpacking limine...");
    extract_zip_member(&zip_tmp, "limine-uefi-cd.bin", &cd_tmp)?;
    extract_zip_member(&zip_tmp, "BOOTX64.EFI", &bootx64_tmp)?;
    fs::rename(&zip_tmp, &zip_path).with_context(|| format!("rename {}", zip_path.display()))?;
    fs::rename(&cd_tmp, &cd_bin).with_context(|| format!("rename {}", cd_bin.display()))?;
    fs::rename(&bootx64_tmp, &bootx64).with_context(|| format!("rename {}", bootx64.display()))?;
    fs::write(&tag_path, &tag)?;
    fs::write(&sha_path, &digest)?;
    println!("  Installed limine -> {}", cache.display());
    Ok(())
}

fn extract_zip_member(zip_path: &Path, wanted: &str, dest: &Path) -> Result<()> {
    let file = fs::File::open(zip_path).with_context(|| format!("open {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("invalid Limine zip archive")?;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;

        if entry.name()?.ends_with(wanted) {
            let mut out =
                fs::File::create(dest).with_context(|| format!("create {}", dest.display()))?;
            io::copy(&mut entry, &mut out)?;

            return Ok(());
        }
    }
    bail!("{wanted} not found in {}", zip_path.display())
}

fn update_ovmf(root: &Path, options: &UpdateOptions) -> Result<()> {
    println!("Updating ovmf...");
    let source = Source::LATEST;
    let cache = cache_path(root, "ovmf");
    let sha_path = cache.join("sha256");
    let code = cache.join("x64").join("code.fd");
    let vars = cache.join("x64").join("vars.fd");
    let cached = fs::read_to_string(&sha_path)
        .ok()
        .is_some_and(|cached_sha| cached_sha.trim() == source.sha256)
        && code.is_file()
        && vars.is_file();

    println!("  Checking cache...");

    if cached && !options.force {
        println!("  Hit ovmf {} (up to date)", source.tag);

        return Ok(());
    }

    let downloader = Downloader::new(options);
    let url = format!("{OVMF_RELEASE_BASE}/{0}/{0}-bin.tar.xz", source.tag);
    println!("  Get ovmf {}", source.tag);
    let archive = cache_path(root, "ovmf.tar.xz.new");
    let _ = fs::remove_file(&archive);
    fs::create_dir_all(root.join("build/cache"))?;
    downloader.download(&url, &archive, "ovmf")?;

    println!("  Verifying ovmf...");
    let actual = sha256_file(&archive)?;

    if actual != source.sha256 {
        let _ = fs::remove_file(&archive);
        bail!(
            "ovmf checksum mismatch: expected {}, got {actual}",
            source.sha256
        );
    }

    println!("  Unpacking ovmf...");
    let temp_dir = cache_path(root, "ovmf.tmp");
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir)?;
    extract_tar_xz(&archive, &temp_dir)?;

    if !temp_dir.join("x64").join("code.fd").is_file()
        || !temp_dir.join("x64").join("vars.fd").is_file()
    {
        let _ = fs::remove_dir_all(&temp_dir);
        let _ = fs::remove_file(&archive);
        bail!("ovmf archive does not contain x64/code.fd and x64/vars.fd");
    }

    if cache.exists() {
        fs::remove_dir_all(&cache)?;
    }
    fs::rename(&temp_dir, &cache)?;
    fs::write(cache.join("sha256"), source.sha256)?;
    let _ = fs::remove_file(&archive);
    println!("  Installed ovmf -> {}", cache.display());
    Ok(())
}

fn extract_tar_xz(archive: &Path, dest: &Path) -> Result<()> {
    let data = fs::read(archive).with_context(|| format!("read {}", archive.display()))?;
    let mut decompressed = Vec::new();
    lzma_rs::xz_decompress(&mut Cursor::new(data), &mut decompressed)
        .context("decompress OVMF archive")?;
    let mut archive = tar::Archive::new(Cursor::new(decompressed));

    for entry in archive.entries().context("read OVMF tar entries")? {
        let mut entry = entry.context("read OVMF tar entry")?;
        let entry_path = entry.path().context("read OVMF entry path")?.into_owned();
        let relative: PathBuf = entry_path.components().skip(1).collect();

        if relative.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(relative);

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        entry
            .unpack(&target)
            .with_context(|| format!("unpack {}", target.display()))?;
    }
    Ok(())
}

fn extract_zip_atomic(zip_path: &Path, wanted: &str, dest: &Path) -> Result<()> {
    let tmp = dest.with_extension("new");
    extract_zip_member(zip_path, wanted, &tmp)?;
    fs::rename(&tmp, dest).with_context(|| format!("rename {}", dest.display()))?;
    Ok(())
}

pub(crate) fn limine_files(root: &Path) -> Result<LimineFiles> {
    let cache = cache_path(root, "limine");
    let cd_bin = cache.join("limine-uefi-cd.bin");
    let bootx64 = cache.join("BOOTX64.EFI");
    let zip = cache.join("limine-binary.zip");

    if (!cd_bin.is_file() || !bootx64.is_file()) && zip.is_file() {
        if !cd_bin.is_file() {
            extract_zip_atomic(&zip, "limine-uefi-cd.bin", &cd_bin)?;
        }

        if !bootx64.is_file() {
            extract_zip_atomic(&zip, "BOOTX64.EFI", &bootx64)?;
        }
    }

    if !cd_bin.is_file() || !bootx64.is_file() {
        bail!("Limine cache missing; run `cargo xtask update limine` first");
    }
    Ok(LimineFiles { cd_bin, bootx64 })
}

pub(crate) fn ovmf_files(root: &Path) -> Result<(PathBuf, PathBuf)> {
    let cache = cache_path(root, "ovmf");
    let code = cache.join("x64").join("code.fd");
    let vars = cache.join("x64").join("vars.fd");

    if !code.is_file() || !vars.is_file() {
        bail!("OVMF cache missing; run `cargo xtask update ovmf` first");
    }
    Ok((code, vars))
}
