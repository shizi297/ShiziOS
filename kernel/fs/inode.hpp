/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "superblock.hpp"
#include <cpp/spinlock.hpp>
#include <cpp/list.hpp>
#include <cpp/refptr.hpp>
#include <cpp/klib.hpp>
#include <stdatomic.h>

/**
 * 硬链接计数
 *
 * 只允许通过自增和自减修改
 * 禁止直接赋值
 * 默认构造时自动初始化为 0
 */
class Nlink {
public:
    Nlink& operator++() {
        ++m_value;
        return *this;
    }

    Nlink operator++(int) {
        Nlink tmp = *this;
        ++m_value;
        return tmp;
    }

    Nlink& operator--() {
        --m_value;
        return *this;
    }

    Nlink operator--(int) {
        Nlink tmp = *this;
        --m_value;
        return tmp;
    }

    operator nlink_t() const {
        return m_value;
    }

    Nlink& operator=(const Nlink&) = delete;
    Nlink& operator+=(nlink_t) = delete;
    Nlink& operator-=(nlink_t) = delete;

private:
    nlink_t m_value = 0;
};

/**
 * Inode 只读信息
 *
 * 这些字段在 inode 初始化后保持不变
 * 直到 inode 销毁
 */
struct InodeInfoRaw {
    ino_t ino{};                                  // 索引节点号
    SuperBlockRef sb;                             // 所属超级块
    struct inode_operations *ops = nullptr;       // 索引节点操作表
    struct file_operations *fop = nullptr;        // 文件操作表
};

/**
 * Inode 只读信息的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 Inode 和 InodeRef 可以获取
 */
using InodeInfo = Vault<InodeInfoRaw, Inode, InodeRef>;

/**
 * Inode 锁保护数据
 *
 * 这些字段只能在持锁时访问
 * 由 InodeLock 提供访问入口
 */
struct InodeLockInfoRaw {
    mode_t mode = S_NONE;                          // 文件模式
    uid_t uid = 0;                            // 属主用户 ID
    gid_t gid = 0;                            // 属主组 ID
    off_t size = 0;                           // 文件大小
    struct timespec atime {};                 // 最后访问时间
    struct timespec mtime {};                 // 最后修改时间
    struct timespec ctime {};                 // 最后状态改变时间
    blkcnt_t blocks = 0;                      // 占用的块数
    Nlink nlink;                              // 硬链接数
    dev_t rdev = 0;                           // 设备号
    void *private_data = nullptr;             // 文件系统私有数据
};

/**
 * Inode 锁保护数据的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 Inode 和 InodeLock 可以获取
 */
using InodeLockInfo = Vault<InodeLockInfoRaw, Inode, InodeLock>;

/**
 * 文件系统中的一个索引节点
 *
 * 存储文件元数据
 * 管理自身的生命周期
 * 调用者通过 InodeRef 持有活跃引用
 * 通过 InodeLock 短期访问可变字段
 */
class Inode : public HlistNode, public ListHead {
public:
    /**
     * @param sb 所属超级块
     * @param ops 索引节点操作表
     * @param fop 文件操作表
     * @param ino 索引节点号
     */
    Inode(
        SuperBlockRef sb,
        struct inode_operations *ops,
        struct file_operations *fop,
        ino_t ino
    );

    ~Inode();

    Inode(const Inode&) = delete;
    Inode& operator=(const Inode&) = delete;
    Inode(Inode&&) = delete;
    Inode& operator=(Inode&&) = delete;

    void ref();

    void unref();

    const InodeInfo& info() const;

    InodeLockInfo& lock_info();

    Spinlock& lock();

private:
    friend class InodeLock;

    InodeInfo m_info;                        // 只读信息
    Spinlock m_lock;                         // 保护可变数据
    InodeLockInfo m_lock_info;               // 锁保护数据
    ListHead m_lru;                          // LRU 链表节点
    atomic_uint m_count = 1;                 // 引用计数
};

/**
 * Inode 的持锁引用
 *
 * 用于安全持锁访问数据
 */
class InodeLock : public Guard<InodeRef, InodeLockInfoRaw, Spinlock> {
public:
    using Base = Guard<InodeRef, InodeLockInfoRaw, Spinlock>;

    explicit InodeLock(const InodeRef& ref);

    InodeLockInfoRaw& raw();
};