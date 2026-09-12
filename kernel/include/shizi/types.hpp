/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "types.h"
#include <kl/type_traits.hpp>
#include <kl/utility.hpp>

/**
 * C++ 内部错误结果类型
 *
 * 成功时 m_val 有效，失败时 m_err 为错误码
 * 调用者必须通过宏检查错误
 */
template <typename T>
class Kresult {
public:
    Kresult()
        : m_err(0), m_val{} {}

    Kresult(Kresult&& other) noexcept
        : m_err(other.m_err), m_val(KL::move(other.m_val)) {
        other.m_err = 0;
    }

    Kresult& operator=(Kresult&& other) noexcept {
        if (this != &other) {
            m_err = other.m_err;
            m_val = KL::move(other.m_val);
            other.m_err = 0;
        }
        return *this;
    }

    Kresult(const Kresult&) = delete;
    Kresult& operator=(const Kresult&) = delete;

    static Kresult ok(T value) {
        Kresult res;
        res.m_err = 0;
        res.m_val = KL::move(value);
        return res;
    }

    static Kresult err(int error) {
        Kresult res;
        res.m_err = error;
        return res;
    }

    bool is_ok() const {
        return m_err == 0;
    }

    template <typename... Args>
    bool is_ok(Args... args) const {
        return ((m_err == args) || ...);
    }

    bool is_err() const {
        return m_err != 0;
    }

    template <typename... Args>
    bool is_err(Args... args) const {
        return ((m_err == args) || ...);
    }

    int error() const {
        return m_err;
    }

    T& value() {
        return m_val;
    }

    const T& value() const {
        return m_val;
    }

private:
    int m_err;
    T m_val;
};

// 用于在宏中自动适配不同的 Kresult<T>
class ErrorProxy {
public:
    ErrorProxy(int error) : m_error(error) {}

    template <typename T>
    operator Kresult<T>() const {
        return Kresult<T>::err(m_error);
    }

private:
    int m_error;
};

/**
 * 通用锁守卫
 *
 * 构造时持有底层对象引用，并立即加锁。
 * 析构时如果仍持有锁，则自动解锁。
 *
 * 支持移动构造和移动赋值，禁止拷贝
 *
 * @tparam Ref  底层对象的活跃引用类型
 * @tparam Raw  受锁保护的数据类型
 * @tparam Lock 锁类型或锁适配器类型
 */
template <typename Ref, typename Raw, typename Lock>
class Guard {
protected:
    Ref m_ref;
    Raw *m_raw = nullptr;
    Lock *m_lock = nullptr;
    bool m_owns_lock = false;

public:
    Guard(const Ref& ref, Raw& raw, Lock& lock)
        : m_ref(ref),
          m_raw(&raw),
          m_lock(&lock),
          m_owns_lock(true)
    {
        m_lock->lock();
    }

    ~Guard() {
        if (m_owns_lock && m_lock) {
            m_lock->unlock();
        }
    }

    Guard(const Guard&) = delete;
    Guard& operator=(const Guard&) = delete;

    Guard(Guard&& other) noexcept
        : m_ref(KL::move(other.m_ref)),
          m_raw(other.m_raw),
          m_lock(other.m_lock),
          m_owns_lock(other.m_owns_lock)
    {
        other.m_raw = nullptr;
        other.m_lock = nullptr;
        other.m_owns_lock = false;
    }

    Guard& operator=(Guard&& other) noexcept {
        if (this != &other) {
            // 先释放当前持有的锁
            if (m_owns_lock && m_lock) {
                m_lock->unlock();
            }

            // 接管 other 的资源
            m_ref = KL::move(other.m_ref);
            m_raw = other.m_raw;
            m_lock = other.m_lock;
            m_owns_lock = other.m_owns_lock;

            // 清空 other
            other.m_raw = nullptr;
            other.m_lock = nullptr;
            other.m_owns_lock = false;
        }
        return *this;
    }

    Raw& raw() {
        return *m_raw;
    }
};

/**
 * 私有数据盒
 *
 * 将 Raw 私有化，并只允许 Owners 中的类型访问
 * 自身不提供任何操作方法，访问方式由所有者决定
 *
 * @tparam Raw 实际数据类型
 * @tparam Owners 有权限访问 Raw 的类型列表
 */
template <typename Raw, typename... Owners>
class Vault;

template <typename Raw, typename O1>
class Vault<Raw, O1> {
    friend O1;
    Raw m_raw;
};

template <typename Raw, typename O1, typename O2>
class Vault<Raw, O1, O2> {
    friend O1;
    friend O2;
    Raw m_raw;
};

template <typename Raw, typename O1, typename O2, typename O3>
class Vault<Raw, O1, O2, O3> {
    friend O1;
    friend O2;
    friend O3;
    Raw m_raw;
};

template <typename Raw, typename O1, typename O2, typename O3, typename O4>
class Vault<Raw, O1, O2, O3, O4> {
    friend O1;
    friend O2;
    friend O3;
    friend O4;
    Raw m_raw;
};

template <typename Raw, typename O1, typename O2, typename O3, typename O4, typename O5>
class Vault<Raw, O1, O2, O3, O4, O5> {
    friend O1;
    friend O2;
    friend O3;
    friend O4;
    friend O5;
    Raw m_raw;
};

template <
    typename Raw, typename O1, typename O2, typename O3, 
    typename O4, typename O5, typename O6
>
class Vault<Raw, O1, O2, O3, O4, O5, O6> {
    friend O1;
    friend O2;
    friend O3;
    friend O4;
    friend O5;
    friend O6;
    Raw m_raw;
};

template <
    typename Raw, typename O1, typename O2, typename O3, typename O4, 
    typename O5, typename O6, typename O7
>
class Vault<Raw, O1, O2, O3, O4, O5, O6, O7> {
    friend O1;
    friend O2;
    friend O3;
    friend O4;
    friend O5;
    friend O6;
    friend O7;
    Raw m_raw;
};

template <
    typename Raw, typename O1, typename O2, typename O3, typename O4, 
    typename O5, typename O6, typename O7, typename O8
>
class Vault<Raw, O1, O2, O3, O4, O5, O6, O7, O8> {
    friend O1;
    friend O2;
    friend O3;
    friend O4;
    friend O5;
    friend O6;
    friend O7;
    friend O8;
    Raw m_raw;
};