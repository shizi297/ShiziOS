/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#ifdef __cplusplus

#include <cpp/refptr.hpp>

class Inode;
using InodeRef = RefPtrData<Inode>;

#else
typedef struct InodeRef InodeRef;

#ifdef __CHECKER__
struct InodeRef {
    char stub[1];
};
#else
#ifndef KOBJCREATE
#include <generated/inode.info>
#endif
#endif
#endif