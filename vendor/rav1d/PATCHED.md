rav1d 1.1.0 (BSD-2-Clause, https://github.com/memorysafety/rav1d), vendored
with one change.

Every `extern "C" fn` defined in Rust (the `dav1d_*` entry points and the
function pointers of its DSP routines) is `extern "C-unwind" fn`. A panic
inside the decoder (it has some on damaged data, for example
`src/decode.rs` `on_error`) then unwinds to the caller, which catches it
and reports a damaged picture, instead of aborting the whole program
("panic in a function that cannot unwind"). The `extern "C" { ... }` blocks
of the assembly are untouched (the assembly is not built). To be reported
upstream; drop this copy when a release can unwind.
The crate-level lints are relaxed (`#![allow(warnings)]`) so a build of this repository stays free of its warnings.

The assembly sources (`.asm`, `.S`), the CI configuration and the upstream
tooling files are not vendored: this copy builds without the `asm` feature
only. Take them from the upstream release if that feature is ever wanted.
