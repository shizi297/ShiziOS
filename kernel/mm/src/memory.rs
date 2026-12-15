use core::alloc::Allocator;

use arch::{PhysAddr, VirtAddr};

/// 物理地址转 HHDM 虚拟地址
pub(crate) fn phys_to_virt(phys: PhysAddr) -> VirtAddr {
    let hhdm = VirtAddr::new(boot::info().memory.hhdm_offset as usize);
    hhdm + phys.as_usize()
}

/// HHDM 虚拟地址转物理地址
pub(crate) fn virt_to_phys(virt: VirtAddr) -> PhysAddr {
    let hhdm = VirtAddr::new(boot::info().memory.hhdm_offset as usize);
    PhysAddr::new(virt.as_usize() - hhdm.as_usize())
}

/// 页大小指数
pub(crate) const PAGE_SHIFT: usize = 12;
/// 页大小
pub(crate) const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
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

/// 提供物理页范围和位图自身位置
pub(crate) trait PhysicalPageSource: Allocator {
    /// 返回连续物理页范围及其是否空闲
    fn runs(&self) -> impl Iterator<Item = (Pfn, usize, bool)>;

    /// 返回可索引的物理页数
    fn page_count(&self) -> usize;

    /// 返回位图自身占用的物理页范围
    fn bitmap_range(&self) -> (Pfn, usize);
}
