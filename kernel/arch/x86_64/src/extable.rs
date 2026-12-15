use linkme::distributed_slice;

/// 内核 fault 的修复条目
#[repr(C)]
pub struct ExtableEntry {
    /// 可能触发异常的指令地址
    pub insn: usize,
    /// 异常发生后跳转的修复地址
    pub fixup: usize,
}

#[distributed_slice]
pub static EXTAB: [ExtableEntry];

/// 查找当前指令是否有修复点
pub(crate) fn find_fixup(rip: usize) -> Option<usize> {
    EXTAB
        .iter()
        .find(|entry| entry.insn == rip)
        .map(|entry| entry.fixup)
}
