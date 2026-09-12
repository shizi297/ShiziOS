/*
 * SPDX-License-Identifier: Apache-2.0
 * SPDX-FileCopyrightText: 2026 shizi <https://github.com/shizi297>
 */

#include "core.h"
#include <stdbool.h>
#include <kio.h>
#include <heap.h>
#include <fs/core.h>
#include <initcall.h>
#include <task.h>
#include <klibc.h>

#define FS_TEST_PRINT(fmt, ...) \
    printk("[FS_TEST]" fmt, ##__VA_ARGS__)

#define NUM_THREADS 12
#define NUM_READERS 2
#define NUM_WRITERS 2

static int pass_count = 0;
static int fail_count = 0;

// 用于并发测试线程
struct concurrent_thread_data {
    Path *pwd;
    int id;
    int error;
    bool done;
    atomic_int *barrier;
    atomic_int *remaining;
};

// 用于并发读写的线程
struct concurrent_rw_thread_data {
    Path *pwd;
    int id;
    int error;
    bool done;
    bool is_reader;
    atomic_int *barrier;
    atomic_int *remaining;
};

// 并发创建不同文件的线程函数
static void concurrent_create_thread_func(void *arg) {
    struct concurrent_thread_data *t = arg;
    
    atomic_fetch_sub(t->barrier, 1);
    while (atomic_load(t->barrier) > 0) {
        task_sched();
    }

    char path[64];
    snprintk(path, sizeof(path), "/concurrent_%d", t->id);

    FileRef file = {0};

    open_how_t how = {
        .flags = O_CREAT | O_RDWR | O_TRUNC,
        .mode = S_IRUSR | S_IWUSR,
        .resolve = RESOLVE_NONE,
    };

    int err = vfs_open(&file, path, &how, t->pwd);
    if (!err) {
        char data[4];
        snprintk(data, sizeof(data), "t%d", t->id);

        size_t data_len = strlen(data);

        vfs_write(
            &file,
            data,
            data_len,
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};

        t->error = 0;
    } else {
        t->error = err;
    }

    t->done = true;
    atomic_fetch_sub(t->remaining, 1);
}

// 并发创建同名文件的线程函数
static void concurrent_create_same_func(void *arg) {
    struct concurrent_thread_data *t = arg;
    
    atomic_fetch_sub(t->barrier, 1);
    while (atomic_load(t->barrier) > 0) {
        task_sched();
    }

    FileRef file = {0};

    open_how_t how = {
        .flags = O_CREAT | O_RDWR | O_TRUNC | O_EXCL,
        .mode = S_IRUSR | S_IWUSR,
        .resolve = RESOLVE_NONE,
    };

    int err = vfs_open(&file, "/concurrent_same", &how, t->pwd);
    if (!err) {
        vfs_write(
            &file,
            "data",
            strlen("data"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};

        t->error = 0;
    } else {
        t->error = err;
    }

    t->done = true;
    atomic_fetch_sub(t->remaining, 1);
}

// 并发读写的线程函数
static void concurrent_rw_thread_func(void *arg) {
    struct concurrent_rw_thread_data *t = arg;
    
    atomic_fetch_sub(t->barrier, 1);
    while (atomic_load(t->barrier) > 0) {
        task_sched();
    }

    if (t->is_reader) {
        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/concurrent_rw", &how, t->pwd);
        if (!err) {
            char buf[128];
            for (int i = 0; i < 5; i++) {
                vfs_lseek(&file, 0, SEEK_SET);
                vfs_read(
                    &file,
                    buf,
                    sizeof(buf),
                    NULL
                );
            }
            vfs_close(&file);
            file = (FileRef){0};

            t->error = 0;
        } else {
            t->error = err;
        }
    } else {
        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDWR | O_APPEND,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/concurrent_rw", &how, t->pwd);
        if (!err) {
            for (int i = 0; i < 2; i++) {
                vfs_write(
                    &file,
                    "wdat",
                    strlen("wdat"),
                    NULL
                );
            }
            vfs_close(&file);
            file = (FileRef){0};

            t->error = 0;
        } else {
            t->error = err;
        }
    }

    t->done = true;
    atomic_fetch_sub(t->remaining, 1);
}

// 基本文件操作测试
TEST_ENTRY(test_file_basic, step, do_run, (Path *pwd, int global_step), {
    char buf[32];
    ssize_t ret;
    struct kstat stat;

    // 创建文件并写入初始数据
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create and write /test_basic");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR | O_TRUNC,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/test_basic", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /test_basic failed: %d",
            err
        );

        const char *hello = "hello";
        size_t hello_len = strlen(hello);

        ret = vfs_write(
            &file,
            hello,
            hello_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == (ssize_t)hello_len,
            "write failed: got %d",
            ret
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 以只读方式重新打开，验证写入会被拒绝
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "reopen O_RDONLY and verify read-only");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/test_basic", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "reopen /test_basic (O_RDONLY) failed: %d",
            err
        );

        const char *hello = "hello";
        size_t hello_len = strlen(hello);

        memset(buf, 0, sizeof(buf));

        ret = vfs_read(
            &file,
            buf,
            hello_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == (ssize_t)hello_len,
            "read (O_RDONLY) failed: got %d",
            ret
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, hello, hello_len) == 0,
            "data mismatch (O_RDONLY): got '%s'",
            buf
        );

        const char *world = " world";
        size_t world_len = strlen(world);

        ret = vfs_write(
            &file,
            world,
            world_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -EBADF,
            "write on O_RDONLY should return -EBADF, got %d",
            ret
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 以读写方式打开，追加写入并读取全部内容
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "reopen O_RDWR, append and read full");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDWR,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/test_basic", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "reopen /test_basic (O_RDWR) failed: %d",
            err
        );

        const char *hello = "hello";
        size_t hello_len = strlen(hello);

        off_t pos = vfs_lseek(&file, 0, SEEK_END);
        TEST_ASSERT_STEP(
            global_step + step,
            pos == (off_t)hello_len,
            "lseek SEEK_END failed: got %d",
            pos
        );

        const char *world = " world";
        size_t world_len = strlen(world);

        ret = vfs_write(
            &file,
            world,
            world_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == (ssize_t)world_len,
            "append write failed: got %d",
            ret
        );

        const char *full = "hello world";
        size_t full_len = strlen(full);

        vfs_lseek(&file, 0, SEEK_SET);

        memset(buf, 0, sizeof(buf));

        ret = vfs_read(
            &file,
            buf,
            full_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == (ssize_t)full_len,
            "read full failed: got %d",
            ret
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, full, full_len) == 0,
            "full data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 获取文件属性并验证大小
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "getattr /test_basic");

        memset(&stat, 0, sizeof(stat));

        int err = vfs_getattr("/test_basic", &stat, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "getattr failed: %d",
            err
        );

        TEST_ASSERT_STEP(
            global_step + step,
            stat.st_size == (off_t)strlen("hello world"),
            "size mismatch: got %d",
            stat.st_size
        );
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/test_basic", pwd);
    });
})

