//! Durable, containment-aware filesystem primitives.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};
use crate::util::{HashingWriter, Sha256Digest};

/// fsync a directory so that renames/creations inside it are durable.
pub fn sync_dir(dir: &Path) -> Result<()> {
    let f = File::open(dir).map_err(|e| Error::io("sync directory", e))?;
    f.sync_all().map_err(|e| Error::io("sync directory", e))
}

/// Creates a new file exclusively (O_EXCL, no symlink following) with `mode`.
pub fn create_new(path: &Path, mode: u32) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|e| Error::io("create file", e))
}

/// Writes `data` to `path` atomically: temp file in the same directory,
/// fsync, rename, fsync directory.
pub fn write_atomic(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| Error::internal("path without parent"))?;
    let tmp = dir.join(format!(
        ".tmp-{}-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("f"),
        crate::util::new_id("w")
    ));
    {
        let mut f = create_new(&tmp, mode)?;
        f.write_all(data).map_err(|e| Error::io("write file", e))?;
        f.sync_all().map_err(|e| Error::io("sync file", e))?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io("rename file", e));
    }
    sync_dir(dir)
}

/// Writes a new file (must not exist) and fsyncs it. Used inside staging trees.
pub fn write_new(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| Error::io("create directory", e))?;
    }
    let mut f = create_new(path, mode)?;
    f.write_all(data).map_err(|e| Error::io("write file", e))?;
    f.sync_all().map_err(|e| Error::io("sync file", e))
}

/// Copies `src` to a new file `dst`, verifying the expected digest and size
/// while copying. On mismatch the partial destination is removed.
pub fn copy_verified(
    src: &Path,
    dst: &Path,
    expect: &Sha256Digest,
    size: u64,
    mode: u32,
) -> Result<()> {
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p).map_err(|e| Error::io("create directory", e))?;
    }
    let mut input = open_regular_nofollow(src)?;
    let out = create_new(dst, mode)?;
    let mut w = HashingWriter::new(out);
    let res = io::copy(&mut (&mut input).take(size.saturating_add(1)), &mut w);
    let (out, d, n) = w.finish();
    let ok = res.is_ok() && n == size && d == *expect;
    if !ok {
        drop(out);
        let _ = fs::remove_file(dst);
        if let Err(e) = res {
            return Err(Error::io("copy object", e));
        }
        return Err(Error::verification(
            "object_corrupt",
            format!(
                "stored object {} does not match its recorded digest",
                expect.prefixed()
            ),
        ));
    }
    out.sync_all().map_err(|e| Error::io("sync file", e))
}

/// Hard-links `src` to `dst` if possible, otherwise copies (unverified copy is
/// never used for objects; callers pass already-verified published files).
pub fn link_or_copy(src: &Path, dst: &Path) -> Result<()> {
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p).map_err(|e| Error::io("create directory", e))?;
    }
    match fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(Error::io("link file", e)),
        Err(_) => {
            let mut i = open_regular_nofollow(src)?;
            let mut o = create_new(dst, 0o444)?;
            io::copy(&mut i, &mut o).map_err(|e| Error::io("copy file", e))?;
            o.sync_all().map_err(|e| Error::io("sync file", e))
        }
    }
}

/// Opens a regular file without following a final symlink.
pub fn open_regular_nofollow(path: &Path) -> Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|e| Error::io("open file", e))?;
    let m = f.metadata().map_err(|e| Error::io("stat file", e))?;
    if !m.is_file() {
        return Err(Error::invalid(
            "not_regular_file",
            "expected a regular file",
        ));
    }
    Ok(f)
}

/// Streams a file's SHA-256 and length.
pub fn hash_file(path: &Path) -> Result<(Sha256Digest, u64)> {
    let f = open_regular_nofollow(path)?;
    crate::util::sha256_reader(f).map_err(|e| Error::io("hash file", e))
}

