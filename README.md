# ShiziOS

ShiziOS is a lightweight, practical personal operating system with its own self-developed Unix-like kernel.

## About

ShiziOS aims to become a lightweight but complete personal operating system:
with its own Unix-like kernel, graphical interface, modern features, and APIs.

It does not take extreme performance as its primary goal, but requires the system to be smooth enough.
Compared with performance numbers, it places more value on a clear and extensible architecture.

The project is first and foremost intended for the author's own daily use, and hopes to gradually build its own software ecosystem and small community on that basis.

## Build and run

Before building for the first time, fetch the Limine and OVMF resources:

```bash
cargo xtask update
```

`make kernel` does not need Limine or OVMF; `make boot` needs Limine, and `run` also needs OVMF.

Build only the kernel:

```bash
cargo xtask make kernel
```

Build the kernel and ISO:

```bash
cargo xtask make boot
```

As long as the kernel, Limine, and `limine.conf` have not changed, `make boot` reuses the existing ISO. To force regeneration:

```bash
cargo xtask make boot --force
```

When no ISO is specified, `run` completes the build before starting QEMU:

```bash
cargo xtask run
```

When an ISO already exists, it can be run directly:

```bash
cargo xtask run --iso build/shizios.iso
```

The build profile is stored in `build.toml`. The default is `debug`. To build and run a release kernel:

```bash
cargo xtask config --profile release
cargo xtask make boot
cargo xtask run --iso build/shizios.iso
```

Debug and release builds share `build/shizios.iso`; changing the profile causes the next build to replace it when needed.

Serial logs contain kaomoji and emoji. You only need to disable them if you view serial output in a terminal and it cannot render these characters correctly:

```bash
cargo xtask config --log-kaomoji=false
```

If you view logs through the system's internal graphical interface, or your terminal renders them correctly, no change to this setting is needed.

If you want plain kernel logs without flavored messages or kaomoji, disable both:

```bash
cargo xtask config --log-flavor=false --log-kaomoji=false
```

This only changes kernel log content; `xtask` and Limine output is not affected.

Target architecture, build profile, logging, and other settings are configured with `cargo xtask config`. See `cargo xtask --help` for all commands and options, and `cargo xtask deps` for external tool dependencies.

## Project home

The primary development platform is GitHub: [shizi297/ShiziOS](https://github.com/shizi297/ShiziOS/)

Please submit issues and pull requests on GitHub.

## License

This project is licensed under the Apache License 2.0. See [LICENSE](LICENSE) for details.