// 目录操作测试
TEST_ENTRY(test_directory, step, do_run, (Path *pwd, int global_step), {
    int ret;

    // 创建目录并在其中创建文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "mkdir and create file in dir");

        ret = vfs_mkdir(
            "/testdir",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/testdir/file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create file in dir failed: %d",
            err
        );

        vfs_write(
            &file,
            "test",
            strlen("test"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 删除非空目录应失败
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "rmdir non-empty dir");

        ret = vfs_rmdir("/testdir", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -ENOTEMPTY,
            "rmdir non-empty should fail: got %d",
            ret
        );
    }));

    // 删除文件后删除空目录
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "unlink file and rmdir empty dir");

        ret = vfs_unlink("/testdir/file", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "unlink file in dir failed: %d",
            ret
        );

        ret = vfs_rmdir("/testdir", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "rmdir empty failed: %d",
            ret
        );
    }));

    // 删除不存在的文件应返回 -ENOENT
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "unlink nonexistent file");

        ret = vfs_unlink("/nonexistent", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -ENOENT,
            "unlink nonexistent should fail: got %d",
            ret
        );
    }));
})

// 链接操作测试
TEST_ENTRY(test_links, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建源文件并写入数据
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create source file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/link_src", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create link_src failed: %d",
            err
        );

        vfs_write(
            &file,
            "linkdata",
            strlen("linkdata"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建符号链接并读取其内容
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "symlink and read through symlink");

        ret = vfs_symlink("/link_src", "/symlink", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/symlink", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open symlink failed: %d",
            err
        );

        const char *linkdata = "linkdata";
        size_t linkdata_len = strlen(linkdata);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            linkdata_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)linkdata_len,
            "symlink read failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, linkdata, linkdata_len) == 0,
            "symlink data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建硬链接，删除源文件后硬链接仍可用
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "hardlink, delete src, read hardlink");

        ret = vfs_link("/link_src", pwd, "/hardlink", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "link failed: %d",
            ret
        );

        ret = vfs_unlink("/link_src", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "unlink src failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/hardlink", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open hardlink after src removal failed: %d",
            err
        );

        const char *linkdata = "linkdata";
        size_t linkdata_len = strlen(linkdata);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            linkdata_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)linkdata_len,
            "hardlink read failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, linkdata, linkdata_len) == 0,
            "hardlink data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/hardlink", pwd);
        vfs_unlink("/symlink", pwd);
    });
})

