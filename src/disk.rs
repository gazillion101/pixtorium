//! How much room a folder's disk has: onboarding says it before a download
//! (OM-26), so a model never fails halfway for want of space.

/// Free bytes on the disk that holds `path` (or its nearest existing
/// parent), for a person writing there; None where it cannot be read.
#[cfg(not(target_arch = "wasm32"))]
pub fn free_bytes(path: &std::path::Path) -> Option<u64> {
    let mut at = path;
    while !at.exists() {
        at = at.parent()?;
    }
    free_bytes_of(at)
}

#[cfg(unix)]
fn free_bytes_of(at: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `s` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    // (The fields are narrower on some systems: the casts are needed there.)
    #[allow(clippy::unnecessary_cast)]
    Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
}

#[cfg(windows)]
fn free_bytes_of(at: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = at.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated wide string; the other two outputs
    // may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(all(not(unix), not(windows), not(target_arch = "wasm32")))]
fn free_bytes_of(_: &std::path::Path) -> Option<u64> {
    None
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    /// OM-26: the free space of a folder, even one that does not exist yet.
    #[test]
    fn a_folders_free_space_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let here = super::free_bytes(dir.path()).expect("readable");
        assert!(here > 1_000_000, "{here}");
        let later = dir.path().join("not/made/yet");
        assert!(super::free_bytes(&later).is_some());
    }
}
