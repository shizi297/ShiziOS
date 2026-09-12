/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "file.hpp"
#include <cpp/heap.hpp>

File::~File() = default;

void File::ref() {
    atomic_fetch_add(&m_count, 1);
}

void File::unref() {
    if (atomic_fetch_sub(&m_count, 1) == 1)
        kheap_delete(this);
}