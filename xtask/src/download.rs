//! 网络下载、进度显示和 sha256 计算

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::write::AtomicFile;

const USER_AGENT: &str = "shizios-xtask";

/// 将字节转换为小写十六进制文本
pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut out = String::with_capacity(bytes.len() * 2);

    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }

    out
}

/// 资源更新选项
#[derive(Clone)]
pub(crate) struct UpdateOptions {
    /// 可选的下载代理
    pub(crate) proxy: Option<String>,

    /// 网络全局超时
    pub(crate) timeout: Duration,

    /// 是否强制更新
    pub(crate) force: bool,
}

/// 资源更新使用的下载接口
pub(crate) trait Download {
    /// 请求并解析 JSON
    fn get_json(&self, url: &str) -> Result<Value>;

    /// 将 URL 内容下载到目标路径
    fn download(&self, url: &str, dest: &Path, label: &str) -> Result<()>;
}

/// 下载进度显示状态
struct Progress {
    /// 进度标签
    label: String,

    /// 已知的总字节数
    total: Option<u64>,

    /// 已下载字节数
    done: u64,

    /// 是否启用终端进度输出
    enabled: bool,

    /// 上次输出的百分比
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

            // 根据是否有总长度选择两种进度格式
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

/// 格式化字节数
fn format_size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);

    if mib >= 1.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{} KiB", (bytes + 1023) / 1024)
    }
}

/// 基于 ureq 的 HTTP 下载实现
pub(crate) struct HttpDownloader {
    /// ureq 客户端
    client: ureq::Agent,

    /// 下载代理
    proxy: Option<String>,
}

impl HttpDownloader {
    /// 创建使用 ring TLS provider 的下载器
    #[allow(deprecated)]
    pub(crate) fn new(options: &UpdateOptions) -> Self {
        // TLS provider 只配置在这个 Agent 上
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(options.timeout))
            .tls_config(tls)
            .build();
        let client = ureq::Agent::new_with_config(config);

        Self {
            client,
            proxy: options.proxy.clone(),
        }
    }
}

impl Download for HttpDownloader {
    fn get_json(&self, url: &str) -> Result<Value> {
        // 请求 GitHub API 并读取完整响应体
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
        // 可选代理会在请求前拼接目标地址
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

        // 下载内容写入临时文件，成功后提交到目标路径
        let mut file = AtomicFile::create(dest)?;
        let mut progress = Progress::new(label, total);
        let mut buffer = [0u8; 64 * 1024];

        loop {
            let read = reader.read(&mut buffer)?;

            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            progress.advance(read as u64);
        }

        progress.finish();
        file.commit()?;
        Ok(())
    }
}

/// 计算文件的 sha256
pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    // 分块读取文件并更新摘要
    loop {
        let read = file.read(&mut buffer)?;

        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(hex_lower(&hasher.finalize()))
}
