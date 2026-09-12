/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "core.h"
#include "cache.hpp"
#include "vfsmount.hpp"
#include "file.hpp"
#include "pathwalk.hpp"
#include <cpp/klib.hpp>
#include <cpp/enum.hpp>
#include <task.h>
#include <drivers.h>
#include <initcall.h>

namespace {
    struct {
        Spinlock lock;
        ListHead list;
    } fs_list_head;

    /**
     * 准备创建路径组件
     *
     * 调用者必须已经持有父目录的 inode 锁
     *
     * @param parent_lock 父目录 inode 锁，用于验证调用者已持锁
     * @param parent 父目录 dentry
     * @param name 组件名
     * @param len 组件名长度
     *
     * @return 已准备好的 dentry 引用
     */
    Kresult<DentryRef> vfs_prepare_dentry(
        InodeLock& parent_lock,
        const DentryRef& parent,
        const char *name,
        size_t len
    ) {
        (void)parent_lock;

        // 先查找缓存，避免重复创建同名 dentry
        DentryRef existing = vfs_cache_dentry_find(&*parent, name, len);
        if (existing) {
            DentryLock existing_lock(existing);

            // 已存在正 dentry，说明组件已经存在
            if (existing_lock.raw().inode)
                return KCXX_ERR(-EEXIST);

            // 已存在负 dentry，直接复用
            return KCXX_OK(KL::move(existing));
        }

        // 缓存未命中，分配新的负 dentry
        DentryRef new_dentry = kheap_create<Dentry, DentryRef>(
            parent,
            name,
            len
        );
        if (!new_dentry)
            return KCXX_ERR(-ENOMEM);

        /*
         * 作为负缓存立即发布
         * 这样调用者无需再自行加入缓存和父链表
         */
        vfs_cache_dentry_add(&*new_dentry);
        vfs_dentry_attach(parent, new_dentry);

        return KCXX_OK(KL::move(new_dentry));
    }

    /**
     * 查找路径组件
     *
     * 调用者必须已经持有父目录的 inode 锁
     *
     * @param parent_lock 父目录 inode 锁，用于验证调用者已持锁
     * @param parent 父目录 dentry
     * @param name 组件名
     * @param len 组件名长度
     *
     * @return 已存在的 dentry 引用
     */
    Kresult<DentryRef> vfs_lookup_component(
        InodeLock& parent_lock,
        const DentryRef& parent,
        const char *name,
        size_t len
    ) {
        (void)parent_lock;

        DentryRef existing = vfs_cache_dentry_find(&*parent, name, len);
        if (existing) {
            DentryLock existing_lock(existing);
            if (existing_lock.raw().inode)
                return KCXX_OK(KL::move(existing));
            else
                return KCXX_ERR(-ENOENT);
        }

        DentryRef new_dentry = kheap_create<Dentry, DentryRef>(
            parent,
            name,
            len
        );
        if (!new_dentry)
            return KCXX_ERR(-ENOMEM);

        InodeRef parent_inode_ref;
        {
            DentryLock dlock(parent);
            parent_inode_ref = dlock.raw().inode;
        }
        if (!parent_inode_ref)
            return KCXX_ERR(-ENOTDIR);

        struct inode_operations *ops = parent_inode_ref.raw().ops;
        if (!ops || !ops->lookup)
            return KCXX_ERR(-ENOTDIR);

        int err = ops->lookup(&parent_inode_ref, &new_dentry);
        if (err)
            return KCXX_ERR(err);

        {
            DentryLock new_dentry_lock(new_dentry);
            if (!new_dentry_lock.raw().inode)
                return KCXX_ERR(-ENOENT);
        }

        vfs_cache_dentry_add(&*new_dentry);
        vfs_dentry_attach(parent, new_dentry);

        return KCXX_OK(KL::move(new_dentry));
    }

    /**
     * 检查 inode 权限
     *
     * @param inode 目标 inode 引用
     * @param mask 权限掩码
     */
    bool vfs_inode_permission(const InodeRef& inode, perm_mask_t mask) {
        uid_t uid;
        gid_t gid;
        task_get_current_ugid(&uid, &gid);

        // root 用户拥有全部权限
        if (uid == 0)
            return true;

        InodeLock lock(inode);
        const auto& raw = lock.raw();

        mode_t mode = raw.mode;
        uid_t owner_uid = raw.uid;
        gid_t owner_gid = raw.gid;

        if (uid == owner_uid) {
            // 属主权限
            if ((mask & MAY_READ) && !(mode & S_IRUSR))
                return false;
            if ((mask & MAY_WRITE) && !(mode & S_IWUSR))
                return false;
            if ((mask & MAY_EXEC) && !(mode & S_IXUSR))
                return false;
        } else if (gid == owner_gid) {
            // 属组权限
            if ((mask & MAY_READ) && !(mode & S_IRGRP))
                return false;
            if ((mask & MAY_WRITE) && !(mode & S_IWGRP))
                return false;
            if ((mask & MAY_EXEC) && !(mode & S_IXGRP))
                return false;
        } else {
            // 其他用户权限
            if ((mask & MAY_READ) && !(mode & S_IROTH))
                return false;
            if ((mask & MAY_WRITE) && !(mode & S_IWOTH))
                return false;
            if ((mask & MAY_EXEC) && !(mode & S_IXOTH))
                return false;
        }

        return true;
    }

