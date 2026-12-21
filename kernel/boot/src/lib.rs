#![no_std]

mod bootloader;

pub use bootloader::init;

/// 固件类型
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareType {
    X86Bios,
    Efi32,
    Efi64,
    Sbi,
    Unknown(u64),
}

/// 引导器信息
#[derive(Clone, Copy, Debug)]
pub struct BootloaderInfo {
    pub name: &'static str,
    pub version: &'static str,
    /// 引导协议本身要求的版本
    pub protocol_revision: Option<u64>,
}

/// 物理内存区域的类型
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryRegionKind {
    Usable,
    Reserved,
    AcpiReclaimable,
    AcpiNvs,
    BadMemory,
    BootloaderReclaimable,
    ExecutableAndModules,
    Framebuffer,
    MappedReserved,
    Unknown,
}

/// 物理内存映射中的一个区域
#[derive(Clone, Copy, Debug)]
pub struct MemoryRegion {
    pub base: u64,
    pub length: u64,
    pub kind: MemoryRegionKind,
}

/// 物理内存映射，惰性转换自引导器数据
pub struct MemoryMap {
    entries: &'static [&'static limine::memmap::Entry],
}

impl MemoryMap {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = MemoryRegion> + '_ {
        self.entries.iter().map(|entry| MemoryRegion {
            base: entry.base,
            length: entry.length,
            kind: memory_region_kind(entry.type_),
        })
    }
}

fn memory_region_kind(entry_type: u64) -> MemoryRegionKind {
    use limine::memmap::*;

    match entry_type {
        MEMMAP_USABLE => MemoryRegionKind::Usable,
        MEMMAP_RESERVED => MemoryRegionKind::Reserved,
        MEMMAP_ACPI_RECLAIMABLE => MemoryRegionKind::AcpiReclaimable,
        MEMMAP_ACPI_NVS => MemoryRegionKind::AcpiNvs,
        MEMMAP_BAD_MEMORY => MemoryRegionKind::BadMemory,
        MEMMAP_BOOTLOADER_RECLAIMABLE => MemoryRegionKind::BootloaderReclaimable,
        MEMMAP_EXECUTABLE_AND_MODULES => MemoryRegionKind::ExecutableAndModules,
        MEMMAP_FRAMEBUFFER => MemoryRegionKind::Framebuffer,
        MEMMAP_MAPPED_RESERVED => MemoryRegionKind::MappedReserved,
        _ => MemoryRegionKind::Unknown,
    }
}

/// 通用唯一标识符
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uuid {
    pub a: u32,
    pub b: u16,
    pub c: u16,
    pub d: [u8; 8],
}

impl Uuid {
    pub fn is_null(&self) -> bool {
        self.a == 0 && self.b == 0 && self.c == 0 && self.d == [0; 8]
    }
}

/// 引导器加载的文件信息，内核和模块共用
#[derive(Clone, Copy, Debug)]
pub struct FileInfo {
    pub data: &'static [u8],
    pub path: &'static str,
    pub cmdline: &'static str,
    pub media_type: u32,
    pub tftp_ip: u32,
    pub tftp_port: u32,
    pub partition_index: u32,
    pub mbr_disk_id: u32,
    pub gpt_disk_uuid: Uuid,
    pub gpt_part_uuid: Uuid,
    pub part_uuid: Uuid,
}

/// 已加载的模块列表
pub struct Modules {
    files: &'static [&'static limine::file::File],
}

impl Modules {
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = FileInfo> + '_ {
        self.files.iter().map(|file| file_info(file))
    }
}

fn file_info(file: &'static limine::file::File) -> FileInfo {
    FileInfo {
        data: file.data(),
        path: file.path(),
        cmdline: file.cmdline(),
        media_type: file.media_type,
        tftp_ip: file.tftp_ip,
        tftp_port: file.tftp_port,
        partition_index: file.partition_index,
        mbr_disk_id: file.mbr_disk_id,
        gpt_disk_uuid: uuid(file.gpt_disk_uuid),
        gpt_part_uuid: uuid(file.gpt_part_uuid),
        part_uuid: uuid(file.part_uuid),
    }
}

fn uuid(value: limine::uuid::Uuid) -> Uuid {
    Uuid {
        a: value.a,
        b: value.b,
        c: value.c,
        d: value.d,
    }
}

/// 单个 CPU 的信息
#[derive(Clone, Copy, Debug)]
pub struct CpuEntry {
    pub processor_id: u64,
    /// 架构相关的硬件 id
    /// x86 为 APIC id，aarch64 为 MPIDR，riscv 为 hart id，loongarch 为物理 id
    pub hardware_id: u64,
}

