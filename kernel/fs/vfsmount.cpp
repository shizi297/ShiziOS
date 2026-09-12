/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "vfsmount.hpp"
#include <cpp/heap.hpp>
#include <cpp/enum.hpp>
#include <kl/utility.hpp>

namespace {
    RwLock g_mount_tree_lock;
    VfsMount *g_mount_root = nullptr;
}

VfsMount::VfsMount(
    SuperBlockRef sb,
    DentryRef root,
    DentryRef mountpoint,
    const VfsMountRef& parent,
    mount_flags_t flags
) {
    m_info.m_raw.sb = KL::move(sb);
    m_info.m_raw.root = KL::move(root);
    m_info.m_raw.mountpoint = KL::move(mountpoint);
    m_info.m_raw.flags = flags;

    // 先初始化节点自身的数据
    INIT_LIST_HEAD(&m_lock_info.m_raw.mounts);

    m_lock_info.m_raw.parent = nullptr;

    // 节点完整后再挂入树，并标记挂载点
    if (parent) {
        VfsMountLock<false> guard(VfsMountRef(this));
        guard.attach_to_parent(parent, VfsMountRef(this));
    }
}

VfsMount::~VfsMount() {}

void VfsMount::ref() {
    atomic_fetch_add(&m_count, 1);
}

void VfsMount::unref() {
    if (atomic_fetch_sub(&m_count, 1) != 1)
        return;

    /*
     * 计数归零，进入销毁流程
     * 不创建 VfsMountRef 或 VfsMountLock，避免对象复活
     */
    g_mount_tree_lock.write_lock();

    VfsMount *parent = m_lock_info.m_raw.parent;
    if (parent) {
        // 从父节点的子挂载链表摘除
        this->del();
        m_lock_info.m_raw.parent = nullptr;
    }

    // 清除挂载点标志
    if (m_info.m_raw.mountpoint) {
        // 挂载树锁先于 dentry 锁获取，锁顺序固定
        DentryLock dentry_lock(m_info.m_raw.mountpoint);
        dentry_lock.raw().flags &= ~DCACHE_MOUNTED;
    }

    // 如果销毁的是根挂载，清空全局根指针
    if (g_mount_root == this) {
        g_mount_root = nullptr;
    }

    g_mount_tree_lock.write_unlock();

    kheap_delete(this);
}

template <bool IsRead>
VfsMountLock<IsRead>::VfsMountLock(VfsMountRef ref)
    : RwLockAdapter<IsRead>(g_mount_tree_lock),
      Guard<VfsMountRef, typename VfsMountLock<IsRead>::Raw, RwLockAdapter<IsRead>>(
          ref,
          ref->m_lock_info.m_raw,
          *static_cast<RwLockAdapter<IsRead>*>(this)
      ) {}

template <bool IsRead>
VfsMountRef VfsMountLock<IsRead>::find(DentryRef mountpoint) requires VfsMountLock_must_be_read<IsRead> {
    // 入口先检查是否为挂载点
    {
        DentryLock dentry_lock(mountpoint);
        if (!(dentry_lock.raw().flags & DCACHE_MOUNTED))
            return VfsMountRef(nullptr);
    }

    VfsMount *found = nullptr;
    const VfsMount *curr = g_mount_root;

    while (curr) {
        const VfsMountInfoRaw& info = curr->info().m_raw;
        const VfsMountLockInfoRaw *raw = &curr->m_lock_info.m_raw;

        // 检查当前节点的挂载点是否匹配
        if (info.mountpoint && &*info.mountpoint == &*mountpoint) {
            found = const_cast<VfsMount *>(curr);
            break;
        }

        // 优先下降到子挂载链表
        if (!raw->mounts.empty()) {
            curr = static_cast<const VfsMount *>(raw->mounts.next);
        } else {
            // 当前层已遍历完，回溯到父挂载
            while (raw->parent &&
                   curr->next == &raw->parent->m_lock_info.m_raw.mounts) {
                curr = raw->parent;
                raw = &curr->m_lock_info.m_raw;
            }

            // 回溯到父节点后，继续访问父节点的下一个兄弟节点
            if (raw->parent) {
                curr = static_cast<const VfsMount *>(curr->next);
            } else {
                break;
            }
        }
    }

    return VfsMountRef(found);
}

template <bool IsRead>
void VfsMountLock<IsRead>::set_root(VfsMountRef root) requires VfsMountLock_must_be_write<IsRead> {
    VfsMount *old_root = g_mount_root;

    // 先增加新根引用，再释放旧根引用
    // 防止新旧根是同一个对象时被提前释放
    if (root)
        root->ref();

    g_mount_root = root.operator->();

    if (old_root)
        old_root->unref();
}

template <bool IsRead>
void VfsMountLock<IsRead>::attach_to_parent(VfsMountRef parent, VfsMountRef child) requires VfsMountLock_must_be_write<IsRead> {
    if (!parent)
        return;

    // 标记子挂载的挂载点，路径遍历遇到该 dentry 时需要跨越挂载
    if (child.raw().mountpoint) {
        // 挂载树锁先于 dentry 锁获取，锁顺序固定
        DentryLock dentry_lock(child.raw().mountpoint);
        dentry_lock.raw().flags |= DCACHE_MOUNTED;
    }

    // 父节点持有子节点引用，防止子节点在挂载树中时被销毁
    child->ref();
    parent->m_lock_info.m_raw.mounts.add_tail(child.operator->());
    child->m_lock_info.m_raw.parent = parent.operator->();
}

template <bool IsRead>
void VfsMountLock<IsRead>::detach_from_parent(VfsMountRef child) requires VfsMountLock_must_be_write<IsRead> {
    VfsMount *parent = child->m_lock_info.m_raw.parent;
    if (!parent)
        return;

    // 清除挂载点标志
    if (child.raw().mountpoint) {
        // 挂载树锁先于 dentry 锁获取，锁顺序固定
        DentryLock dentry_lock(child.raw().mountpoint);
        dentry_lock.raw().flags &= ~DCACHE_MOUNTED;
    }

    // 从父链表摘除后，释放父节点对子节点的引用
    child->del();
    child->m_lock_info.m_raw.parent = nullptr;
    child->unref();
}

int vfsmount_get_root(VfsMountRef *out) {
    if (!out)
        return -EINVAL;

    g_mount_tree_lock.read_lock();

    VfsMount *root = g_mount_root;
    if (!root) {
        g_mount_tree_lock.read_unlock();
        return -ENOENT;
    }

    /*
     * 在持读锁期间直接构造输出引用
     * 读锁阻塞写锁，因此 g_mount_root 不会被并发销毁
     * VfsMountRef 构造函数会增加引用计数，保证解锁后对象继续存活
     */
    new (out) VfsMountRef(root);

    g_mount_tree_lock.read_unlock();

    return 0;
}

bool vfsmount_has_child(ListHead *head) {
    return !head->empty();
}

void vfsmount_init() {
    new (&g_mount_tree_lock) RwLock();
}

// 显式实例化模板
template class VfsMountLock<true>;
template class VfsMountLock<false>;