    /**
     * 查找文件系统类型
     *
     * @param name 文件系统名称
     *
     * @return 文件系统类型指针
     */
    struct file_system_type *vfs_find_filesystem(const char *name) {
        if (!name)
            return nullptr;

        struct file_system_type *fs = nullptr;

        fs_list_head.lock.lock();

        list_head *pos = fs_list_head.list.next;
        while (pos != &fs_list_head.list) {
            struct file_system_type *entry =
                cxx_container_of(pos, struct file_system_type, list);

            if (!strcmp(entry->name, name)) {
                fs = entry;
                break;
            }

            pos = pos->next;
        }

        fs_list_head.lock.unlock();
        return fs;
    }

    /**
     * 挂载根文件系统
     *
     * 根挂载没有挂载点和父挂载
     * 成功后将设置全局根挂载
     */
    int vfs_mount_root(void) {
        // 查找 tmpfs 文件系统类型
        struct file_system_type *fs = vfs_find_filesystem("tmpfs");
        if (!fs)
            return -ENODEV;

        // 调用 tmpfs mount 回调，获取超级块
        SuperBlockRef sb;
        int err = fs->mount(fs, MS_NOUSER, nullptr, nullptr, &sb);
        if (err)
            return err;

        // 根目录项引用
        DentryRef root_dentry(sb.raw().root);
        if (!root_dentry)
            return -EIO;

        // 创建根挂载实例，没有挂载点和父挂载
        VfsMountRef root_mnt = kheap_create<VfsMount, VfsMountRef>(
            KL::move(sb),
            KL::move(root_dentry),
            DentryRef(nullptr),
            VfsMountRef(nullptr),
            MS_NOUSER
        );
        if (!root_mnt)
            return -ENOMEM;

        // 设置全局根挂载
        {
            VfsMountLock<false> wlock(root_mnt);
            wlock.set_root(root_mnt);
        }

        return 0;
    }

    /**
     * 重命名核心逻辑
     *
     * 调用者必须已经持有两个父目录的 inode 锁
     * 同目录时两个锁引用指向同一个对象
     */
    int vfs_rename_do(
        InodeLock& old_parent_lock,
        InodeLock& new_parent_lock,
        InodeRef& old_parent_inode_ref,
        InodeRef& new_parent_inode_ref,
        const DentryRef& old_parent_dentry,
        const DentryRef& new_parent_dentry,
        const char *old_name,
        size_t old_namelen,
        const char *new_name,
        size_t new_namelen
    ) {
        // 查找源 dentry
        Kresult<DentryRef> old_dentry_res = vfs_lookup_component(
            old_parent_lock,
            old_parent_dentry,
            old_name,
            old_namelen
        );
        KCXX_ERR_RETURN(old_dentry_res);

        DentryRef old_dentry = KL::move(old_dentry_res.value());
        InodeRef old_inode_ref;
        {
            DentryLock dlock(old_dentry);
            old_inode_ref = dlock.raw().inode;
        }
        if (!old_inode_ref)
            return -ENOENT;

        // 如果源是目录，检查目标父目录不能位于源目录内部
        {
            InodeLock ilock(old_inode_ref);
            if (S_ISDIR(ilock.raw().mode)) {
                DentryRef tmp(new_parent_dentry);
                while (tmp) {
                    if (&*tmp == &*old_dentry) {
                        // 目标父目录在源目录内部，会形成目录环
                        return -EINVAL;
                    }
                    Dentry *parent_ptr = tmp.raw().parent;
                    if (!parent_ptr)
                        break;
                    tmp = DentryRef(parent_ptr);
                }
            }
        }

        // 查找或创建目标 dentry
        DentryRef new_dentry;
        bool new_dentry_created = false;

        DentryRef existing = vfs_cache_dentry_find(
            &*new_parent_dentry,
            new_name,
            new_namelen
        );
        if (existing) {
            // 已存在，直接使用
            new_dentry = KL::move(existing);
        } else {
            // 目标不存在，创建新的负 dentry
            new_dentry = kheap_create<Dentry, DentryRef>(
                new_parent_dentry,
                new_name,
                new_namelen
            );
            if (!new_dentry)
                return -ENOMEM;
            new_dentry_created = true;
        }

        struct inode_operations *ops = old_parent_inode_ref.raw().ops;
        if (!ops || !ops->rename)
            return -EINVAL;

        // 调用文件系统 rename 回调
        int err = ops->rename(
            &old_parent_inode_ref,
            &old_dentry,
            &new_parent_inode_ref,
            &new_dentry
        );
        if (err)
            return err;

        // 移除源 dentry 的缓存和父链表关系
        vfs_cache_dentry_del(&*old_dentry);
        vfs_dentry_detach(old_dentry);

        // 只有新创建的 dentry 才需要加入缓存和父链表
        if (new_dentry_created) {
            vfs_cache_dentry_add(&*new_dentry);
            vfs_dentry_attach(new_parent_dentry, new_dentry);
        }

        return 0;
    }

    /**
     * 设备节点默认打开函数
     *
     * 在打开设备节点时，根据设备号查找真实驱动操作表，
     * 替换 File 对象中的操作表，并调用真实驱动的 open。
     */
    int dev_fops_open(InodeRef *inode, FileRef *file) {
        // 从 inode 读取设备号
        dev_t dev = 0;
        mode_t mode = S_NONE;
        {
            InodeRef inode_ref = *inode;
            InodeLock lock(inode_ref);
            dev = lock.raw().rdev;
            mode = lock.raw().mode;
        }

        struct file_operations *real_fops = drivers_dev_find(dev, mode);
        if (!real_fops)
            return -ENODEV;

        // 替换 File 中的操作表
        {
            FileLock lock(*file);
            lock.raw().fop = real_fops;
        }

        // 调用真实驱动的 open（如果存在）
        if (real_fops->open)
            return real_fops->open(inode, file);

        return 0;
    }
}