/// fsyncs every regular file and directory under `root` (bottom-up dirs).
pub fn sync_tree(root: &Path) -> Result<()> {
    let mut dirs = vec![root.to_path_buf()];
    let mut i = 0;
    while i < dirs.len() {
        let d = dirs[i].clone();
        for e in fs::read_dir(&d).map_err(|e| Error::io("read directory", e))? {
            let e = e.map_err(|e| Error::io("read directory", e))?;
            let ft = e.file_type().map_err(|e| Error::io("stat", e))?;
            if ft.is_dir() {
                dirs.push(e.path());
            } else if ft.is_file() {
                File::open(e.path())
                    .and_then(|f| f.sync_all())
                    .map_err(|e| Error::io("sync file", e))?;
            }
        }
        i += 1;
    }
    for d in dirs.iter().rev() {
        sync_dir(d)?;
    }
    Ok(())
}

/// Returns true if `p` is lexically normal and absolute (no `.`/`..`).
pub fn is_clean_absolute(p: &Path) -> bool {
    p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// Canonical path of an existing directory, rejecting non-directories.
pub fn canonical_dir(p: &Path, what: &str) -> Result<PathBuf> {
    let c = fs::canonicalize(p).map_err(|_| {
        Error::invalid(
            "invalid_layout",
            format!("{what} does not exist or is not accessible"),
        )
    })?;
    if !c.is_dir() {
        return Err(Error::invalid(
            "invalid_layout",
            format!("{what} is not a directory"),
        ));
    }
    Ok(c)
}

/// Checks that a directory is owned by the current user and not writable by
/// group or others. `private` additionally requires no access for others.
pub fn check_dir_security(p: &Path, what: &str, private: bool) -> Result<()> {
    let m = fs::symlink_metadata(p).map_err(|e| Error::io(what, e))?;
    if m.file_type().is_symlink() {
        return Err(Error::invalid(
            "invalid_layout",
            format!("{what} must not be a symlink"),
        ));
    }
    let uid = rustix::process::geteuid().as_raw();
    if m.uid() != uid {
        return Err(Error::invalid(
            "invalid_layout",
            format!("{what} must be owned by the management user (uid {uid})"),
        ));
    }
    let mode = m.permissions().mode() & 0o7777;
    if mode & 0o022 != 0 {
        return Err(Error::invalid(
            "invalid_layout",
            format!("{what} must not be group/other writable (mode {mode:o})"),
        ));
    }
    if private && mode & 0o007 != 0 {
        return Err(Error::invalid(
            "invalid_layout",
            format!("{what} must not be accessible by others (mode {mode:o})"),
        ));
    }
    Ok(())
}

/// Free bytes available to unprivileged users on the filesystem of `p`.
pub fn available_bytes(p: &Path) -> Result<u64> {
    let s = rustix::fs::statvfs(p).map_err(|e| Error::io("statvfs", e.into()))?;
    Ok(s.f_bavail.saturating_mul(s.f_frsize))
}

/// Removes a tree; missing is not an error.
pub fn remove_tree(p: &Path) -> Result<()> {
    match fs::remove_dir_all(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io("remove directory", e)),
    }
}

/// Validates a relative publication path: forward slashes, no empty, `.` or
/// `..` segments, no leading `/`, bounded length, printable ASCII subset.
pub fn valid_rel_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 1024
        && !p.starts_with('/')
        && p.split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && s.len() <= 255)
        && p.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+~-/:".contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_paths() {
        assert!(valid_rel_path("dists/stable/InRelease"));
        assert!(valid_rel_path("pool/sha256/ab/x_1.0_all.deb"));
        for bad in ["", "/etc", "a//b", "a/../b", "./a", "a/ b", "a\\b", "a/\0"] {
            assert!(!valid_rel_path(bad), "{bad:?}");
        }
    }

    #[test]
    fn atomic_write_and_verified_copy() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        write_atomic(&p, b"one", 0o600).unwrap();
        write_atomic(&p, b"two", 0o600).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        let dg = Sha256Digest::of(b"two");
        copy_verified(&p, &d.path().join("c/ok"), &dg, 3, 0o444).unwrap();
        let bad = Sha256Digest::of(b"three");
        assert!(copy_verified(&p, &d.path().join("c/bad"), &bad, 3, 0o444).is_err());
        assert!(!d.path().join("c/bad").exists());
        // Symlink is not followed.
        std::os::unix::fs::symlink(&p, d.path().join("l")).unwrap();
        assert!(open_regular_nofollow(&d.path().join("l")).is_err());
    }
}