/// CPU 列表
pub struct Cpus {
    entries: &'static [&'static limine::mp::MpInfo],
}

impl Cpus {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = CpuEntry> + '_ {
        self.entries.iter().map(|cpu| CpuEntry {
            processor_id: cpu.processor_id as u64,
            hardware_id: cpu_hardware_id(*cpu),
        })
    }
}

#[cfg(target_arch = "x86_64")]
fn cpu_hardware_id(cpu: &limine::mp::MpInfo) -> u64 {
    cpu.lapic_id as u64
}

#[cfg(target_arch = "aarch64")]
fn cpu_hardware_id(cpu: &limine::mp::MpInfo) -> u64 {
    cpu.mpidr
}

#[cfg(target_arch = "riscv64")]
fn cpu_hardware_id(cpu: &limine::mp::MpInfo) -> u64 {
    cpu.hartid
}

#[cfg(target_arch = "loongarch64")]
fn cpu_hardware_id(cpu: &limine::mp::MpInfo) -> u64 {
    cpu.phys_id
}

/// 分页模式
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagingMode {
    X86_64_4Lvl,
    X86_64_5Lvl,
    Aarch64_4Lvl,
    Aarch64_5Lvl,
    RiscvSv39,
    RiscvSv48,
    RiscvSv57,
    Loongarch64_4Lvl,
    Unknown(u64),
}

/// 帧缓冲信息
#[derive(Clone, Copy, Debug)]
pub struct FramebufferInfo {
    pub address: *mut (),
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
    pub size: usize,
    pub edid: &'static [u8],
}

/// 帧缓冲列表
pub struct Framebuffers {
    entries: &'static [&'static limine::framebuffer::Framebuffer],
}

impl Framebuffers {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = FramebufferInfo> + '_ {
        self.entries.iter().map(|fb| framebuffer_info(*fb))
    }
}

fn framebuffer_info(fb: &'static limine::framebuffer::Framebuffer) -> FramebufferInfo {
    FramebufferInfo {
        address: fb.address(),
        width: fb.width,
        height: fb.height,
        pitch: fb.pitch,
        bpp: fb.bpp,
        memory_model: fb.memory_model,
        red_mask_size: fb.red_mask_size,
        red_mask_shift: fb.red_mask_shift,
        green_mask_size: fb.green_mask_size,
        green_mask_shift: fb.green_mask_shift,
        blue_mask_size: fb.blue_mask_size,
        blue_mask_shift: fb.blue_mask_shift,
        size: fb.size(),
        edid: fb.edid(),
    }
}

/// 可选显示模式
#[derive(Clone, Copy, Debug)]
pub struct VideoModeInfo {
    pub pitch: u64,
    pub width: u64,
    pub height: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
}

/// 所有帧缓冲的可选模式
pub struct VideoModes {
    framebuffers: &'static [&'static limine::framebuffer::FramebufferRev1],
}

impl VideoModes {
    pub fn is_empty(&self) -> bool {
        self.framebuffers.iter().all(|fb| fb.modes().is_empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = VideoModeInfo> + '_ {
        self.framebuffers
            .iter()
            .flat_map(|fb| fb.modes().iter())
            .map(|mode| VideoModeInfo {
                pitch: mode.pitch,
                width: mode.width,
                height: mode.height,
                bpp: mode.bpp,
                memory_model: mode.memory_model,
                red_mask_size: mode.red_mask_size,
                red_mask_shift: mode.red_mask_shift,
                green_mask_size: mode.green_mask_size,
                green_mask_shift: mode.green_mask_shift,
                blue_mask_size: mode.blue_mask_size,
                blue_mask_shift: mode.blue_mask_shift,
            })
    }
}

/// 显示旋转
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    Rot0,
    Rot90,
    Rot180,
    Rot270,
    Unknown(u64),
}

/// 字体信息
#[derive(Clone, Copy, Debug)]
pub struct FontInfo {
    pub data: &'static [u8],
    pub width: u64,
    pub height: u64,
    pub spacing: u64,
    pub scale_x: u64,
    pub scale_y: u64,
}

/// Flanterm 控制台参数
#[derive(Clone, Copy, Debug)]
pub struct ConsoleInfo {
    pub canvas: *mut u8,
    pub canvas_len: usize,
    pub ansi_colors: [u32; 8],
    pub ansi_bright_colors: [u32; 8],
    pub default_bg: u32,
    pub default_fg: u32,
    pub default_bg_bright: u32,
    pub default_fg_bright: u32,
    pub margin: u64,
    pub rotation: Rotation,
    pub font: Option<FontInfo>,
}

/// 控制台参数列表
pub struct Consoles {
    entries: &'static [&'static limine::flanterm::FlantermParams],
}

