/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

// 为标志枚举提供位运算支持，避免手动强转底层类型

template <typename T>
requires (__is_enum(T))
constexpr T operator~(T value) {
    using underlying = __underlying_type(T);
    return static_cast<T>(~static_cast<underlying>(value));
}

template <typename T>
requires (__is_enum(T))
constexpr T operator&(T lhs, T rhs) {
    using underlying = __underlying_type(T);
    return static_cast<T>(static_cast<underlying>(lhs) & static_cast<underlying>(rhs));
}

template <typename T>
requires (__is_enum(T))
constexpr T operator|(T lhs, T rhs) {
    using underlying = __underlying_type(T);
    return static_cast<T>(static_cast<underlying>(lhs) | static_cast<underlying>(rhs));
}

template <typename T>
requires (__is_enum(T))
constexpr T operator^(T lhs, T rhs) {
    using underlying = __underlying_type(T);
    return static_cast<T>(static_cast<underlying>(lhs) ^ static_cast<underlying>(rhs));
}

template <typename T>
requires (__is_enum(T))
constexpr T& operator&=(T& lhs, T rhs) {
    lhs = lhs & rhs;
    return lhs;
}

template <typename T>
requires (__is_enum(T))
constexpr T& operator|=(T& lhs, T rhs) {
    lhs = lhs | rhs;
    return lhs;
}

template <typename T>
requires (__is_enum(T))
constexpr T& operator^=(T& lhs, T rhs) {
    lhs = lhs ^ rhs;
    return lhs;
}