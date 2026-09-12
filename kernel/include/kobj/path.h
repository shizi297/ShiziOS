/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#ifdef __cplusplus
class Path;
#else
typedef struct Path Path;

#ifdef __CHECKER__
struct Path {
    char stub[1];
};
#else
#ifndef KOBJCREATE
#include <generated/path.info>
#endif
#endif
#endif