// 设备节点默认操作表
struct file_operations dev_fops = {
    .open = dev_fops_open,
    .release = nullptr,
    .read = nullptr,
    .write = nullptr,
    .llseek = nullptr,
    .fsync = nullptr,
};

int vfs_register_filesystem(struct file_system_type *fs) {
    if (!fs || !fs->name)
        return -EINVAL;

    fs_list_head.lock.lock();

    list_head *pos = fs_list_head.list.next;
    while (pos != &fs_list_head.list) {
        struct file_system_type *entry =
            cxx_container_of(pos, struct file_system_type, list);

        if (!strcmp(entry->name, fs->name)) {
            fs_list_head.lock.unlock();
            return -EEXIST;
        }

        pos = pos->next;
    }

    fs_list_head.list.add_tail(static_cast<ListHead *>(&fs->list));

    fs_list_head.lock.unlock();

    VFS_INFO_PRINT(fs->name);

    return 0;
}

int vfs_file_copy(FileRef *out, const FileRef *file) {
    if (!out || !file)
        return -EINVAL;

    new (out) FileRef(*file);
    return 0;
}

void vfs_close(FileRef *file) {
    file->~FileRef();
}

int vfs_path_copy(Path *out, const Path *path) {
    if (!out || !path)
        return -EINVAL;

    new (out) Path(*path);
    return 0;
}

void vfs_path_release(Path *path) {
    path->~Path();
}

int vfs_mount(
    const char *dev_name,
    const char *dir_name,
    const char *type,
    mount_flags_t flags,
    void *data,
    bool from_kernel
) {
    if (!dir_name || !type)
        return -EINVAL;

    if (!from_kernel && (flags & MS_NOUSER))
        return -EINVAL;

    Path root;
    Path pwd;
    task_get_current_fs(&root, &pwd);

    // 解析挂载点
    Kresult<Path> mp_res = vfs_pathwalk_lookup(
        dir_name,
        LOOKUP_DIRECTORY,
        &pwd
    );
    KCXX_ERR_RETURN(mp_res);

    Path mountpoint = KL::move(mp_res.value());

    // 查找文件系统类型
    struct file_system_type *fs = vfs_find_filesystem(type);
    if (!fs)
        return -ENODEV;

    // 调用文件系统 mount 回调
    SuperBlockRef sb;
    int err = fs->mount(fs, flags, dev_name, data, &sb);
    if (err)
        return err;

    DentryRef root_dentry(sb.raw().root);
    VfsMountRef parent_mnt(mountpoint.mnt());
    DentryRef mp_dentry(mountpoint.dentry());

    // 创建挂载实例
    VfsMountRef mnt = kheap_create<VfsMount, VfsMountRef>(
        KL::move(sb),
        KL::move(root_dentry),
        KL::move(mp_dentry),
        parent_mnt,
        flags
    );
    if (!mnt)
        return -ENOMEM;

    return 0;
}

int vfs_umount(const char *dir_name, int flags, bool from_kernel) {
    if (!dir_name || flags)
        return -EINVAL;

    Path root;
    Path pwd;
    task_get_current_fs(&root, &pwd);

    // 解析挂载点路径
    Kresult<Path> mp_res = vfs_pathwalk_lookup(
        dir_name,
        LOOKUP_DIRECTORY,
        &pwd
    );
    KCXX_ERR_RETURN(mp_res);

    Path mountpoint = KL::move(mp_res.value());
    DentryRef mp_dentry(mountpoint.dentry());

    // 获取根挂载作为查找种子
    VfsMountRef seed(root.mnt());

    // 查找挂载实例
    VfsMountRef target;
    {
        VfsMountLock<true> rlock(seed);
        target = rlock.find(mp_dentry);
        if (!target)
            return -ENOENT;

        if (!from_kernel && (target.raw().flags & MS_NOUSER))
            return -EPERM;
    }

    // 写锁下检查子挂载并摘除
    {
        VfsMountLock<false> wlock(target);

        // 检查是否有子挂载
        if (!wlock.raw().mounts.empty())
            return -EBUSY;

        // 摘除，根挂载没有父，内部会处理
        wlock.detach_from_parent(target);
    }

    return 0;
}

int vfs_get_root_path(Path *out) {
    if (!out)
        return -EINVAL;

    // 获取全局根挂载
    VfsMountRef root_mnt;
    int err = vfsmount_get_root(&root_mnt);
    if (err)
        return err;

    // 从根挂载取出根目录项引用
    DentryRef root_dentry(root_mnt.raw().root);

    // 在调用者提供的内存上构造 Path
    new (out) Path(KL::move(root_dentry), KL::move(root_mnt));
    return 0;
}

dev_t vfs_inode_get_rdev(InodeRef *inode) {
    if (!inode)
        return 0;

    InodeRef ref = *inode;
    InodeLock lock(ref);
    return lock.raw().rdev;
}

void *vfs_file_get_private(FileRef *file) {
    if (!file)
        return nullptr;

    FileRef ref = *file;
    FileLock lock(ref);
    return lock.raw().private_data;
}

