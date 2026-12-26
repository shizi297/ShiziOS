#![no_std]

use arch_address::VirtAddr;

#[cfg(target_arch = "x86_64")]
mod entry;
#[cfg(target_arch = "x86_64")]
mod exceptions;
#[cfg(target_arch = "x86_64")]
mod extable;

#[cfg(target_arch = "x86_64")]
pub use entry::entry_table;
#[cfg(target_arch = "x86_64")]
pub use exceptions::set_address_fault_handler;

/// 虚拟地址 fault
#[derive(Clone, Copy, Debug)]
pub struct AddressFault {
    pub addr: VirtAddr,
    pub rip: VirtAddr,
    pub error: u64,
    pub user: bool,
}

/// 后期的 virtual address fault 处理函数
pub type AddressFaultHandler = fn(AddressFault) -> bool;
