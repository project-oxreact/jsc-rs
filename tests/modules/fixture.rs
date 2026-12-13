// SPDX-License-Identifier: BSD-3-Clause
//! Materialize only the small test graphs for the native shell.
pub fn native(i: usize, files: &[(&str, &str)]) -> std::process::Output {
    use std::{fs, path::PathBuf, process::Command};
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("remove module fixture");
        }
    }
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let root = std::env::temp_dir().join(format!("jsc-modules-{}-{i}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = Fixture(root);
    for &(name, text) in files {
        fs::write(dir.0.join(name), text).unwrap();
    }
    Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .arg("-m")
        .arg(dir.0.join("main"))
        .output()
        .unwrap()
}
