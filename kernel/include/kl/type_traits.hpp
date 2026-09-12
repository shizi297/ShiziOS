/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <stddef.h>

namespace KL {

/**
 * 编译期常量
 *
 * 把某个类型 T 的某个值 Val 包装成一个独立的类型
 * 用于在模板元编程中表示编译期已知的常量
 *
 * @tparam T 常量类型
 * @tparam Val 常量值
 */
template <typename T, T Val>
struct integral_constant {
    static constexpr T value = Val;

    using value_type = T;
    using type = integral_constant<T, Val>;

    constexpr operator value_type() const noexcept {
        return value;
    }

    constexpr value_type operator()() const noexcept {
        return value;
    }
};

/**
 * 编译期布尔常量
 *
 * 把 bool 值包装为类型
 * true 对应 true_type，false 对应 false_type
 *
 * @tparam Val 布尔值
 */
template <bool Val>
using bool_constant = integral_constant<bool, Val>;

// 编译期 true 类型
using true_type = bool_constant<true>;

// 编译期 false 类型
using false_type = bool_constant<false>;

/**
 * 类型选择
 *
 * 根据编译期 bool 条件选择两个类型中的一个
 * 用于替代 if-else 在类型层面的表达
 *
 * @tparam Cond 条件值
 * @tparam TrueType 条件为 true 时选择的类型
 * @tparam FalseType 条件为 false 时选择的类型
 */
template <bool Cond, typename TrueType, typename FalseType>
struct conditional;

// 条件为 true 时，type 是 TrueType
template <typename TrueType, typename FalseType>
struct conditional<true, TrueType, FalseType> {
    using type = TrueType;
};

// 条件为 false 时，type 是 FalseType
template <typename TrueType, typename FalseType>
struct conditional<false, TrueType, FalseType> {
    using type = FalseType;
};

/**
 * 类型选择别名
 *
 * 直接获取 conditional 的 type 成员
 *
 * @tparam Cond 条件值
 * @tparam TrueType 条件为 true 时选择的类型
 * @tparam FalseType 条件为 false 时选择的类型
 */
template <bool Cond, typename TrueType, typename FalseType>
using conditional_t = typename conditional<Cond, TrueType, FalseType>::type;

/**
 * 条件启用
 *
 * 只有当 Cond 为 true 时才定义内部 type 成员
 * 用于 SFINAE 场景，让某些模板只在条件满足时参与重载决议
 *
 * @tparam Cond 条件值
 * @tparam T 条件为 true 时定义的 type 类型
 */
template <bool Cond, typename T = void>
struct enable_if;

// 条件为 true 时定义 type
template <typename T>
struct enable_if<true, T> {
    using type = T;
};

/**
 * 条件启用别名
 *
 * 直接获取 enable_if 的 type 成员
 *
 * @tparam Cond 条件值
 * @tparam T 条件为 true 时定义的 type 类型
 */
template <bool Cond, typename T = void>
using enable_if_t = typename enable_if<Cond, T>::type;

/**
 * 逻辑与
 *
 * 对多个编译期布尔条件求与
 * 所有条件都为 true 时结果为 true
 * 短路求值：遇到第一个 false 就停止
 *
 * @tparam Ts 条件序列
 */
template <typename... Ts>
struct conjunction : true_type {};

// 只有一个条件时，直接继承该条件本身
template <typename T>
struct conjunction<T> : T {};

/**
 * 多个条件时，检查第一个条件
 * 如果第一个条件为 true，则继续检查剩余条件
 * 如果第一个条件为 false，则直接继承 false 类型
 */
template <typename T, typename... Ts>
struct conjunction<T, Ts...>
    : conditional_t<bool(T::value), conjunction<Ts...>, T> {};

/**
 * 逻辑与结果值
 *
 * @tparam Ts 条件序列
 */
template <typename... Ts>
inline constexpr bool conjunction_v = conjunction<Ts...>::value;

/**
 * 逻辑或
 *
 * 对多个编译期布尔条件求或
 * 任一条件为 true 时结果为 true
 * 短路求值：遇到第一个 true 就停止
 *
 * @tparam Ts 条件序列
 */
template <typename... Ts>
struct disjunction : false_type {};

// 只有一个条件时，直接继承该条件本身
template <typename T>
struct disjunction<T> : T {};

/**
 * 多个条件时，检查第一个条件
 * 如果第一个条件为 true，则直接继承 true 类型
 * 如果第一个条件为 false，则继续检查剩余条件
 */
template <typename T, typename... Ts>
struct disjunction<T, Ts...>
    : conditional_t<bool(T::value), T, disjunction<Ts...>> {};

/**
 * 逻辑或结果值
 *
 * @tparam Ts 条件序列
 */
template <typename... Ts>
inline constexpr bool disjunction_v = disjunction<Ts...>::value;

/**
 * 逻辑非
 *
 * 对编译期布尔条件求非
 *
 * @tparam T 条件类型
 */
template <typename T>
struct negation : bool_constant<!bool(T::value)> {};

/**
 * 逻辑非结果值
 *
 * @tparam T 条件类型
 */
template <typename T>
inline constexpr bool negation_v = negation<T>::value;

/**
 * 判断两个类型是否完全相同
 *
 * @tparam T 第一个类型
 * @tparam U 第二个类型
 */
template <typename T, typename U>
struct is_same : bool_constant<__is_same(T, U)> {};

/**
 * is_same 的便捷结果值
 *
 * @tparam T 第一个类型
 * @tparam U 第二个类型
 */
template <typename T, typename U>
inline constexpr bool is_same_v = is_same<T, U>::value;

/**
 * 判断类型是否为 void
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_void : bool_constant<__is_void(T)> {};

/**
 * 判断类型是否为 nullptr_t
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_null_pointer : is_same<T, decltype(nullptr)> {};

/**
 * 判断类型是否为整数类型
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_integral : bool_constant<__is_integral(T)> {};

/**
 * 判断类型是否为浮点类型
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_floating_point : bool_constant<__is_floating_point(T)> {};

/**
 * 判断类型是否为数组
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_array : bool_constant<__is_array(T)> {};

/**
 * 判断类型是否为枚举
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_enum : bool_constant<__is_enum(T)> {};

/**
 * 判断类型是否为联合体
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_union : bool_constant<__is_union(T)> {};

/**
 * 判断类型是否为类
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_class : bool_constant<__is_class(T)> {};

/**
 * 判断类型是否为函数
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_function : bool_constant<__is_function(T)> {};

/**
 * 判断类型是否为指针
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_pointer : bool_constant<__is_pointer(T)> {};

/**
 * 判断类型是否为左值引用
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_lvalue_reference : bool_constant<__is_lvalue_reference(T)> {};

/**
 * 判断类型是否为右值引用
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_rvalue_reference : bool_constant<__is_rvalue_reference(T)> {};

/**
 * 判断类型是否为成员对象指针
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_member_object_pointer : bool_constant<__is_member_object_pointer(T)> {};

/**
 * 判断类型是否为成员函数指针
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_member_function_pointer : bool_constant<__is_member_function_pointer(T)> {};

/**
 * is_void 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_void_v = is_void<T>::value;

/**
 * is_integral 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_integral_v = is_integral<T>::value;

/**
 * is_floating_point 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_floating_point_v = is_floating_point<T>::value;

/**
 * is_array 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_array_v = is_array<T>::value;

/**
 * is_enum 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_enum_v = is_enum<T>::value;

/**
 * is_union 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_union_v = is_union<T>::value;

/**
 * is_class 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_class_v = is_class<T>::value;

/**
 * is_function 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_function_v = is_function<T>::value;

/**
 * is_pointer 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_pointer_v = is_pointer<T>::value;

/**
 * is_lvalue_reference 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_lvalue_reference_v = is_lvalue_reference<T>::value;

/**
 * is_rvalue_reference 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_rvalue_reference_v = is_rvalue_reference<T>::value;

/**
 * is_member_object_pointer 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_member_object_pointer_v = is_member_object_pointer<T>::value;

/**
 * is_member_function_pointer 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_member_function_pointer_v = is_member_function_pointer<T>::value;

/**
 * 判断类型是否为基本类型
 *
 * 基本类型包括 void、整数、浮点、nullptr_t
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_fundamental : bool_constant<__is_fundamental(T)> {};

/**
 * 判断类型是否为算术类型
 *
 * 算术类型包括整数和浮点类型
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_arithmetic : bool_constant<__is_arithmetic(T)> {};

/**
 * 判断类型是否为标量类型
 *
 * 标量类型包括算术、枚举、指针、成员指针、nullptr_t
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_scalar : bool_constant<__is_scalar(T)> {};

/**
 * 判断类型是否为对象类型
 *
 * 对象类型是非函数、非引用、非 void 的类型
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_object : bool_constant<__is_object(T)> {};

/**
 * 判断类型是否为复合类型
 *
 * 复合类型包括数组、函数、指针、引用、类、联合、枚举
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_compound : bool_constant<__is_compound(T)> {};

/**
 * 判断类型是否为引用
 *
 * 引用包括左值引用和右值引用
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_reference : bool_constant<__is_reference(T)> {};

/**
 * 判断类型是否为成员指针
 *
 * 成员指针包括成员对象指针和成员函数指针
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_member_pointer : bool_constant<__is_member_pointer(T)> {};

/**
 * is_fundamental 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_fundamental_v = is_fundamental<T>::value;

/**
 * is_arithmetic 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_arithmetic_v = is_arithmetic<T>::value;

/**
 * is_scalar 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_scalar_v = is_scalar<T>::value;

/**
 * is_object 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_object_v = is_object<T>::value;

/**
 * is_compound 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_compound_v = is_compound<T>::value;

/**
 * is_reference 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_reference_v = is_reference<T>::value;

/**
 * is_member_pointer 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_member_pointer_v = is_member_pointer<T>::value;

/**
 * 判断类型是否带 const 限定
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_const : bool_constant<__is_const(T)> {};

/**
 * 判断类型是否带 volatile 限定
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_volatile : bool_constant<__is_volatile(T)> {};

/**
 * 判断类型是否平凡
 *
 * 平凡类型没有非平凡的构造/析构/拷贝语义
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_trivial : bool_constant<__is_trivial(T)> {};

/**
 * 判断类型是否可平凡复制
 *
 * 可平凡复制的类型可以通过 memcpy 安全复制
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_trivially_copyable : bool_constant<__is_trivially_copyable(T)> {};

/**
 * 判断类型是否标准布局
 *
 * 标准布局类型的内存布局和 C 结构体兼容
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_standard_layout : bool_constant<__is_standard_layout(T)> {};

/**
 * 判断类型是否为空类
 *
 * 空类没有任何非静态数据成员
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_empty : bool_constant<__is_empty(T)> {};

/**
 * 判断类型是否多态
 *
 * 多态类型拥有虚函数
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_polymorphic : bool_constant<__is_polymorphic(T)> {};

/**
 * 判断类型是否抽象
 *
 * 抽象类型拥有纯虚函数，不能实例化
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_abstract : bool_constant<__is_abstract(T)> {};

/**
 * 判断类型是否标记为 final
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_final : bool_constant<__is_final(T)> {};

/**
 * 判断类型是否聚合类型
 *
 * 聚合类型可以用花括号初始化列表初始化
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_aggregate : bool_constant<__is_aggregate(T)> {};

/**
 * 判断类型是否有符号
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_signed : bool_constant<__is_signed(T)> {};

/**
 * 判断类型是否无符号
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_unsigned : bool_constant<__is_unsigned(T)> {};

/**
 * 判断类型是否为 enum class
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_scoped_enum : bool_constant<__is_scoped_enum(T)> {};

/**
 * is_const 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_const_v = is_const<T>::value;

/**
 * is_volatile 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_volatile_v = is_volatile<T>::value;

/**
 * is_trivial 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_trivial_v = is_trivial<T>::value;

/**
 * is_trivially_copyable 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_trivially_copyable_v = is_trivially_copyable<T>::value;

/**
 * is_standard_layout 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_standard_layout_v = is_standard_layout<T>::value;

/**
 * is_empty 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_empty_v = is_empty<T>::value;

/**
 * is_polymorphic 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_polymorphic_v = is_polymorphic<T>::value;

/**
 * is_abstract 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_abstract_v = is_abstract<T>::value;

/**
 * is_final 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_final_v = is_final<T>::value;

/**
 * is_aggregate 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_aggregate_v = is_aggregate<T>::value;

/**
 * is_signed 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_signed_v = is_signed<T>::value;

/**
 * is_unsigned 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_unsigned_v = is_unsigned<T>::value;

/**
 * is_scoped_enum 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_scoped_enum_v = is_scoped_enum<T>::value;

/**
 * 判断一个类型是否为另一个类型的基类
 *
 * @tparam Base 可能是基类的类型
 * @tparam Derived 可能是派生类的类型
 */
template <typename Base, typename Derived>
struct is_base_of : bool_constant<__is_base_of(Base, Derived)> {};

/**
 * is_base_of 的便捷结果值
 *
 * @tparam Base 可能是基类的类型
 * @tparam Derived 可能是派生类的类型
 */
template <typename Base, typename Derived>
inline constexpr bool is_base_of_v = is_base_of<Base, Derived>::value;

/**
 * 判断一个类型是否能转换为另一个类型
 *
 * @tparam From 源类型
 * @tparam To 目标类型
 */
template <typename From, typename To>
struct is_convertible : bool_constant<__is_convertible_to(From, To)> {};

/**
 * is_convertible 的便捷结果值
 *
 * @tparam From 源类型
 * @tparam To 目标类型
 */
template <typename From, typename To>
inline constexpr bool is_convertible_v = is_convertible<From, To>::value;

/**
 * 判断类型是否可以用指定参数构造
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
struct is_constructible : bool_constant<__is_constructible(T, Args...)> {};

/**
 * 判断类型是否可以用指定参数平凡构造
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
struct is_trivially_constructible : bool_constant<__is_trivially_constructible(T, Args...)> {};

/**
 * 判断类型是否可以用指定参数不抛异常构造
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
struct is_nothrow_constructible : bool_constant<__is_nothrow_constructible(T, Args...)> {};

/**
 * 判断一个类型是否可以从另一个类型赋值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
struct is_assignable : bool_constant<__is_assignable(T, U)> {};

/**
 * 判断一个类型是否可以从另一个类型平凡赋值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
struct is_trivially_assignable : bool_constant<__is_trivially_assignable(T, U)> {};

/**
 * 判断一个类型是否可以从另一个类型不抛异常赋值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
struct is_nothrow_assignable : bool_constant<__is_nothrow_assignable(T, U)> {};

/**
 * 判断类型是否可析构
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_destructible : bool_constant<__is_destructible(T)> {};

/**
 * 判断类型是否可平凡析构
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_trivially_destructible : bool_constant<__is_trivially_destructible(T)> {};

/**
 * 判断类型是否可不抛异常析构
 *
 * @tparam T 要判断的类型
 */
template <typename T>
struct is_nothrow_destructible : bool_constant<__is_nothrow_destructible(T)> {};

/**
 * is_constructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
inline constexpr bool is_constructible_v = is_constructible<T, Args...>::value;

/**
 * is_trivially_constructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
inline constexpr bool is_trivially_constructible_v = is_trivially_constructible<T, Args...>::value;

/**
 * is_nothrow_constructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 * @tparam Args 构造参数类型
 */
template <typename T, typename... Args>
inline constexpr bool is_nothrow_constructible_v = is_nothrow_constructible<T, Args...>::value;

/**
 * is_assignable 的便捷结果值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
inline constexpr bool is_assignable_v = is_assignable<T, U>::value;

/**
 * is_trivially_assignable 的便捷结果值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
inline constexpr bool is_trivially_assignable_v = is_trivially_assignable<T, U>::value;

/**
 * is_nothrow_assignable 的便捷结果值
 *
 * @tparam T 目标类型
 * @tparam U 源类型
 */
template <typename T, typename U>
inline constexpr bool is_nothrow_assignable_v = is_nothrow_assignable<T, U>::value;

/**
 * is_destructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_destructible_v = is_destructible<T>::value;

/**
 * is_trivially_destructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_trivially_destructible_v = is_trivially_destructible<T>::value;

/**
 * is_nothrow_destructible 的便捷结果值
 *
 * @tparam T 要判断的类型
 */
template <typename T>
inline constexpr bool is_nothrow_destructible_v = is_nothrow_destructible<T>::value;

/**
 * 移除类型的 const 限定
 *
 * 如果 T 带有 const，则 type 是去除 const 后的类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_const {
    using type = T;
};

// 匹配 const T，移除 const
template <typename T>
struct remove_const<const T> {
    using type = T;
};

/**
 * remove_const 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_const_t = typename remove_const<T>::type;

/**
 * 移除类型的 volatile 限定
 *
 * 如果 T 带有 volatile，则 type 是去除 volatile 后的类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_volatile {
    using type = T;
};

// 匹配 volatile T，移除 volatile
template <typename T>
struct remove_volatile<volatile T> {
    using type = T;
};

/**
 * remove_volatile 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_volatile_t = typename remove_volatile<T>::type;

/**
 * 移除类型的 const 和 volatile 限定
 *
 * 同时去除 const 和 volatile
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_cv {
    using type = remove_volatile_t<remove_const_t<T>>;
};

/**
 * remove_cv 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_cv_t = typename remove_cv<T>::type;

/**
 * 添加 const 限定
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_const {
    using type = const T;
};

/**
 * add_const 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_const_t = typename add_const<T>::type;

/**
 * 添加 volatile 限定
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_volatile {
    using type = volatile T;
};

/**
 * add_volatile 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_volatile_t = typename add_volatile<T>::type;

/**
 * 同时添加 const 和 volatile 限定
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_cv {
    using type = const volatile T;
};

/**
 * add_cv 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_cv_t = typename add_cv<T>::type;

/**
 * 移除类型的引用
 *
 * 如果 T 是左值引用或右值引用，则 type 是引用去除后的类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_reference {
    using type = T;
};

// 匹配左值引用，移除 &
template <typename T>
struct remove_reference<T&> {
    using type = T;
};

// 匹配右值引用，移除 &&
template <typename T>
struct remove_reference<T&&> {
    using type = T;
};

/**
 * remove_reference 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_reference_t = typename remove_reference<T>::type;

namespace detail {
    // 左值引用推导辅助，用于 void 等不能形成引用的类型
    template <typename T>
    auto AddLvalueReferenceHelper(int) -> T&;

    // 不能形成左值引用时回退到原类型
    template <typename T>
    auto AddLvalueReferenceHelper(...) -> T;
}

/**
 * 添加左值引用
 *
 * 为类型 T 添加 &，如果 T 已经带引用则保持不变
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_lvalue_reference {
    using type = decltype(detail::AddLvalueReferenceHelper<T>(0));
};

/**
 * add_lvalue_reference 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_lvalue_reference_t = typename add_lvalue_reference<T>::type;

namespace detail {
    // 右值引用推导辅助，用于 void 等不能形成引用的类型
    template <typename T>
    auto AddRvalueReferenceHelper(int) -> T&&;

    // 不能形成右值引用时回退到原类型
    template <typename T>
    auto AddRvalueReferenceHelper(...) -> T;
}

/**
 * 添加右值引用
 *
 * 为类型 T 添加 &&，如果 T 已经带引用则保持不变
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_rvalue_reference {
    using type = decltype(detail::AddRvalueReferenceHelper<T>(0));
};

/**
 * add_rvalue_reference 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_rvalue_reference_t = typename add_rvalue_reference<T>::type;

/**
 * 移除类型的指针
 *
 * 如果 T 是指针类型，则 type 是指针指向的类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_pointer {
    using type = T;
};

// 匹配原生指针
template <typename T>
struct remove_pointer<T*> {
    using type = T;
};

// 匹配 const 指针
template <typename T>
struct remove_pointer<T* const> {
    using type = T;
};

// 匹配 volatile 指针
template <typename T>
struct remove_pointer<T* volatile> {
    using type = T;
};

// 匹配 const volatile 指针
template <typename T>
struct remove_pointer<T* const volatile> {
    using type = T;
};

/**
 * remove_pointer 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_pointer_t = typename remove_pointer<T>::type;

/**
 * 添加指针
 *
 * 为类型 T 添加 *，如果 T 是引用类型则先移除引用
 *
 * @tparam T 源类型
 */
template <typename T>
struct add_pointer {
    using type = remove_reference_t<T>*;
};

/**
 * add_pointer 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using add_pointer_t = typename add_pointer<T>::type;

/**
 * 转换为有符号类型
 *
 * 对于无符号整数类型，得到对应的有符号类型
 * 对于其他类型，保持原类型不变
 *
 * @tparam T 源类型
 */
template <typename T>
struct make_signed {
    using type = __make_signed(T);
};

/**
 * make_signed 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using make_signed_t = typename make_signed<T>::type;

/**
 * 转换为无符号类型
 *
 * 对于有符号整数类型，得到对应的无符号类型
 * 对于其他类型，保持原类型不变
 *
 * @tparam T 源类型
 */
template <typename T>
struct make_unsigned {
    using type = __make_unsigned(T);
};

/**
 * make_unsigned 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using make_unsigned_t = typename make_unsigned<T>::type;

/**
 * 移除一层数组
 *
 * 如果 T 是数组类型，则 type 是数组元素类型
 * 如果 T 不是数组类型，则 type 是 T 本身
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_extent {
    using type = T;
};

// 匹配不定长数组，得到元素类型
template <typename T>
struct remove_extent<T[]> {
    using type = T;
};

// 匹配定长数组，得到元素类型
template <typename T, size_t N>
struct remove_extent<T[N]> {
    using type = T;
};

/**
 * remove_extent 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_extent_t = typename remove_extent<T>::type;

/**
 * 移除所有数组层
 *
 * 递归移除所有数组，得到最内层的元素类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_all_extents {
    using type = T;
};

// 匹配不定长数组，继续向内递归
template <typename T>
struct remove_all_extents<T[]> {
    using type = typename remove_all_extents<T>::type;
};

// 匹配定长数组，继续向内递归
template <typename T, size_t N>
struct remove_all_extents<T[N]> {
    using type = typename remove_all_extents<T>::type;
};

/**
 * remove_all_extents 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_all_extents_t = typename remove_all_extents<T>::type;

/**
 * 移除 cv 限定和引用
 *
 * 同时去除 const、volatile 和引用
 *
 * @tparam T 源类型
 */
template <typename T>
struct remove_cvref {
    using type = remove_cv_t<remove_reference_t<T>>;
};

/**
 * remove_cvref 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using remove_cvref_t = typename remove_cvref<T>::type;

/**
 * 保持类型不变
 *
 * 用于在某些上下文中显式保留类型
 *
 * @tparam T 源类型
 */
template <typename T>
struct type_identity {
    using type = T;
};

/**
 * type_identity 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using type_identity_t = typename type_identity<T>::type;

/**
 * 检测合法性的工具
 *
 * 把任意类型序列映射为 void
 * 用于 SFINAE 中检测某个表达式是否合法
 *
 * @tparam Ts 任意类型序列
 */
template <typename...>
using void_t = void;

/**
 * 获取枚举的底层类型
 *
 * 对于 enum 或 enum class，得到编译器的底层整数类型
 *
 * @tparam T 枚举类型
 */
template <typename T>
struct underlying_type {
    using type = __underlying_type(T);
};

/**
 * underlying_type 的快捷别名
 *
 * @tparam T 枚举类型
 */
template <typename T>
using underlying_type_t = typename underlying_type<T>::type;

/**
 * 类型退化
 *
 * 模拟函数参数传递时的类型转换规则
 * 数组退化为指针，函数退化为函数指针
 * 同时移除引用和 cv 限定
 *
 * @tparam T 源类型
 */
template <typename T>
struct decay {
private:
    using U = remove_reference_t<T>;

public:
    using type = typename conditional<
        is_array_v<U>,
        remove_extent_t<U>*,
        typename conditional<
            is_function_v<U>,
            add_pointer_t<U>,
            remove_cv_t<U>
        >::type
    >::type;
};

/**
 * decay 的快捷别名
 *
 * @tparam T 源类型
 */
template <typename T>
using decay_t = typename decay<T>::type;

/**
 * 声明值
 *
 * 在未求值上下文中获取类型的引用
 * 用于 decltype 等场景，不需要实际构造对象
 *
 * @tparam T 要声明的类型
 */
template <typename T>
T&& declval();

namespace detail {
    // 尝试通过三元表达式获取两个类型的公共类型
    template <typename T, typename U>
    using CommonTypeResult = decltype(true ? declval<T>() : declval<U>());