void vfs_file_set_private(FileRef *file, void *priv) {
    if (!file)
        return;

    FileRef ref = *file;
    FileLock lock(ref);
    lock.raw().private_data = priv;
}

bool vfs_init(void) {
    // 初始化 dcache 哈希表
    if (!vfs_cache_dentry_init())
        return false;

    // 初始化 icache 哈希表
    if (!vfs_cache_inode_init())
        return false;

    // 触发文件系统注册
    initcall(fs, 0);

    // 挂载根文件系统
    if (vfs_mount_root() != 0)
        return false;

    // 获取根路径
    Path root_path;
    if (vfs_get_root_path(&root_path) != 0)
        return false;

    // 创建 /dev 目录
    int err = vfs_mkdir(
        "/dev",
        S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
        &root_path
    );
    if (err)
        return false;

    // 挂载 /dev
    err = vfs_mount(nullptr, "/dev", "tmpfs", MS_NOUSER, nullptr, true);
    if (err)
        return false;

    VFS_PRINT("vfs init success\n");
    return true;
}

off_t vfs_lseek(FileRef *file, off_t offset, seek_whence_t whence) {
    if (!file)
        return -EBADF;

    FileRef ref = *file;
    FileLock lock(ref);

    struct file_operations *ops = lock.raw().fop;
    if (!ops || !ops->llseek)
        return -ESPIPE;

    off_t current = lock.raw().pos;
    off_t new_pos = ops->llseek(file, current, offset, whence);
    if (new_pos < 0)
        return new_pos;

    lock.raw().pos = new_pos;
    return new_pos;
}

ssize_t vfs_read(FileRef *file, char *buf, size_t count, off_t *pos) {
    if (!file)
        return -EBADF;

    FileRef ref = *file;
    FileLock lock(ref);

    struct file_operations *ops = lock.raw().fop;
    if (!ops || !ops->read)
        return -EINVAL;

    // 外部偏移优先，否则使用文件内部偏移
    off_t offset = pos ? *pos : lock.raw().pos;

    ssize_t ret = ops->read(file, buf, count, &offset);
    if (ret > 0) {
        if (pos)
            *pos = offset;
        else
            lock.raw().pos = offset;
    }

    return ret;
}

ssize_t vfs_write(FileRef *file, const char *buf, size_t count, off_t *pos) {
    if (!file)
        return -EBADF;

    FileRef ref = *file;
    FileLock lock(ref);

    struct file_operations *ops = lock.raw().fop;
    if (!ops || !ops->write)
        return -EINVAL;

    // 外部偏移优先，否则使用文件内部偏移
    off_t offset = pos ? *pos : lock.raw().pos;

    // 追加写时从 inode 获取文件大小
    if (ref.raw().flags & O_APPEND) {
        DentryRef dentry(ref.raw().path.dentry());
        InodeRef inode_ref;
        {
            DentryLock dlock(dentry);
            inode_ref = dlock.raw().inode;
        }
        if (!inode_ref)
            return -EBADF;

        InodeLock ilock(inode_ref);
        offset = ilock.raw().size;
    }

    ssize_t ret = ops->write(file, buf, count, &offset);
    if (ret > 0) {
        if (pos)
            *pos = offset;
        else
            lock.raw().pos = offset;
    }

    return ret;
}

int vfs_truncate(FileRef *file, off_t length) {
    if (!file)
        return -EBADF;

    FileRef ref = *file;

    // 从文件路径获取 inode
    DentryRef dentry(ref.raw().path.dentry());
    InodeRef inode_ref;
    {
        DentryLock dlock(dentry);
        inode_ref = dlock.raw().inode;
    }
    if (!inode_ref)
        return -EBADF;

    struct inode_operations *ops = inode_ref.raw().ops;
    if (!ops || !ops->setattr)
        return -EINVAL;

    struct iattr attr = {
        .ia_valid = ATTR_SIZE,
        .ia_size  = length,
    };

    return ops->setattr(&dentry, &attr);
}

int vfs_mkdir(const char *path, mode_t mode, const Path *pwd) {
    if (!path || !pwd)
        return -EINVAL;

    const char *name;
    size_t namelen;

    // 解析父目录和组件名
    Kresult<Path> parent_res = vfs_pathwalk_parent(path, pwd, &name, &namelen);
    KCXX_ERR_RETURN(parent_res);

    Path parent_path = KL::move(parent_res.value());
    DentryRef parent_dentry(parent_path.dentry());

    InodeRef parent_inode_ref;
    {
        DentryLock dlock(parent_dentry);
        parent_inode_ref = dlock.raw().inode;
    }
    if (!parent_inode_ref)
        return -ENOENT;

    // 父目录需要写和执行权限
    if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有父目录 inode 锁
    InodeLock parent_lock(parent_inode_ref);

    // 在锁内准备 dentry，避免并发创建同名条目
    Kresult<DentryRef> new_dentry_res = vfs_prepare_dentry(
        parent_lock,
        parent_dentry,
        name,
        namelen
    );
    KCXX_ERR_RETURN(new_dentry_res);

    DentryRef new_dentry = KL::move(new_dentry_res.value());

    struct inode_operations *ops = parent_inode_ref.raw().ops;
    if (!ops || !ops->mkdir)
        return -EINVAL;

    // 调用文件系统 mkdir 回调
    int err = ops->mkdir(&parent_inode_ref, &new_dentry, mode);
    if (err)
        return err;

    /*
     * mkdir 成功后，vfs_prepare_dentry 已经将 dentry 加入缓存和父链表
     * 这里不需要重复操作
     */
    return 0;
}

