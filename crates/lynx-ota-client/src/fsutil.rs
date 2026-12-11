use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

use flate2::read::GzDecoder;

/// Writes `bytes` to `path` so readers see either the old or the new file,
/// never a partial one: write a sibling temp file, fsync, rename, fsync dir.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no parent"))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        random_suffix()
    ));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    sync_dir(dir);
    Ok(())
}

pub fn sync_dir(dir: &Path) {
    // Directory fsync makes the rename durable on Unix. It is not supported
    // everywhere, and a failure here doesn't make the data wrong.
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

pub fn random_suffix() -> String {
    let mut b = [0u8; 6];
    getrandom::getrandom(&mut b).expect("OS random number generator unavailable");
    hex::encode(b)
}

/// Unpacks a `.tar.gz` into `dest`, rejecting anything other than plain files
/// and directories with safe relative paths, and stopping once more than
/// `max_bytes` would be written.
pub fn extract_tar_gz(archive: &[u8], dest: &Path, max_bytes: u64) -> io::Result<()> {
    let mut tar = tar::Archive::new(GzDecoder::new(archive));
    let mut written: u64 = 0;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if path.as_os_str().is_empty()
            || !path
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(io::Error::other(format!(
                "unsafe path in archive: {}",
                path.display()
            )));
        }
        let target = dest.join(&path);
        match entry.header().entry_type() {
            tar::EntryType::Directory => fs::create_dir_all(&target)?,
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&target)?;
                let remaining = max_bytes.saturating_sub(written);
                let n = io::copy(&mut (&mut entry).take(remaining + 1), &mut out)?;
                written += n;
                if written > max_bytes {
                    return Err(io::Error::other("archive expands beyond the size limit"));
                }
                out.sync_all()?;
            }
            // GNU/PAX metadata records carry no file data for us.
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader => {}
            other => {
                return Err(io::Error::other(format!(
                    "unsupported entry type {other:?} for {}",
                    path.display()
                )))
            }
        }
    }
    Ok(())
}
