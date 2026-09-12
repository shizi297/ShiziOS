/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#pragma once

#ifdef __cplusplus

#include <cpp/refptr.hpp>

class Dentry;
class DentryLock;
class Inode;
class InodeLock;
class File;
class FileLock;
class SuperBlock;
class SuperBlockLock;
class VfsMount;

template <bool IsRead>
class VfsMountLock;

using DentryRef = RefPtrData<Dentry>;
using InodeRef = RefPtrData<Inode>;
using FileRef = RefPtrData<File>;
using SuperBlockRef = RefPtrData<SuperBlock>;
using VfsMountRef = RefPtrData<VfsMount>;

#else
typedef struct Dentry Dentry;
typedef struct DentryRef DentryRef;
typedef struct DentryLock DentryLock;
typedef struct Inode Inode;
typedef struct InodeRef InodeRef;
typedef struct InodeLock InodeLock;
typedef struct File File;
typedef struct FileRef FileRef;
typedef struct FileLock FileLock;
typedef struct SuperBlock SuperBlock;
typedef struct SuperBlockRef SuperBlockRef;
typedef struct SuperBlockLock SuperBlockLock;
typedef struct VfsMount VfsMount;
typedef struct VfsMountRef VfsMountRef;
typedef struct VfsMountLock VfsMountLock;
#endif