int vfs_rmdir(const char *path, const Path *pwd) {
    if (!path || !pwd)
        return -EINVAL;

    const char *name;
    size_t namelen;

    // 解析父目录和组件名
    Kresult<Path> parent_res = vfs_pathwalk_parent(path, pwd, &name, &namelen);
    KCXX_ERR_RETURN(parent_res);

    Path parent_path = KL::move(parent_res.value());
    DentryRef parent_dentry(parent_path.dentry());

    InodeRef parent_inode_ref;
    {
        DentryLock dlock(parent_dentry);
        parent_inode_ref = dlock.raw().inode;
    }
    if (!parent_inode_ref)
        return -ENOENT;

    // 父目录需要写和执行权限
    if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有父目录 inode 锁
    InodeLock parent_lock(parent_inode_ref);

    // 查找目标组件
    Kresult<DentryRef> target_res = vfs_lookup_component(
        parent_lock,
        parent_dentry,
        name,
        namelen
    );
    KCXX_ERR_RETURN(target_res);

    DentryRef target = KL::move(target_res.value());

    // 确保目标是目录
    {
        DentryLock target_lock(target);
        InodeRef target_inode_ref = target_lock.raw().inode;
        if (!target_inode_ref)
            return -ENOENT;

        InodeLock target_inode_lock(target_inode_ref);
        if (!S_ISDIR(target_inode_lock.raw().mode))
            return -ENOTDIR;
    }

    struct inode_operations *ops = parent_inode_ref.raw().ops;
    if (!ops || !ops->rmdir)
        return -EINVAL;

    // 调用文件系统 rmdir 回调
    int err = ops->rmdir(&parent_inode_ref, &target);
    if (err)
        return err;

    // 从缓存和父目录子链表移除
    vfs_cache_dentry_del(&*target);
    vfs_dentry_detach(target);

    return 0;
}

int vfs_unlink(const char *path, const Path *pwd) {
    if (!path || !pwd)
        return -EINVAL;

    const char *name;
    size_t namelen;

    // 解析父目录和组件名
    Kresult<Path> parent_res = vfs_pathwalk_parent(path, pwd, &name, &namelen);
    KCXX_ERR_RETURN(parent_res);

    Path parent_path = KL::move(parent_res.value());
    DentryRef parent_dentry(parent_path.dentry());

    InodeRef parent_inode_ref;
    {
        DentryLock dlock(parent_dentry);
        parent_inode_ref = dlock.raw().inode;
    }
    if (!parent_inode_ref)
        return -ENOENT;

    // 父目录需要写和执行权限
    if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有父目录 inode 锁
    InodeLock parent_lock(parent_inode_ref);

    // 查找目标组件
    Kresult<DentryRef> target_res = vfs_lookup_component(
        parent_lock,
        parent_dentry,
        name,
        namelen
    );
    KCXX_ERR_RETURN(target_res);

    DentryRef target = KL::move(target_res.value());

    // 确保目标不是目录
    {
        DentryLock target_lock(target);
        InodeRef target_inode_ref = target_lock.raw().inode;
        if (!target_inode_ref)
            return -ENOENT;

        InodeLock target_inode_lock(target_inode_ref);
        if (S_ISDIR(target_inode_lock.raw().mode))
            return -EISDIR;
    }

    struct inode_operations *ops = parent_inode_ref.raw().ops;
    if (!ops || !ops->unlink)
        return -EINVAL;

    // 调用文件系统 unlink 回调
    int err = ops->unlink(&parent_inode_ref, &target);
    if (err)
        return err;

    // 从缓存和父目录子链表移除
    vfs_cache_dentry_del(&*target);
    vfs_dentry_detach(target);

    return 0;
}

int vfs_symlink(const char *target, const char *linkpath, const Path *pwd) {
    if (!target || !linkpath || !pwd)
        return -EINVAL;

    const char *name;
    size_t namelen;

    // 解析父目录和组件名
    Kresult<Path> parent_res = vfs_pathwalk_parent(linkpath, pwd, &name, &namelen);
    KCXX_ERR_RETURN(parent_res);

    Path parent_path = KL::move(parent_res.value());
    DentryRef parent_dentry(parent_path.dentry());

    InodeRef parent_inode_ref;
    {
        DentryLock dlock(parent_dentry);
        parent_inode_ref = dlock.raw().inode;
    }
    if (!parent_inode_ref)
        return -ENOENT;

    // 父目录需要写和执行权限
    if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有父目录 inode 锁
    InodeLock parent_lock(parent_inode_ref);

    // 准备新的 dentry
    Kresult<DentryRef> new_dentry_res = vfs_prepare_dentry(
        parent_lock,
        parent_dentry,
        name,
        namelen
    );
    KCXX_ERR_RETURN(new_dentry_res);

    DentryRef new_dentry = KL::move(new_dentry_res.value());

    struct inode_operations *ops = parent_inode_ref.raw().ops;
    if (!ops || !ops->symlink)
        return -EINVAL;

    // 调用文件系统 symlink 回调
    int err = ops->symlink(&parent_inode_ref, &new_dentry, target);
    if (err)
        return err;

    /*
     * symlink 成功后，vfs_prepare_dentry 已经将 dentry 加入缓存和父链表
     * 这里不需要重复操作
     */
    return 0;
}

