use crate::VirtAddr;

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
