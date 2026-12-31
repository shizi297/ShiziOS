//! 资源更新流程
//!
//! 更新在 staging 中完成下载、校验、完整解压和元数据写入
//! 成功后整体替换缓存目录

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::UpdateTarget;
use crate::cache::Cache;
use crate::download::{Download, HttpDownloader, UpdateOptions, sha256_file};
use crate::write::{self, StagedDir};

const LIMINE_RELEASE_URL: &str =
    "https://api.github.com/repos/Limine-Bootloader/Limine/releases/latest";
const OVMF_RELEASE_URL: &str =
    "https://api.github.com/repos/rust-osdev/ovmf-prebuilt/releases/latest";

/// GitHub release 中选中的资源版本
pub(crate) struct Release {
    /// release tag
    pub(crate) tag: String,

    /// 资产内容的 sha256
    pub(crate) sha256: String,

    /// 资产下载地址
    pub(crate) url: String,
}

/// 可缓存资源的更新策略
pub(crate) trait Resource {
    /// 返回缓存目录名称
    fn name(&self) -> &'static str;

    /// 查询当前 release 并选择资产
    fn resolve(&self, download: &dyn Download) -> Result<Release>;

    /// 将完整归档解压到指定目录
    fn extract(&self, archive: &Path, use_dir: &Path) -> Result<()>;

    /// 判断解压结果是否包含所需文件
    fn is_complete(&self, use_dir: &Path) -> bool;
}

/// Limine 资源
pub(crate) struct Limine;

impl Resource for Limine {
    fn name(&self) -> &'static str {
        "limine"
    }

    fn resolve(&self, download: &dyn Download) -> Result<Release> {
        let release = download.get_json(LIMINE_RELEASE_URL)?;
        let asset = find_asset(&release, |name| {
            name.starts_with("limine-binary") && name.ends_with(".zip")
        })
        .context("release has no limine-binary*.zip asset")?;
        release_from_asset(&release, asset)
    }

    fn extract(&self, archive: &Path, use_dir: &Path) -> Result<()> {
        extract_with_bsdtar(archive, use_dir)
    }

    fn is_complete(&self, use_dir: &Path) -> bool {
        let base = use_dir.join("limine-binary");
        base.join("limine-uefi-cd.bin").is_file() && base.join("BOOTX64.EFI").is_file()
    }
}

/// OVMF 资源
pub(crate) struct Ovmf;

impl Resource for Ovmf {
    fn name(&self) -> &'static str {
        "ovmf"
    }

    fn resolve(&self, download: &dyn Download) -> Result<Release> {
        let release = download.get_json(OVMF_RELEASE_URL)?;
        let asset = find_asset(&release, |name| name.ends_with("-bin.tar.xz"))
            .context("release has no *-bin.tar.xz asset")?;
        release_from_asset(&release, asset)
    }

    fn extract(&self, archive: &Path, use_dir: &Path) -> Result<()> {
        extract_with_bsdtar(archive, use_dir)
    }

    fn is_complete(&self, use_dir: &Path) -> bool {
        find_ovmf_file(use_dir, "x86_64", "code.fd").is_ok()
            && find_ovmf_file(use_dir, "x86_64", "vars.fd").is_ok()
    }
}

