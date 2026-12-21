use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .expect("console crate must live under the repository root")
        .to_path_buf();
    let build_toml = root.join("build.toml");

    let text = fs::read_to_string(&build_toml)
        .unwrap_or_else(|err| panic!("read {}: {err}", build_toml.display()));
    let doc: toml::Value =
        toml::from_str(&text).unwrap_or_else(|err| panic!("parse {}: {err}", build_toml.display()));

    let kmsg = doc.get("kmsg").unwrap_or_else(|| {
        panic!(
            "{} has no [kmsg]; run `cargo xtask config`",
            build_toml.display()
        )
    });

    let slots = kmsg
        .get("slots")
        .and_then(toml::Value::as_integer)
        .unwrap_or_else(|| panic!("{} has no [kmsg].slots", build_toml.display()))
        as usize;
    let payload = kmsg
        .get("payload")
        .and_then(toml::Value::as_integer)
        .unwrap_or_else(|| panic!("{} has no [kmsg].payload", build_toml.display()))
        as usize;

    assert!(
        slots > 0 && slots.is_power_of_two(),
        "kmsg slots must be a nonzero power of two"
    );
    assert!(payload > 0, "kmsg payload must be nonzero");

    let level = doc
        .get("log")
        .and_then(|log| log.get("maxlevel"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| {
            panic!(
                "{} has no [log].maxlevel; run `cargo xtask config`",
                build_toml.display()
            )
        });
    let max_level = match level {
        "error" => 0,
        "warn" => 1,
        "info" => 2,
        "debug" => 3,
        "trace" => 4,
        other => panic!("invalid [log].maxlevel `{other}`; expected error/warn/info/debug/trace"),
    };

    for (name, value) in [
        ("error", 0),
        ("warn", 1),
        ("info", 2),
        ("debug", 3),
        ("trace", 4),
    ] {
        if value <= max_level {
            println!("cargo:rustc-cfg=log_{name}");
        }
        println!("cargo:rustc-check-cfg=cfg(log_{name})");
    }

    let kaomoji = doc
        .get("log")
        .and_then(|log| log.get("kaomoji"))
        .and_then(toml::Value::as_bool)
        .unwrap_or_else(|| {
            panic!(
                "{} has no [log].kaomoji; run `cargo xtask config`",
                build_toml.display()
            )
        });

    if kaomoji {
        println!("cargo:rustc-cfg=kaomoji");
    }
    println!("cargo:rustc-check-cfg=cfg(kaomoji)");

    let flavor = doc
        .get("log")
        .and_then(|log| log.get("flavor"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);

    if flavor {
        println!("cargo:rustc-cfg=flavor");
    }
    println!("cargo:rustc-check-cfg=cfg(flavor)");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("kmsg_config.rs");
    fs::write(
        &out,
        format!(
            "pub const KMSG_SLOTS: usize = {slots};\n\
             pub const KMSG_PAYLOAD: usize = {payload};\n"
        ),
    )
    .unwrap();

    println!("cargo:rerun-if-changed={}", build_toml.display());
}
