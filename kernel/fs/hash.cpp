/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "hash.hpp"
#include "dentry.hpp"
#include "inode.hpp"
#include "superblock.hpp"

uint32_t vfs_hash_name(const char *name, unsigned int len) {
    uint32_t hash = 0;
    while (len--)
        hash = (hash << 5) + hash + *name++;
    return hash;
}

uint32_t vfs_hash_dentry_key(const struct dentry_key *key) {
    uint32_t h;

    h = (uint32_t)(uintptr_t)key->parent ^ key->name.hash;
    h *= 0x9e370001u;
    return h;
}

bool vfs_hash_dentry_eq(const struct dentry_key *a, const struct dentry_key *b) {
    if (a->parent != b->parent)
        return false;

    if (a->name.len != b->name.len)
        return false;

    if (a->name.hash != b->name.hash)
        return false;

    return !memcmp(a->name.name, b->name.name, a->name.len);
}

struct dentry_key vfs_hash_dentry_get_key(const Dentry *dentry) {
    struct dentry_key key;

    DentryRef ref(const_cast<Dentry *>(dentry));
    key.parent = ref.raw().parent;
    key.name = ref.raw().name;
    return key;
}

uint32_t vfs_hash_inode_key(const struct inode_key *key) {
    uint32_t h;

    SuperBlockRef sb_ref(key->sb);
    h = (uint32_t)sb_ref.raw().dev;
    h += (uint32_t)key->ino;
    h *= 0x9e370001u;
    return h;
}

bool vfs_hash_inode_eq(const struct inode_key *a, const struct inode_key *b) {
    SuperBlockRef a_sb(a->sb);
    SuperBlockRef b_sb(b->sb);

    return (a_sb.raw().dev == b_sb.raw().dev) && (a->ino == b->ino);
}

struct inode_key vfs_hash_inode_get_key(const Inode *inode) {
    struct inode_key key;

    InodeRef ref(const_cast<Inode *>(inode));
    key.sb = &*ref.raw().sb;
    key.ino = ref.raw().ino;
    return key;
}