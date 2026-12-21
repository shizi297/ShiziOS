use core::sync::atomic::{AtomicPtr, Ordering};

use limine::request::{
    BootloaderInfoRequest, BootloaderPerformanceRequest, DateAtBootRequest, DtbRequest,
    EfiMemmapRequest, EfiRequest, ExecutableAddressRequest, ExecutableCmdlineRequest,
    ExecutableFileRequest, FirmwareTypeRequest, FlantermParamsRequest, FramebufferRequest,
    HhdmRequest, KeepIommuRequest, MemmapRequest, ModulesRequest, MpRequest, PagingModeRequest,
    RsdpRequest, SmbiosRequest, StackSizeRequest, TscFrequencyRequest,
};
use limine::{BaseRevision, RequestsEndMarker, RequestsStartMarker};

use crate::{
    AcpiInfo, ApEntry, BootInfo, BootPerformance, BootloaderInfo, Consoles, CpuInfo, Cpus, EfiInfo,
    EfiMemoryMap, FirmwareType, Framebuffers, KernelInfo, MemoryInfo, MemoryMap, Modules, MpHooks,
    PagingMode, SmbiosInfo, VideoModes,
};

#[used]
#[unsafe(link_section = ".requests_start")]
static REQUESTS_START: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BaseRevision = BaseRevision::new();

#[used]
#[unsafe(link_section = ".requests")]
static BOOTLOADER: BootloaderInfoRequest = BootloaderInfoRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static FIRMWARE: FirmwareTypeRequest = FirmwareTypeRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static EXECUTABLE_CMDLINE: ExecutableCmdlineRequest = ExecutableCmdlineRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static DATE_AT_BOOT: DateAtBootRequest = DateAtBootRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static BOOTLOADER_PERFORMANCE: BootloaderPerformanceRequest = BootloaderPerformanceRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static HHDM: HhdmRequest = HhdmRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static MEMMAP: MemmapRequest = MemmapRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static EXECUTABLE_ADDRESS: ExecutableAddressRequest = ExecutableAddressRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static EXECUTABLE_FILE: ExecutableFileRequest = ExecutableFileRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static PAGING: PagingModeRequest = PagingModeRequest::PREFER_MAXIMUM;

#[used]
#[unsafe(link_section = ".requests")]
static MP: MpRequest = MpRequest::new(0);

#[used]
#[unsafe(link_section = ".requests")]
static FRAMEBUFFER: FramebufferRequest = FramebufferRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static FLANTERM: FlantermParamsRequest = FlantermParamsRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static MODULES: ModulesRequest = ModulesRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static RSDP: RsdpRequest = RsdpRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static SMBIOS: SmbiosRequest = SmbiosRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static EFI: EfiRequest = EfiRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static EFI_MEMMAP: EfiMemmapRequest = EfiMemmapRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static DTB: DtbRequest = DtbRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static TSC_FREQUENCY: TscFrequencyRequest = TscFrequencyRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static STACK_SIZE: StackSizeRequest = StackSizeRequest::new(64 * 1024);

#[used]
#[unsafe(link_section = ".requests")]
static KEEP_IOMMU: KeepIommuRequest = KeepIommuRequest::new();

#[used]
#[unsafe(link_section = ".requests_end")]
static REQUESTS_END: RequestsEndMarker = RequestsEndMarker::new();

