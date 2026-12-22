#![no_std]

mod address;
mod fault;
pub mod irq;
pub mod smp_irq;

pub use address::{PhysAddr, VirtAddr};
pub use fault::{AddressFault, AddressFaultHandler};
pub use irq::{Irq, IrqSave};
pub use smp_irq::{CpuId, Smp, SmpIrq, SmpIrqMessage, SmpIrqTarget};

/// CPU 虚拟化环境
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HypervisorKind {
    Xen,
    Vmware,
    HyperV,
    Kvm,
    Qemu,
    Bhyve,
    Qnx,
    Acrn,
    Other,
}

/// arch 初始化后返回的 CPU 摘要
impl core::fmt::Display for HypervisorKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let name = match self {
            Self::Xen => "Xen",
            Self::Vmware => "VMware",
            Self::HyperV => "Hyper-V",
            Self::Kvm => "KVM",
            Self::Qemu => "QEMU",
            Self::Bhyve => "bhyve",
            Self::Qnx => "QNX",
            Self::Acrn => "ACRN",
            Self::Other => "unknown",
        };
        f.write_str(name)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CpuSummary {
    pub arch: &'static str,
    pub hypervisor: Option<HypervisorKind>,
    pub kvm: bool,
}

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

// 平台早期串口定位接口
//
// 只描述资源，不负责初始化
unitrait::unitrait! {
    #[symbol_prefix = "_shizios_arch_serial"]
    pub trait EarlySerial {
        fn kind() -> EarlySerialKind;

        fn mmio() -> Option<MmioSerial>;

        fn port() -> Option<u16>;
    }

    pub struct Serial;
    macro serial_impl(path = $crate);
}
