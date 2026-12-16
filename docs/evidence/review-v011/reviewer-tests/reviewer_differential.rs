/// Reviewer differential test (independent review v0.1.1; scratch copy only,
/// not part of the product): random trees with directories, files and
/// symlinks (relative, absolute, "..", loops, chains); for random request
/// paths the fallback walk must never open an object that the kernel's
/// openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS) refuses, and where both
/// succeed they must open the same object (dev, ino). Static trees only.
#[cfg(test)]
mod reviewer_differential {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
        fn pick<'a>(&mut self, v: &'a [&'a str]) -> &'a str { v[(self.next() % v.len() as u64) as usize] }
    }
    #[test]
    fn walk_never_opens_what_openat2_refuses() {
        let names = ["a", "b", "c", "l1", "l2", "x"];
        let targets = ["a", "b", "../a", "../../a", "../../../outside", "..", ".", "/etc", "/tmp", "a/b", "../b/c",
                       "l1", "l2", "x", "a/../b", "./a", "../../outside/s.txt", "b/../../..", "c/x", "../l1"];
        let mut kfile = 0u64; let (mut both, mut walk_only, mut kernel_only, mut neither, mut mismatch) = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut rng = Rng(0x5eed_2026_1216);
        for _tree in 0..3000 {
            let d = tempfile::tempdir().unwrap();
            let base = std::fs::canonicalize(d.path()).unwrap();
            let root = base.join("pub"); std::fs::create_dir(&root).unwrap();
            std::fs::create_dir(base.join("outside")).unwrap();
            std::fs::write(base.join("outside/s.txt"), b"SECRET").unwrap();
            // random tree, depth <= 3
            let mut dirs = vec![root.clone()];
            for _ in 0..14 {
                let parent = dirs[(rng.next() % dirs.len() as u64) as usize].clone();
                let n = parent.join(rng.pick(&names));
                if n.symlink_metadata().is_ok() { continue; }
                match rng.next() % 4 {
                    0 if parent.components().count() < root.components().count() + 3 => { std::fs::create_dir(&n).unwrap(); dirs.push(n); }
                    1 => std::fs::write(&n, b"inside").unwrap(),
                    _ => std::os::unix::fs::symlink(rng.pick(&targets), &n).unwrap(),
                }
            }
            let fd = open_root(&root).unwrap();
            if !openat2_supported(&fd) { panic!("openat2 unavailable: differential test needs it"); }
            for _ in 0..60 {
                let k = 1 + rng.next() % 5;
                let p: Vec<&str> = (0..k).map(|_| rng.pick(&names)).collect();
                let p = p.join("/");
                let kern = open_beneath(&fd, &p);
                let walk = open_walk(&fd, &p);
                match (&kern, &walk) {
                    (Ok(a), Ok((b, _))) => {
                        let (ma, mb) = (a.metadata().unwrap(), b.metadata().unwrap());
                        if (ma.dev(), ma.ino()) != (mb.dev(), mb.ino()) { mismatch += 1; eprintln!("MISMATCH {p}"); } else { both += 1; }
                    }
                    (Err(_), Ok((b, names))) => {
                        let mut s = Vec::new(); let _ = std::io::Read::read_to_end(&mut b.try_clone().unwrap(), &mut s);
                        walk_only += 1; eprintln!("WALK-ONLY {p} -> {names:?} body {:?} (kernel {:?})", String::from_utf8_lossy(&s), kern.as_ref().err());
                    }
                    (Ok(a), Err(e)) => { kernel_only += 1; if a.metadata().unwrap().is_file() { eprintln!("KERNEL-ONLY-REGULAR-FILE {p}: {e}"); kfile += 1; } }
                    (Err(_), Err(_)) => neither += 1,
                }
            }
        }
        eprintln!("DIFFERENTIAL: both-same {both}, walk-only {walk_only}, kernel-only {kernel_only}, both-refused {neither}, object-mismatch {mismatch}, kernel-only regular files {kfile}");
        assert_eq!(walk_only, 0, "walk opened objects openat2 refuses");
        assert_eq!(mismatch, 0, "walk and openat2 opened different objects");
    }
}
