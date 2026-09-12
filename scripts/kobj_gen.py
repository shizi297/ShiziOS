#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>

import os
import struct
import subprocess
import sys
import tempfile


def parse_config(config_file: str):
    """
    解析 kobject.ini，返回 section 列表
    """
    if not os.path.isfile(config_file):
        print(f"Error: config file not found: {config_file}", file=sys.stderr)
        sys.exit(1)

    sections = []
    current_section = None

    with open(config_file, 'r', encoding='utf-8') as f:
        for line in f:
            line = line.strip()

            # 跳过空行和注释
            if not line or line.startswith(';') or line.startswith('#'):
                continue

            # section 开始
            if line.startswith('[') and line.endswith(']'):
                section_name = line[1:-1].strip()
                current_section = {
                    'name': section_name,
                    'headers': [],
                    'types': [],
                }
                sections.append(current_section)
                continue

            if current_section is None:
                continue

            # 只支持冒号分隔
            if ':' not in line:
                continue

            key, value = line.split(':', 1)
            key = key.strip().lower()
            value = value.strip()

            if key == 'in':
                current_section['headers'].append(value)
            elif key == 'kobj':
                current_section['types'].append(value)

    if not sections:
        print("Error: no sections found in kobject.ini", file=sys.stderr)
        sys.exit(1)

    return sections


def generate_probe_source(section: dict) -> str:
    """
    生成探测源文件内容
    """
    # 将头文件列表转换为 include 语句
    includes = "\n".join(
        f"#include <{header}>" for header in section['headers']
    )

    # 为每个类型生成一个探测条目
    entries = []
    for idx, type_name in enumerate(section['types']):
        entry = f"""
__attribute__((section(".kobj_info"), used, retain))
const struct
{{
    uint32_t size;
    uint32_t align;
}} kobj_info_{idx} =
{{
    (uint32_t)sizeof({type_name}),
    (uint32_t)alignof({type_name})
}};
"""
        entries.append(entry)

    probe_entries = "\n".join(entries)

    source = f"""
#include <stdint.h>

{includes}

extern "C" void _start()
{{
    return;
}}

{probe_entries}
"""
    return source


def parse_script_options(argv):
    """
    解析脚本自身的选项
    """
    opts = {}
    rest = []

    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg == '--config-list':
            opts['config_list'] = True
            i += 1
        elif arg == '--config-root':
            if i + 1 >= len(argv):
                print("Error: --config-root requires an argument", file=sys.stderr)
                sys.exit(1)
            opts['config_root'] = argv[i + 1]
            i += 2
        elif arg.startswith('--config-root='):
            opts['config_root'] = arg.split('=', 1)[1]
            i += 1
        elif arg == '--config-file':
            if i + 1 >= len(argv):
                print("Error: --config-file requires an argument", file=sys.stderr)
                sys.exit(1)
            opts['config_file'] = argv[i + 1]
            i += 2
        elif arg.startswith('--config-file='):
            opts['config_file'] = arg.split('=', 1)[1]
            i += 1
        elif arg == '--config-build':
            if i + 1 >= len(argv):
                print("Error: --config-build requires an argument", file=sys.stderr)
                sys.exit(1)
            opts['config_build'] = argv[i + 1]
            i += 2
        elif arg.startswith('--config-build='):
            opts['config_build'] = arg.split('=', 1)[1]
            i += 1
        else:
            # 遇到第一个非脚本选项，后面全部作为编译器参数
            rest = argv[i:]
            break

    return opts, rest


def config_list_mode(config_root: str, config_file: str):
    """
    --config-list 模式：输出每个 section 的代表 in 文件和 section 名
    """
    sections = parse_config(config_file)
    for section in sections:
        if not section['headers']:
            continue
        in_file = section['headers'][0]
        if not os.path.isabs(in_file):
            in_file = os.path.abspath(os.path.join(config_root, in_file))
        print(f"{in_file}:{section['name']}")


def find_section_by_source(config_root, sections, source_file):
    """
    根据源文件路径匹配 section
    """
    source_real = os.path.realpath(source_file)
    for section in sections:
        for header in section['headers']:
            header_path = header
            if not os.path.isabs(header_path):
                header_path = os.path.join(config_root, header_path)
            if os.path.realpath(header_path) == source_real:
                return section
    return None