    // 默认实现为空，无法推导时无 type
    template <typename T, typename U, typename = void>
    struct CommonTypeImpl {};

    // 只有在三元表达式合法的前提下才定义 type
    template <typename T, typename U>
    struct CommonTypeImpl<T, U, void_t<CommonTypeResult<T, U>>> {
        using type = decay_t<CommonTypeResult<T, U>>;
    };
}

/**
 * 获取多个类型的公共类型
 *
 * 即所有类型都能转换到的共同类型
 * 如果不存在公共类型，则不定义 type
 *
 * @tparam Ts 类型序列
 */
template <typename... Ts>
struct common_type;

// 单类型时，公共类型就是它本身
template <typename T>
struct common_type<T> : common_type<T, T> {};

// 两个类型时，尝试用三元表达式推导
template <typename T, typename U>
struct common_type<T, U> : detail::CommonTypeImpl<T, U> {};

// 多个类型时，先求前两个的公共类型，再和后面的类型继续递归
template <typename T, typename U, typename... Rest>
struct common_type<T, U, Rest...>
    : common_type<typename common_type<T, U>::type, Rest...> {};

/**
 * common_type 的快捷别名
 *
 * @tparam Ts 类型序列
 */
template <typename... Ts>
using common_type_t = typename common_type<Ts...>::type;

} // namespace KL