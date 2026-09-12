/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#include "core.h"
#include "path.hpp"
#include <cpp/spinlock.hpp>
#include <cpp/refptr.hpp>
#include <shizi/types.hpp>
#include <kl/utility.hpp>
#include <stdatomic.h>

/**
 * File 只读信息
 *
 * 这些字段在文件打开后保持不变
 * 直到文件关闭
 */
struct FileInfoRaw {
    Path path;                                // 文件路径
    open_flags_t flags;                       // 打开标志
    mode_t mode;                              // 打开模式
};

/**
 * File 只读信息的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 File 和 FileRef 可以获取
 */
using FileInfo = Vault<FileInfoRaw, File, FileRef>;

/**
 * File 锁保护数据
 *
 * 这些字段只能在持锁时访问
 * 由 FileLock 提供访问入口
 */
struct FileLockInfoRaw {
    off_t pos = 0;                            // 当前文件偏移
    void *private_data = nullptr;             // 驱动/文件系统私有数据
    struct file_operations *fop = nullptr;    // 文件操作表
};

/**
 * File 锁保护数据的数据盒
 *
 * 外部无法直接访问内部 Raw
 * 只有 File 和 FileLock 可以获取
 */
using FileLockInfo = Vault<FileLockInfoRaw, File, FileLock>;

/**
 * 打开的文件对象
 *
 * 表示一个已打开的文件描述
 * 管理文件偏移和引用计数
 * 调用者通过 FileRef 持有长期引用
 * 通过 FileLock 短期访问可变字段
 */
class File {
public:
    /**
     * @param path 文件路径
     * @param flags 打开标志
     * @param mode 打开模式
     * @param ops 文件操作表
     */
    File(
        Path&& path,
        open_flags_t flags,
        mode_t mode,
        struct file_operations *ops
    ) {
        m_info.m_raw.path = KL::move(path);
        m_info.m_raw.flags = flags;
        m_info.m_raw.mode = mode;
        m_lock_info.m_raw.fop = ops;
    }

    ~File();

    File(const File&) = delete;
    File& operator=(const File&) = delete;
    File(File&&) = delete;
    File& operator=(File&&) = delete;

    void ref();

    void unref();

    /**
     * 获取文件只读信息
     *
     * @return 只读信息数据盒
     */
    const FileInfo& info() const {
        return m_info;
    }

    /**
     * 获取锁保护数据的数据盒
     *
     * @return 锁保护数据数据盒
     */
    FileLockInfo& lock_info() {
        return m_lock_info;
    }

    /**
     * 获取文件内部锁
     *
     * @return 锁引用
     */
    Spinlock& lock() {
        return m_lock;
    }

private:
    friend class FileLock;

    FileInfo m_info;                         // 只读信息
    Spinlock m_lock;                         // 保护可变数据
    FileLockInfo m_lock_info;                // 锁保护数据
    atomic_uint m_count = 1;                 // 引用计数
};

/**
 * File 的持锁引用
 *
 * 构造时增加引用并获取锁
 * 析构时释放锁并减少引用
 */
class FileLock : public Guard<FileRef, FileLockInfoRaw, Spinlock> {
public:
    using Base = Guard<FileRef, FileLockInfoRaw, Spinlock>;

    explicit FileLock(const FileRef& ref)
        : Base(
              ref,
              ref->m_lock_info.m_raw,
              ref->m_lock
          ) {}

    // 获取锁保护数据
    FileLockInfoRaw& raw() {
        return Base::raw();
    }
};