use arch_address::{HhdmAddr, PhysAddr};
pub(crate) use arch_paging::PAGE_SIZE;

use crate::page_allocator::PageAllocator;

/// 物理地址转 HHDM 地址
pub(crate) fn phys_to_virt(phys: PhysAddr) -> HhdmAddr {
    phys.to_hhdm()
}

/// HHDM 地址转物理地址
#[allow(dead_code)]
pub(crate) fn virt_to_phys(hhdm: HhdmAddr) -> PhysAddr {
    hhdm.to_phys()
}

/// 从 HHDM 地址指针取得物理地址
pub(crate) fn phys_from_hhdm_ptr(ptr: *const u8) -> PhysAddr {
    let hhdm = boot::info().memory.hhdm_offset as usize;

    PhysAddr::new(ptr as usize - hhdm)
}

/// 页大小指数
pub(crate) const PAGE_SHIFT: usize = PAGE_SIZE.trailing_zeros() as usize;

/// 页内偏移掩码
pub(crate) const PAGE_MASK: usize = PAGE_SIZE - 1;

/// 物理页帧号
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Pfn(usize);

impl Pfn {
    /// 用页帧号构造
    pub(crate) const fn new(index: usize) -> Self {
        Self(index)
    }

    /// 返回页帧号
    pub(crate) const fn as_usize(self) -> usize {
        self.0
    }

    /// 从页对齐物理地址构造
    pub(crate) fn from_phys(addr: PhysAddr) -> Option<Self> {
        if addr.as_usize() & PAGE_MASK != 0 {
            None
        } else {
            Some(Self(addr.as_usize() >> PAGE_SHIFT))
        }
    }

    /// 转成物理地址
    pub(crate) fn to_phys(self) -> PhysAddr {
        PhysAddr::new(self.0 << PAGE_SHIFT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfn_roundtrip() {
        let pfn = Pfn::new(3);

        assert_eq!(pfn.as_usize(), 3);
        assert_eq!(pfn.to_phys().as_usize(), 3 * PAGE_SIZE);
        assert_eq!(Pfn::from_phys(pfn.to_phys()), Some(pfn));
    }

    #[test]
    fn from_unaligned_phys_fails() {
        assert!(Pfn::from_phys(PhysAddr::new(1)).is_none());
    }
}

/// 启动期页来源
pub(crate) trait EarlyPageSource: PageAllocator {
    /// 返回连续物理页范围及其是否空闲
    fn runs(&self) -> impl Iterator<Item = (Pfn, usize, bool)>;

    /// 返回可索引的物理页数
    fn page_count(&self) -> usize;

    /// 返回位图自身占用的物理页范围
    fn bitmap_range(&self) -> (Pfn, usize);

    /// 返回早期分配器额外元数据占用的物理页范围
    fn meta_range(&self) -> (Pfn, usize);
}
