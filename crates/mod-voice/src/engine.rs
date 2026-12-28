//! The engine that turns sound into words: `transcribe.cpp` (MIT), opened as
//! a library at run time. Only the helper process does this, so a fault in
//! it, or in a model of the person's own, ends the helper and nothing else.
//!
//! The structures are those of the header of release 0.6.0. Their sizes are
//! asked of the library before anything is called.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::null;

use libloading::Library;

/// The release the structures below belong to.
pub const VERSION: &str = "0.6.0";
const UNSUPPORTED_LANGUAGE: c_int = 10;
const FEATURE_VOCABULARY: c_int = 7;

#[repr(C)]
#[derive(Debug)]
struct LoadParams {
    size: u64,
    backend: c_int,
    device: *const c_void,
    no_mmap: bool,
    metadata_only: bool,
}
#[repr(C)]
#[derive(Debug)]
struct SessionParams {
    size: u64,
    threads: c_int,
    kv_type: c_int,
    ctx: i32,
}
#[repr(C)]
#[derive(Debug)]
struct RunParams {
    size: u64,
    task: c_int,
    timestamps: c_int,
    pnc: c_int,
    itn: c_int,
    diarize: c_int,
    language: *const c_char,
    target_language: *const c_char,
    keep_special_tags: bool,
    family: *const c_void,
    spec_k_drafts: i32,
    vocabulary: *const *const c_char,
    n_vocabulary: i32,
    prompt: *const c_char,
    prefix: *const c_char,
    style: c_int,
}

type Session = *mut c_void;

/// A model that is open and ready.
#[derive(Debug)]
pub struct Engine {
    lib: Library,
    session: Session,
    words: bool,
}

/// The name of the library in the engine's folder.
#[must_use]
pub fn library() -> &'static str {
    match std::env::consts::OS {
        "windows" => "transcribe.dll",
        "macos" => "libtranscribe.dylib",
        _ => "libtranscribe.so",
    }
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

impl Engine {
    /// Opens the engine in `dir` and the model file.
    ///
    /// # Errors
    /// The library is of another release, or the model cannot be read.
    pub fn open(dir: &Path, model: &Path) -> Result<Self, String> {
        let file = dir.join(library());
        let path = c(&model.to_string_lossy());
        let place = c(&dir.to_string_lossy());
        // SAFETY: the library is the release whose header these signatures
        // and structures are written from; the sizes are compared first, and
        // every pointer lives until the call it is given to has returned.
        unsafe {
            let lib = Library::new(&file)
                .map_err(|e| format!("the speech engine cannot be opened: {e}"))?;
            let size: unsafe extern "C" fn(c_int) -> usize =
                *lib.get(b"transcribe_abi_struct_size\0").map_err(said)?;
            for (which, ours) in [
                (0, size_of::<LoadParams>()),
                (1, size_of::<SessionParams>()),
                (2, size_of::<RunParams>()),
            ] {
                if size(which) != ours {
                    return Err(format!("this speech engine is not release {VERSION}"));
                }
            }
            let quiet: unsafe extern "C" fn(
                Option<unsafe extern "C" fn(c_int, *const c_char, *mut c_void)>,
                *mut c_void,
            ) = *lib.get(b"transcribe_log_set\0").map_err(said)?;
            quiet(Some(log), std::ptr::null_mut());
            let init: unsafe extern "C" fn(*const c_char) -> c_int =
                *lib.get(b"transcribe_init_backends\0").map_err(said)?;
            let status = init(place.as_ptr());
            if status != 0 {
                return Err(told(&lib, status));
            }
            let mut load = std::mem::MaybeUninit::<LoadParams>::zeroed();
            let fill: unsafe extern "C" fn(*mut LoadParams) = *lib
                .get(b"transcribe_model_load_params_init\0")
                .map_err(said)?;
            fill(load.as_mut_ptr());
            let mut own = std::mem::MaybeUninit::<SessionParams>::zeroed();
            let fill: unsafe extern "C" fn(*mut SessionParams) =
                *lib.get(b"transcribe_session_params_init\0").map_err(said)?;
            fill(own.as_mut_ptr());
            let open: unsafe extern "C" fn(
                *const c_char,
                *const LoadParams,
                *const SessionParams,
                *mut Session,
            ) -> c_int = *lib.get(b"transcribe_open\0").map_err(said)?;
            let mut session: Session = std::ptr::null_mut();
            let status = open(path.as_ptr(), load.as_ptr(), own.as_ptr(), &raw mut session);
            if status != 0 || session.is_null() {
                return Err(format!(
                    "the model cannot be opened: {}",
                    told(&lib, status)
                ));
            }
            let of: unsafe extern "C" fn(Session) -> *const c_void =
                *lib.get(b"transcribe_get_model\0").map_err(said)?;
            let can: unsafe extern "C" fn(*const c_void, c_int) -> bool =
                *lib.get(b"transcribe_model_supports\0").map_err(said)?;
            let words = can(of(session), FEATURE_VOCABULARY);
            Ok(Self {
                lib,
                session,
                words,
            })
        }
    }