def launcher_mode(config_root: str, config_file: str, config_build: str, compiler_args):
    """
    启动器模式：解析编译命令，执行 kobj 生成
    """
    if not compiler_args:
        print("Error: missing compiler command", file=sys.stderr)
        sys.exit(1)

    compiler = compiler_args[0]
    src_file = None
    obj_file = None

    # 构建新的参数列表：保留所有参数，但替换 -c 后的源文件，过滤 LTO 选项
    new_args = [compiler]
    i = 1
    while i < len(compiler_args):
        arg = compiler_args[i]
        if arg == '-c':
            if i + 1 >= len(compiler_args):
                print("Error: -c requires an argument", file=sys.stderr)
                sys.exit(1)
            src_file = compiler_args[i + 1]
            # 保留 -c，源文件稍后替换
            new_args.append(arg)
            new_args.append('__KOBJ_PROBE_SRC__')
            i += 2
        elif arg == '-o':
            if i + 1 >= len(compiler_args):
                print("Error: -o requires an argument", file=sys.stderr)
                sys.exit(1)
            obj_file = compiler_args[i + 1]
            new_args.append(arg)
            new_args.append(obj_file)
            i += 2
        elif arg.startswith('-flto') or arg == '-fno-fat-lto-objects':
            # 忽略 LTO 相关选项
            i += 1
        else:
            new_args.append(arg)
            i += 1

    if not src_file or not obj_file:
        print("Error: missing -c or -o in compiler command", file=sys.stderr)
        sys.exit(1)

    # 日志：解析命令行
    print(f"[KOBJ][parse command] compiler: {compiler}")
    print(f"[KOBJ][parse command] source: {src_file}")
    print(f"[KOBJ][parse command] output: {obj_file}")

    sections = parse_config(config_file)
    section = find_section_by_source(config_root, sections, src_file)
    if not section:
        print(f"Error: no section found for source file: {src_file}", file=sys.stderr)
        sys.exit(1)

    # .info 输出路径
    info_file = os.path.join(config_build, 'kobj', 'generated', section['name'])

    # 日志：匹配 section
    print(f"[KOBJ][match section] source: {src_file} -> section: {section['name']}")

    # 生成探测源文件（稳定路径，供依赖跟踪使用）
    probe_src_content = generate_probe_source(section)
    probe_dir = os.path.join(config_build, 'kobj', 'probe')
    os.makedirs(probe_dir, exist_ok=True)
    probe_name = section['name']
    if probe_name.endswith('.info'):
        probe_name = probe_name[:-len('.info')]
    probe_src_path = os.path.join(probe_dir, probe_name + '.cpp')
    with open(probe_src_path, 'w', encoding='utf-8') as f:
        f.write(probe_src_content)

    # 临时 obj 文件
    with tempfile.NamedTemporaryFile(suffix='.o', delete=False) as f:
        tmp_obj_path = f.name

    # 日志：生成探测源文件
    print(f"[KOBJ][generate probe] headers: {', '.join(section['headers'])}")
    print(f"[KOBJ][generate probe] types: {', '.join(section['types'])}")

    try:
        # 将占位符替换为 [-DKOBJCREATE, probe_src_path]，同时把 -o 指向临时 obj
        final_args = []
        skip_next = False
        for arg in new_args:
            if skip_next:
                # 这是被 -o 保留的 obj_file，替换为临时 obj
                final_args.append(tmp_obj_path)
                skip_next = False
                continue
            if arg == '__KOBJ_PROBE_SRC__':
                final_args.append('-DKOBJCREATE')
                final_args.append(probe_src_path)
            elif arg == '-o':
                final_args.append(arg)
                skip_next = True
            else:
                final_args.append(arg)

        # 日志：构造命令
        print(f"[KOBJ][build command] command: {' '.join(final_args)}")

        result = subprocess.run(
            final_args,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

        # 日志：执行探测编译
        print(f"[KOBJ][compile probe] exit code: {result.returncode}")
        if result.stderr:
            print(f"[KOBJ][compile probe] error: {result.stderr.strip()}")

        if result.returncode != 0:
            sys.exit(1)

        # 解析 ELF 对象文件获取布局信息
        entries = parse_elf_get_kobj_info(tmp_obj_path)

        # 日志：解析 ELF
        print(f"[KOBJ][parse elf] entries: {len(entries)}")
        for type_name, (size, align) in zip(section['types'], entries):
            print(f"[KOBJ][parse elf] {type_name}: size={size} align={align}")

        # 生成 .info 内容
        info_content = generate_info_content(section['types'], entries)

        # 确保输出目录存在
        os.makedirs(os.path.dirname(info_file), exist_ok=True)

        # 写入 .info 文件
        with open(info_file, 'w', encoding='utf-8') as f:
            f.write(info_content)

        # 日志：生成 .info
        print(f"[KOBJ][generate info] output: {info_file}")

        # 生成一个真正的空对象文件
        os.makedirs(os.path.dirname(obj_file), exist_ok=True)
        target_flags = [arg for arg in new_args if arg.startswith('--target=')]
        dummy_c = "static int __kobj_dummy;\n"
        dummy_result = subprocess.run(
            [compiler, *target_flags, "-x", "c", "-c", "-o", obj_file, "-"],
            input=dummy_c,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        if dummy_result.returncode != 0:
            print(f"[KOBJ][dummy obj] error: {dummy_result.stderr.strip()}", file=sys.stderr)
            sys.exit(1)
        print(f"[KOBJ][dummy obj] output: {obj_file}")

    finally:
        # 清理临时 obj 文件
        if os.path.exists(tmp_obj_path):
            os.unlink(tmp_obj_path)


def parse_elf_get_kobj_info(obj_path: str):
    """
    解析 ELF 对象文件，返回 kobj_info 段中的 (size, align) 列表
    """
    with open(obj_path, 'rb') as f:
        data = f.read()

    if len(data) < 64 or data[:4] != b'\x7fELF':
        raise RuntimeError("not an ELF file")

    if data[4] != 2:
        raise RuntimeError("not a 64-bit ELF")

    # ELF header 中 section header 表的偏移和条目大小
    e_shoff = struct.unpack_from('<Q', data, 0x28)[0]
    e_shentsize = struct.unpack_from('<H', data, 0x3A)[0]
    e_shnum = struct.unpack_from('<H', data, 0x3C)[0]
    e_shstrndx = struct.unpack_from('<H', data, 0x3E)[0]

    # section header string table 的偏移和大小
    shstr_offset = e_shoff + e_shstrndx * e_shentsize
    shstr_sh_offset = struct.unpack_from('<Q', data, shstr_offset + 0x18)[0]
    shstr_sh_size = struct.unpack_from('<Q', data, shstr_offset + 0x20)[0]
    shstr_data = data[shstr_sh_offset : shstr_sh_offset + shstr_sh_size]

    kobj_section_offset = None
    kobj_section_size = None

    # 遍历 section header，寻找 .kobj_info 段
    for i in range(e_shnum):
        sh_offset = e_shoff + i * e_shentsize
        sh_name = struct.unpack_from('<I', data, sh_offset + 0x00)[0]
        sh_file_offset = struct.unpack_from('<Q', data, sh_offset + 0x18)[0]
        sh_size = struct.unpack_from('<Q', data, sh_offset + 0x20)[0]

        # 从 string table 中读取 section 名称
        name_end = shstr_data.find(b'\x00', sh_name)
        if name_end == -1:
            name = shstr_data[sh_name:].decode('utf-8', errors='replace')
        else:
            name = shstr_data[sh_name:name_end].decode('utf-8', errors='replace')

        if name == '.kobj_info':
            kobj_section_offset = sh_file_offset
            kobj_section_size = sh_size
            break

    if kobj_section_offset is None:
        raise RuntimeError("kobj_info section not found in ELF")

    section_data = data[
        kobj_section_offset : kobj_section_offset + kobj_section_size
    ]

    # 每个条目 8 字节：uint32_t size, uint32_t align
    if len(section_data) % 8 != 0:
        raise RuntimeError("kobj_info section size not multiple of 8")

    entries = []
    for offset in range(0, len(section_data), 8):
        size, align = struct.unpack_from('<II', section_data, offset)
        entries.append((size, align))

    return entries


def generate_info_content(types, entries) -> str:
    """
    生成 .info 文件内容
    """
    if len(types) != len(entries):
        raise RuntimeError("type count and entry count mismatch")

    # 为每个类型生成 POD 结构体定义
    type_defs = []
    for type_name, (size, align) in zip(types, entries):
        type_def = f"""
typedef struct {type_name} {{
    __attribute__((aligned({align})))
    char opaque[{size}];
}} {type_name};
"""
        type_defs.append(type_def)

    return "\n".join(type_defs)


def main():
    opts, rest = parse_script_options(sys.argv[1:])

    if 'config_root' not in opts or 'config_file' not in opts:
        print("Error: --config-root and --config-file are required", file=sys.stderr)
        sys.exit(1)

    if opts.get('config_list'):
        config_list_mode(opts['config_root'], opts['config_file'])
    else:
        if 'config_build' not in opts:
            print("Error: --config-build is required in launcher mode", file=sys.stderr)
            sys.exit(1)
        launcher_mode(
            opts['config_root'],
            opts['config_file'],
            opts['config_build'],
            rest
        )


if __name__ == '__main__':
    main()