// 重命名测试
TEST_ENTRY(test_rename, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建文件并写入数据
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create file for rename");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/rename_old", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create rename_old failed: %d",
            err
        );

        vfs_write(
            &file,
            "renamed",
            strlen("renamed"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 执行重命名
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "rename file");

        ret = vfs_rename(
            "/rename_old",
            pwd,
            "/rename_new",
            pwd,
            RENAME_NONE
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "rename failed: %d",
            ret
        );
    }));

    // 验证旧路径消失，新路径可用且数据一致
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "verify old path gone, new path valid");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/rename_old", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -ENOENT,
            "old path should be gone: %d",
            err
        );

        err = vfs_open(&file, "/rename_new", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open rename_new failed: %d",
            err
        );

        const char *renamed = "renamed";
        size_t renamed_len = strlen(renamed);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            renamed_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)renamed_len,
            "rename read failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, renamed, renamed_len) == 0,
            "rename data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/rename_new", pwd);
    });
})

// 截断测试
TEST_ENTRY(test_truncate, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    struct kstat stat;
    int ret;

    // 创建文件并写入初始数据
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create file and write initial data");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create trunc_test failed: %d",
            err
        );

        const char *data = "1234567890";
        size_t data_len = strlen(data);

        ret = vfs_write(
            &file,
            data,
            data_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == (ssize_t)data_len,
            "write failed: got %d",
            ret
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 截断到 5 字节并验证
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "truncate to 5 bytes");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDWR,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open for trunc failed: %d",
            err
        );

        ret = vfs_truncate(&file, 5);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "truncate failed: %d",
            ret
        );

        memset(&stat, 0, sizeof(stat));

        ret = vfs_getattr("/trunc_test", &stat, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "getattr after trunc failed: %d",
            ret
        );

        TEST_ASSERT_STEP(
            global_step + step,
            stat.st_size == 5,
            "size after trunc: got %d",
            stat.st_size
        );

        vfs_lseek(&file, 0, SEEK_SET);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            5,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == 5,
            "read after trunc failed: %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, "12345", 5) == 0,
            "trunc data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 扩展到 10 字节并验证
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "expand to 10 bytes");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDWR,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open for expand failed: %d",
            err
        );

        ret = vfs_truncate(&file, 10);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "expand trunc failed: %d",
            ret
        );

        memset(&stat, 0, sizeof(stat));

        ret = vfs_getattr("/trunc_test", &stat, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "getattr after expand failed: %d",
            ret
        );

        TEST_ASSERT_STEP(
            global_step + step,
            stat.st_size == 10,
            "size after expand: got %d",
            stat.st_size
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/trunc_test", pwd);
    });
})

// 符号链接后接剩余路径组件测试
TEST_ENTRY(test_symlink_trailing_path, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建目标目录和子文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "setup directory and subfile");

        ret = vfs_mkdir(
            "/real_dir",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir /real_dir failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/real_dir/subfile", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /real_dir/subfile failed: %d",
            err
        );

        vfs_write(
            &file,
            "trailing",
            strlen("trailing"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建指向目录的符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "symlink to directory");

        ret = vfs_symlink("/real_dir", "/link_to_dir", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink /link_to_dir failed: %d",
            ret
        );
    }));

    // 通过符号链接访问子文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "access subfile via symlink");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/link_to_dir/subfile", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /link_to_dir/subfile failed: %d",
            err
        );

        const char *trailing = "trailing";
        size_t trailing_len = strlen(trailing);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            trailing_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)trailing_len,
            "read /link_to_dir/subfile failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, trailing, trailing_len) == 0,
            "data mismatch: got '%s'",
            buf
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/link_to_dir", pwd);
        vfs_unlink("/real_dir/subfile", pwd);
        vfs_rmdir("/real_dir", pwd);
    });
})

