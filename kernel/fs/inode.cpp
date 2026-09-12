/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "inode.hpp"
#include <cpp/heap.hpp>
#include <kl/utility.hpp>

namespace {
    struct InodeLru {
        ListHead list;
        Spinlock lock;
    } inode_lru;
}

Inode::Inode(
    SuperBlockRef sb,
    struct inode_operations *ops,
    struct file_operations *fop,
    ino_t ino
) {
    m_info.m_raw.ino = ino;
    m_info.m_raw.sb = KL::move(sb);
    m_info.m_raw.ops = ops;
    m_info.m_raw.fop = fop;
}

Inode::~Inode() = default;

void Inode::ref() {
    uint64_t old = atomic_fetch_add(&m_count, 1);

    if (old == 0) {
        inode_lru.lock.lock();
        if (!m_lru.empty())
            m_lru.del_init();
        inode_lru.lock.unlock();
    }
}

void Inode::unref() {
    uint64_t old = atomic_fetch_sub(&m_count, 1);

    if (old == 1) {
        inode_lru.lock.lock();

        if (atomic_load(&m_count) == 0 && m_lru.empty())
            inode_lru.list.add_tail(&m_lru);

        inode_lru.lock.unlock();
    }
}

const InodeInfo& Inode::info() const {
    return m_info;
}

InodeLockInfo& Inode::lock_info() {
    return m_lock_info;
}

Spinlock& Inode::lock() {
    return m_lock;
}

InodeLock::InodeLock(const InodeRef& ref)
    : Base(
          ref,
          ref->m_lock_info.m_raw,
          ref->m_lock
      ) {}

InodeLockInfoRaw& InodeLock::raw() {
    return Base::raw();
}