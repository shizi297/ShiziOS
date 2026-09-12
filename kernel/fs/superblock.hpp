/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "dentry.hpp"
#include <cpp/spinlock.hpp>
#include <cpp/list.hpp>
#include <cpp/refptr.hpp>
#include <kl/utility.hpp>
#include <stdatomic.h>
#include <cpp/klib.hpp>
#include <cpp/heap.hpp>

/**
 * SuperBlock 只读信息
 *
 * 这些字段在挂载完成后保持不变
 * 直到超级块被销毁
 */
struct SuperBlockInfoRaw {
    DentryRef root;                             // 根目录项引用
    dev_t dev = 0;                              // 设备号
    mount_flags_t flags = MS_NONE;              // 挂载标志
    uint32_t block_size = 0;                    // 块大小
    uint8_t block_size_bits = 0;                // 块大小的位数
    uint32_t magic = 0;                         // 文件系统魔数
    void *private_data = nullptr;               // 文件系统私有数据
    struct file_system_type *type = nullptr;    // 文件系统类型
    struct super_operations *ops = nullptr;     // 超级块操作表
};

/**
 * SuperBlock 只读信息的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 SuperBlock 和 SuperBlockRef 可以获取
 */
using SuperBlockInfo = Vault<SuperBlockInfoRaw, SuperBlock, SuperBlockRef>;

/**
 * SuperBlock 锁保护数据
 *
 * 这些字段只能在持锁时访问
 * 由 SuperBlockLock 提供访问入口
 */
struct SuperBlockLockInfoRaw {
    ListHead inodes;                            // 已加载的 inode 链表头
};

/**
 * SuperBlock 锁保护数据的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 SuperBlock 和 SuperBlockLock 可以获取
 */
using SuperBlockLockInfo = Vault<SuperBlockLockInfoRaw, SuperBlock, SuperBlockLock>;

/**
 * 文件系统实例
 *
 * 表示一个已挂载的文件系统
 * 管理自身的生命周期
 * 调用者通过 SuperBlockRef 持有活跃引用
 * 通过 SuperBlockLock 短期访问可变字段
 */
class SuperBlock {
public:
    /**
     * @param root 根目录项
     * @param dev 设备号
     * @param flags 挂载标志
     * @param block_size 块大小
     * @param block_size_bits 块大小的位数
     * @param magic 文件系统魔数
     * @param private_data 文件系统私有数据
     * @param type 文件系统类型
     * @param ops 超级块操作表
     */
    SuperBlock(
        DentryRef root,
        dev_t dev,
        mount_flags_t flags,
        uint32_t block_size,
        uint8_t block_size_bits,
        uint32_t magic,
        void *private_data,
        struct file_system_type *type,
        struct super_operations *ops
    ) {
        m_info.m_raw.root = KL::move(root);
        m_info.m_raw.dev = dev;
        m_info.m_raw.flags = flags;
        m_info.m_raw.block_size = block_size;
        m_info.m_raw.block_size_bits = block_size_bits;
        m_info.m_raw.magic = magic;
        m_info.m_raw.private_data = private_data;
        m_info.m_raw.type = type;
        m_info.m_raw.ops = ops;
    }

    ~SuperBlock() {}

    SuperBlock(const SuperBlock&) = delete;
    SuperBlock& operator=(const SuperBlock&) = delete;
    SuperBlock(SuperBlock&&) = delete;
    SuperBlock& operator=(SuperBlock&&) = delete;

    void ref() {
        atomic_fetch_add(&m_count, 1);
    }

    void unref() {
        if (atomic_fetch_sub(&m_count, 1) == 1)
            kheap_delete(this);
    }

    /**
     * 获取超级块只读信息
     *
     * @return 只读信息数据盒
     */
    const SuperBlockInfo& info() const {
        return m_info;
    }

    /**
     * 获取锁保护数据的数据盒
     *
     * @return 锁保护数据数据盒
     */
    SuperBlockLockInfo& lock_info() {
        return m_lock_info;
    }

    /**
     * 获取超级块内部锁
     *
     * @return 锁引用
     */
    Spinlock& lock() {
        return m_lock;
    }

private:
    friend class SuperBlockLock;

    SuperBlockInfo m_info; // 只读信息
    Spinlock m_lock; // 保护可变数据
    SuperBlockLockInfo m_lock_info; // 锁保护数据
    atomic_uint m_count = 1; // 引用计数
};

/**
 * SuperBlock 的持锁引用
 *
 * 用于自动获取锁
 * 安全访问数据
 */
class SuperBlockLock : public Guard<SuperBlockRef, SuperBlockLockInfoRaw, Spinlock> {
public:
    using Base = Guard<SuperBlockRef, SuperBlockLockInfoRaw, Spinlock>;

    explicit SuperBlockLock(const SuperBlockRef& ref)
        : Base(
              ref,
              ref->m_lock_info.m_raw,
              ref->m_lock
          ) {}

    // 获取锁保护数据
    SuperBlockLockInfoRaw& raw() {
        return Base::raw();
    }
};