// 相对符号链接测试
TEST_ENTRY(test_symlink_relative, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建目录和文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "setup relative symlink directory");

        ret = vfs_mkdir(
            "/rel_dir",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir /rel_dir failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/rel_dir/target_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create target_file failed: %d",
            err
        );

        vfs_write(
            &file,
            "reltarget",
            strlen("reltarget"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建同目录相对符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create relative symlink in same dir");

        ret = vfs_symlink("target_file", "/rel_dir/link_same", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink link_same failed: %d",
            ret
        );
    }));

    // 验证同目录相对链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "read through same-dir relative symlink");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/rel_dir/link_same", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open link_same failed: %d",
            err
        );

        const char *reltarget = "reltarget";
        size_t reltarget_len = strlen(reltarget);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            reltarget_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)reltarget_len,
            "read link_same failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, reltarget, reltarget_len) == 0,
            "data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建上级目录相对符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create relative symlink with ..");

        ret = vfs_symlink("../rel_dir/target_file", "/rel_dir/link_up", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink link_up failed: %d",
            ret
        );
    }));

    // 验证上级目录相对链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "read through parent-relative symlink");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/rel_dir/link_up", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open link_up failed: %d",
            err
        );

        const char *reltarget = "reltarget";
        size_t reltarget_len = strlen(reltarget);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            reltarget_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)reltarget_len,
            "read link_up failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, reltarget, reltarget_len) == 0,
            "data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/rel_dir/link_same", pwd);
        vfs_unlink("/rel_dir/link_up", pwd);
        vfs_unlink("/rel_dir/target_file", pwd);
        vfs_rmdir("/rel_dir", pwd);
    });
})

// 嵌套符号链接测试
TEST_ENTRY(test_symlink_nested, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建源文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create source file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/nested_src", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /nested_src failed: %d",
            err
        );

        vfs_write(
            &file,
            "nestdata",
            strlen("nestdata"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 构建符号链接链
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "build symlink chain");

        ret = vfs_symlink("/nested_src", "/sym2", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink /sym2 failed: %d",
            ret
        );

        ret = vfs_symlink("/sym2", "/sym1", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink /sym1 failed: %d",
            ret
        );
    }));

    // 通过两层符号链接访问
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "read through nested symlinks");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/sym1", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /sym1 failed: %d",
            err
        );

        const char *nestdata = "nestdata";
        size_t nestdata_len = strlen(nestdata);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            nestdata_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)nestdata_len,
            "read /sym1 failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, nestdata, nestdata_len) == 0,
            "data mismatch: got '%s'",
            buf
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/sym1", pwd);
        vfs_unlink("/sym2", pwd);
        vfs_unlink("/nested_src", pwd);
    });
})

// 符号链接指向不存在的目标测试
TEST_ENTRY(test_symlink_dangling, step, do_run, (Path *pwd, int global_step), {
    int ret;

    // 创建指向不存在目标的符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create dangling symlink");

        ret = vfs_symlink("/nonexistent_target", "/dangling_link", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink /dangling_link failed: %d",
            ret
        );
    }));

    // 打开悬空符号链接应返回 -ENOENT
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "open dangling symlink");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/dangling_link", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -ENOENT,
            "dangling symlink should return -ENOENT, got %d",
            err
        );
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/dangling_link", pwd);
    });
})

// 负缓存测试
TEST_ENTRY(test_negative_cache, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 首次打开不存在的文件，期望 -ENOENT
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "first open - expect ENOENT");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/neg_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -ENOENT,
            "first open should return -ENOENT, got %d",
            err
        );
    }));

    // 创建文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create the file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/neg_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /neg_test failed: %d",
            err
        );

        vfs_write(
            &file,
            "negative",
            strlen("negative"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 再次打开应成功，验证负缓存失效
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "reopen - expect success");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/neg_test", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "reopen /neg_test after create failed: %d",
            err
        );

        const char *negative = "negative";
        size_t negative_len = strlen(negative);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            negative_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)negative_len,
            "read /neg_test failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, negative, negative_len) == 0,
            "data mismatch: got '%s'",
            buf
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/neg_test", pwd);
    });
})

