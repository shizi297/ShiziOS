/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "pathwalk.hpp"
#include "cache.hpp"
#include "vfsmount.hpp"
#include "core.h"
#include <kl/utility.hpp>

#define MAX_SYMLINKS 8

typedef struct {
    const char *path;    // 待解析路径字符串
    Path cur;            // 当前路径
    size_t offset;       // 当前解析偏移
} vfs_pathwalk_prs_t;

static Kresult<DentryRef> vfs_pathwalk_next(
    vfs_pathwalk_prs_t *prs,
    const Path *pwd,
    vfs_lookup_flags_t flags
) {
    if (!prs || !prs->path)
        return KCXX_ERR(-EINVAL);

    // 当前路径未初始化时，根据路径类型设置初始目录
    if (!prs->cur.valid()) {
        VfsMountRef mnt;
        DentryRef root;

        if (prs->path[0] == '/') {
            // 绝对路径从全局根挂载开始
            int err = vfsmount_get_root(&mnt);
            if (err)
                return KCXX_ERR(err);

            root = DentryRef(mnt.raw().root);
            if (!root)
                return KCXX_ERR(-ENOENT);
        } else {
            // 相对路径从当前工作目录开始
            if (!pwd || !pwd->valid())
                return KCXX_ERR(-EINVAL);

            mnt = VfsMountRef(pwd->mnt());
            root = DentryRef(pwd->dentry());
        }

        prs->cur = Path(KL::move(root), KL::move(mnt));
    }

    // 跳过连续的路径分隔符
    while (prs->path[prs->offset] == '/')
        prs->offset++;

    // 到达路径末尾，表示没有更多组件
    if (prs->path[prs->offset] == '\0')
        return KCXX_OK(DentryRef(nullptr));

    const char *start = prs->path + prs->offset;

    // 提取下一个组件名
    while (prs->path[prs->offset] != '/' && prs->path[prs->offset] != '\0')
        prs->offset++;

    size_t len = prs->path + prs->offset - start;

    // 判断当前组件是否为最后一个组件
    size_t save_offset = prs->offset;
    while (prs->path[save_offset] == '/')
        save_offset++;
    bool is_last = (prs->path[save_offset] == '\0');

    // 先在 dcache 中查找
    DentryRef child = vfs_cache_dentry_find(&*prs->cur.dentry(), start, len);

    if (child) {
        // 缓存命中，需要区分负缓存与正缓存
        DentryLock child_lock(child);
        if (!child_lock.raw().inode) {
            // 缓存中是负 dentry
            if (is_last && (flags & LOOKUP_CREATE_NEGATIVE)) {
                // 最终组件且允许负缓存，直接返回负 dentry
                return KCXX_OK(KL::move(child));
            } else {
                // 中间组件不允许负缓存，最终组件不允许负缓存，返回错误
                return KCXX_ERR(-ENOENT);
            }
        }

        // 正缓存，直接返回
        return KCXX_OK(KL::move(child));
    }

    // 缓存未命中，创建新 dentry
    DentryRef new_child = kheap_create<Dentry, DentryRef>(
        DentryRef(prs->cur.dentry()),
        start,
        len
    );
    if (!new_child)
        return KCXX_ERR(-ENOMEM);

    Dentry *new_dentry = &*new_child;

    // 获取父目录的 inode
    InodeRef dir_inode_ref;
    {
        DentryRef parent_ref(prs->cur.dentry());
        DentryLock parent_lock(parent_ref);
        dir_inode_ref = parent_lock.raw().inode;
    }
    if (!dir_inode_ref)
        return KCXX_ERR(-ENOTDIR);

    InodeLock dir_lock(dir_inode_ref);

    struct inode_operations *ops = dir_inode_ref.raw().ops;
    if (!ops || !ops->lookup)
        return KCXX_ERR(-ENOTDIR);

    // 调用文件系统 lookup 填充 inode
    int err = ops->lookup(&dir_inode_ref, &new_child);
    if (err)
        return KCXX_ERR(err);

    // 根据查找结果和组件位置处理负缓存
    {
        DentryLock new_dentry_lock(new_child);
        if (!new_dentry_lock.raw().inode) {
            // 查找结果为空，表示文件不存在
            if (is_last && (flags & LOOKUP_CREATE_NEGATIVE)) {
                /*
                 * 最终组件且允许负缓存，标记为负缓存并加入缓存
                 * 负缓存由 inode 为空表达，无需额外标志
                 */
                vfs_cache_dentry_add(new_dentry);
                vfs_dentry_attach(DentryRef(prs->cur.dentry()), new_child);
                return KCXX_OK(KL::move(new_child));
            } else {
                // 中间组件不允许负缓存，返回错误
                return KCXX_ERR(-ENOENT);
            }
        }

        // 正 dentry，加入缓存和父目录
        vfs_cache_dentry_add(new_dentry);
        vfs_dentry_attach(DentryRef(prs->cur.dentry()), new_child);
    }

    return KCXX_OK(KL::move(new_child));
}

