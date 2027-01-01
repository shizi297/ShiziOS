#![no_std]

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "x86_64")]
pub use x86_64::X86_64SmpIrq as Smp;

/// 内核逻辑 CPU 编号
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CpuId(pub u32);

/// IPI 目标
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmpIrqTarget {
    Cpu(CpuId),
    All,
    AllExceptSelf,
    Self_,
}

/// IPI 语义
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmpIrqMessage {
    Reschedule,
    TlbShootdown,
    Stop,
    FunctionCall,
}

/// 跨 CPU 中断发送接口
pub trait SmpIrq {
    /// 发送 IPI
    ///
    /// 没有实际发送时返回 None
    fn send_irq(target: SmpIrqTarget, message: SmpIrqMessage) -> Option<()>;
}
