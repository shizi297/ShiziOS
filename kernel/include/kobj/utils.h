/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#ifdef __cplusplus
extern "C" {
#endif

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

// 判断 kobj 是否有效
#define KOBJ_VALID(obj) ({ \
    const uint8_t *_p = (const uint8_t *)(obj); \
    size_t _n = sizeof(*(obj)); \
    bool _valid = false; \
    for (size_t _i = 0; _i < _n; _i++) { \
        if (_p[_i] != 0) { \
            _valid = true; \
            break; \
        } \
    } \
    _valid; \
})

#ifdef __cplusplus
}
#endif