    /// The words in `sound` (16 kHz, one channel). `language` is left to the
    /// model when it does not know it.
    ///
    /// # Errors
    /// What the engine says.
    pub fn hear(
        &mut self,
        sound: &[f32],
        language: Option<&str>,
        words: &[CString],
    ) -> Result<String, String> {
        let list: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).collect();
        let named = language.map(c);
        let n = c_int::try_from(sound.len()).map_err(|_| "too much sound at once".to_owned())?;
        // SAFETY: as in `open`; `list`, `named` and `sound` outlive the call,
        // and the text is copied before the session is used again.
        unsafe {
            let mut p = std::mem::MaybeUninit::<RunParams>::zeroed();
            let fill: unsafe extern "C" fn(*mut RunParams) = *self
                .lib
                .get(b"transcribe_run_params_init\0")
                .map_err(said)?;
            fill(p.as_mut_ptr());
            let mut p = p.assume_init();
            if self.words && !list.is_empty() {
                p.vocabulary = list.as_ptr();
                p.n_vocabulary = i32::try_from(list.len()).unwrap_or(0);
            }
            p.language = named.as_ref().map_or(null(), |l| l.as_ptr());
            let run: unsafe extern "C" fn(Session, *const f32, c_int, *const RunParams) -> c_int =
                *self.lib.get(b"transcribe_run\0").map_err(said)?;
            let mut status = run(self.session, sound.as_ptr(), n, &raw const p);
            if status == UNSUPPORTED_LANGUAGE && !p.language.is_null() {
                p.language = null();
                status = run(self.session, sound.as_ptr(), n, &raw const p);
            }
            if status != 0 {
                return Err(told(&self.lib, status));
            }
            let text: unsafe extern "C" fn(Session) -> *const c_char =
                *self.lib.get(b"transcribe_full_text\0").map_err(said)?;
            let t = text(self.session);
            Ok(if t.is_null() {
                String::new()
            } else {
                CStr::from_ptr(t).to_string_lossy().trim().to_owned()
            })
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the session came from `transcribe_open` and is closed once.
        unsafe {
            if let Ok(close) = self
                .lib
                .get::<unsafe extern "C" fn(Session)>(b"transcribe_close\0")
            {
                close(self.session);
            }
        }
    }
}

#[allow(clippy::needless_pass_by_value)]
fn said(e: libloading::Error) -> String {
    format!("the speech engine is not complete: {e}")
}

/// What the library calls a status.
unsafe fn told(lib: &Library, status: c_int) -> String {
    // SAFETY: takes a number and gives a text that is never freed.
    unsafe {
        lib.get::<unsafe extern "C" fn(c_int) -> *const c_char>(b"transcribe_status_string\0")
            .ok()
            .map(|f| f(status))
            .filter(|t| !t.is_null())
            .map_or_else(
                || format!("status {status}"),
                |t| CStr::from_ptr(t).to_string_lossy().into_owned(),
            )
    }
}

/// Warnings and errors go to the log of the helper; what was said never does.
unsafe extern "C" fn log(level: c_int, text: *const c_char, _: *mut c_void) {
    if !matches!(level, 2 | 3) || text.is_null() {
        return;
    }
    // SAFETY: a text that ends in a zero, for the time of the call.
    eprint!("{}", unsafe { CStr::from_ptr(text) }.to_string_lossy());
}
