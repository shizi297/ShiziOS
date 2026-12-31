# ShiziOS

ShiziOS 是一个拥有自研 Unix-like 内核的轻量级实用型个人操作系统。

## 关于

ShiziOS 的目标是成为一个轻量但完整的个人操作系统：
拥有自己的 Unix-like 内核、图形界面、现代特性与 API。

它不以极致性能为首要目标，但要求系统足够流畅；
相比性能数字，它更重视清晰、可扩展的架构。

项目首先服务于作者自己的日常使用，并希望在此基础上逐步形成自己的软件生态和小社区。

## 构建与运行

首次构建前需要获取 Limine 和 OVMF 资源：

```bash
cargo xtask update
```

`make kernel` 不需要这些资源；`make boot` 需要 Limine，`run` 还需要 OVMF。

只编译内核：

```bash
cargo xtask make kernel
```

构建内核和 ISO：

```bash
cargo xtask make boot
```

只要内核、Limine 和 `limine.conf` 没有变化，`make boot` 会复用已有 ISO。需要强制重新生成时：

```bash
cargo xtask make boot --force
```

没有指定 ISO 时，`run` 会先完成构建，再启动 QEMU：

```bash
cargo xtask run
```

已有 ISO 时可以直接运行：

```bash
cargo xtask run --iso build/shizios.iso
```

构建 profile 保存在 `build.toml` 中，默认是 `debug`。要构建并运行 release 内核：

```bash
cargo xtask config --profile release
cargo xtask make boot
cargo xtask run --iso build/shizios.iso
```

debug 和 release 共用 `build/shizios.iso`；切换 profile 后，下一次构建会在需要时覆盖它。

串口日志中包含 kaomoji 和 emoji。只有当你通过终端查看串口输出，并且终端无法正确显示这些字符时，才需要关闭它们：

```bash
cargo xtask config --log-kaomoji=false
```

如果通过系统内部的图形界面查看日志，或者在终端中显示正常，则不需要调整这一项。

如果只想看到不带风格化消息和 kaomoji 的纯文本内核日志，可以同时关闭两项：

```bash
cargo xtask config --log-flavor=false --log-kaomoji=false
```

这只会改变内核日志内容，不会影响 `xtask` 和 Limine 的输出。

目标架构、构建 profile 和日志等配置通过 `cargo xtask config` 修改。完整命令和选项见 `cargo xtask --help`，外部工具依赖见 `cargo xtask deps`。

## 项目主页

主要开发平台是 GitHub：[shizi297/ShiziOS](https://github.com/shizi297/ShiziOS/)

Issues 和 Pull Requests 请提交到 GitHub。

## 许可证

本项目采用 Apache License 2.0 开源协议。详情请见 [LICENSE](LICENSE)。
