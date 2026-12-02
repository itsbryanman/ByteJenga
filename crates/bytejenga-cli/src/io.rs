//! Safe file input/output: bounded reads, no-clobber atomic publication,
//! and refusal to write onto (or through a link to) the input.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct IoFail(pub String);

/// Read a regular file of at most `limit` bytes.
pub fn read_input(p: &Path, limit: u64) -> Result<Vec<u8>, IoFail> {
    let md = fs::metadata(p).map_err(|e| IoFail(format!("{}: {}", p.display(), e)))?;
    if !md.is_file() {
        return Err(IoFail(format!("{} is not a regular file", p.display())));
    }
    if md.len() > limit {
        return Err(IoFail(format!(
            "{} is {} bytes; the input limit is {} bytes",
            p.display(),
            md.len(),
            limit
        )));
    }
    let f = fs::File::open(p).map_err(|e| IoFail(format!("{}: {}", p.display(), e)))?;
    let mut buf = Vec::with_capacity(md.len() as usize);
    f.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| IoFail(format!("{}: {}", p.display(), e)))?;
    if buf.len() as u64 > limit {
        return Err(IoFail(format!(
            "{} grew beyond the input limit while reading",
            p.display()
        )));
    }
    Ok(buf)
}

pub fn read_text(p: &Path, limit: u64) -> Result<String, IoFail> {
    let b = read_input(p, limit)?;
    String::from_utf8(b).map_err(|_| IoFail(format!("{} is not UTF-8", p.display())))
}

fn resolved_parent(p: &Path) -> Result<PathBuf, IoFail> {
    let parent = match p.parent() {
        Some(x) if !x.as_os_str().is_empty() => x.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::canonicalize(&parent)
        .map_err(|e| IoFail(format!("output directory {}: {}", parent.display(), e)))
}

pub fn same_target(a: &Path, b: &Path) -> bool {
    match (resolved_parent(a), resolved_parent(b)) {
        (Ok(pa), Ok(pb)) => pa == pb && a.file_name() == b.file_name(),
        _ => false,
    }
}

/// Refuse existing destinations (including dangling symlinks) and any
/// destination that resolves to the input.
pub fn check_destination(out: &Path, input: &Path) -> Result<(), IoFail> {
    if fs::symlink_metadata(out).is_ok() {
        return Err(IoFail(format!(
            "{} already exists; ByteJenga never overwrites files",
            out.display()
        )));
    }
    let name = out
        .file_name()
        .ok_or_else(|| IoFail(format!("{} has no file name", out.display())))?;
    let dest = resolved_parent(out)?.join(name);
    if let Ok(inp) = fs::canonicalize(input) {
        if inp == dest {
            return Err(IoFail("output would overwrite the input".into()));
        }
    }
    Ok(())
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to a new file at `out`. Data goes to a temp file in the
/// same directory and is published with a hard link, which fails if the
/// destination appeared meanwhile (no clobbering).
pub fn write_new(out: &Path, input: &Path, bytes: &[u8]) -> Result<(), IoFail> {
    check_destination(out, input)?;
    let dir = resolved_parent(out)?;
    let tmp = dir.join(format!(
        ".bytejenga-tmp-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::hard_link(&tmp, dir.join(out.file_name().unwrap()))
    })();
    let _ = fs::remove_file(&tmp);
    res.map_err(|e| IoFail(format!("could not create {}: {}", out.display(), e)))
}
