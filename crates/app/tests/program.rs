#![cfg(all(windows, target_env = "msvc"))]

use std::fs;

use goblin::pe::PE;

#[test]
fn needs_nothing_extra_installed() {
    let program = fs::read(env!("CARGO_BIN_EXE_exeplain")).unwrap();
    let libraries = PE::parse(&program).unwrap().libraries;
    let extra: Vec<_> = libraries
        .iter()
        .filter(|name| {
            let name = name.to_ascii_lowercase();
            ["vcruntime", "msvcp", "vcomp", "ucrtbased", "vulkan"]
                .iter()
                .any(|start| name.starts_with(start))
        })
        .collect();
    assert!(extra.is_empty(), "{extra:?}");
}
