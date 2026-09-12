/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <kl/type_traits.hpp>

namespace KL {

// 强制转换为右值引用
template <typename T>
constexpr KL::remove_reference_t<T>&& move(T&& t) noexcept {
    return static_cast<KL::remove_reference_t<T>&&>(t);
}

// 完美转发（左值版本）
template <typename T>
constexpr T&& forward(KL::remove_reference_t<T>& t) noexcept {
    return static_cast<T&&>(t);
}

// 完美转发（右值版本）
template <typename T>
constexpr T&& forward(KL::remove_reference_t<T>&& t) noexcept {
    static_assert(
        !KL::is_lvalue_reference_v<T>,
        "Cannot forward an rvalue as an lvalue."
    );
    
    return static_cast<T&&>(t);
}

// 用新值替换旧值，返回旧值
template <typename T, typename U = T>
constexpr T exchange(T& obj, U&& new_val) noexcept {
    T old = KL::move(obj);
    obj = KL::forward<U>(new_val);
    return old;
}

} // namespace Kernel Leaf