// SPDX-License-Identifier: BSD-3-Clause
//! Only an explicit CLI script file delegates access to its directory.
//! No current-directory lookup, network URLs or ambient library loader.
use jsc_rs::compiler::ScriptLoader;
use std::rc::Rc;

type Entry = (std::io::Result<String>, Rc<dyn ScriptLoader>);

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub(super) fn open_entry(_: &str) -> Option<Entry> {
    // Fail closed where the descriptor traversal below is unavailable.
    None
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) use linux::open_entry;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use super::*;
    use std::{
        fs::File,
        io::Read,
        os::unix::{fs::OpenOptionsExt, io::AsRawFd},
        path::{Component, Path, PathBuf},
    };

    struct Directory {
        root: File,
        prefix: PathBuf,
    }

    // Read the entry through the same pinned directory as its resources.
    // If the explicitly selected input isn't a regular script (including
    // an entry symlink), leave it to the ordinary CLI input path with no
    // delegated access.
    pub(crate) fn open_entry(entry: &str) -> Option<Entry> {
        let entry = Path::new(entry);
        let prefix = entry.parent()?.to_owned();
        let root = File::open(if prefix.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &prefix
        })
        .ok()?;
        let directory = Rc::new(Directory { root, prefix });
        let file = directory.open(Path::new(entry.file_name()?))?;
        let result = std::io::read_to_string(file);
        Some((result, directory))
    }

    fn descriptor(file: &File) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
    }

    impl Directory {
        fn open(&self, relative: &Path) -> Option<File> {
            // Linux x86-64 open(2) flags. Pin each component without opening
            // a device or waiting on a FIFO. O_PATH | O_NOFOLLOW yields the
            // symlink itself, rejected by the type checks. Reopen only the
            // pinned regular inode, never a previously checked pathname.
            const O_PATH: i32 = 0o10000000;
            const O_NOFOLLOW: i32 = 0o400000;
            let mut current = self.root.try_clone().ok()?;
            for component in relative.components() {
                let Component::Normal(name) = component else {
                    return None;
                };
                if !current.metadata().ok()?.is_dir() {
                    return None;
                }
                current = File::options()
                    .read(true)
                    .custom_flags(O_PATH | O_NOFOLLOW)
                    .open(descriptor(&current).join(name))
                    .ok()?;
            }
            if !current.metadata().ok()?.is_file() {
                return None;
            }
            File::open(descriptor(&current)).ok()
        }
    }
    impl ScriptLoader for Directory {
        fn load(
            &self,
            caller: &str,
            request: &str,
            relative: bool,
            limit: usize,
        ) -> Option<(String, String)> {
            // A deliberately narrow subset of file URLs. Never decode a
            // second representation of a path after validating its parts.
            if !relative
                || request.is_empty()
                || request.ends_with('/')
                || request.ends_with("/.")
                || request.contains([':', '\\', '\0', '%', '?', '#'])
            {
                return None;
            }
            let mut path = Path::new(caller)
                .strip_prefix(&self.prefix)
                .ok()?
                .parent()?
                .to_owned();
            for part in Path::new(request).components() {
                match part {
                    Component::CurDir => {}
                    Component::ParentDir if path.pop() => {}
                    Component::Normal(name) => path.push(name),
                    _ => return None,
                }
            }
            let file = self.open(&path)?;
            if file.metadata().ok()?.len() > limit as u64 {
                return None;
            }
            let mut source = Vec::new();
            file.take(limit as u64 + 1).read_to_end(&mut source).ok()?;
            if source.len() > limit {
                return None;
            }
            // jscSource decodes the entire resource as Latin-1 if UTF-8 fails.
            // The bytes of a WebAssembly module are never text.
            let source = if source.starts_with(b"\0asm") {
                source.into_iter().map(char::from).collect()
            } else {
                String::from_utf8(source)
                    .unwrap_or_else(|err| err.into_bytes().into_iter().map(char::from).collect())
            };
            Some((self.prefix.join(path).to_str()?.into(), source))
        }
    }
}
