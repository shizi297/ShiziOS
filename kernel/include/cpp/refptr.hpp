/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <stddef.h>
#include <kl/utility.hpp>

// T 必须提供 ref 和 unref 方法
template <typename T>
concept T_must_have_ref_and_unref_methods = requires(T& t) {
    t.ref();
    t.unref();
};

template <typename T>
class RefPtrData;

/**
 * 侵入式引用计数智能指针
 *
 * 通过对象自身的 ref/unref 管理引用计数
 * 支持拷贝和移动，拷贝时自动增加引用计数
 */
template <typename T>
class RefPtr {
public:
    RefPtr() : m_ptr(nullptr) {}

    explicit RefPtr(T* ptr)
        requires T_must_have_ref_and_unref_methods<T>
        : m_ptr(ptr)
    {
        if (m_ptr)
            m_ptr->ref();
    }

    RefPtr(const RefPtr& other)
        requires T_must_have_ref_and_unref_methods<T>
        : m_ptr(other.m_ptr)
    {
        if (m_ptr)
            m_ptr->ref();
    }

    RefPtr(RefPtr&& other) noexcept
        : m_ptr(KL::exchange(other.m_ptr, nullptr)) {}

    ~RefPtr() {
        if (m_ptr)
            m_ptr->unref();
    }

    RefPtr& operator=(const RefPtr& other)
        requires T_must_have_ref_and_unref_methods<T>
    {
        if (this != &other) {
            // 先增加新引用，再释放旧引用
            if (other.m_ptr)
                other.m_ptr->ref();
            if (m_ptr)
                m_ptr->unref();
            m_ptr = other.m_ptr;
        }
        return *this;
    }

    RefPtr& operator=(RefPtr&& other) noexcept {
        if (this != &other) {
            if (m_ptr)
                m_ptr->unref();
            m_ptr = KL::exchange(other.m_ptr, nullptr);
        }
        return *this;
    }

    T* operator->() const {
        return m_ptr;
    }

    T& operator*() const {
        return *m_ptr;
    }

    explicit operator bool() const {
        return m_ptr != nullptr;
    }

private:
    friend class RefPtrData<T>;

    T* m_ptr;
};

/**
 * 带只读信息访问的侵入式引用计数智能指针
 *
 * 在 RefPtr 的基础上提供 raw() 方法
 * 用于访问对象内部 Vault 中的只读信息
 *
 * RefPtrData 需要是 Vault 的 Owner
 * 因为需要访问 Vault 的 m_raw
 */
template <typename T>
class RefPtrData final : public RefPtr<T> {
public:
    RefPtrData() : RefPtr<T>() {}

    explicit RefPtrData(T* ptr) : RefPtr<T>() {
        this->m_ptr = ptr;
        if (this->m_ptr)
            this->m_ptr->ref();
    }

    RefPtrData(const RefPtrData& other) : RefPtr<T>() {
        this->m_ptr = other.m_ptr;
        if (this->m_ptr)
            this->m_ptr->ref();
    }

    RefPtrData(RefPtrData&& other) noexcept : RefPtr<T>() {
        this->m_ptr = KL::exchange(other.m_ptr, nullptr);
    }

    RefPtrData& operator=(const RefPtrData& other) {
        if (this != &other) {
            if (other.m_ptr)
                other.m_ptr->ref();
            if (this->m_ptr)
                this->m_ptr->unref();
            this->m_ptr = other.m_ptr;
        }
        return *this;
    }

    RefPtrData& operator=(RefPtrData&& other) noexcept {
        if (this != &other) {
            if (this->m_ptr)
                this->m_ptr->unref();
            this->m_ptr = KL::exchange(other.m_ptr, nullptr);
        }
        return *this;
    }

    ~RefPtrData() {
        if (this->m_ptr)
            this->m_ptr->unref();
    }

    const auto& raw() const {
        return (*this)->info().m_raw;
    }
};