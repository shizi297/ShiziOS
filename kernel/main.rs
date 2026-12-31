#![no_std]
#![no_main]

use arch_init::init;
use arch_serial::{EarlySerial, EarlySerialKind, NS16550_CLOCK, Serial};
use boot::BootInfo;

/// 内核启动横幅
const BANNER: &str = concat!(
    "   _____ __    _       _ ____  _____\r\n",
    "  / ___// /_  (_)___  (_) __ \\/ ___/\r\n",
    "  \\__ \\/ __ \\/ /_  / / / / / /\\__ \\\r\n",
    " ___/ / / / / / / /_/ / /_/ /___/ /\r\n",
    "/____/_/ /_/_/ /___/_/\\____//____/\r\n",
);

/// 内核入口，由引导协议直接跳转到这里
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    kmain(boot::init())
}

fn kmain(info: BootInfo) -> ! {
    if boot::set(info).is_err() {
        panic!("boot info already initialized");
    }
    let info = boot::info();

    let backend = match Serial::kind() {
        EarlySerialKind::Ns16550 => {
            if let Some(mmio) = Serial::mmio() {
                // SAFETY: 平台提供的 MMIO 基址已经映射
                unsafe { console::SerialBackend::new_mmio(mmio.base, mmio.width, NS16550_CLOCK) }
            } else if let Some(port) = Serial::port() {
                console::SerialBackend::new_port(port, NS16550_CLOCK)
            } else {
                panic!("NS16550 serial resource is missing");
            }
        }
        other => panic!("unsupported serial kind: {other:?}"),
    };
    console::set_backend(backend);

    console::info!("{}", BANNER);
    console::info!("ShiziOS: kernel entered");
    console::flavor!("[Kernel] Ehh~?");
    console::flavor!("[Kernel] Am I up?"; "(๑•̀ㅂ•́)و✧");

    let cpu = match init() {
        Some(cpu) => cpu,
        None => panic!("This environment is not supported"),
    };

    // 引导器与固件
    if let Some(bootloader) = info.bootloader {
        console::info!("bootloader: {} {}", bootloader.name, bootloader.version);
    }
    console::info!("firmware: {:?}", info.firmware);

    // CPU
    console::info!("CPU: {}", cpu.arch);

    match cpu.hypervisor {
        Some(hypervisor) => console::info!("hypervisor: {}", hypervisor),
        None => console::info!("hypervisor: none"),
    }
    console::info!("kvm: {}", cpu.kvm);
    console::info!("smep: {}", cpu.smep);
    console::info!("smap: {}", cpu.smap);

    // 内存
    console::info!("physical base: {:#x}", info.kernel.physical_base);
    console::info!("virtual base:  {:#x}", info.kernel.virtual_base);
    console::info!("hhdm offset:   {:#x}", info.memory.hhdm_offset);
    console::info!("boot memory map entries: {}", info.memory.map.len());

    // 系统
    console::info!("modules: {}", info.modules.len());
    console::info!("cpus: {}", info.cpu.cpus.len());

    if let Some(mode) = info.cpu.paging_mode {
        console::info!("paging mode: {:?}", mode);
    }

    if let Some(frequency) = info.cpu.tsc_frequency {
        console::info!("tsc frequency: {} Hz", frequency);
    }
    console::info!("framebuffers: {}", info.framebuffers.len());

    if let Some(rsdp) = info.acpi.rsdp {
        console::info!("rsdp: {:#x}", rsdp);
    }

    if !info.kernel.cmdline.is_empty() {
        console::info!("cmdline: {}", info.kernel.cmdline);
    }

    console::flavor!("ShiziOS is ready to get to work"; "ᗜ 𖥦 ᗜ");

    // kmsg
    let (kmsg_slots, kmsg_payload) = console::kmsg_config();
    console::info!("kmsg slots: {}", kmsg_slots);
    console::info!("kmsg payload: {} bytes", kmsg_payload);
    console::info!("kmsg buffer: {} bytes", kmsg_slots * (32 + kmsg_payload));
    console::flavor!("kmsg's taking notes!"; "(´｡• ᵕ •｡`)");

    // 早期串口
    console::info!("early serial kind: {:?}", Serial::kind());

    match Serial::mmio() {
        Some(mmio) => console::info!(
            "early serial mmio: Some(base={:#x}, width={})",
            mmio.base,
            mmio.width
        ),
        None => console::info!("early serial mmio: None"),
    }

    match Serial::port() {
        Some(port) => console::info!("early serial port: Some({:#x})", port),
        None => console::info!("early serial port: None"),
    }
    console::flavor!("early serial's on the line!"; "(˶ᵔ ᵕ ᵔ˶)");
    console::flavor!("[EarlySerial] Um... hello...?"; "₌᳐ ᗜ ֊ ᗜ ₌᳐");

    if mm::init().is_none() {
        panic!("MM init failed");
    }

    loop {
        core::hint::spin_loop();
    }
}
