/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "dentry.hpp"
#include "superblock.hpp"
#include <cpp/list.hpp>
#include <cpp/rwlock.hpp>
#include <cpp/refptr.hpp>
#include <kl/type_traits.hpp>
#include <stdatomic.h>

/**
 * VfsMount 只读信息
 *
 * 这些字段在挂载完成后保持不变
 * 直到挂载点被卸载
 */
struct VfsMountInfoRaw {
    SuperBlockRef sb;                  // 超级块引用
    DentryRef root;                    // 根目录项引用
    DentryRef mountpoint;              // 挂载点目录项引用
    mount_flags_t flags = MS_NONE;     // 挂载标志
};

// VfsMount 只读锁概念
template <bool IsRead>
concept VfsMountLock_must_be_read = (IsRead == true);

// VfsMount 写锁概念
template <bool IsRead>
concept VfsMountLock_must_be_write = (IsRead == false);

/**
 * VfsMount 只读信息的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 VfsMount、VfsMountRef 以及 VfsMountLock 可以获取
 */
using VfsMountInfo = Vault<
    VfsMountInfoRaw,
    VfsMount,
    VfsMountRef,
    VfsMountLock<true>,
    VfsMountLock<false>
>;

/**
 * VfsMount 锁保护数据
 *
 * 这些字段只能在持有挂载树锁时访问
 * 由 VfsMountLock 提供访问入口
 */
struct VfsMountLockInfoRaw {
    VfsMount *parent = nullptr;                    // 父挂载
    ListHead mounts;                               // 子挂载链表头
};

/**
 * VfsMount 锁保护数据的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 VfsMount 和 VfsMountLock 可以获取
 */
using VfsMountLockInfo = Vault<VfsMountLockInfoRaw, VfsMount, VfsMountLock<true>, VfsMountLock<false>>;

/**
 * 已挂载的文件系统实例
 *
 * 表示一个挂载关系，同时作为挂载树节点
 * 调用者通过 VfsMountRef 持有活跃引用
 * 通过 VfsMountLock 短期访问锁保护数据
 */
class VfsMount : public ListHead {
public:
    /**
     * @param sb 所属超级块
     * @param root 被挂载文件系统的根目录项
     * @param mountpoint 挂载点目录项（根挂载为 nullptr）
     * @param parent 父挂载（根挂载为 nullptr）
     * @param flags 挂载标志
     */
    VfsMount(
        SuperBlockRef sb,
        DentryRef root,
        DentryRef mountpoint,
        const VfsMountRef& parent,
        mount_flags_t flags
    );

    ~VfsMount();

    VfsMount(const VfsMount&) = delete;
    VfsMount& operator=(const VfsMount&) = delete;
    VfsMount(VfsMount&&) = delete;
    VfsMount& operator=(VfsMount&&) = delete;

    void ref();

    void unref();

    /**
     * 获取挂载只读信息
     *
     * @return 只读信息数据盒
     */
    const VfsMountInfo& info() const {
        return m_info;
    }

    /**
     * 获取锁保护数据的数据盒
     *
     * @return 锁保护数据数据盒
     */
    VfsMountLockInfo& lock_info() {
        return m_lock_info;
    }

private:
    friend class VfsMountLock<true>;
    friend class VfsMountLock<false>;

    VfsMountInfo m_info;                    // 只读信息
    VfsMountLockInfo m_lock_info;           // 锁保护数据
    atomic_uint m_count = 1;                // 引用计数
};

/**
 * VfsMount 的持锁引用
 *
 * 通过模板参数选择读锁或写锁
 * 构造时获取锁，析构时释放锁
 */
template <bool IsRead>
class VfsMountLock
    : public RwLockAdapter<IsRead>,
      public Guard<
        VfsMountRef, 
        KL::conditional_t<IsRead, const VfsMountLockInfoRaw, VfsMountLockInfoRaw>, 
        RwLockAdapter<IsRead>
      >
{
public:
    using Raw = KL::conditional_t<IsRead, const VfsMountLockInfoRaw, VfsMountLockInfoRaw>;
    using Base = Guard<VfsMountRef, Raw, RwLockAdapter<IsRead>>;

    /**
     * @param ref 挂载活跃引用
     */
    explicit VfsMountLock(VfsMountRef ref);

    ~VfsMountLock() = default;

    VfsMountLock(const VfsMountLock&) = delete;
    VfsMountLock& operator=(const VfsMountLock&) = delete;
    VfsMountLock(VfsMountLock&&) = delete;
    VfsMountLock& operator=(VfsMountLock&&) = delete;

    /**
     * 获取锁保护数据
     *
     * @return 锁保护数据引用
     */
    Raw& raw() {
        return Base::raw();
    }

    /**
     * 根据挂载点查找挂载
     *
     * @param mountpoint 挂载点目录项
     *
     * @return 找到的挂载活跃引用
     */
    VfsMountRef find(DentryRef mountpoint) requires VfsMountLock_must_be_read<IsRead>;

    /**
     * 设置根挂载
     *
     * @param root 新的根挂载
     */
    void set_root(VfsMountRef root) requires VfsMountLock_must_be_write<IsRead>;

    /**
     * 将挂载节点挂到父挂载链表
     *
     * @param parent 父挂载
     * @param child 子挂载
     */
    void attach_to_parent(VfsMountRef parent, VfsMountRef child) requires VfsMountLock_must_be_write<IsRead>;

    /**
     * 将挂载节点从父挂载链表摘除
     *
     * @param child 子挂载
     */
    void detach_from_parent(VfsMountRef child) requires VfsMountLock_must_be_write<IsRead>;
};

/**
 * 获取全局根挂载
 *
 * @param out 输出根挂载引用，指向未构造的内存
 *
 * @return 0 表示成功，负错误码表示失败
 */
int vfsmount_get_root(VfsMountRef *out);

/**
 * 检查子挂载链表是否为空
 *
 * @param head 子挂载链表头
 */
bool vfsmount_has_child(ListHead *head);

// 初始化挂载模块
void vfsmount_init();