/// 收集引导器响应并转换为 `BootInfo`
pub fn init() -> BootInfo {
    if !BASE_REVISION.is_supported() {
        panic!(
            "unsupported Limine base revision: {:?}",
            BASE_REVISION.actual_revision()
        );
    }

    let hhdm = HHDM
        .response()
        .expect("Limine did not honour the HHDM request");
    let memory_map = MEMMAP
        .response()
        .expect("Limine did not honour the memory map request");
    let executable_address = EXECUTABLE_ADDRESS
        .response()
        .expect("Limine did not honour the executable address request");

    let bootloader = BOOTLOADER.response().map(|response| BootloaderInfo {
        name: response.name(),
        version: response.version(),
        protocol_revision: BASE_REVISION.actual_revision(),
    });

    let firmware = FIRMWARE
        .response()
        .map(|response| firmware_type(response.firmware_type))
        .unwrap_or(FirmwareType::Unknown(u64::MAX));

    let cmdline = EXECUTABLE_CMDLINE
        .response()
        .map(|response| response.cmdline())
        .unwrap_or("");

    let executable = EXECUTABLE_FILE
        .response()
        .map(|response| crate::file_info(response.executable_file()));

    let (framebuffers, video_modes) = match FRAMEBUFFER.response() {
        Some(response) => (
            response.framebuffers(),
            response.framebuffers_rev1().unwrap_or(&[]),
        ),
        None => (&[][..], &[][..]),
    };

    let modules = MODULES
        .response()
        .map(|response| response.modules())
        .unwrap_or(&[]);

    let consoles = FLANTERM
        .response()
        .map(|response| response.entries())
        .unwrap_or(&[]);

    let (mp_flags, bsp_id, cpus) = match MP.response() {
        Some(response) => (
            mp_flags(response),
            Some(mp_bsp_id(response)),
            response.cpus(),
        ),
        None => (0, None, &[][..]),
    };

    let paging_mode = PAGING.response().map(|response| paging_mode(response.mode));

    let tsc_frequency = TSC_FREQUENCY.response().map(|response| response.frequency);

    let smbios = SMBIOS.response().map(|response| SmbiosInfo {
        entry_32: pointer_option(response.entry_32),
        entry_64: pointer_option(response.entry_64),
    });

    let efi = EFI.response().map(|response| EfiInfo {
        system_table: pointer_option(response.address),
        memory_map: EFI_MEMMAP.response().map(|response| EfiMemoryMap {
            bytes: response.memmap(),
            desc_size: response.desc_size,
            desc_version: response.desc_version,
        }),
    });

    BootInfo {
        bootloader,
        firmware,
        memory: MemoryInfo {
            hhdm_offset: hhdm.offset,
            map: MemoryMap {
                entries: memory_map.entries(),
            },
        },
        kernel: KernelInfo {
            physical_base: executable_address.physical_base,
            virtual_base: executable_address.virtual_base,
            cmdline,
            executable,
        },
        modules: Modules { files: modules },
        framebuffers: Framebuffers {
            entries: framebuffers,
        },
        video_modes: VideoModes {
            framebuffers: video_modes,
        },
        consoles: Consoles { entries: consoles },
        cpu: CpuInfo {
            paging_mode,
            tsc_frequency,
            bsp_id,
            mp_flags,
            cpus: Cpus { entries: cpus },
        },
        acpi: AcpiInfo {
            rsdp: RSDP
                .response()
                .and_then(|response| pointer_option(response.address)),
        },
        smbios,
        efi,
        device_tree: DTB
            .response()
            .and_then(|response| pointer_option(response.dtb_ptr)),
        boot_time: DATE_AT_BOOT.response().map(|response| response.timestamp),
        performance: BOOTLOADER_PERFORMANCE
            .response()
            .map(|response| BootPerformance {
                reset_usec: response.reset_usec,
                init_usec: response.init_usec,
                exec_usec: response.exec_usec,
            }),
        iommu_retained: KEEP_IOMMU.response().is_some(),
        mp: MP.response().map(|_| &LIMINE_MP as &'static dyn MpHooks),
    }
}

/// 多处理器能力实现
struct LimineMp;

static LIMINE_MP: LimineMp = LimineMp;

static AP_ENTRY: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

unsafe extern "C" fn ap_trampoline(info: &limine::mp::MpInfo) -> ! {
    let raw = AP_ENTRY.load(Ordering::Acquire);
    let entry: ApEntry = unsafe { core::mem::transmute(raw) };

    unsafe { entry(info.extra_argument()) }
}

impl MpHooks for LimineMp {
    fn cpu_count(&self) -> usize {
        MP.response()
            .map(|response| response.cpus().len())
            .unwrap_or(0)
    }

    fn bootstrap(&self, cpu: usize, entry: ApEntry, arg: u64) {
        let response = MP.response().expect("Limine did not honour the MP request");
        let info = response.cpus().get(cpu).expect("CPU index out of range");
        AP_ENTRY.store(entry as *mut (), Ordering::Release);
        info.bootstrap(ap_trampoline, arg);
    }
}

fn firmware_type(value: u64) -> FirmwareType {
    use limine::firmware::*;

    match value {
        FIRMWARE_TYPE_X86BIOS => FirmwareType::X86Bios,
        FIRMWARE_TYPE_EFI32 => FirmwareType::Efi32,
        FIRMWARE_TYPE_EFI64 => FirmwareType::Efi64,
        FIRMWARE_TYPE_SBI => FirmwareType::Sbi,
        other => FirmwareType::Unknown(other),
    }
}

fn pointer_option<T>(pointer: *const T) -> Option<u64> {
    if pointer.is_null() {
        None
    } else {
        Some(pointer as u64)
    }
}

fn paging_mode(mode: limine::paging::PagingMode) -> PagingMode {
    #[cfg(target_arch = "x86_64")]
    {
        match mode {
            limine::paging::PagingMode::X86_64_4LVL => PagingMode::X86_64_4Lvl,
            limine::paging::PagingMode::X86_64_5LVL => PagingMode::X86_64_5Lvl,
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        match mode {
            limine::paging::PagingMode::AARCH64_4LVL => PagingMode::Aarch64_4Lvl,
            limine::paging::PagingMode::AARCH64_5LVL => PagingMode::Aarch64_5Lvl,
        }
    }
    #[cfg(target_arch = "riscv64")]
    {
        match mode {
            limine::paging::PagingMode::RISCV_SV39 => PagingMode::RiscvSv39,
            limine::paging::PagingMode::RISCV_SV48 => PagingMode::RiscvSv48,
            limine::paging::PagingMode::RISCV_SV57 => PagingMode::RiscvSv57,
        }
    }
    #[cfg(target_arch = "loongarch64")]
    {
        match mode {
            limine::paging::PagingMode::LOONGARCH64_4LVL => PagingMode::Loongarch64_4Lvl,
        }
    }
}

fn mp_flags(response: &limine::mp::MpRespData) -> u64 {
    response.flags as u64
}

fn mp_bsp_id(response: &limine::mp::MpRespData) -> u64 {
    #[cfg(target_arch = "x86_64")]
    let id = response.bsp_lapic_id as u64;
    #[cfg(target_arch = "aarch64")]
    let id = response.bsp_mpidr;
    #[cfg(target_arch = "riscv64")]
    let id = response.bsp_hartid;
    #[cfg(target_arch = "loongarch64")]
    let id = response.bsp_phys_id;
    id
}
