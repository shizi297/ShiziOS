/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <cpp/list.hpp>
#include <hash.h>

/**
 * 类型安全的哈希表封装
 *
 * 使用具体对象类型和键类型，避免暴露 void*
 * 底层复用 C 哈希表的桶和节点管理
 */
template <typename Object, typename Key>
class HashTable {
public:
    using HashFn = uint32_t (*)(const Key *);
    using EqFn = bool (*)(const Key *, const Key *);
    using GetKeyFn = Key (*)(const Object *);

    /**
     * @param buckets 桶数组
     * @param bucket_count 桶数量
     * @param hash 键哈希函数
     * @param eq 键比较函数
     * @param get_key 从对象获取键的函数
     */
    HashTable(
        hlist_head *buckets,
        size_t bucket_count,
        HashFn hash,
        EqFn eq,
        GetKeyFn get_key
    ) : m_buckets(buckets),
        m_bucket_count(bucket_count),
        m_hash(hash),
        m_eq(eq),
        m_get_key(get_key) {}

    /**
     * 将对象插入哈希表
     *
     * @param obj 对象
     * @param key 对象对应的键
     */
    void add(Object *obj, const Key *key) {
        uint32_t h = m_hash(key);
        size_t idx = h & (m_bucket_count - 1);

        hlist_add_head(static_cast<HlistNode *>(obj), &m_buckets[idx]);
    }

    /**
     * 从哈希表移除对象
     *
     * @param obj 对象
     */
    void del(Object *obj) {
        hlist_del(static_cast<HlistNode *>(obj));
    }

    /**
     * 在哈希表中查找对象
     *
     * @param key 查找键
     *
     * @return 对象指针
     */
    Object *find(const Key *key) {
        uint32_t h = m_hash(key);
        size_t idx = h & (m_bucket_count - 1);

        struct hlist_head *head = &m_buckets[idx];
        struct hlist_node *pos;

        hlist_for_each(pos, head) {
            HlistNode *hnode = static_cast<HlistNode *>(pos);
            Object *obj = static_cast<Object *>(hnode);
            Key obj_key = m_get_key(obj);

            if (m_eq(key, &obj_key))
                return obj;
        }

        return nullptr;
    }

private:
    hlist_head *m_buckets;
    size_t m_bucket_count;
    HashFn m_hash;
    EqFn m_eq;
    GetKeyFn m_get_key;
};