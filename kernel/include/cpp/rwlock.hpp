/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <rwlock.h>
#include <kl/type_traits.hpp>

class RwLock : public rwlock_t {
public:
    RwLock() {
        rwlock_init(this);
    }

    void read_lock() {
        rwlock_read_lock(this);
    }

    void read_unlock() {
        rwlock_read_unlock(this);
    }

    void write_lock() {
        rwlock_write_lock(this);
    }

    void write_unlock() {
        rwlock_write_unlock(this);
    }
};

/**
 * 读锁适配器
 *
 * 将 RwLock 的读锁 API 适配为统一的 lock/unlock 接口
 * 供 Guard 使用
 */
class RwLock_R {
public:
    explicit RwLock_R(RwLock& lock) : m_lock(&lock) {}

    void lock() {
        m_lock->read_lock();
    }

    void unlock() {
        m_lock->read_unlock();
    }

private:
    RwLock *m_lock;
};

/**
 * 写锁适配器
 *
 * 将 RwLock 的写锁 API 适配为统一的 lock/unlock 接口
 * 供 Guard 使用
 */
class RwLock_W {
public:
    explicit RwLock_W(RwLock& lock) : m_lock(&lock) {}

    void lock() {
        m_lock->write_lock();
    }

    void unlock() {
        m_lock->write_unlock();
    }

private:
    RwLock *m_lock;
};

/**
 * 读写锁适配器
 *
 * 将 RwLock 的读写锁接口统一为 lock / unlock
 * 供 Guard 通过模板参数选择读锁或写锁模式
 *
 * @tparam IsRead true 使用读锁，false 使用写锁
 */
template <bool IsRead>
class RwLockAdapter {
public:
    explicit RwLockAdapter(RwLock& lock)
        : m_lock(lock) {}

    void lock() {
        if constexpr (IsRead) {
            m_lock.read_lock();
        } else {
            m_lock.write_lock();
        }
    }

    void unlock() {
        if constexpr (IsRead) {
            m_lock.read_unlock();
        } else {
            m_lock.write_unlock();
        }
    }

    RwLockAdapter(const RwLockAdapter&) = delete;
    RwLockAdapter& operator=(const RwLockAdapter&) = delete;

    RwLockAdapter(RwLockAdapter&&) = default;
    RwLockAdapter& operator=(RwLockAdapter&&) = default;

private:
    RwLock& m_lock;
};