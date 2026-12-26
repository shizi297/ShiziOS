#![no_std]

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "x86_64")]
pub use x86_64::init;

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

/// arch 初始化后返回的 CPU 摘要
#[derive(Clone, Copy, Debug)]
pub struct CpuSummary {
    pub arch: &'static str,
    pub hypervisor: Option<HypervisorKind>,
    pub kvm: bool,
    pub smep: bool,
    pub smap: bool,
}