// 路径规范化测试
TEST_ENTRY(test_path_normalization, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建测试目录和文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "setup directory and file");

        ret = vfs_mkdir(
            "/normdir",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir /normdir failed: %d",
            ret
        );

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/normdir/file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /normdir/file failed: %d",
            err
        );

        vfs_write(
            &file,
            "normdata",
            strlen("normdata"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 测试 .. 路径解析
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "test parent dir traversal");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/normdir/../normdir/file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /normdir/../normdir/file failed: %d",
            err
        );

        const char *normdata = "normdata";
        size_t normdata_len = strlen(normdata);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            normdata_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)normdata_len,
            "read .. test failed: got %d",
            r
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 测试 . 路径解析
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "test current dir reference");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/normdir/./file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /normdir/./file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 测试连续斜杠
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "test multiple slashes");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "//normdir///file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open //normdir///file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/normdir/file", pwd);
        vfs_rmdir("/normdir", pwd);
    });
})

// 挂载点与符号链接结合测试
TEST_ENTRY(test_mount_and_symlink, step, do_run, (Path *pwd, int global_step), {
    char buf[16];
    int ret;

    // 创建挂载点并挂载 tmpfs
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "mount tmpfs");

        ret = vfs_mkdir(
            "/mnt",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir /mnt failed: %d",
            ret
        );

        int mnt_ret = vfs_mount(
            NULL,
            "/mnt",
            "tmpfs",
            MS_NONE,
            NULL,
            true
        );
        TEST_ASSERT_STEP(
            global_step + step,
            mnt_ret == 0,
            "mount tmpfs on /mnt failed: %d",
            mnt_ret
        );
    }));

    // 在挂载点下创建文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create file under mount");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR | S_IRGRP | S_IROTH,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/mnt/mountfile", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /mnt/mountfile failed: %d",
            err
        );

        vfs_write(
            &file,
            "mounted",
            strlen("mounted"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 通过挂载点访问文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "access file through mount");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/mnt/mountfile", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /mnt/mountfile failed: %d",
            err
        );

        const char *mounted = "mounted";
        size_t mounted_len = strlen(mounted);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            mounted_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)mounted_len,
            "read /mnt/mountfile failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, mounted, mounted_len) == 0,
            "data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建指向挂载点内文件的符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "symlink to mounted file");

        ret = vfs_symlink("/mnt/mountfile", "/link_to_mount", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink to mount failed: %d",
            ret
        );
    }));

    // 通过符号链接访问挂载点内文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "access mount through symlink");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/link_to_mount", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /link_to_mount failed: %d",
            err
        );

        const char *mounted = "mounted";
        size_t mounted_len = strlen(mounted);

        memset(buf, 0, sizeof(buf));

        ssize_t r = vfs_read(
            &file,
            buf,
            mounted_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)mounted_len,
            "read /link_to_mount failed: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, mounted, mounted_len) == 0,
            "data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/link_to_mount", pwd);
        vfs_unlink("/mnt/mountfile", pwd);
        vfs_umount("/mnt", 0, true);
        vfs_rmdir("/mnt", pwd);
    });
})

// O_PATH 测试
TEST_ENTRY(test_open_path_flag, step, do_run, (Path *pwd, int global_step), {
    // 创建普通文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create file for O_PATH test");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/opath_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create opath_file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 使用 O_PATH 打开，验证不能读写和 seek
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "open with O_PATH and verify no I/O");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_PATH,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/opath_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "O_PATH open failed: %d",
            err
        );

        char buf[1];

        int ret = vfs_read(&file, buf, 1, NULL);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -EBADF,
            "O_PATH read should fail, got %d",
            ret
        );

        ret = vfs_write(&file, "x", 1, NULL);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -EBADF,
            "O_PATH write should fail, got %d",
            ret
        );

        ret = vfs_lseek(&file, 0, SEEK_SET);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == -EBADF,
            "O_PATH lseek should fail, got %d",
            ret
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/opath_file", pwd);
    });
})

