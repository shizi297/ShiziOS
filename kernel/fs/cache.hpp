/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "dentry.hpp"
#include "inode.hpp"
#include <cpp/hash.hpp>

// 初始化 dcache 哈希表
bool vfs_cache_dentry_init();

/**
 * 在 dcache 中查找 dentry
 *
 * @param parent 父目录 dentry
 * @param name 组件名
 * @param len 名称长度
 *
 * @return 找到的 dentry（已持有活跃引用）
 */
DentryRef vfs_cache_dentry_find(Dentry *parent, const char *name, size_t len);

/**
 * 将 dentry 加入 dcache
 *
 * @param dentry 要加入缓存的 dentry
 */
void vfs_cache_dentry_add(Dentry *dentry);

/**
 * 将 dentry 从 dcache 移除
 *
 * @param dentry 要从缓存移除的 dentry
 */
void vfs_cache_dentry_del(Dentry *dentry);

// 初始化 icache 哈希表
bool vfs_cache_inode_init();

/**
 * 在 icache 中查找 inode
 *
 * @param sb 超级块
 * @param ino inode 号
 *
 * @return 找到的 inode（已持有活跃引用）
 */
InodeRef vfs_cache_inode_find(SuperBlock *sb, ino_t ino);

/**
 * 将 inode 加入 icache
 *
 * @param inode 要加入缓存的 inode
 */
void vfs_cache_inode_add(Inode *inode);

/**
 * 将 inode 从 icache 移除
 *
 * @param inode 要从缓存移除的 inode
 */
void vfs_cache_inode_del(Inode *inode);