Kresult<Path> vfs_pathwalk_lookup(
    const char *path,
    vfs_lookup_flags_t flags,
    const Path *pwd
) {
    if (!path)
        return KCXX_ERR(-EINVAL);

    vfs_pathwalk_prs_t stack[MAX_SYMLINKS];
    int depth = 0;
    int err = 0;

    // 初始化最外层解析器，复制路径字符串
    stack[0].path = strdup(path);
    if (!stack[0].path)
        return KCXX_ERR(-ENOMEM);
    stack[0].offset = 0;
    stack[0].cur = Path();

    while (true) {
        vfs_pathwalk_prs_t *walker = &stack[depth];

        Kresult<DentryRef> next_res = vfs_pathwalk_next(walker, pwd, flags);
        KCXX_ERR_BREAK_AND_SAVE(next_res, err);

        DentryRef child = KL::move(next_res.value());

        // 当前层路径已经解析完成
        if (!child) {
            if (depth == 0) {
                // 最外层完成，准备返回最终路径
                Path result = KL::move(walker->cur);

                InodeRef final_inode_ref;
                {
                    DentryRef final_dentry_ref(result.dentry());
                    DentryLock final_dentry_lock(final_dentry_ref);
                    final_inode_ref = final_dentry_lock.raw().inode;
                }

                // 最终组件不存在且允许负缓存
                if (!final_inode_ref) {
                    // 负缓存情况：只有允许负缓存时才会走到这里
                    kheap_delete(stack[0].path);
                    return KCXX_OK(KL::move(result));
                }

                InodeLock final_lock(final_inode_ref);
                // 调用者要求最后组件必须是目录
                if ((flags & LOOKUP_DIRECTORY) && !S_ISDIR(final_lock.raw().mode)) {
                    err = -ENOTDIR;
                    break;
                }

                // 解析成功，释放路径字符串后返回
                kheap_delete(stack[0].path);
                return KCXX_OK(KL::move(result));
            }

            // 符号链接层解析完成，回退到上一层
            Path target_path = KL::move(walker->cur);

            // 释放当前层路径字符串
            kheap_delete(stack[depth].path);
            depth--;

            stack[depth].cur = KL::move(target_path);
            continue;
        }

        Dentry *child_dentry = &*child;

        // 负缓存只能出现在最终组件，此时直接推进路径，下一次循环将结束
        {
            DentryLock child_lock(child);
            if (!child_lock.raw().inode) {
                DentryRef child_keep(child_dentry);
                VfsMountRef mnt_keep(walker->cur.mnt());
                walker->cur = Path(KL::move(child_keep), KL::move(mnt_keep));
                continue;
            }
        }

        // 检查是否遇到挂载点，需要跨越到新文件系统
        {
            VfsMountRef cur_mnt(walker->cur.mnt());
            if (cur_mnt) {
                VfsMountLock<true> lock(cur_mnt);
                VfsMountRef new_mnt = lock.find(DentryRef(child_dentry));
                if (new_mnt) {
                    DentryRef root_dentry(new_mnt.raw().root);
                    walker->cur = Path(KL::move(root_dentry), KL::move(new_mnt));
                    continue;
                }
            }
        }

        InodeRef child_inode_ref;
        {
            DentryLock child_dentry_lock(child);
            child_inode_ref = child_dentry_lock.raw().inode;
        }

        InodeLock child_inode_lock(child_inode_ref);

        // 检查是否遇到符号链接
        if (S_ISLNK(child_inode_lock.raw().mode) && (flags & LOOKUP_FOLLOW)) {
            if (depth >= MAX_SYMLINKS - 1) {
                err = -ELOOP;
                break;
            }

            struct inode_operations *ops = child_inode_ref.raw().ops;
            if (!ops || !ops->readlink) {
                err = -EINVAL;
                break;
            }

            char target[PATH_MAX];
            ssize_t ret = ops->readlink(&child_inode_ref, target, sizeof(target) - 1);
            if (ret < 0) {
                err = ret;
                break;
            }

            target[ret] = '\0';

            // 保存链接所在父目录，作为相对符号链接的解析基准
            Path parent_path = KL::move(walker->cur);

            depth++;

            // 复制符号链接目标路径
            stack[depth].path = strdup(target);
            if (!stack[depth].path) {
                depth--;
                err = -ENOMEM;
                break;
            }
            stack[depth].offset = 0;

            if (target[0] == '/')
                stack[depth].cur = Path();
            else
                stack[depth].cur = KL::move(parent_path);

            continue;
        }

        // 普通组件，推进当前路径
        DentryRef child_keep(child_dentry);
        VfsMountRef mnt_keep(walker->cur.mnt());

        walker->cur = Path(KL::move(child_keep), KL::move(mnt_keep));
    }

    // 清理所有栈帧的路径字符串
    for (int i = 0; i <= depth; i++) {
        if (stack[i].path)
            kheap_delete(stack[i].path);
    }

    return KCXX_ERR(err);
}

