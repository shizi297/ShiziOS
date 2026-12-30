//! 原子文件和目录写入辅助
//!
//! 单文件先写入临时文件，提交时替换目标文件
//! 目录先写入 staging 目录，提交时替换整个目标目录

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// 在目标路径后追加固定后缀
fn temp_path(target: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = target.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 单个文件的原子写入状态
pub(crate) struct AtomicFile {
    /// 最终目标路径
    target: PathBuf,

    /// 提交前使用的临时文件
    temp: PathBuf,

    /// 当前打开的文件句柄
    file: Option<File>,

    /// 是否已经成功提交
    committed: bool,
}

impl AtomicFile {
    /// 创建临时文件并准备写入目标路径
    pub(crate) fn create(target: &Path) -> Result<Self> {
        // 目标所在目录必须存在，临时文件也放在同一目录
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create directory {}", parent.display()))?;
        }

        // 临时文件使用固定后缀，提交前不会触碰目标路径
        let temp = temp_path(target, ".tmp");
        let file = File::create(&temp).with_context(|| format!("create {}", temp.display()))?;

        Ok(Self {
            target: target.to_owned(),
            temp,
            file: Some(file),
            committed: false,
        })
    }

    /// 返回当前打开的文件句柄
    pub(crate) fn file(&mut self) -> &mut File {
        self.file.as_mut().expect("atomic file is open")
    }

    /// 向临时文件写入一段数据
    pub(crate) fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        self.file()
            .write_all(bytes)
            .with_context(|| format!("write {}", self.temp.display()))
    }

    /// 刷新并同步临时文件后替换目标文件
    pub(crate) fn commit(mut self) -> Result<()> {
        // 先关闭文件并确保数据已经落盘
        let mut file = self.file.take().expect("atomic file is open");
        file.flush()
            .with_context(|| format!("flush {}", self.temp.display()))?;
        file.sync_all()
            .with_context(|| format!("sync {}", self.temp.display()))?;
        drop(file);

        // 用临时文件替换目标，不先删除旧文件
        fs::rename(&self.temp, &self.target).with_context(|| {
            format!(
                "rename {} to {}",
                self.temp.display(),
                self.target.display()
            )
        })?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for AtomicFile {
    fn drop(&mut self) {
        // 未提交的文件留在临时路径，直接清理
        if self.committed {
            return;
        }
        self.file.take();
        let _ = fs::remove_file(&self.temp);
    }
}

/// 目录整体替换的 staging 状态
pub(crate) struct StagedDir {
    /// 最终目标目录
    target: PathBuf,

    /// 提交前使用的 staging 目录
    temp: PathBuf,

    /// 提交期间保存旧目录的备份路径
    backup: PathBuf,

    /// 是否已经成功提交
    committed: bool,
}

impl StagedDir {
    /// 创建 staging 目录
    pub(crate) fn new(target: &Path) -> Result<Self> {
        // staging 目录和备份目录都放在目标父目录下
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create directory {}", parent.display()))?;
        }

        let temp = temp_path(target, ".tmp");
        let backup = temp_path(target, ".old");

        // 清理上次中断留下的 staging 目录
        if temp.exists() {
            fs::remove_dir_all(&temp).with_context(|| format!("remove {}", temp.display()))?;
        }
        fs::create_dir_all(&temp).with_context(|| format!("create {}", temp.display()))?;

        Ok(Self {
            target: target.to_owned(),
            temp,
            backup,
            committed: false,
        })
    }

    /// 返回 staging 目录路径
    pub(crate) fn path(&self) -> &Path {
        &self.temp
    }

    /// 备份旧目录后换入 staging 目录
    pub(crate) fn commit(mut self) -> Result<()> {
        // 先把旧目录移到备份路径
        if self.target.exists() {
            if self.backup.exists() {
                fs::remove_dir_all(&self.backup)
                    .with_context(|| format!("remove {}", self.backup.display()))?;
            }
            fs::rename(&self.target, &self.backup).with_context(|| {
                format!(
                    "rename {} to {}",
                    self.target.display(),
                    self.backup.display()
                )
            })?;
        }

        // 换入新目录，失败时恢复旧目录
        if let Err(err) = fs::rename(&self.temp, &self.target) {
            if self.backup.exists() {
                let _ = fs::rename(&self.backup, &self.target);
            }
            return Err(err).with_context(|| {
                format!(
                    "rename {} to {}",
                    self.temp.display(),
                    self.target.display()
                )
            });
        }
        self.committed = true;

        // 新目录生效后再删除备份
        if self.backup.exists() {
            fs::remove_dir_all(&self.backup)
                .with_context(|| format!("remove {}", self.backup.display()))?;
        }
        Ok(())
    }
}

impl Drop for StagedDir {
    fn drop(&mut self) {
        // 未提交时清理 staging，必要时恢复旧目录
        if self.committed {
            return;
        }
        let _ = fs::remove_dir_all(&self.temp);
        if self.backup.exists() && !self.target.exists() {
            let _ = fs::rename(&self.backup, &self.target);
        }
    }
}

/// 原子写入完整字节内容
pub(crate) fn bytes(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = AtomicFile::create(path)?;
    file.write_all(data)?;
    file.commit()
}

/// 原子写入完整字符串内容
pub(crate) fn string(path: &Path, data: &str) -> Result<()> {
    bytes(path, data.as_bytes())
}