/// 更新一个或全部资源
pub(crate) fn update(
    root: &Path,
    target: Option<UpdateTarget>,
    options: UpdateOptions,
) -> Result<()> {
    let downloader = HttpDownloader::new(&options);

    match target {
        Some(UpdateTarget::Limine) => update_resource(root, &Limine, &downloader, &options),
        Some(UpdateTarget::Ovmf) => update_resource(root, &Ovmf, &downloader, &options),
        None => {
            let mut failed = false;

            if let Err(err) = update_resource(root, &Limine, &downloader, &options) {
                eprintln!("error: {err:#}");
                failed = true;
            }
            if let Err(err) = update_resource(root, &Ovmf, &downloader, &options) {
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

/// 更新单个资源并提交缓存
fn update_resource(
    root: &Path,
    resource: &dyn Resource,
    download: &dyn Download,
    options: &UpdateOptions,
) -> Result<()> {
    let name = resource.name();
    let cache = Cache::new(root).resource(name);

    println!("Updating {name}...");
    let release = resource.resolve(download)?;

    // 缓存命中只比较 tag 和必需文件，不重新计算归档哈希
    let cached = cache.tag().as_deref() == Some(release.tag.as_str())
        && cache.archive().is_file()
        && cache.use_dir().is_dir()
        && resource.is_complete(&cache.use_dir());

    println!("  Checking cache...");
    if cached && !options.force {
        println!("  Hit {name} {} (up to date)", release.tag);
        return Ok(());
    }

    println!("  Get {name} {}", release.tag);
    // 所有新文件先写入 staging 目录
    let stage = StagedDir::new(cache.dir())?;
    let archive = stage.path().join("archive");
    download.download(&release.url, &archive, name)?;

    println!("  Verifying {name}...");
    let actual = sha256_file(&archive)?;
    if actual != release.sha256 {
        bail!(
            "{name} checksum mismatch: expected {}, got {actual}",
            release.sha256
        );
    }

    println!("  Unpacking {name}...");
    let use_dir = stage.path().join("use");
    fs::create_dir_all(&use_dir).with_context(|| format!("create {}", use_dir.display()))?;
    resource.extract(&archive, &use_dir)?;

    // 元数据和归档一起提交
    write::string(&stage.path().join("tag"), &release.tag)?;
    write::string(&stage.path().join("sha256"), &release.sha256)?;
    stage.commit()?;
    println!("  Installed {name} -> {}", cache.dir().display());
    Ok(())
}

/// 从 release 和选中的资产构造版本信息
fn release_from_asset(release: &Value, asset: &Value) -> Result<Release> {
    let tag = release["tag_name"]
        .as_str()
        .context("release has no tag_name")?
        .to_string();
    let url = asset["browser_download_url"]
        .as_str()
        .context("asset has no browser_download_url")?
        .to_string();
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("asset has no sha256 digest")?
        .to_string();
    Ok(Release { tag, sha256, url })
}

/// 查找第一个满足条件的 release 资产
fn find_asset<'a>(release: &'a Value, predicate: impl Fn(&str) -> bool) -> Option<&'a Value> {
    release["assets"]
        .as_array()?
        .iter()
        .find(|asset| asset["name"].as_str().map(&predicate).unwrap_or(false))
}

/// 使用 bsdtar 将归档完整解压到目录
fn extract_with_bsdtar(archive: &Path, use_dir: &Path) -> Result<()> {
    // bsdtar 根据文件内容识别归档格式
    let status = bsdtar_tool()?
        .args(["--no-same-owner", "--no-same-permissions", "-xf"])
        .arg(archive)
        .arg("-C")
        .arg(use_dir)
        .status()
        .context("failed to run bsdtar")?;

    if !status.success() {
        bail!("bsdtar failed: {status}");
    }
    Ok(())
}

/// 构造 bsdtar 命令并登记依赖
fn bsdtar_tool() -> Result<Command> {
    prepare_bsdtar()?;
    let _ = bsdtar_current()?;
    cmd!(
        "update",
        "bsdtar",
        current = bsdtar_current,
        notes = [
            "Available since Windows 10 1803",
            "Available since macOS 10.4",
            "Those systems usually provide it as tar",
            "Linux package names vary",
            "Debian/Ubuntu use libarchive-tools",
        ],
    )
}

/// 返回当前使用的 bsdtar 命令名
fn bsdtar_current() -> Result<String> {
    if let Ok(output) = Command::new("tar").arg("--version").output() {
        let version = String::from_utf8_lossy(&output.stdout);
        if version.contains("bsdtar") {
            return Ok("tar".to_string());
        }
    }

    if Command::new("bsdtar")
        .arg("--version")
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
    {
        return Ok("bsdtar".to_string());
    }

    Ok("bsdtar".to_string())
}

/// 在 `tar` 是 bsdtar 时创建进程别名
fn prepare_bsdtar() -> Result<()> {
    // 只有 tar --version 输出包含 bsdtar 时才创建别名
    let tar_is_bsdtar = Command::new("tar")
        .arg("--version")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).contains("bsdtar"))
        .unwrap_or(false);
    if !tar_is_bsdtar {
        return Ok(());
    }

    let tar = find_program("tar").context("tar not found in PATH")?;
    let tools = crate::repo_root().join("build/tools");
    fs::create_dir_all(&tools).with_context(|| format!("create {}", tools.display()))?;
    let link = tools.join(if cfg!(windows) {
        "bsdtar.exe"
    } else {
        "bsdtar"
    });
    if link.exists() {
        fs::remove_file(&link).with_context(|| format!("remove {}", link.display()))?;
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(&tar, &link)
        .with_context(|| format!("create symlink {}", link.display()))?;
    #[cfg(not(unix))]
    fs::copy(&tar, &link).with_context(|| format!("create {}", link.display()))?;

    // 让后续 `Command::new("bsdtar")` 找到这个进程别名
    let mut paths = vec![tools];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let path = env::join_paths(paths).context("join PATH")?;

    // SAFETY: xtask 在准备进程别名时是单线程的
    unsafe {
        env::set_var("PATH", path);
    }
    Ok(())
}

/// 在 PATH 中查找程序
fn find_program(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        });
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 在解压目录中查找指定架构的 OVMF 文件
pub(crate) fn find_ovmf_file(dir: &Path, arch: &str, file_name: &str) -> Result<PathBuf> {
    let arch_dir = match arch {
        "x86_64" => "x64",
        other => bail!("OVMF boot is not supported for architecture {other}"),
    };
    let wanted = Path::new(arch_dir).join(file_name);
    let mut stack = vec![dir.to_path_buf()];

    // 递归查找以 `<arch_dir>/<file_name>` 结尾的文件
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)
            .with_context(|| format!("read directory {}", current.display()))?
        {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                stack.push(path);
            } else if path.ends_with(&wanted) {
                return Ok(path);
            }
        }
    }
    bail!(
        "{file_name} not found under {}; run `cargo xtask update ovmf` first",
        dir.display()
    )
}
