/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#ifdef __cplusplus

#include <cpp/refptr.hpp>

class File;
using FileRef = RefPtrData<File>;

#else
typedef struct FileRef FileRef;

#ifdef __CHECKER__
struct FileRef {
    char stub[1];
};
#else
#ifndef KOBJCREATE
#include <generated/file.info>
#endif
#endif
#endif