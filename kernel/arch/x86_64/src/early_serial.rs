use arch_api::{EarlySerial, EarlySerialKind, MmioSerial};

/// COM1 的端口基地址
const COM1_PORT: u16 = 0x3F8;

/// NS16550 常见输入时钟
pub const NS16550_CLOCK: u32 = 1_843_200;

/// x86_64 平台的早期串口描述
struct X86_64EarlySerial;

impl EarlySerial for X86_64EarlySerial {
    fn kind() -> EarlySerialKind {
        EarlySerialKind::Ns16550
    }

    fn mmio() -> Option<MmioSerial> {
        None
    }

    fn port() -> Option<u16> {
        Some(COM1_PORT)
    }
}

arch_api::serial_impl!(X86_64EarlySerial);
