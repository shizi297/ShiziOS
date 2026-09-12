/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <spinlock.h>

class Spinlock : public spinlock_t {
public:
    Spinlock() {
        spinlock_init(this);
    }

    void lock() {
        spin_lock(this);
    }

    void unlock() {
        spin_unlock(this);
    }

    bool try_lock() {
        return spin_trylock(this);
    }
};

/**
 * 自旋锁保护的数据组合
 *
 * 将锁和受保护数据 Raw 组合在一起
 *
 * 访问权授予 Owner 和 Guard
 * Owner 是具体守卫类型，Guard 是 RAII 锁守卫
 *
 * @tparam Raw 被保护的数据类型
 * @tparam Owner 唯一有权使用该锁和数据的具体守卫类型
 */
template <typename Raw, typename Owner>
struct SpinlockInfo {
private:
    friend Owner;

    template <typename, typename>
    friend class Guard;

    Spinlock m_lock;
    Raw m_raw;
};