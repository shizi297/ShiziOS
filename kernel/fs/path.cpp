/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "path.hpp"
#include "dentry.hpp"
#include "vfsmount.hpp"
#include <kl/utility.hpp>

Path::Path() = default;

Path::Path(DentryRef&& dentry, VfsMountRef&& mnt)
    : m_dentry(KL::move(dentry)), m_mnt(KL::move(mnt)) {}

Path::Path(Path&&) noexcept = default;
Path& Path::operator=(Path&&) noexcept = default;

Path::Path(const Path&) = default;
Path& Path::operator=(const Path&) = default;

Path::~Path() = default;

DentryRef Path::dentry() const {
    return m_dentry;
}

VfsMountRef Path::mnt() const {
    return m_mnt;
}

bool Path::valid() const {
    return m_dentry && m_mnt;
}