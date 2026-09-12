/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"

/**
 * 路径容器
 *
 * 持有目录项引用和挂载实例引用
 * 表示“从该挂载实例看到的目录项”
 */
class Path {
public:
    Path();

    Path(DentryRef&& dentry, VfsMountRef&& mnt);

    Path(Path&&) noexcept;
    Path& operator=(Path&&) noexcept;

    Path(const Path&);
    Path& operator=(const Path&);

    ~Path();

    DentryRef dentry() const;

    VfsMountRef mnt() const;

    bool valid() const;

private:
    DentryRef m_dentry;
    VfsMountRef m_mnt;
};