// O_DIRECTORY 测试
TEST_ENTRY(test_open_directory_flag, step, do_run, (Path *pwd, int global_step), {
    // 创建目录
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create directory for O_DIRECTORY test");

        int ret = vfs_mkdir(
            "/odir_dir",
            S_IRWXU | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH,
            pwd
        );
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "mkdir odir_dir failed: %d",
            ret
        );
    }));

    // 使用 O_DIRECTORY 打开目录
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_DIRECTORY open directory");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY | O_DIRECTORY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/odir_dir", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "O_DIRECTORY open dir failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 使用 O_DIRECTORY 打开普通文件应失败
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_DIRECTORY open regular file should fail");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/odir_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create regular file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};

        how.flags = O_RDONLY | O_DIRECTORY;

        err = vfs_open(&file, "/odir_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -ENOTDIR,
            "O_DIRECTORY on regular file should fail, got %d",
            err
        );
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/odir_file", pwd);
        vfs_rmdir("/odir_dir", pwd);
    });
})

// O_NOFOLLOW 测试
TEST_ENTRY(test_open_nofollow_flag, step, do_run, (Path *pwd, int global_step), {
    // 创建普通文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create regular file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/nofollow_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create nofollow_file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 使用 O_NOFOLLOW 打开普通文件成功
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_NOFOLLOW open regular file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY | O_NOFOLLOW,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/nofollow_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "O_NOFOLLOW on regular file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 创建符号链接
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create symlink");

        int ret = vfs_symlink("/nofollow_file", "/nofollow_link", pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            ret == 0,
            "symlink nofollow_link failed: %d",
            ret
        );
    }));

    // 使用 O_NOFOLLOW 打开符号链接应失败
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_NOFOLLOW open symlink should fail");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY | O_NOFOLLOW,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/nofollow_link", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err != 0,
            "O_NOFOLLOW on symlink should fail, got %d",
            err
        );
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/nofollow_link", pwd);
        vfs_unlink("/nofollow_file", pwd);
    });
})

// O_EXCL 测试
TEST_ENTRY(test_open_excl_flag, step, do_run, (Path *pwd, int global_step), {
    // 创建已存在文件
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create existing file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/excl_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create excl_file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // O_EXCL 打开已存在文件应失败
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_EXCL on existing file should fail");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_EXCL | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/excl_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -EEXIST,
            "O_EXCL should return -EEXIST, got %d",
            err
        );
    }));

    // O_EXCL 创建新文件成功
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_EXCL create new file");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_EXCL | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/excl_new", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "O_EXCL create new file failed: %d",
            err
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/excl_file", pwd);
        vfs_unlink("/excl_new", pwd);
    });
})

// 非法标志组合测试
TEST_ENTRY(test_open_invalid_flags, step, do_run, (Path *pwd, int global_step), {
    // O_DIRECTORY 与 O_CREAT 互斥
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_DIRECTORY | O_CREAT invalid");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_DIRECTORY | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/invalid_flags", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == -EINVAL,
            "should return -EINVAL, got %d",
            err
        );
    }));
})

// O_TRUNC 只读互斥测试
TEST_ENTRY(test_open_trunc_rdonly, step, do_run, (Path *pwd, int global_step), {
    // 创建文件并写入数据
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "create file with data");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_ro_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create trunc_ro_file failed: %d",
            err
        );

        vfs_write(
            &file,
            "data",
            strlen("data"),
            NULL
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    // 尝试 O_RDONLY | O_TRUNC 应失败
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "O_RDONLY | O_TRUNC should fail");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY | O_TRUNC,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_ro_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err != 0,
            "should fail, got %d",
            err
        );
    }));

    // 验证文件内容未被截断
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "verify file not truncated");

        FileRef file = {0};

        open_how_t how = {
            .flags = O_RDONLY,
            .mode = 0,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&file, "/trunc_ro_file", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open for verification failed: %d",
            err
        );

        char buf[8];
        memset(buf, 0, sizeof(buf));

        size_t data_len = strlen("data");

        ssize_t r = vfs_read(
            &file,
            buf,
            data_len,
            NULL
        );
        TEST_ASSERT_STEP(
            global_step + step,
            r == (ssize_t)data_len,
            "read length mismatch: got %d",
            r
        );

        TEST_ASSERT_STEP(
            global_step + step,
            memcmp(buf, "data", data_len) == 0,
            "data mismatch"
        );

        vfs_close(&file);
        file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/trunc_ro_file", pwd);
    });
})

