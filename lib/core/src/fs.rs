//! The file system that core reads and writes. On Unix it's the real one. Elsewhere, such as in a
//! browser, the files are kept in memory, so the same rules, logs and undo run there too.
//!
//! The functions below stand for the `Path` methods of the same names, which always go to the real
//! file system.

#[cfg(unix)]
use std::path::Path;

#[cfg(unix)]
pub(crate) use std::fs::*;

#[cfg(not(unix))]
pub(crate) use memory::*;

#[cfg(unix)]
pub(crate) fn exists(path: impl AsRef<Path>) -> bool {
    path.as_ref().exists()
}

#[cfg(unix)]
pub(crate) fn is_symlink(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_symlink()
}

/// Files in memory, for a computer without its own, such as a browser. One set for the whole program.
#[cfg(not(unix))]
pub mod memory {
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        ffi::OsString,
        io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
        path::{Component, Path, PathBuf},
        rc::Rc,
    };

    #[derive(Clone)]
    enum Entry {
        File(Rc<RefCell<Vec<u8>>>),
        Folder,
    }

    thread_local! {
        static FILES: RefCell<BTreeMap<PathBuf, Entry>> = RefCell::new(BTreeMap::from([("/".into(), Entry::Folder)]));
    }

    /// Without `.` and `..`, and always from the root.
    fn clean(path: &Path) -> PathBuf {
        let mut clean = PathBuf::from("/");
        for part in path.components() {
            match part {
                Component::ParentDir => {
                    clean.pop();
                }
                Component::Normal(name) => clean.push(name),
                _ => {}
            }
        }
        clean
    }

    fn get(path: &Path) -> Option<Entry> {
        FILES.with(|files| files.borrow().get(&clean(path)).cloned())
    }

    fn missing(path: &Path) -> io::Error {
        io::Error::new(
            ErrorKind::NotFound,
            format!("{} isn't there", path.display()),
        )
    }

    fn has_folder(path: &Path) -> bool {
        matches!(
            clean(path).parent().map(get),
            Some(Some(Entry::Folder)) | None
        )
    }

    fn file(path: &Path) -> io::Result<Rc<RefCell<Vec<u8>>>> {
        match get(path) {
            Some(Entry::File(bytes)) => Ok(bytes),
            Some(Entry::Folder) => Err(io::Error::new(ErrorKind::IsADirectory, "a folder")),
            None => Err(missing(path)),
        }
    }

    pub fn exists(path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        get(path).is_some()
    }

    pub fn is_symlink(_path: impl AsRef<Path>) -> bool {
        false
    }

    pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let path = path.as_ref();
        get(path).map(|_| clean(path)).ok_or_else(|| missing(path))
    }

    pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let path = clean(path);
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            for folder in path.ancestors() {
                match files.get(folder) {
                    Some(Entry::File(_)) => {
                        return Err(io::Error::new(ErrorKind::AlreadyExists, "a file"));
                    }
                    Some(Entry::Folder) => break,
                    None => {
                        files.insert(folder.to_owned(), Entry::Folder);
                    }
                }
            }
            Ok(())
        })
    }

    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let path = path.as_ref();
        Ok(file(path)?.borrow().clone())
    }

    pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
        let path = path.as_ref();
        String::from_utf8(read(path)?).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
    }

    /// Like `std::fs::write`: the folder has to be there.
    pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        let path = path.as_ref();
        if !has_folder(path) {
            return Err(missing(path));
        }
        let bytes = bytes.as_ref().to_vec();
        match get(path) {
            Some(Entry::File(old)) => *old.borrow_mut() = bytes,
            Some(Entry::Folder) => return Err(io::Error::new(ErrorKind::IsADirectory, "a folder")),
            None => FILES.with(|files| {
                let file = Entry::File(Rc::new(RefCell::new(bytes)));
                files.borrow_mut().insert(clean(path), file);
            }),
        }
        Ok(())
    }

    pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        file(path)?;
        FILES.with(|files| files.borrow_mut().remove(&clean(path)));
        Ok(())
    }

    /// Moves a file, or a folder with everything in it. Replaces a file that's there.
    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let (from, to) = (clean(from.as_ref()), clean(to.as_ref()));
        if get(&from).is_none() {
            return Err(missing(&from));
        }
        if !has_folder(&to) {
            return Err(missing(&to));
        }
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            let moving: Vec<PathBuf> = files
                .keys()
                .filter(|p| p.starts_with(&from))
                .cloned()
                .collect();
            for old in moving {
                let entry = files.remove(&old).expect("listed above");
                let new = to.join(old.strip_prefix(&from).expect("inside"));
                files.insert(new.components().collect(), entry);
            }
        });
        Ok(())
    }

    pub struct DirEntry(PathBuf);

    impl DirEntry {
        pub fn path(&self) -> PathBuf {
            self.0.clone()
        }

        pub fn file_name(&self) -> OsString {
            self.0.file_name().unwrap_or_default().to_owned()
        }
    }

    pub fn read_dir(
        path: impl AsRef<Path>,
    ) -> io::Result<impl Iterator<Item = io::Result<DirEntry>>> {
        let path = path.as_ref();
        let path = clean(path);
        match get(&path) {
            Some(Entry::Folder) => {}
            Some(Entry::File(_)) => return Err(io::Error::new(ErrorKind::NotADirectory, "a file")),
            None => return Err(missing(&path)),
        }
        let inside: Vec<_> = FILES.with(|files| {
            let files = files.borrow();
            let children = files
                .keys()
                .filter(|p| p.parent() == Some(&path) && **p != path);
            children.map(|p| Ok(DirEntry(p.clone()))).collect()
        });
        Ok(inside.into_iter())
    }

    pub struct Metadata {
        len: u64,
        is_file: bool,
    }

    #[allow(clippy::len_without_is_empty, reason = "the same as the real one")]
    impl Metadata {
        pub fn len(&self) -> u64 {
            self.len
        }

        pub fn is_file(&self) -> bool {
            self.is_file
        }
    }

    pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let path = path.as_ref();
        match get(path) {
            Some(Entry::File(bytes)) => Ok(Metadata {
                len: bytes.borrow().len() as u64,
                is_file: true,
            }),
            Some(Entry::Folder) => Ok(Metadata {
                len: 0,
                is_file: false,
            }),
            None => Err(missing(path)),
        }
    }

    #[allow(dead_code, reason = "matched as the real one is, but never made")]
    pub enum TryLockError {
        Error(io::Error),
        WouldBlock,
    }

    /// An open file. Nobody else runs here, so locks always hold at once.
    #[derive(Debug)]
    pub struct File {
        bytes: Rc<RefCell<Vec<u8>>>,
        at: u64,
    }

    impl File {
        pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
            let path = path.as_ref();
            OpenOptions::new().read(true).open(path)
        }

        pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
            let path = path.as_ref();
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)
        }

        pub fn lock(&self) -> io::Result<()> {
            Ok(())
        }

        pub fn lock_shared(&self) -> io::Result<()> {
            Ok(())
        }

        pub fn try_lock(&self) -> Result<(), TryLockError> {
            Ok(())
        }

        pub fn sync_all(&self) -> io::Result<()> {
            Ok(())
        }

        pub fn metadata(&self) -> io::Result<Metadata> {
            Ok(Metadata {
                len: self.bytes.borrow().len() as u64,
                is_file: true,
            })
        }

        pub fn set_len(&self, len: u64) -> io::Result<()> {
            self.bytes.borrow_mut().resize(len as usize, 0);
            Ok(())
        }
    }

    impl Read for File {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let bytes = self.bytes.borrow();
            let start = (self.at as usize).min(bytes.len());
            let count = buffer.len().min(bytes.len() - start);
            buffer[..count].copy_from_slice(&bytes[start..start + count]);
            self.at += count as u64;
            Ok(count)
        }
    }

    impl Write for File {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            let mut bytes = self.bytes.borrow_mut();
            let start = self.at as usize;
            if bytes.len() < start + buffer.len() {
                bytes.resize(start + buffer.len(), 0);
            }
            bytes[start..start + buffer.len()].copy_from_slice(buffer);
            self.at += buffer.len() as u64;
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for File {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            let len = self.bytes.borrow().len() as i64;
            let at = match to {
                SeekFrom::Start(at) => at as i64,
                SeekFrom::End(by) => len + by,
                SeekFrom::Current(by) => self.at as i64 + by,
            };
            self.at = u64::try_from(at).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
            Ok(self.at)
        }
    }

    #[derive(Default)]
    pub struct OpenOptions {
        write: bool,
        create: bool,
        truncate: bool,
    }

    impl OpenOptions {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn read(&mut self, _read: bool) -> &mut Self {
            self
        }

        pub fn write(&mut self, write: bool) -> &mut Self {
            self.write = write;
            self
        }

        pub fn create(&mut self, create: bool) -> &mut Self {
            self.create = create;
            self
        }

        pub fn truncate(&mut self, truncate: bool) -> &mut Self {
            self.truncate = truncate;
            self
        }

        pub fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
            let path = path.as_ref();
            let bytes = match get(path) {
                Some(Entry::File(bytes)) => bytes,
                // A folder is opened to sync it, and nothing else.
                Some(Entry::Folder) => Rc::default(),
                None if self.create => {
                    write(path, [])?;
                    file(path)?
                }
                None => return Err(missing(path)),
            };
            if self.truncate && self.write {
                bytes.borrow_mut().clear();
            }
            Ok(File { bytes, at: 0 })
        }
    }
}
