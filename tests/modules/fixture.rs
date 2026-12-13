// SPDX-License-Identifier: BSD-3-Clause
//! Materialize only the small test graphs for the native shell.
pub fn native(i: usize, files: &[(&str, &str)]) -> std::process::Output {
    native_entry(i, files, None)
}

pub fn native_entry(
    i: usize,
    files: &[(&str, &str)],
    script: Option<&str>,
) -> std::process::Output {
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
        let path = std::path::Path::new(name);
        assert!(
            path.components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
        );
        let file = dir.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let mut command = Command::new("timeout");
    command.arg("20s").arg(&native);
    let entry = match script {
        Some(script) => script,
        None => {
            command.arg("-m");
            "main"
        }
    };
    assert!(files.iter().any(|&(name, _)| name == entry));
    command.arg(dir.0.join(entry)).output().unwrap()
}