// 并发创建不同文件测试
TEST_ENTRY(test_concurrent_create_different, step, do_run, (Path *pwd, int global_step), {
    struct concurrent_thread_data tdata[NUM_THREADS];
    atomic_int barrier;
    atomic_int remaining;

    // 初始化并运行并发创建测试
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "concurrent create different files");

        for (int i = 0; i < NUM_THREADS; i++) {
            tdata[i].pwd = pwd;
            tdata[i].id = i;
            tdata[i].error = 0;
            tdata[i].done = false;
            tdata[i].barrier = &barrier;
            tdata[i].remaining = &remaining;
        }

        atomic_init(&barrier, NUM_THREADS);
        atomic_init(&remaining, NUM_THREADS);

        for (int i = 0; i < NUM_THREADS; i++) {
            task_create_kernel_thread(concurrent_create_thread_func, &tdata[i]);
        }

        while (atomic_load(&remaining) > 0) {
            task_sched();
        }

        for (int i = 0; i < NUM_THREADS; i++) {
            char path[64];
            snprintk(path, sizeof(path), "/concurrent_%d", i);

            FileRef file = {0};

            open_how_t how = {
                .flags = O_RDONLY,
                .mode = 0,
                .resolve = RESOLVE_NONE,
            };

            int err = vfs_open(&file, path, &how, pwd);
            TEST_ASSERT_STEP(
                global_step + step,
                err == 0,
                "concurrent file %d not found: %d",
                i,
                err
            );

            if (!err) {
                char buf[4] = {0};

                ssize_t r = vfs_read(
                    &file,
                    buf,
                    2,
                    NULL
                );
                TEST_ASSERT_STEP(
                    global_step + step,
                    r == 2,
                    "concurrent file %d read failed: %d",
                    i,
                    r
                );

                vfs_close(&file);
                file = (FileRef){0};
            }
        }
    }));

    TEST_CLEANUP(do_run, {
        for (int i = 0; i < NUM_THREADS; i++) {
            char path[64];
            snprintk(path, sizeof(path), "/concurrent_%d", i);
            vfs_unlink(path, pwd);
        }
    });
})

// 并发创建同名文件测试（验证互斥）
TEST_ENTRY(test_concurrent_create_same, step, do_run, (Path *pwd, int global_step), {
    struct concurrent_thread_data tdata[NUM_THREADS];
    atomic_int barrier;
    atomic_int remaining;

    // 初始化并运行并发创建同名文件测试
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "concurrent create same file");

        for (int i = 0; i < NUM_THREADS; i++) {
            tdata[i].pwd = pwd;
            tdata[i].id = i;
            tdata[i].error = 0;
            tdata[i].done = false;
            tdata[i].barrier = &barrier;
            tdata[i].remaining = &remaining;
        }

        atomic_init(&barrier, NUM_THREADS);
        atomic_init(&remaining, NUM_THREADS);

        for (int i = 0; i < NUM_THREADS; i++) {
            task_create_kernel_thread(concurrent_create_same_func, &tdata[i]);
        }

        while (atomic_load(&remaining) > 0) {
            task_sched();
        }

        int success_count = 0;
        for (int i = 0; i < NUM_THREADS; i++) {
            if (tdata[i].error == 0) {
                success_count++;
            } else {
                TEST_ASSERT_STEP(
                    global_step + step,
                    tdata[i].error == -EEXIST,
                    "thread %d unexpected error: %d",
                    i,
                    tdata[i].error
                );
            }
        }

        TEST_ASSERT_STEP(
            global_step + step,
            success_count == 1,
            "exactly one thread should succeed, got %d",
            success_count
        );
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/concurrent_same", pwd);
    });
})

