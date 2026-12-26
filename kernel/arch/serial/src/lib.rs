#![no_std]

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "x86_64")]
pub use x86_64::{NS16550_CLOCK, X86_64EarlySerial as Serial};

/// 早期串口控制器类型
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EarlySerialKind {
    Ns16550,
    Pl011,
    DwApb,
    RockchipFiq,
}

/// MMIO 访问的串口资源
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmioSerial {
    pub base: usize,
    pub width: usize,
}

/// 平台早期串口定位接口
///
/// 只描述资源，不负责初始化
pub trait EarlySerial {
    fn kind() -> EarlySerialKind;

    fn mmio() -> Option<MmioSerial>;

    fn port() -> Option<u16>;
}
