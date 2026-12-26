#![no_std]

//! 页表与地址翻译接口

extern crate alloc;

use arch_address::{PhysAddr, VirtAddr};

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "x86_64")]
pub use x86_64::{PAGE_SIZE, X86_64MapPlan, X86_64Paging as Paging, X86_64Root, X86_64TlbFlush};

/// 页大小
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSize {
    Size4KiB,
    Size2MiB,
    Size1GiB,
}

impl PageSize {
    /// 页大小对应的字节数
    pub const fn bytes(self) -> usize {
        match self {
            Self::Size4KiB => 4 * 1024,
            Self::Size2MiB => 2 * 1024 * 1024,
            Self::Size1GiB => 1024 * 1024 * 1024,
        }
    }

    /// 页大小的位移
    pub const fn shift(self) -> u32 {
        match self {
            Self::Size4KiB => 12,
            Self::Size2MiB => 21,
            Self::Size1GiB => 30,
        }
    }
}

/// 映射权限
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapFlags(u8);

impl MapFlags {
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const EXECUTE: Self = Self(1 << 2);
    pub const USER: Self = Self(1 << 3);
    pub const GLOBAL: Self = Self(1 << 4);

    /// 是否包含某个权限
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// 是否没有权限
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 权限位
    pub const fn bits(self) -> u8 {
        self.0
    }
}

impl Default for MapFlags {
    fn default() -> Self {
        Self::READ
    }
}

impl core::ops::BitOr for MapFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitOrAssign for MapFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 页表操作错误
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapError {
    /// 物理页分配失败
    OutOfMemory,
    /// 目标地址已经有映射
    AlreadyMapped,
    /// 目标地址没有映射
    NotMapped,
    /// 虚拟或物理地址不可映射
    InvalidAddress,
    /// 虚拟或物理地址没有按页大小对齐
    Misaligned,
    /// 当前操作不支持该页大小
    UnsupportedPageSize,
    /// 权限组合无效
    InvalidFlags,
}

impl core::fmt::Display for MapError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let message = match self {
            Self::OutOfMemory => "out of memory",
            Self::AlreadyMapped => "address already mapped",
            Self::NotMapped => "address not mapped",
            Self::InvalidAddress => "invalid address",
            Self::Misaligned => "address misaligned",
            Self::UnsupportedPageSize => "unsupported page size",
            Self::InvalidFlags => "invalid mapping flags",
        };

        f.write_str(message)
    }
}

/// 查询得到的地址翻译
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Translation {
    /// `va` 对应的物理地址，包含页内偏移
    pub phys: PhysAddr,
    /// 覆盖 `va` 的映射页大小
    pub size: PageSize,
    /// 映射权限
    pub flags: MapFlags,
}

/// 页表变化留下的 TLB 失效义务
pub trait TlbFlush {
    /// 只对当前 CPU 执行失效
    fn flush_local(self);

    /// 明确不执行失效
    fn ignore(self);
}

/// 页表操作
///
/// 操作作用于用户地址空间的 root，只允许操作用户半区
/// root 自带锁，映射操作持有锁直到提交或回滚
pub trait PagingOps {
    /// 拥有一个页表 root
    type Root;

    /// 尚未提交的映射计划，持有 root 锁
    type MapPlan<'a>: Drop;

    /// 页表变化返回的 TLB 刷新凭据
    type Flush: TlbFlush;

    /// 创建一个用户地址空间 root
    fn create_root() -> Result<Self::Root, MapError>;

    /// 销毁一个用户地址空间 root
    ///
    /// root 必须不再被任何 CPU 使用
    fn destroy_root(root: Self::Root);

    /// 准备一次映射
    ///
    /// 可能分配页表页，但不会写入叶子映射
    ///
    /// 失败时回滚本次分配
    fn prepare_map<'a>(
        root: &'a Self::Root,
        va: VirtAddr,
        pa: PhysAddr,
        size: PageSize,
        flags: MapFlags,
    ) -> Result<Self::MapPlan<'a>, MapError>;

    /// 写入已经准备好的叶子映射
    ///
    /// 提交后释放 root 锁
    fn commit_map(plan: Self::MapPlan<'_>);

    /// 解除一个映射并返回原来的物理页基址
    ///
    /// 不释放叶子物理页
    /// 实际移除映射时返回对应的 TLB 刷新凭据
    fn unmap(
        root: &Self::Root,
        va: VirtAddr,
        size: PageSize,
    ) -> Result<Option<(PhysAddr, Self::Flush)>, MapError>;

    /// 修改一个已经存在的映射的权限
    ///
    /// 返回对应的 TLB 刷新凭据
    fn protect(
        root: &Self::Root,
        va: VirtAddr,
        size: PageSize,
        flags: MapFlags,
    ) -> Result<Self::Flush, MapError>;

    /// 查询地址翻译
    fn query(root: &Self::Root, va: VirtAddr) -> Result<Option<Translation>, MapError>;

    /// 返回 root 页的物理地址
    fn root_phys(root: &Self::Root) -> PhysAddr;

    /// 回收已经没有映射的页表页
    ///
    /// 不释放 root 和叶子物理页
    /// 调用前相关 TLB 必须已经失效
    fn reclaim(root: &Self::Root);
}