impl Consoles {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = ConsoleInfo> + '_ {
        self.entries.iter().map(|params| console_info(*params))
    }
}

fn console_info(params: &'static limine::flanterm::FlantermParams) -> ConsoleInfo {
    let canvas = params.canvas();
    let font = params.font().map(|font| FontInfo {
        data: font.font,
        width: font.width,
        height: font.height,
        spacing: font.spacing,
        scale_x: font.scale_x,
        scale_y: font.scale_y,
    });
    ConsoleInfo {
        canvas: canvas
            .map(|c| c.as_ptr() as *mut u8)
            .unwrap_or(core::ptr::null_mut()),
        canvas_len: canvas.map(|c| c.len()).unwrap_or(0),
        ansi_colors: params.ansi_colors,
        ansi_bright_colors: params.ansi_bright_colors,
        default_bg: params.default_bg,
        default_fg: params.default_fg,
        default_bg_bright: params.default_bg_bright,
        default_fg_bright: params.default_fg_bright,
        margin: params.margin,
        rotation: match params.rotation {
            limine::flanterm::ROTATE_0 => Rotation::Rot0,
            limine::flanterm::ROTATE_90 => Rotation::Rot90,
            limine::flanterm::ROTATE_180 => Rotation::Rot180,
            limine::flanterm::ROTATE_270 => Rotation::Rot270,
            other => Rotation::Unknown(other),
        },
        font,
    }
}

/// 内存相关信息
pub struct MemoryInfo {
    pub hhdm_offset: u64,
    pub map: MemoryMap,
}

/// 内核相关信息
pub struct KernelInfo {
    pub physical_base: u64,
    pub virtual_base: u64,
    pub cmdline: &'static str,
    pub executable: Option<FileInfo>,
}

/// CPU 相关信息
pub struct CpuInfo {
    pub paging_mode: Option<PagingMode>,
    pub tsc_frequency: Option<u64>,
    pub bsp_id: Option<u64>,
    pub mp_flags: u64,
    pub cpus: Cpus,
}

/// ACPI 相关信息
#[derive(Clone, Copy, Debug)]
pub struct AcpiInfo {
    pub rsdp: Option<u64>,
}

/// SMBIOS 入口
#[derive(Clone, Copy, Debug)]
pub struct SmbiosInfo {
    pub entry_32: Option<u64>,
    pub entry_64: Option<u64>,
}

/// EFI 内存映射
#[derive(Clone, Copy, Debug)]
pub struct EfiMemoryMap {
    pub bytes: &'static [u8],
    pub desc_size: u64,
    pub desc_version: u64,
}

/// EFI 信息
#[derive(Clone, Copy, Debug)]
pub struct EfiInfo {
    pub system_table: Option<u64>,
    pub memory_map: Option<EfiMemoryMap>,
}

/// 引导性能数据
#[derive(Clone, Copy, Debug)]
pub struct BootPerformance {
    pub reset_usec: u64,
    pub init_usec: u64,
    pub exec_usec: u64,
}

/// AP 入口
pub type ApEntry = unsafe extern "C" fn(arg: u64) -> !;

/// 多处理器能力
pub trait MpHooks: Send + Sync {
    fn cpu_count(&self) -> usize;
    fn bootstrap(&self, cpu: usize, entry: ApEntry, arg: u64);
}

/// 从引导协议传给内核的信息
pub struct BootInfo {
    pub bootloader: Option<BootloaderInfo>,
    pub firmware: FirmwareType,
    pub memory: MemoryInfo,
    pub kernel: KernelInfo,
    pub modules: Modules,
    pub framebuffers: Framebuffers,
    pub video_modes: VideoModes,
    pub consoles: Consoles,
    pub cpu: CpuInfo,
    pub acpi: AcpiInfo,
    pub smbios: Option<SmbiosInfo>,
    pub efi: Option<EfiInfo>,
    pub device_tree: Option<u64>,
    pub boot_time: Option<i64>,
    pub performance: Option<BootPerformance>,
    pub iommu_retained: bool,
    pub mp: Option<&'static dyn MpHooks>,
}

use lf_sync::OnceLock;

static BOOT_INFO: OnceLock<BootInfo> = OnceLock::new();

pub fn set(info: BootInfo) -> Result<(), BootInfo> {
    BOOT_INFO.set(info)
}

pub fn info() -> &'static BootInfo {
    BOOT_INFO.get().expect("boot info not initialized")
}

// SAFETY: BootInfo 只包含引导器提供的只读数据
// 生命周期覆盖整个内核，初始化后不再修改，可以安全跨 CPU 共享
unsafe impl Send for BootInfo {}
unsafe impl Sync for BootInfo {}
