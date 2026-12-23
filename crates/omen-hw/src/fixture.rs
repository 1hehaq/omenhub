//! A private copy of the captured sensor tree, for one test to change as it likes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::Root;

#[derive(Debug)]
pub struct Fixture(PathBuf);

impl Fixture {
    /// The OMEN 16 with board `8BCD`, idle on its charger, with the NVIDIA GPU asleep.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Fixture {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("omenhub-fixture-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/8bcd"), &dir);
        Fixture(dir)
    }

    pub fn root(&self) -> Root {
        Root::at(&self.0)
    }

    /// Writes a file, creating it if the capture did not have it.
    pub fn set(&self, path: &str, content: &str) {
        let path = self.root().path(path);
        fs::create_dir_all(path.parent().expect("a file has a directory")).expect("create fixture directory");
        fs::write(&path, content).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    pub fn get(&self, path: &str) -> String {
        let path = self.root().path(path);
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).trim_end().to_owned()
    }

    /// Removes a file or a directory with all it holds.
    pub fn remove(&self, path: &str) {
        let path = self.root().path(path);
        let gone = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        gone.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    pub fn rename(&self, from: &str, to: &str) {
        fs::rename(self.root().path(from), self.root().path(to)).expect("rename in fixture");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create fixture directory");
    for entry in fs::read_dir(from).expect("read fixture") {
        let entry = entry.expect("fixture entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("fixture file type").is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy fixture file");
        }
    }
}
