/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <heap.h>
#include <stddef.h>
#include <kl/type_traits.hpp>
#include <kl/utility.hpp>

inline void* operator new(size_t, void* p) noexcept {
    return p;
}

// T 必须是数组类型
template <typename T>
concept T_must_be_array_type = KL::is_array_v<T>;

// 数组元素类型必须是平凡类型
template <typename T>
concept T_element_type_must_be_trivial =
    __is_trivial(KL::remove_extent_t<T>);

// Ref 必须能从 T* 构造
template <typename T, typename Ref>
concept Ref_must_be_constructible_from_T_pointer = requires(T *p) {
    Ref(p);
};

// Ref 必须可默认构造
template <typename Ref>
concept Ref_must_be_default_constructible = requires {
    Ref();
};

// T 必须提供 unref 方法
template <typename T>
concept T_must_have_unref_method = requires(T &t) {
    t.unref();
};

/**
 * 分配单对象并调用构造函数
 *
 * @tparam T 要分配的对象类型
 * @tparam Args 构造函数参数类型
 * @param args 构造函数参数
 */
template <typename T, typename... Args>
requires (!KL::is_array_v<T>)
T* kheap_new(Args&&... args) {
    void* mem = kheap_alloc(sizeof(T));
    if (!mem)
        return nullptr;
    return new (mem) T(KL::forward<Args>(args)...);
}

/**
 * 分配数组
 *
 * @tparam T 数组类型
 * @param count 数组元素个数
 *
 * 数组只能是平凡类型
 */
template <typename T>
requires T_must_be_array_type<T> && T_element_type_must_be_trivial<T>
KL::remove_extent_t<T>* kheap_new(size_t count) {
    using element_type = KL::remove_extent_t<T>;
    return static_cast<element_type*>(kheap_alloc(sizeof(element_type) * count));
}

/**
 * 创建对象并初始化
 *
 * @tparam T 要创建的对象类型
 * @tparam Ref 返回类型，默认为 T*
 * @tparam Args 构造或初始化参数类型
 * @param args 构造或初始化参数
 *
 * 当 T 有 init 时，args 传递给 init
 * 没有 init 时，args 传递给构造函数
 * Ref 不传递或为 T 时，T 必须有 unref 函数
 */
template <typename T, typename Ref = T*, typename... Args>
requires Ref_must_be_constructible_from_T_pointer<T, Ref> &&
         Ref_must_be_default_constructible<Ref> &&
         (__is_pointer(Ref) || T_must_have_unref_method<T>)
Ref kheap_create(Args&&... args) {
    if constexpr (__is_pointer(Ref)) {
        // 裸指针模式
        if constexpr (requires(T &obj, Args... args) { obj.init(args...); }) {
            T *obj = kheap_new<T>();
            if (!obj)
                return nullptr;

            // 调用 init 进行可能失败的初始化
            if (obj->init(KL::forward<Args>(args)...)) {
                kheap_delete(obj);
                return nullptr;
            }
            return obj;
        } else {
            return kheap_new<T>(KL::forward<Args>(args)...);
        }
    } else {
        // 引用包装模式
        T *raw = nullptr;

        if constexpr (requires(T &obj, Args... args) { obj.init(args...); }) {
            raw = kheap_new<T>();
            if (!raw)
                return Ref();

            if (raw->init(KL::forward<Args>(args)...)) {
                kheap_delete(raw);
                return Ref();
            }
        } else {
            raw = kheap_new<T>(KL::forward<Args>(args)...);
            if (!raw)
                return Ref();
        }

        // Ref 构造函数会增加引用计数，释放原始引用平衡计数
        Ref ref(raw);
        raw->unref();
        return ref;
    }
}

/**
 * 析构并释放对象
 *
 * @param ptr 对象指针
 */
template <typename T>
void kheap_delete(T* ptr) {
    if (ptr) {
        if constexpr (!__is_trivially_destructible(T)) {
            ptr->~T();
        }
        kheap_free(const_cast<void *>(static_cast<const void *>(ptr)));
    }
}