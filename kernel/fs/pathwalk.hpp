/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "path.hpp"
#include <cpp/klib.hpp>

// 路径查找标志
typedef enum lookup_flags {
    LOOKUP_FOLLOW           = 1 << 0,   // 跟随符号链接
    LOOKUP_DIRECTORY        = 1 << 1,   // 要求最后组件是目录
    LOOKUP_CREATE_NEGATIVE  = 1 << 2,   // 路径不存在时创建负 dentry
} vfs_lookup_flags_t;

/**
 * 解析完整路径
 *
 * @param path 路径字符串
 * @param flags 查找标志
 * @param pwd 当前工作目录
 *
 * @return 解析后的路径
 */
Kresult<Path> vfs_pathwalk_lookup(
    const char *path,
    vfs_lookup_flags_t flags,
    const Path *pwd
);

/**
 * 解析到父目录并返回最后组件
 *
 * @param path 路径字符串
 * @param pwd 当前工作目录
 * @param name 输出最后组件名
 * @param len 输出最后组件长度
 *
 * @return 父目录路径
 */
Kresult<Path> vfs_pathwalk_parent(
    const char *path,
    const Path *pwd,
    const char **name,
    size_t *len
);