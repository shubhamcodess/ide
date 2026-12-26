//! Platform glue. All `unsafe` in this crate lives in `unix.rs` (two
//! `pre_exec` hooks) and is documented there (rule 18.1).

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::process_group_alive;
#[cfg(unix)]
pub(crate) use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;
