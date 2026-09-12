/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"

// 用于 dentry 哈希缓存的键
struct dentry_key {
    Dentry *parent;
    struct qstr name;
};

// 用于 inode 哈希缓存的键
struct inode_key {
    SuperBlock *sb;
    ino_t ino;
};

/**
 * 计算字符串的哈希值
 *
 * @param name 字符串
 * @param len 字符串长度
 *
 * @return 32 位哈希值
 */
uint32_t vfs_hash_name(const char *name, unsigned int len);

/**
 * 计算 dentry 键的哈希值
 *
 * @param key dentry 键
 *
 * @return 32 位哈希值
 */
uint32_t vfs_hash_dentry_key(const struct dentry_key *key);

/**
 * 比较两个 dentry 键是否相等
 *
 * @param a dentry 键
 * @param b dentry 键
 */
bool vfs_hash_dentry_eq(const struct dentry_key *a, const struct dentry_key *b);

/**
 * 获取 dentry 的缓存键
 *
 * @param dentry 目录项
 *
 * @return dentry 键
 */
struct dentry_key vfs_hash_dentry_get_key(const Dentry *dentry);

/**
 * 计算 inode 键的哈希值
 *
 * @param key inode 键
 *
 * @return 32 位哈希值
 */
uint32_t vfs_hash_inode_key(const struct inode_key *key);

/**
 * 比较两个 inode 键是否相等
 *
 * @param a inode 键
 * @param b inode 键
 */
bool vfs_hash_inode_eq(const struct inode_key *a, const struct inode_key *b);

/**
 * 获取 inode 的缓存键
 *
 * @param inode 索引节点
 *
 * @return inode 键
 */
struct inode_key vfs_hash_inode_get_key(const Inode *inode);