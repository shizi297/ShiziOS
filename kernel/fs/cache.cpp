/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "cache.hpp"
#include "hash.hpp"
#include <cpp/hash.hpp>
#include <cpp/heap.hpp>
#include <cpp/rwlock.hpp>
#include <heap.h>
#include <minmax.h>
#include <klibc.h>

#define VFS_HASH_MIN 256
#define VFS_HASH_MAX (1 << 18)

namespace {
    HashTable<Dentry, dentry_key> *g_dcache_hash = nullptr;
    HashTable<Inode, inode_key> *g_icache_hash = nullptr;
    RwLock g_dcache_lock;
    RwLock g_icache_lock;

    /**
     * 根据内存规模和对象大小计算哈希桶数量
     *
     * @param obj_size 对象大小
     * @param scale 对象数量缩放系数
     *
     * @return 2 的幂的桶数量
     */
    uint64_t vfs_get_hash_size(uint64_t obj_size, uint64_t scale) {
        uint64_t total_pages = kheap_max_page();
        uint64_t objs_per_page = PAGE_SIZE / obj_size;
        uint64_t max_objs = total_pages * objs_per_page;
        uint64_t buckets = max_objs / scale;

        buckets = clamp(buckets, (uint64_t)VFS_HASH_MIN, (uint64_t)VFS_HASH_MAX);

        if (buckets == 0) {
            buckets = 1;
        } else {
            buckets--;
            buckets |= buckets >> 1;
            buckets |= buckets >> 2;
            buckets |= buckets >> 4;
            buckets |= buckets >> 8;
            buckets |= buckets >> 16;
            buckets |= buckets >> 32;
            buckets++;
        }

        return buckets;
    }
}

bool vfs_cache_dentry_init() {
    if (g_dcache_hash)
        return true;

    size_t bucket_count = vfs_get_hash_size(sizeof(Dentry), 8);
    hlist_head *buckets = kheap_new<hlist_head[]>(bucket_count);
    if (!buckets)
        return false;

    g_dcache_hash = kheap_create<HashTable<Dentry, dentry_key>>(
        buckets,
        bucket_count,
        vfs_hash_dentry_key,
        vfs_hash_dentry_eq,
        vfs_hash_dentry_get_key
    );

    if (!g_dcache_hash) {
        kheap_delete(buckets);
        return false;
    }

    new (&g_dcache_lock) RwLock();

    return true;
}

DentryRef vfs_cache_dentry_find(Dentry *parent, const char *name, size_t len) {
    if (!g_dcache_hash)
        return DentryRef(nullptr);

    struct dentry_key key;
    key.parent = parent;
    key.name.name = name;
    key.name.len = len;
    key.name.hash = vfs_hash_name(name, len);

    g_dcache_lock.read_lock();

    Dentry *dentry = g_dcache_hash->find(&key);
    DentryRef ref(dentry);

    g_dcache_lock.read_unlock();

    return ref;
}

void vfs_cache_dentry_add(Dentry *dentry) {
    if (!g_dcache_hash)
        return;

    struct dentry_key key = vfs_hash_dentry_get_key(dentry);

    g_dcache_lock.write_lock();
    g_dcache_hash->add(dentry, &key);
    g_dcache_lock.write_unlock();
}

void vfs_cache_dentry_del(Dentry *dentry) {
    if (!g_dcache_hash)
        return;

    g_dcache_lock.write_lock();
    g_dcache_hash->del(dentry);
    g_dcache_lock.write_unlock();
}

bool vfs_cache_inode_init() {
    if (g_icache_hash)
        return true;

    size_t bucket_count = vfs_get_hash_size(sizeof(Inode), 8);
    hlist_head *buckets = kheap_new<hlist_head[]>(bucket_count);
    if (!buckets)
        return false;

    g_icache_hash = kheap_create<HashTable<Inode, inode_key>>(
        buckets,
        bucket_count,
        vfs_hash_inode_key,
        vfs_hash_inode_eq,
        vfs_hash_inode_get_key
    );

    if (!g_icache_hash) {
        kheap_delete(buckets);
        return false;
    }

    new (&g_icache_lock) RwLock();

    return true;
}

InodeRef vfs_cache_inode_find(SuperBlock *sb, ino_t ino) {
    if (!g_icache_hash)
        return InodeRef(nullptr);

    struct inode_key key;
    key.sb = sb;
    key.ino = ino;

    g_icache_lock.read_lock();

    Inode *inode = g_icache_hash->find(&key);
    InodeRef ref(inode);

    g_icache_lock.read_unlock();

    return ref;
}

void vfs_cache_inode_add(Inode *inode) {
    if (!g_icache_hash)
        return;

    struct inode_key key = vfs_hash_inode_get_key(inode);

    g_icache_lock.write_lock();
    g_icache_hash->add(inode, &key);
    g_icache_lock.write_unlock();
}

void vfs_cache_inode_del(Inode *inode) {
    if (!g_icache_hash)
        return;

    g_icache_lock.write_lock();
    g_icache_hash->del(inode);
    g_icache_lock.write_unlock();
}