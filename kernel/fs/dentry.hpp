/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "inode.hpp"
#include <cpp/spinlock.hpp>
#include <cpp/list.hpp>
#include <cpp/heap.hpp>
#include <cpp/enum.hpp>
#include <cpp/refptr.hpp>
#include <cpp/klib.hpp>
#include <stdatomic.h>

// 目录项标志
typedef enum dentry_flags {
    DCACHE_NONE     = 0,
    DCACHE_MOUNTED  = 1 << 0,   // 挂载点
} dentry_flags_t;

/**
 * 目录项的只读信息
 *
 * 这些字段在目录项初始化后保持不变
 * 直到目录项销毁
 */
struct DentryInfoRaw {
    struct qstr name{};                     // 目录项名称
    Dentry *parent = nullptr;               // 父目录项指针
    struct dentry_operations *ops = nullptr; // 目录项操作表
};

/**
 * 目录项只读信息的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 Dentry 和 DentryRef 可以获取
 */
using DentryInfo = Vault<DentryInfoRaw, Dentry, DentryRef>;

/**
 * 目录项锁保护数据
 *
 * 这些字段只能在持锁时访问
 */
struct DentryLockInfoRaw {
    InodeRef inode;                         // 目录项对应的 inode
    dentry_flags_t flags = DCACHE_NONE;     // 状态标志
    ListHead subdirs;                       // 子目录项链表头
    ListHead child;                         // 父目录的子链表节点
};

/**
 * 目录项锁保护数据的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 Dentry 和 DentryLock 可以获取
 */
using DentryLockInfo = Vault<DentryLockInfoRaw, Dentry, DentryLock>;

/**
 * 文件系统中的一个目录项
 *
 * 路径解析的基本单位
 * 管理自身的生命周期
 * 调用者通过 DentryRef 持有活跃引用
 * 通过 DentryLock 短期访问可变字段
 */
class Dentry : public HlistNode {
public:
    Dentry() {}

    ~Dentry() {
        if (m_info.m_raw.name.name)
            kheap_delete(m_info.m_raw.name.name);

        if (m_info.m_raw.parent)
            m_info.m_raw.parent->unref();
    }

    Dentry(const Dentry&) = delete;
    Dentry& operator=(const Dentry&) = delete;
    Dentry(Dentry&&) = delete;
    Dentry& operator=(Dentry&&) = delete;

    /**
     * @param parent 父目录 dentry
     * @param name 组件名
     * @param len 名称长度
     * @param flags 初始状态标志
     */
    int init(
        const DentryRef& parent,
        const char *name,
        size_t len,
        dentry_flags_t flags = DCACHE_NONE
    );

    void ref();

    void unref();

    /**
     * 获取目录项只读信息
     *
     * @return 只读信息数据盒
     */
    const DentryInfo& info() const {
        return m_info;
    }

    /**
     * 获取锁保护数据的数据盒
     *
     * @return 锁保护数据数据盒
     */
    DentryLockInfo& lock_info() {
        return m_lock_info;
    }

private:
    friend class DentryLock;

    DentryInfo m_info;                   // 只读信息
    Spinlock m_lock;                     // 保护可变数据
    DentryLockInfo m_lock_info;          // 锁保护数据
    ListHead m_lru;                      // LRU 链表节点
    atomic_uint m_count = 1;             // 引用计数
};

/**
 * Dentry 的持锁引用
 *
 * 用于自动获取锁
 * 安全访问数据
 */
class DentryLock : public Guard<DentryRef, DentryLockInfoRaw, Spinlock> {
public:
    using Base = Guard<DentryRef, DentryLockInfoRaw, Spinlock>;

    explicit DentryLock(const DentryRef& ref)
        : Base(
              ref,
              ref->m_lock_info.m_raw,
              ref->m_lock
          ) {}

    // 获取锁保护数据
    DentryLockInfoRaw& raw() {
        return Base::raw();
    }
};

/**
 * 挂到父目录 subdirs 链表
 *
 * @param parent 父目录 dentry
 * @param child 子目录 dentry
 */
void vfs_dentry_attach(const DentryRef& parent, const DentryRef& child);

/**
 * 从父目录 subdirs 链表摘除
 *
 * @param child 子目录 dentry
 */
void vfs_dentry_detach(const DentryRef& child);