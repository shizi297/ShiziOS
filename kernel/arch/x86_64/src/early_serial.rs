use arch_api::{EarlySerial, EarlySerialKind, MmioSerial};

/// COM1 的端口基地址
pub const COM1_PORT: u16 = 0x3F8;

/// NS16550 常见输入时钟
pub const NS16550_CLOCK: u32 = 1_843_200;

/// x86_64 平台的早期串口描述
pub struct X86_64EarlySerial;

impl EarlySerial for X86_64EarlySerial {
    fn kind(&self) -> EarlySerialKind {
        EarlySerialKind::Ns16550
    }

    fn mmio(&self) -> Option<MmioSerial> {
        None
    }

    fn port(&self) -> Option<u16> {
        Some(COM1_PORT)
    }
}

pub static EARLY_SERIAL: X86_64EarlySerial = X86_64EarlySerial;
