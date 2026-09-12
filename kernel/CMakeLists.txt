# 内核主构建文件

# 内核专用编译选项（C/C++ 通用）
set(KERNEL_FLAGS
    -DKERNEL
    -mno-red-zone
    -mcmodel=kernel
    -mgeneral-regs-only
    -fno-pic
    -ffunction-sections
    -fdata-sections
)

add_compile_options(${KERNEL_FLAGS})
foreach(flag -fno-exceptions -fno-rtti -fno-threadsafe-statics)
    add_compile_options($<$<COMPILE_LANGUAGE:CXX>:${flag}>)
endforeach()

# 内核专用包含路径
set(KERNEL_INCLUDE_DIRS
    ${CMAKE_CURRENT_SOURCE_DIR}/include
    ${CMAKE_CURRENT_SOURCE_DIR}/arch/x86_64/include
    ${CMAKE_CURRENT_SOURCE_DIR}
    ${CMAKE_CURRENT_SOURCE_DIR}/arch/x86_64
    ${CMAKE_CURRENT_SOURCE_DIR}/drivers/acpi/uacpi/include
    ${CMAKE_BINARY_DIR}/kobj
)

include_directories(${KERNEL_INCLUDE_DIRS})

# kobj 生成器路径
set(KOBJ_GENERATOR ${CMAKE_SOURCE_DIR}/scripts/kobj_gen.py)
set(KOBJ_CONFIG_FILE ${CMAKE_SOURCE_DIR}/config/kobject.ini)

# 监听脚本和配置文件变化，自动重新配置
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
    ${KOBJ_CONFIG_FILE}
    ${KOBJ_GENERATOR}
)

# 获取 kobj 生成所需的源文件列表和 section 名称
execute_process(
    COMMAND python3 ${KOBJ_GENERATOR}
        --config-list
        --config-root=${CMAKE_SOURCE_DIR}
        --config-file=${KOBJ_CONFIG_FILE}
    OUTPUT_VARIABLE KOBJ_CONFIG_LIST
    OUTPUT_STRIP_TRAILING_WHITESPACE
    ERROR_QUIET
)

set(KOBJ_IN_FILES "")
set(KOBJ_SECTIONS "")
if(KOBJ_CONFIG_LIST)
    string(REPLACE "\n" ";" KOBJ_CONFIG_LINES "${KOBJ_CONFIG_LIST}")
    foreach(line ${KOBJ_CONFIG_LINES})
        if(line MATCHES "^([^:]+):(.+)$")
            list(APPEND KOBJ_IN_FILES "${CMAKE_MATCH_1}")
            list(APPEND KOBJ_SECTIONS "${CMAKE_MATCH_2}")
        endif()
    endforeach()
endif()

# 拼出 .info 输出文件路径
set(KOBJ_INFO_FILES "")
foreach(section_name ${KOBJ_SECTIONS})
    list(APPEND KOBJ_INFO_FILES "${CMAKE_BINARY_DIR}/kobj/generated/${section_name}")
endforeach()

# 在配置阶段创建空 .info 文件，作为依赖图的引导
file(MAKE_DIRECTORY ${CMAKE_BINARY_DIR}/kobj/generated)
foreach(info_file ${KOBJ_INFO_FILES})
    if(NOT EXISTS ${info_file})
        file(WRITE ${info_file} "")
    endif()
endforeach()

if(KOBJ_IN_FILES)
    add_library(kobj_gen OBJECT ${KOBJ_IN_FILES})
    set_target_properties(kobj_gen PROPERTIES
        CXX_COMPILER_LAUNCHER "python3;${KOBJ_GENERATOR};--config-root=${CMAKE_SOURCE_DIR};--config-file=${KOBJ_CONFIG_FILE};--config-build=${CMAKE_BINARY_DIR}"
        INTERPROCEDURAL_OPTIMIZATION OFF
    )

    # 为每个源文件设置语言为 CXX
    foreach(src_file ${KOBJ_IN_FILES})
        set_source_files_properties(${src_file} PROPERTIES LANGUAGE CXX)
    endforeach()

    # 声明生成的 .info 文件为目标副产物
    set_target_properties(kobj_gen PROPERTIES
        BYPRODUCTS "${KOBJ_INFO_FILES}"
    )

    # 通过 FILE_SET 暴露生成的 .info 文件，自动传播包含路径和依赖
    target_sources(kobj_gen INTERFACE
        FILE_SET kobj_headers TYPE HEADERS
        BASE_DIRS ${CMAKE_BINARY_DIR}/kobj
        FILES ${KOBJ_INFO_FILES}
    )

    # 将生成的 .info 文件追加到 clean 目标
    set_property(DIRECTORY APPEND PROPERTY ADDITIONAL_CLEAN_FILES
        ${KOBJ_INFO_FILES}
    )
endif()

# 添加模块子目录
add_subdirectory(arch/x86_64)
add_subdirectory(drivers)
add_subdirectory(mm)
add_subdirectory(lib)
add_subdirectory(time)
add_subdirectory(task)
add_subdirectory(init)
add_subdirectory(ipc)
add_subdirectory(sync)
add_subdirectory(block)
add_subdirectory(fs)
add_subdirectory(exec)

# 测试模块
if(TEST)
    add_subdirectory(test)
endif()

# 让所有内核模块链接 kobj_gen，自动获得包含路径和生成依赖
target_link_libraries(x86_64_arch PRIVATE kobj_gen)
target_link_libraries(kernel_drivers PRIVATE kobj_gen)
target_link_libraries(kernel_mm PRIVATE kobj_gen)
target_link_libraries(kernel_lib PRIVATE kobj_gen)
target_link_libraries(kernel_time PRIVATE kobj_gen)
target_link_libraries(kernel_task PRIVATE kobj_gen)
target_link_libraries(kernel_init PRIVATE kobj_gen)
target_link_libraries(kernel_ipc PRIVATE kobj_gen)
target_link_libraries(kernel_sync PRIVATE kobj_gen)
target_link_libraries(kernel_block PRIVATE kobj_gen)
target_link_libraries(kernel_fs PRIVATE kobj_gen)
target_link_libraries(kernel_exec PRIVATE kobj_gen)
if(TEST)
    target_link_libraries(kernel_test PRIVATE kobj_gen)
endif()

# 链接生成内核
set(EMPTY_SOURCE ${CMAKE_CURRENT_BINARY_DIR}/empty.c)
file(WRITE ${EMPTY_SOURCE} "// Empty source file for linking libraries\n")
add_executable(kernel.elf ${EMPTY_SOURCE})

# 设置内核链接选项
target_link_options(kernel.elf
    PRIVATE
    -nostdlib
    -no-pie
    -T ${CMAKE_SOURCE_DIR}/linker.ld
    -Wl,--gc-sections
    -Wl,-z,start-stop-visibility=default
)

# 链接库到内核
target_link_libraries(kernel.elf
    -Wl,--whole-archive
    kernel_init
    x86_64_arch
    kernel_drivers
    kernel_mm
    kernel_lib
    kernel_time
    kernel_task
    kernel_ipc
    kernel_sync
    kernel_block
    kernel_fs
    kernel_exec
    libc
    $<$<BOOL:${TEST}>:kernel_test>
    -Wl,--no-whole-archive
)