int vfs_link(
    const char *oldpath,
    const Path *old_pwd,
    const char *newpath,
    const Path *new_pwd
) {
    if (!oldpath || !old_pwd || !newpath || !new_pwd)
        return -EINVAL;

    // 解析旧路径，得到现有文件的 dentry
    Kresult<Path> old_res = vfs_pathwalk_lookup(
        oldpath,
        LOOKUP_FOLLOW,
        old_pwd
    );
    KCXX_ERR_RETURN(old_res);

    Path old_path = KL::move(old_res.value());
    DentryRef old_dentry(old_path.dentry());

    // 解析新路径的父目录和组件名
    const char *new_name;
    size_t new_namelen;
    Kresult<Path> new_parent_res = vfs_pathwalk_parent(
        newpath,
        new_pwd,
        &new_name,
        &new_namelen
    );
    KCXX_ERR_RETURN(new_parent_res);

    Path new_parent_path = KL::move(new_parent_res.value());
    DentryRef new_parent_dentry(new_parent_path.dentry());

    InodeRef old_inode_ref;
    {
        DentryLock dlock(old_dentry);
        old_inode_ref = dlock.raw().inode;
    }
    if (!old_inode_ref)
        return -ENOENT;

    // 检查旧文件不是目录
    {
        InodeLock ilock(old_inode_ref);
        if (S_ISDIR(ilock.raw().mode))
            return -EPERM;
    }

    InodeRef new_parent_inode_ref;
    {
        DentryLock dlock(new_parent_dentry);
        new_parent_inode_ref = dlock.raw().inode;
    }
    if (!new_parent_inode_ref)
        return -ENOENT;

    // 新路径父目录需要写和执行权限
    if (!vfs_inode_permission(new_parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有新路径父目录 inode 锁
    InodeLock new_parent_lock(new_parent_inode_ref);

    // 准备新的 dentry
    Kresult<DentryRef> new_dentry_res = vfs_prepare_dentry(
        new_parent_lock,
        new_parent_dentry,
        new_name,
        new_namelen
    );
    KCXX_ERR_RETURN(new_dentry_res);

    DentryRef new_dentry = KL::move(new_dentry_res.value());

    struct inode_operations *ops = new_parent_inode_ref.raw().ops;
    if (!ops || !ops->link)
        return -EINVAL;

    // 调用文件系统 link 回调
    int err = ops->link(&old_dentry, &new_parent_inode_ref, &new_dentry);
    if (err)
        return err;

    /*
     * link 成功后，vfs_prepare_dentry 已经将 dentry 加入缓存和父链表
     * 这里不需要重复操作
     */
    return 0;
}

int vfs_rename(
    const char *oldpath,
    const Path *old_pwd,
    const char *newpath,
    const Path *new_pwd,
    rename_flags_t flags
) {
    if (!oldpath || !old_pwd || !newpath || !new_pwd)
        return -EINVAL;

    // 当前仅支持 RENAME_NONE
    if (flags != RENAME_NONE)
        return -EINVAL;

    const char *old_name;
    size_t old_namelen;
    const char *new_name;
    size_t new_namelen;

    // 解析旧路径的父目录和组件名
    Kresult<Path> old_parent_res = vfs_pathwalk_parent(
        oldpath,
        old_pwd,
        &old_name,
        &old_namelen
    );
    KCXX_ERR_RETURN(old_parent_res);
    Path old_parent_path = KL::move(old_parent_res.value());
    DentryRef old_parent_dentry(old_parent_path.dentry());

    // 解析新路径的父目录和组件名
    Kresult<Path> new_parent_res = vfs_pathwalk_parent(
        newpath,
        new_pwd,
        &new_name,
        &new_namelen
    );
    KCXX_ERR_RETURN(new_parent_res);
    Path new_parent_path = KL::move(new_parent_res.value());
    DentryRef new_parent_dentry(new_parent_path.dentry());

    // 获取两个父目录的 inode
    InodeRef old_parent_inode_ref;
    InodeRef new_parent_inode_ref;
    {
        DentryLock dlock(old_parent_dentry);
        old_parent_inode_ref = dlock.raw().inode;
    }
    {
        DentryLock dlock(new_parent_dentry);
        new_parent_inode_ref = dlock.raw().inode;
    }
    if (!old_parent_inode_ref || !new_parent_inode_ref)
        return -ENOENT;

    // 父目录权限：都需要写和执行权限
    if (
        !vfs_inode_permission(old_parent_inode_ref, MAY_WRITE | MAY_EXEC) ||
        !vfs_inode_permission(new_parent_inode_ref, MAY_WRITE | MAY_EXEC)
    ) return -EACCES;

    // 判断父目录是否相同，决定锁顺序
    bool same_dir = (
        old_parent_inode_ref.operator->() ==
        new_parent_inode_ref.operator->()
    );

    if (same_dir) {
        // 同目录只需一把锁
        InodeLock old_lock(old_parent_inode_ref);
        return vfs_rename_do(
            old_lock,
            old_lock,
            old_parent_inode_ref,
            new_parent_inode_ref,
            old_parent_dentry,
            new_parent_dentry,
            old_name,
            old_namelen,
            new_name,
            new_namelen
        );
    } else {
        // 跨目录时按 inode 地址排序获取锁，防止死锁
        if (
            old_parent_inode_ref.operator->() <
            new_parent_inode_ref.operator->()
        ) {
            InodeLock old_lock(old_parent_inode_ref);
            InodeLock new_lock(new_parent_inode_ref);
            return vfs_rename_do(
                old_lock,
                new_lock,
                old_parent_inode_ref,
                new_parent_inode_ref,
                old_parent_dentry,
                new_parent_dentry,
                old_name,
                old_namelen,
                new_name,
                new_namelen
            );
        } else {
            InodeLock new_lock(new_parent_inode_ref);
            InodeLock old_lock(old_parent_inode_ref);
            return vfs_rename_do(
                old_lock,
                new_lock,
                old_parent_inode_ref,
                new_parent_inode_ref,
                old_parent_dentry,
                new_parent_dentry,
                old_name,
                old_namelen,
                new_name,
                new_namelen
            );
        }
    }
}

int vfs_getattr(const char *path, struct kstat *stat, const Path *pwd) {
    if (!path || !stat || !pwd)
        return -EINVAL;

    // 解析路径
    Kresult<Path> path_res = vfs_pathwalk_lookup(
        path,
        LOOKUP_FOLLOW,
        pwd
    );
    KCXX_ERR_RETURN(path_res);

    Path target_path = KL::move(path_res.value());
    DentryRef target_dentry(target_path.dentry());

    InodeRef inode_ref;
    {
        DentryLock dlock(target_dentry);
        inode_ref = dlock.raw().inode;
    }
    if (!inode_ref)
        return -ENOENT;

    struct inode_operations *ops = inode_ref.raw().ops;
    if (!ops || !ops->getattr)
        return -EINVAL;

    return ops->getattr(&target_path, stat);
}

int vfs_setattr(const char *path, struct iattr *attr, const Path *pwd) {
    if (!path || !attr || !pwd)
        return -EINVAL;

    // 解析路径
    Kresult<Path> path_res = vfs_pathwalk_lookup(
        path,
        LOOKUP_FOLLOW,
        pwd
    );
    KCXX_ERR_RETURN(path_res);

    Path target_path = KL::move(path_res.value());
    DentryRef target_dentry(target_path.dentry());

    InodeRef inode_ref;
    {
        DentryLock dlock(target_dentry);
        inode_ref = dlock.raw().inode;
    }
    if (!inode_ref)
        return -ENOENT;

    // 修改文件属性需要写权限
    if (!vfs_inode_permission(inode_ref, MAY_WRITE))
        return -EACCES;

    struct inode_operations *ops = inode_ref.raw().ops;
    if (!ops || !ops->setattr)
        return -EINVAL;

    return ops->setattr(&target_dentry, attr);
}

int vfs_open(
    FileRef *out,
    const char *path,
    const open_how_t *how,
    const Path *pwd
) {
    if (!out || !path || !how || !pwd)
        return -EINVAL;

    // 当前仅支持 RESOLVE_NONE
    if (how->resolve != RESOLVE_NONE)
        return -EINVAL;

    open_flags_t flags = how->flags;
    mode_t mode = how->mode;

    // 访问模式只占 bit0-bit1
    int acc_mode = flags & 0x3;
    if (acc_mode == 3)
        return -EINVAL;

    // 根据访问模式确定权限掩码
    perm_mask_t perm_mask;
    if (acc_mode == O_WRONLY) {
        perm_mask = MAY_WRITE;
    } else if (acc_mode == O_RDWR) {
        perm_mask = MAY_READ | MAY_WRITE;
    } else {
        perm_mask = MAY_READ;
    }

    // O_DIRECTORY 与 O_CREAT 互斥：open 不会创建目录
    if ((flags & O_DIRECTORY) && (flags & O_CREAT))
        return -EINVAL;

    vfs_lookup_flags_t lookup_flags = LOOKUP_FOLLOW;

    // O_NOFOLLOW 禁止跟随符号链接
    if (flags & O_NOFOLLOW)
        lookup_flags = (vfs_lookup_flags_t)(lookup_flags & ~LOOKUP_FOLLOW);

    // O_DIRECTORY 要求最终组件必须是目录
    if (flags & O_DIRECTORY)
        lookup_flags = (vfs_lookup_flags_t)(lookup_flags | LOOKUP_DIRECTORY);

    // 需要创建时，让 pathwalk 自动准备负缓存
    if (flags & O_CREAT)
        lookup_flags = (vfs_lookup_flags_t)(lookup_flags | LOOKUP_CREATE_NEGATIVE);

    Path target_path;
    DentryRef target_dentry;
    InodeRef inode_ref;

    Kresult<Path> path_res = vfs_pathwalk_lookup(
        path,
        lookup_flags,
        pwd
    );
    KCXX_ERR_RETURN(path_res);

    target_path = KL::move(path_res.value());
    target_dentry = DentryRef(target_path.dentry());

    // 检查最终 inode
    {
        DentryLock dlock(target_dentry);
        inode_ref = dlock.raw().inode;
    }

    if (!inode_ref) {
        // 文件不存在
        if (!(flags & O_CREAT))
            return -ENOENT;

        // 父目录信息已由 pathwalk 准备好
        Dentry *parent_dentry_ptr = target_dentry.raw().parent;
        if (!parent_dentry_ptr)
            return -ENOENT;

        DentryRef parent_dentry(parent_dentry_ptr);

        InodeRef parent_inode_ref;
        {
            DentryLock parent_dlock(parent_dentry);
            parent_inode_ref = parent_dlock.raw().inode;
        }
        if (!parent_inode_ref)
            return -ENOENT;

        // 创建文件需要父目录的写和执行权限
        if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
            return -EACCES;

        struct inode_operations *parent_ops = parent_inode_ref.raw().ops;
        if (!parent_ops || !parent_ops->create)
            return -EINVAL;

        int create_err;
        {
            InodeLock parent_lock(parent_inode_ref);
            create_err = parent_ops->create(
                &parent_inode_ref,
                &target_dentry,
                mode
            );
        }

        if (create_err == 0) {
            // create 成功，从 dentry 重新读取 inode
            {
                DentryLock dlock(target_dentry);
                inode_ref = dlock.raw().inode;
            }
        } else if (create_err == -EEXIST) {
            // 文件被并发创建
            if (flags & O_EXCL)
                return -EEXIST;

            // 重新查找并打开已存在文件
            Kresult<Path> relookup_res = vfs_pathwalk_lookup(
                path,
                lookup_flags,
                pwd
            );
            KCXX_ERR_RETURN(relookup_res);

            target_path = KL::move(relookup_res.value());
            target_dentry = DentryRef(target_path.dentry());

            {
                DentryLock dlock(target_dentry);
                inode_ref = dlock.raw().inode;
            }
            if (!inode_ref)
                return -ENOENT;
        } else {
            return create_err;
        }
    } else {
        // 文件已存在
        if (flags & O_EXCL)
            return -EEXIST;
    }

    // 权限检查
    if (!(flags & O_PATH)) {
        if (!vfs_inode_permission(inode_ref, perm_mask))
            return -EACCES;
    }

    // 确定文件操作表
    struct file_operations *fop = nullptr;
    if (!(flags & O_PATH)) {
        fop = inode_ref.raw().fop;
        if (!fop)
            return -EINVAL;
    }

    // 构造 File 和 FileRef
    FileRef file = kheap_create<File, FileRef>(
        KL::move(target_path),
        flags,
        mode,
        fop
    );
    if (!file)
        return -ENOMEM;

    // 从 File 对象中读取实际的文件操作表（可能被 dev_fops.open 替换）
    struct file_operations *current_fop = nullptr;
    {
        FileLock flock(file);
        current_fop = flock.raw().fop;
    }

    // 普通打开时调用底层 open 回调
    if (!(flags & O_PATH) && current_fop && current_fop->open) {
        int err = current_fop->open(&inode_ref, &file);
        if (err)
            return err;
    }

    // O_TRUNC：需要写权限且目标是普通文件，且不是 O_PATH
    if (!(flags & O_PATH) && (flags & O_TRUNC) && (perm_mask & MAY_WRITE)) {
        bool is_regular = false;
        {
            InodeLock ilock(inode_ref);
            is_regular = S_ISREG(ilock.raw().mode);
        }

        if (is_regular) {
            struct inode_operations *iops = inode_ref.raw().ops;
            if (!iops || !iops->setattr)
                return -EINVAL;

            struct iattr attr = {
                .ia_valid = ATTR_SIZE,
                .ia_size  = 0,
            };

            int err = iops->setattr(&target_dentry, &attr);
            if (err)
                return err;
        }
    }

    // 成功，将 FileRef 移动到调用者
    new (out) FileRef(KL::move(file));
    return 0;
}

/**
 * 创建设备节点
 *
 * @param path 路径字符串
 * @param mode 文件类型和权限（必须包含 S_IFCHR 或 S_IFBLK）
 * @param dev 设备号
 * @param pwd 当前工作目录
 */
int vfs_mknod(const char *path, mode_t mode, dev_t dev, const Path *pwd) {
    if (!path || !pwd)
        return -EINVAL;

    // mode 必须包含字符设备或块设备类型
    if (!S_ISCHR(mode) && !S_ISBLK(mode))
        return -EINVAL;

    uid_t uid;
    gid_t gid;
    task_get_current_ugid(&uid, &gid);

    // 只有 root 用户可以创建设备节点
    if (uid != 0)
        return -EPERM;

    const char *name;
    size_t namelen;

    // 解析父目录和组件名
    Kresult<Path> parent_res = vfs_pathwalk_parent(path, pwd, &name, &namelen);
    KCXX_ERR_RETURN(parent_res);

    Path parent_path = KL::move(parent_res.value());
    DentryRef parent_dentry(parent_path.dentry());

    InodeRef parent_inode_ref;
    {
        DentryLock dlock(parent_dentry);
        parent_inode_ref = dlock.raw().inode;
    }
    if (!parent_inode_ref)
        return -ENOENT;

    // 父目录需要写和执行权限
    if (!vfs_inode_permission(parent_inode_ref, MAY_WRITE | MAY_EXEC))
        return -EACCES;

    // 持有父目录 inode 锁
    InodeLock parent_lock(parent_inode_ref);

    // 在锁内准备负 dentry
    Kresult<DentryRef> new_dentry_res = vfs_prepare_dentry(
        parent_lock,
        parent_dentry,
        name,
        namelen
    );
    KCXX_ERR_RETURN(new_dentry_res);

    DentryRef new_dentry = KL::move(new_dentry_res.value());

    struct inode_operations *ops = parent_inode_ref.raw().ops;
    if (!ops || !ops->mknod)
        return -EINVAL;

    // 调用文件系统 mknod 回调
    int err = ops->mknod(&parent_inode_ref, &new_dentry, mode, dev);
    if (err)
        return err;

    /*
     * mknod 成功后，vfs_prepare_dentry 已经将 dentry 加入缓存和父链表
     * 这里不需要重复操作
     */
    return 0;
}