// 并发读写混合测试
TEST_ENTRY(test_concurrent_read_write, step, do_run, (Path *pwd, int global_step), {
    struct concurrent_rw_thread_data tdata[NUM_READERS + NUM_WRITERS];
    atomic_int barrier;
    atomic_int remaining;

    // 初始化并运行并发读写测试
    TEST_IMPL(do_run, step, ({
        TEST_DESC(global_step + step, "concurrent read/write test");

        FileRef init_file = {0};

        open_how_t how = {
            .flags = O_CREAT | O_RDWR | O_TRUNC,
            .mode = S_IRUSR | S_IWUSR,
            .resolve = RESOLVE_NONE,
        };

        int err = vfs_open(&init_file, "/concurrent_rw", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "create /concurrent_rw failed: %d",
            err
        );

        const char *init_str = "initial";
        size_t init_len = strlen(init_str);

        vfs_write(
            &init_file,
            init_str,
            init_len,
            NULL
        );

        vfs_close(&init_file);
        init_file = (FileRef){0};

        for (int i = 0; i < NUM_READERS + NUM_WRITERS; i++) {
            tdata[i].pwd = pwd;
            tdata[i].id = i;
            tdata[i].error = 0;
            tdata[i].done = false;
            tdata[i].is_reader = (i < NUM_READERS);
            tdata[i].barrier = &barrier;
            tdata[i].remaining = &remaining;
        }

        atomic_init(&barrier, NUM_READERS + NUM_WRITERS);
        atomic_init(&remaining, NUM_READERS + NUM_WRITERS);

        for (int i = 0; i < NUM_READERS + NUM_WRITERS; i++) {
            task_create_kernel_thread(concurrent_rw_thread_func, &tdata[i]);
        }

        while (atomic_load(&remaining) > 0) {
            task_sched();
        }

        FileRef verify_file = {0};

        how.flags = O_RDONLY;
        how.mode = 0;

        err = vfs_open(&verify_file, "/concurrent_rw", &how, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "open /concurrent_rw after test failed: %d",
            err
        );

        struct kstat stat;
        err = vfs_getattr("/concurrent_rw", &stat, pwd);
        TEST_ASSERT_STEP(
            global_step + step,
            err == 0,
            "getattr /concurrent_rw failed: %d",
            err
        );

        size_t expected_size = strlen("initial") + NUM_WRITERS * 2 * strlen("wdat");

        TEST_ASSERT_STEP(
            global_step + step,
            stat.st_size == (off_t)expected_size,
            "file size mismatch: expected %d, got %d",
            expected_size,
            stat.st_size
        );

        vfs_close(&verify_file);
        verify_file = (FileRef){0};
    }));

    TEST_CLEANUP(do_run, {
        vfs_unlink("/concurrent_rw", pwd);
    });
})

// 主测试入口
void test_fs(void) {
    Path root = {0};
    Path pwd = {0};
    struct test_result result;
    int total_steps = 0;

    FS_TEST_PRINT("starting VFS tests\n");

    int err = vfs_get_root_path(&root);
    if (err) {
        FS_TEST_PRINT("failed to get root path: %d\n", err);
        return;
    }

    err = vfs_get_root_path(&pwd);
    if (err) {
        FS_TEST_PRINT("failed to get pwd path: %d\n", err);
        vfs_path_release(&root);
        return;
    }

    // 基本功能测试
    result = test_file_basic(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_directory(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_links(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_rename(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_truncate(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    // 符号链接相关测试
    result = test_symlink_trailing_path(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_symlink_relative(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_symlink_nested(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_symlink_dangling(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    // 负缓存与路径规范化
    result = test_negative_cache(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_path_normalization(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    // 挂载与符号链接结合
    result = test_mount_and_symlink(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    // 打开标志测试
    result = test_open_path_flag(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_open_directory_flag(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_open_nofollow_flag(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_open_excl_flag(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_open_invalid_flags(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_open_trunc_rdonly(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    // 并发测试
    result = test_concurrent_create_different(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_concurrent_create_same(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    result = test_concurrent_read_write(&pwd, total_steps);
    pass_count += result.pass;
    fail_count += result.fail;
    total_steps += result.total;

    vfs_path_release(&root);
    vfs_path_release(&pwd);

    FS_TEST_PRINT(
        "[%d/%d] all tests done: %d passed, %d failed\n",
        total_steps,
        total_steps,
        pass_count,
        fail_count
    );

    if (fail_count > 0) {
        FS_TEST_PRINT("FAILED %d tests\n", fail_count);
    } else {
        FS_TEST_PRINT("ALL TESTS PASSED\n");
    }
}

INITCALL(kthreadtest, 0, test_fs);