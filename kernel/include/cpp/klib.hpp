/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include <kl/type_traits.hpp>
#include <shizi/types.hpp>
#include <klibc.h>

#define cxx_container_of(ptr, type, member) \
    static_cast<type *>(container_of(ptr, type, member))

// 构造成功返回值
#define KCXX_OK(v)   Kresult<KL::remove_reference_t<decltype(v)>>::ok(v)

// 构造错误返回
#define KCXX_ERR(e) ErrorProxy(e)

// 如果出错，直接返回 err
#define KCXX_ERR_RETURN(res) \
    do { \
        if ((res).is_err()) return (res).error(); \
    } while(0)

// 如果出错，且错误码不在可接受列表中，返回错误码
#define KCXX_ERR_RETURN_IF_NOT(res, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) return (res).error(); \
    } while(0)

// 如果出错，且错误码在指定列表中，返回错误码
#define KCXX_ERR_RETURN_IF_OK(res, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) return (res).error(); \
    } while(0)

// 如果出错，返回原类型
#define KCXX_ERR_RETURN_SELF(res) \
    do { \
        if ((res).is_err()) return res; \
    } while(0)

// 如果出错，且错误码不在可接受列表中，返回原类型
#define KCXX_ERR_RETURN_SELF_IF_NOT(res, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) return res; \
    } while(0)

// 如果出错，且错误码在指定列表中，返回原类型
#define KCXX_ERR_RETURN_SELF_IF_OK(res, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) return res; \
    } while(0)

// 如果出错，用指定的类型重新构造错误值并返回
#define KCXX_ERR_RETURN_SELF_TYPE(res, type) \
    do { \
        if ((res).is_err()) return type::err((res).error()); \
    } while(0)

// 如果出错，且错误码不在可接受列表中，用指定类型重新构造错误值并返回
#define KCXX_ERR_RETURN_SELF_TYPE_IF_NOT(res, type, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) return type::err((res).error()); \
    } while(0)

// 如果出错，且错误码在指定列表中，用指定类型重新构造错误值并返回
#define KCXX_ERR_RETURN_SELF_TYPE_IF_OK(res, type, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) return type::err((res).error()); \
    } while(0)

// 如果错误，跳转到标签
#define KCXX_ERR_LABEL(res, label) \
    do { \
        if ((res).is_err()) goto label; \
    } while(0)

// 如果错误，且错误码不在可接受列表中，跳转到标签
#define KCXX_ERR_LABEL_IF_NOT(res, label, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) goto label; \
    } while(0)

// 如果错误，且错误码在指定列表中，跳转到标签
#define KCXX_ERR_LABEL_IF_OK(res, label, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) goto label; \
    } while(0)

// 如果错误，设置 err 变量，并跳转到标签
#define KCXX_ERR_LABEL_AND_SAVE(res, label, err_name) \
    do { \
        if ((res).is_err()) { \
            err_name = (res).error(); \
            goto label; \
        } \
    } while(0)

// 如果错误，且错误码不在可接受列表中，设置 err 变量并跳转到标签
#define KCXX_ERR_LABEL_AND_SAVE_IF_NOT(res, label, err_name, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) { \
            err_name = (res).error(); \
            goto label; \
        } \
    } while(0)

// 如果错误，且错误码在指定列表中，设置 err 变量并跳转到标签
#define KCXX_ERR_LABEL_AND_SAVE_IF_OK(res, label, err_name, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) { \
            err_name = (res).error(); \
            goto label; \
        } \
    } while(0)

// 如果出错，直接 break
#define KCXX_ERR_BREAK(res) \
    { \
        if ((res).is_err()) break; \
    }

// 如果出错，且错误码不在可接受列表中，跳出循环
#define KCXX_ERR_BREAK_IF_NOT(res, ...) \
    { \
        if (!(res).is_ok(__VA_ARGS__)) break; \
    }

// 如果出错，且错误码在指定列表中，跳出循环
#define KCXX_ERR_BREAK_IF_OK(res, ...) \
    { \
        if ((res).is_err(__VA_ARGS__)) break; \
    }

// 如果出错，保存错误码并 break
#define KCXX_ERR_BREAK_AND_SAVE(res, err_name) \
    { \
        if ((res).is_err()) { \
            err_name = (res).error(); \
            break; \
        } \
    }

// 如果出错，且错误码不在可接受列表中，保存错误码并跳出循环
#define KCXX_ERR_BREAK_AND_SAVE_IF_NOT(res, err_name, ...) \
    { \
        if (!(res).is_ok(__VA_ARGS__)) { \
            err_name = (res).error(); \
            break; \
        } \
    }

// 如果出错，且错误码在指定列表中，保存错误码并跳出循环
#define KCXX_ERR_BREAK_AND_SAVE_IF_OK(res, err_name, ...) \
    { \
        if ((res).is_err(__VA_ARGS__)) { \
            err_name = (res).error(); \
            break; \
        } \
    }

// 如果出错，返回指定的值
#define KCXX_ERR_RESULT(res, result) \
    do { \
        if ((res).is_err()) return (result); \
    } while(0)

// 如果出错，且错误码不在可接受列表中，返回指定的值
#define KCXX_ERR_RESULT_IF_NOT(res, result, ...) \
    do { \
        if (!(res).is_ok(__VA_ARGS__)) return (result); \
    } while(0)

// 如果出错，且错误码在指定列表中，返回指定的值
#define KCXX_ERR_RESULT_IF_OK(res, result, ...) \
    do { \
        if ((res).is_err(__VA_ARGS__)) return (result); \
    } while(0)