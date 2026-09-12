/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "dentry.hpp"
#include "hash.hpp"
#include <cpp/heap.hpp>
#include <cpp/enum.hpp>
#include <cpp/klib.hpp>

namespace {
    struct DentryLru {
        ListHead list;
        Spinlock lock;
    } dentry_lru;
}

int Dentry::init(
    const DentryRef& parent,
    const char *name,
    size_t len,
    dentry_flags_t flags
) {
    m_info.m_raw.parent = parent.operator->();
    parent->ref();

    char *name_copy = kheap_new<char[]>(len + 1);
    if (!name_copy) {
        parent->unref();
        m_info.m_raw.parent = nullptr;
        return -ENOMEM;
    }

    memcpy(name_copy, name, len);
    name_copy[len] = '\0';

    m_info.m_raw.name.name = name_copy;
    m_info.m_raw.name.len = len;
    m_info.m_raw.name.hash = vfs_hash_name(name_copy, len);

    DentryLock lock(DentryRef(this));
    lock.raw().flags = flags;

    return 0;
}

void Dentry::ref() {
    uint64_t old = atomic_fetch_add(&m_count, 1);

    if (old == 0) {
        dentry_lru.lock.lock();
        if (!m_lru.empty())
            m_lru.del_init();
        dentry_lru.lock.unlock();
    }
}

void Dentry::unref() {
    uint64_t old = atomic_fetch_sub(&m_count, 1);

    if (old == 1) {
        dentry_lru.lock.lock();

        if (atomic_load(&m_count) == 0 && m_lru.empty())
            dentry_lru.list.add_tail(&m_lru);

        dentry_lru.lock.unlock();
    }
}

void vfs_dentry_attach(const DentryRef& parent, const DentryRef& child) {
    DentryLock parent_lock(parent);
    DentryLock child_lock(child);

    parent_lock.raw().subdirs.add_tail(&child_lock.raw().child);
}

void vfs_dentry_detach(const DentryRef& child) {
    Dentry *parent = child.raw().parent;
    if (!parent)
        return;

    DentryRef parent_ref(parent);
    DentryLock parent_lock(parent_ref);
    DentryLock child_lock(child);

    child_lock.raw().child.del();
}