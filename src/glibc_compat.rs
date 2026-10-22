// D-2: the prebuilt onnxruntime (ort's download) was compiled against glibc
// 2.38. With the `glibc-2-28` feature (the Linux installers, built in the
// manylinux 2.28 image) the four newer symbols it uses are supplied here,
// so the program runs on glibc 2.28: C23's strtol family differs only in
// accepting "0b" numbers, which onnxruntime does not parse, and
// `__libc_single_threaded` at 0 only means "always use atomics". Included
// by each program (main.rs, bin/pixtorium-mcp.rs); without the feature,
// nothing.
#[cfg(all(feature = "glibc-2-28", target_os = "linux", target_env = "gnu"))]
mod glibc_2_28 {
    use std::ffi::{c_char, c_int, c_long, c_longlong, c_ulonglong};
    unsafe extern "C" {
        fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
        fn strtoll(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_longlong;
        fn strtoull(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_ulonglong;
    }
    /// # Safety
    /// As C's `strtol`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn __isoc23_strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long {
        unsafe { strtol(s, end, base) }
    }
    /// # Safety
    /// As C's `strtoll`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn __isoc23_strtoll(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_longlong {
        unsafe { strtoll(s, end, base) }
    }
    /// # Safety
    /// As C's `strtoull`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn __isoc23_strtoull(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_ulonglong {
        unsafe { strtoull(s, end, base) }
    }
    #[unsafe(no_mangle)]
    pub static __libc_single_threaded: c_char = 0;
}