Kresult<Path> vfs_pathwalk_parent(
    const char *path,
    const Path *pwd,
    const char **name,
    size_t *len
) {
    if (!path || !pwd || !name || !len)
        return KCXX_ERR(-EINVAL);

    // 跳过末尾斜杠，找到实际路径结束位置
    const char *end = path + strlen(path);
    while (end > path && end[-1] == '/')
        end--;

    // 路径全部由斜杠组成，无效
    if (end == path)
        return KCXX_ERR(-ENOENT);

    // 查找最后一个斜杠
    const char *last_slash = nullptr;
    for (const char *p = path; p < end; p++) {
        if (*p == '/')
            last_slash = p;
    }

    if (last_slash) {
        size_t parent_len = last_slash - path;

        if (parent_len == 0) {
            // 父目录是根目录
            Kresult<Path> res = vfs_pathwalk_lookup("/", LOOKUP_DIRECTORY, pwd);
            KCXX_ERR_RETURN_SELF(res);

            *name = last_slash + 1;
            *len = end - (last_slash + 1);
            return KCXX_OK(KL::move(res.value()));
        }

        // 分配父目录字符串并解析
        char *parent_buf = kheap_new<char[]>(parent_len + 1);
        if (!parent_buf)
            return KCXX_ERR(-ENOMEM);

        memcpy(parent_buf, path, parent_len);
        parent_buf[parent_len] = '\0';

        Kresult<Path> res = vfs_pathwalk_lookup(
            parent_buf,
            LOOKUP_DIRECTORY,
            pwd
        );

        kheap_delete(parent_buf);

        KCXX_ERR_RETURN_SELF(res);

        *name = last_slash + 1;
        *len = end - (last_slash + 1);
        return KCXX_OK(KL::move(res.value()));
    }

    // 没有斜杠，父目录就是当前目录
    Kresult<Path> res = vfs_pathwalk_lookup(".", LOOKUP_DIRECTORY, pwd);
    KCXX_ERR_RETURN_SELF(res);

    *name = path;
    *len = end - path;
    return KCXX_OK(KL::move(res.value()));
}