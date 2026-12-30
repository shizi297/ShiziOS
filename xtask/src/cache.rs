//! 缓存目录布局和句柄
//!
//! `build/cache` 只在这里构造路径
//! 资源缓存和构建缓存共用同一个底层目录结构

use std::fs;
use std::path::{Path, PathBuf};

/// 缓存根目录
pub(crate) struct Cache {
    /// `build/cache` 路径
    root: PathBuf,
}

impl Cache {
    /// 基于仓库根目录创建缓存访问对象
    pub(crate) fn new(repo_root: &Path) -> Self {
        Self {
            root: repo_root.join("build/cache"),
        }
    }

    /// 返回指定资源的缓存句柄
    pub(crate) fn resource(&self, name: &'static str) -> ResourceCache {
        ResourceCache {
            inner: CacheDir::new(name, &self.root),
        }
    }

    /// 返回指定构建产物的缓存句柄
    pub(crate) fn build(&self, name: &'static str) -> BuildCache {
        BuildCache {
            inner: CacheDir::new(name, &self.root),
        }
    }
}

/// 单个缓存条目的通用目录状态
struct CacheDir {
    /// 缓存条目名称
    #[allow(dead_code)]
    name: &'static str,

    /// 缓存条目目录
    dir: PathBuf,
}

impl CacheDir {
    /// 构造缓存条目目录
    fn new(name: &'static str, root: &Path) -> Self {
        Self {
            name,
            dir: root.join(name),
        }
    }

    /// 返回缓存条目名称
    #[allow(dead_code)]
    fn name(&self) -> &'static str {
        self.name
    }

    /// 返回缓存条目目录
    fn dir(&self) -> &Path {
        &self.dir
    }

    /// 返回缓存条目下的文件路径
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

/// 资源缓存句柄
pub(crate) struct ResourceCache {
    inner: CacheDir,
}

impl ResourceCache {
    /// 返回资源名称
    #[allow(dead_code)]
    pub(crate) fn name(&self) -> &'static str {
        self.inner.name()
    }

    /// 返回资源缓存根目录
    pub(crate) fn dir(&self) -> &Path {
        self.inner.dir()
    }

    /// 返回 tag 文件路径
    pub(crate) fn tag_path(&self) -> PathBuf {
        self.inner.file("tag")
    }

    /// 返回 sha256 文件路径
    #[allow(dead_code)]
    pub(crate) fn sha256_path(&self) -> PathBuf {
        self.inner.file("sha256")
    }

    /// 返回原始归档路径
    pub(crate) fn archive(&self) -> PathBuf {
        self.inner.file("archive")
    }

    /// 返回完整解压目录
    pub(crate) fn use_dir(&self) -> PathBuf {
        self.inner.file("use")
    }

    /// 读取缓存 tag
    pub(crate) fn tag(&self) -> Option<String> {
        read_metadata(&self.tag_path())
    }

    /// 读取缓存 sha256
    #[allow(dead_code)]
    pub(crate) fn sha256(&self) -> Option<String> {
        read_metadata(&self.sha256_path())
    }
}

/// 构建缓存句柄
pub(crate) struct BuildCache {
    inner: CacheDir,
}

impl BuildCache {
    /// 返回构建缓存名称
    #[allow(dead_code)]
    pub(crate) fn name(&self) -> &'static str {
        self.inner.name()
    }

    /// 返回构建缓存目录
    pub(crate) fn dir(&self) -> &Path {
        self.inner.dir()
    }
}

/// 读取缓存元数据并去除首尾空白
fn read_metadata(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_string())
}