#ifdef __cplusplus
extern "C" {
#endif

#include <stdint.h>

#include <vfs.h>

#include <list.h>

extern struct file_operations dev_fops;

#define PATH_MAX 4096

#define S_ISDIR(mode)  (((mode) & S_IFMT) == S_IFDIR)
#define S_ISREG(mode)  (((mode) & S_IFMT) == S_IFREG)
#define S_ISLNK(mode)  (((mode) & S_IFMT) == S_IFLNK)
#define S_ISCHR(m)  (((m) & S_IFMT) == S_IFCHR)
#define S_ISBLK(m)  (((m) & S_IFMT) == S_IFBLK)
#define S_ISFIFO(m) (((m) & S_IFMT) == S_IFIFO)
#define S_ISSOCK(m) (((m) & S_IFMT) == S_IFSOCK)

#define S_IFIFO  0010000
#define S_IFSOCK 0140000

// POSIX 默认 umask
#define VFS_DEFAULT_UMASK 022

#define VFS_PRINT(fmt, ...) \
    printk("[VFS] " fmt, ##__VA_ARGS__)

#define VFS_PANIC(fmt, ...) \
    printp("[VFS] " fmt, ##__VA_ARGS__)

#define VFS_WARN(fmt, ...) \
    printk("[VFS] WARNING : " fmt, ##__VA_ARGS__)

#define VFS_INFO_PRINT(name) \
    VFS_PRINT("register filesystem : [\"name\" = \"%s\"]\n", name)


// 用于 setattr 的属性有效标志
typedef enum {
    ATTR_MODE  = 1 << 0,
    ATTR_UID   = 1 << 1,
    ATTR_GID   = 1 << 2,
    ATTR_SIZE  = 1 << 3,
    ATTR_ATIME = 1 << 4,
    ATTR_MTIME = 1 << 5,
} iattr_flag_t;

// 权限掩码
typedef enum {
    MAY_READ  = 1 << 0,
    MAY_WRITE = 1 << 1,
    MAY_EXEC  = 1 << 2,
} perm_mask_t;

// 用于快速比较字符串
struct qstr {
    const char *name;
    uint32_t len;
    uint32_t hash;
};

// 文件系统类型，用于注册文件系统
struct file_system_type {
    const char *name;

    /**
     * 挂载文件系统
     *
     * @param fst 文件系统类型指针
     * @param flags 挂载标志
     * @param dev_name 设备名称
     * @param data 文件系统特定数据
     * @param out 输出超级块引用
     */
    int (*mount)(
        struct file_system_type *fst,
        mount_flags_t flags,
        const char *dev_name,
        void *data,
        SuperBlockRef *out
    );

    /**
     * 卸载文件系统时调用，释放超级块资源
     *
     * @param sb 超级块引用
     */
    void (*kill_sb)(SuperBlockRef *sb);
    struct list_head list;   // 用于挂入 fs_list_head 链表的节点
};

// 超级块操作表
struct super_operations {
    /**
     * 分配一个新的 inode 结构体
     *
     * @param sb 所属超级块
     * @param out 输出 inode 引用
     */
    int (*alloc_inode)(SuperBlockRef *sb, InodeRef *out);

    /**
     * 销毁 inode 结构体本身的内存
     *
     * @param inode 要销毁的 inode
     */
    void (*destroy_inode)(InodeRef *inode);

    /**
     * 驱逐 inode 时释放其持有的资源
     *
     * @param inode 要驱逐的 inode
     */
    void (*evict_inode)(InodeRef *inode);

    /**
     * 卸载文件系统时释放超级块私有资源
     *
     * @param sb 要释放的超级块
     */
    void (*put_super)(SuperBlockRef *sb);

    /**
     * 同步文件系统数据到持久存储
     *
     * @param sb 超级块
     * @param wait 是否同步等待完成
     */
    int (*sync_fs)(SuperBlockRef *sb, bool wait);

    /**
     * 获取文件系统统计信息
     *
     * @param dentry 文件系统中的任意目录项
     * @param buf 输出统计信息
     */
    int (*statfs)(DentryRef *dentry, struct statfs *buf);
};

// 索引节点操作表
struct inode_operations {
    /**
     * 在目录中按名称查找目录项
     *
     * @param dir 父目录 inode
     * @param dentry 待查找的 dentry（name 已填充）
     */
    int (*lookup)(InodeRef *dir, DentryRef *dentry);

    /**
     * 在目录中创建普通文件
     *
     * @param dir 父目录 inode
     * @param dentry 新文件的 dentry（name 已填充）
     * @param mode 文件权限
     */
    int (*create)(InodeRef *dir, DentryRef *dentry, mode_t mode);

    /**
     * 创建软链接
     *
     * @param dir 父目录 inode
     * @param dentry 新软链接的 dentry（name 已设置）
     * @param target 软链接指向的目标路径字符串
     */
    int (*symlink)(InodeRef *dir, DentryRef *dentry, const char *target);

    /**
     * 创建硬链接
     *
     * @param old_dentry 已存在文件的 dentry
     * @param dir 目标目录 inode
     * @param new_dentry 新硬链接的 dentry（name 已设置）
     */
    int (*link)(DentryRef *old_dentry, InodeRef *dir, DentryRef *new_dentry);

    /**
     * 删除文件
     *
     * @param dir 父目录 inode
     * @param dentry 待删除文件的 dentry
     */
    int (*unlink)(InodeRef *dir, DentryRef *dentry);

    /**
     * 创建目录
     *
     * @param dir 父目录 inode
     * @param dentry 新目录的 dentry（name 已设置）
     * @param mode 目录权限
     */
    int (*mkdir)(InodeRef *dir, DentryRef *dentry, mode_t mode);

    /**
     * 删除空目录
     *
     * @param dir 父目录 inode
     * @param dentry 待删除目录的 dentry
     */
    int (*rmdir)(InodeRef *dir, DentryRef *dentry);

    /**
     * 重命名或移动文件/目录
     *
     * @param old_dir 源目录 inode
     * @param old_dentry 源目录项
     * @param new_dir 目标目录 inode
     * @param new_dentry 目标目录项
     */
    int (*rename)(
        InodeRef *old_dir,
        DentryRef *old_dentry,
        InodeRef *new_dir,
        DentryRef *new_dentry
    );

    /**
     * 获取文件属性
     *
     * @param path 文件路径
     * @param stat 返回文件状态信息
     */
    int (*getattr)(Path *path, struct kstat *stat);

    /**
     * 设置文件属性
     *
     * @param dentry 目标文件目录项
     * @param attr 要设置的属性
     */
    int (*setattr)(DentryRef *dentry, struct iattr *attr);

    /**
     * 读取符号链接指向的目标路径
     *
     * @param inode 符号链接 inode
     * @param buf 缓冲区，用于接收目标路径
     * @param bufsiz 缓冲区大小
     *
     * @return 实际写入的字节数
     */
    ssize_t (*readlink)(InodeRef *inode, char *buf, size_t bufsiz);

    /**
     * 创建设备节点
     *
     * @param dir 父目录 inode
     * @param dentry 新设备节点的 dentry
     * @param mode 文件类型和权限
     * @param dev 设备号
     */
    int (*mknod)(InodeRef *dir, DentryRef *dentry, mode_t mode, dev_t dev);
};

// 目录项操作表
struct dentry_operations {
    /**
     * 比较目录项名称
     *
     * @param dentry 目录项
     * @param len 字符串长度
     * @param str 待比较的字符串
     */
    int (*compare)(const Dentry *dentry, uint32_t len, const char *str);

    /**
     * 释放目录项资源
     *
     * @param dentry 目录项
     */
    void (*release)(Dentry *dentry);
};

// 注册文件系统
int vfs_register_filesystem(struct file_system_type *fs);

#ifdef __cplusplus
}
#endif