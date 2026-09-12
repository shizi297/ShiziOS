ENTRY(_start)

SECTIONS
{
    . = 0x400000;

    .text : {
        *(.text._start)
        *(.text)
    } :text

    .rodata : {
        *(.rodata)
    } :text

    .kobj_info : {
        KEEP(*(kobj_info))
    } :text

    .data : {
        *(.data)
    } :data

    .bss : {
        *(.bss)
    } :data

    /DISCARD/ : {
        *(.comment)
        *(.note)
        *(.eh_frame)
    }
}

PHDRS
{
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}