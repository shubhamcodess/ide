//! Newer versions of the app (northstar §17.7, ADR-0146): looked for, got and
//! put in its place by Tauri's updater. The page only asks; where versions come
//! from, whose signature counts and what the organisation allows are read here,
//! so that nothing in the page can change them.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use core_settings::{Paths, Settings};
use semver::Version;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State, Url};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::{RESTARTING, STOP_TIMEOUT, daemon_lives};

const LOOK_TIMEOUT: Duration = Duration::from_secs(30);
const GET_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// A version that was got and checked, until it is put in place.
#[derive(Default)]
pub struct Got(Mutex<Option<(Update, Vec<u8>)>>);

/// Where versions come from and whose signature counts: part of the program.
#[derive(Debug, Default, PartialEq)]
struct Source {
    address: String,
    /// The key in use, and a spare one for the day it has to change.
    keys: Vec<String>,
    page: String,
}

impl Source {
    fn of(conf: Option<&Value>) -> Self {
        let text = |k: &str| {
            conf.and_then(|c| c.get(k))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            address: text("address"),
            keys: [text("pubkey"), text("spare")]
                .into_iter()
                .filter(|k| !k.is_empty())
                .collect(),
            page: text("page"),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Mode {
    Auto,
    Asked,
    Off,
}

/// What the person or the organisation set (`updates.*`).
#[derive(Debug, PartialEq)]
struct Wish {
    mode: Mode,
    beta: bool,
    /// Nothing newer than this.
    hold: Option<Version>,
    /// Another place than ours, such as a server of the company.
    address: Option<String>,
}

impl Wish {
    fn of(s: &Settings) -> Result<Self, String> {
        let text = |k: &str| {
            s.get(k)
                .and_then(|v| v.as_str().map(|t| t.trim().to_owned()))
                .filter(|t| !t.is_empty())
        };
        let hold = text("updates.hold")
            .map(|v| {
                Version::parse(v.trim_start_matches('v'))
                    .map_err(|_| format!("The setting for the newest version allowed, “{v}”, is not a version like 1.2.0."))
            })
            .transpose()?;
        Ok(Self {
            mode: match text("updates.mode").as_deref() {
                Some("off") => Mode::Off,
                Some("asked") => Mode::Asked,
                _ => Mode::Auto,
            },
            beta: text("updates.channel").as_deref() == Some("beta"),
            hold,
            address: text("updates.address"),
        })
    }
    fn read() -> Result<Self, String> {
        let paths = Paths::resolve().map_err(|e| e.to_string())?;
        let s = Settings::load(&paths.settings, json!({})).map_err(|e| e.to_string())?;
        Self::of(&s)
    }
}

/// The list of one channel at an address: `stable.json` or `beta.json`.
fn list_at(address: &str, beta: bool) -> Result<Url, String> {
    let name = if beta { "beta.json" } else { "stable.json" };
    Url::parse(&format!("{}/{name}", address.trim_end_matches('/')))
        .map_err(|_| format!("“{address}” is not an address updates can come from."))
}

/// The number of the key a signature or a public key belongs to, as minisign writes it.
fn key_id(text: &str) -> Option<[u8; 8]> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let whole = String::from_utf8(b64.decode(text.trim()).ok()?).ok()?;
    let line = whole.lines().nth(1)?;
    b64.decode(line.trim()).ok()?.get(2..10)?.try_into().ok()
}

/// Of our keys the one that signed; the first where that cannot be told, so that
/// the check itself says no.
fn key_for<'a>(keys: &'a [String], signature: &str) -> Option<&'a String> {
    let id = key_id(signature);
    keys.iter()
        .find(|k| id.is_some() && key_id(k) == id)
        .or_else(|| keys.first())
}

/// Why this copy of the app cannot replace itself, if so.
fn stuck(exe: &Path, appimage: bool) -> Option<&'static str> {
    let at = exe.to_string_lossy();
    if cfg!(target_os = "macos") {
        if !at.contains(".app/Contents/MacOS") {
            return Some("This copy was built on this computer and is not updated by itself.");
        }
        if at.contains("/AppTranslocation/") || at.starts_with("/Volumes/") {
            return Some(
                "Move the app to the Applications folder and open it from there. Then it can update itself.",
            );
        }
    }
    if cfg!(target_os = "linux") && !appimage {
        return Some(
            "This copy is not updated by itself. Install the new version the way this one was installed.",
        );
    }
    if cfg!(windows) && !exe.with_file_name("uninstall.exe").exists() {
        return Some("This copy was not installed and is not updated by itself.");
    }
    None
}

fn here() -> Option<&'static str> {
    std::env::current_exe().map_or(Some("The app cannot tell where it is installed."), |exe| {
        stuck(&exe, std::env::var_os("APPIMAGE").is_some())
    })
}

/// An error in words that say what to do.
fn say(e: &Error) -> String {
    match e {
        Error::Minisign(_) | Error::MissingSignedVersion => {
            "The new version is not signed by us, so it was not installed.".to_owned()
        }
        Error::InsecureTransportProtocol => {
            "The address for updates must begin with https.".to_owned()
        }
        Error::ReleaseNotFound | Error::Serialization(_) | Error::Semver(_) => {
            "There is no list of versions at the address for updates.".to_owned()
        }
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => {
            "The new version is not there yet for this kind of computer.".to_owned()
        }
        Error::Reqwest(e) if e.is_timeout() => {
            "The server for updates did not answer in time. Try again later.".to_owned()
        }
        Error::Reqwest(_) | Error::Network(_) => {
            "The server for updates cannot be reached, or the download was cut off. This version stays as it is.".to_owned()
        }
        Error::AuthenticationFailed => {
            "The system did not allow the app to be replaced. This version stays as it is.".to_owned()
        }
        Error::PreviousAppNotRestored(at) => format!(
            "The new version could not be put in place. The one before is kept at {}.",
            at.display()
        ),
        other if other.to_string().contains("signed for") => {
            "The new version is not the one it says it is, so it was not installed.".to_owned()
        }
        other => format!("The update did not work: {other}. This version stays as it is."),
    }
}

async fn ask(app: &AppHandle, source: &Source, wish: &Wish) -> Result<Option<Update>, String> {
    let list = list_at(
        wish.address.as_deref().unwrap_or(&source.address),
        wish.beta,
    )?;
    let look = async |key: &str| {
        app.updater_builder()
            .pubkey(key)
            .endpoints(vec![list.clone()])
            .and_then(|b| b.timeout(LOOK_TIMEOUT).build())
            .map_err(|e| say(&e))?
            .check()
            .await
            .map_err(|e| say(&e))
    };
    let first = source.keys.first().ok_or("No key is set for updates.")?;
    let Some(found) = look(first).await? else {
        return Ok(None);
    };
    match key_for(&source.keys, &found.signature) {
        Some(key) if key != first => look(key).await,
        _ => Ok(Some(found)),
    }
}

/// The size of the file that would be got, as the list tells it.
fn size_of(list: &Value, url: &str) -> Option<u64> {
    list.get("platforms")?
        .as_object()?
        .values()
        .find(|p| p.get("url").and_then(Value::as_str) == Some(url))?
        .get("size")?
        .as_u64()
}

fn source(app: &AppHandle) -> Source {
    Source::of(app.config().plugins.0.get("updater"))
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Look {
    /// The person or the organisation does not want it.
    Off,
    /// Only when asked, and nobody did.
    Quiet,
    /// This copy knows no place for updates.
    Unset,
    Current,
    /// There is a newer one than may be installed.
    Held {
        version: String,
    },
    New {
        version: String,
        notes: String,
        size: Option<u64>,
        /// Why it cannot be installed by the app, and where to get it then.
        stuck: Option<&'static str>,
        page: String,
    },
}

/// Looks for a newer version; `asked` is a person's click.
#[tauri::command]
pub async fn update_look(app: AppHandle, asked: bool) -> Result<Look, String> {
    let (source, wish) = (source(&app), Wish::read()?);
    if wish.mode == Mode::Off {
        return Ok(Look::Off);
    }
    if wish.mode == Mode::Asked && !asked {
        return Ok(Look::Quiet);
    }
    if source.keys.is_empty() || (source.address.is_empty() && wish.address.is_none()) {
        return Ok(Look::Unset);
    }
    let Some(found) = ask(&app, &source, &wish).await? else {
        return Ok(Look::Current);
    };
    if too_new(&found.version, wish.hold.as_ref()) {
        return Ok(Look::Held {
            version: found.version,
        });
    }
    Ok(Look::New {
        size: size_of(&found.raw_json, found.download_url.as_str()),
        version: found.version,
        notes: found.body.unwrap_or_default(),
        stuck: here(),
        page: source.page,
    })
}

fn too_new(version: &str, hold: Option<&Version>) -> bool {
    hold.is_some_and(|h| Version::parse(version).map_or(true, |v| v > *h))
}

/// Gets the version the person was shown and checks its signature; work goes on
/// meanwhile. Progress is told as `update-progress`.
#[tauri::command]
pub async fn update_get(
    app: AppHandle,
    got: State<'_, Got>,
    version: String,
) -> Result<(), String> {
    if let Some(why) = here() {
        return Err(why.to_owned());
    }
    let (source, wish) = (source(&app), Wish::read()?);
    if wish.mode == Mode::Off {
        return Err("Updates are switched off.".to_owned());
    }
    let mut found = ask(&app, &source, &wish)
        .await?
        .filter(|u| u.version == version && !too_new(&u.version, wish.hold.as_ref()))
        .ok_or("This version is no longer offered. Look again.")?;
    found.timeout = Some(GET_TIMEOUT);
    let (mut have, mut told) = (0_u64, Instant::now());
    let bytes = found
        .download(
            |part, all| {
                have += part as u64;
                if told.elapsed() > Duration::from_millis(100) {
                    told = Instant::now();
                    let _ = app.emit("update-progress", json!({ "got": have, "all": all }));
                }
            },
            || {},
        )
        .await
        .map_err(|e| say(&e))?;
    *got.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((found, bytes));
    Ok(())
}

/// Puts the version in place once the daemon has ended, which the page asks of
/// it (`kernel.stop`) after calling this, and starts the app anew. What goes
/// wrong is told as `update-failed`; the page then brings the daemon back.
#[tauri::command]
pub fn update_put(app: AppHandle, got: State<'_, Got>) -> Result<(), String> {
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    let (found, bytes) = got
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or("The new version has to be downloaded first.")?;
    if RESTARTING.swap(true, Ordering::SeqCst) {
        return Err("The app is already starting anew.".to_owned());
    }
    std::thread::spawn(move || {
        let asked = Instant::now();
        while daemon_lives(&paths) && asked.elapsed() < STOP_TIMEOUT {
            std::thread::sleep(Duration::from_millis(50));
        }
        let done = if daemon_lives(&paths) {
            Err("Something that runs did not end. Stop it and try again.".to_owned())
        } else {
            found.install(&bytes).map_err(|e| say(&e))
        };
        match done {
            Ok(()) => app.request_restart(),
            Err(why) => {
                // It can be tried again without getting it again.
                *app.state::<Got>()
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some((found, bytes));
                RESTARTING.store(false, Ordering::SeqCst);
                let _ = app.emit("update-failed", why);
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn settings(user: &str, policy: &str) -> (tempfile::TempDir, Settings) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(core_settings::USER_FILE), user).unwrap();
        std::fs::write(dir.path().join(core_settings::POLICY_FILE), policy).unwrap();
        let s = Settings::load(dir.path(), json!({})).unwrap();
        (dir, s)
    }

    /// A key or signature in the way minisign and Tauri write them.
    fn minisign(id: u8) -> String {
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut raw = b"Ed".to_vec();
        raw.extend([id; 8]);
        raw.extend([0; 32]);
        b64.encode(format!("untrusted comment: x\n{}\n", b64.encode(raw)))
    }

    #[test]
    fn what_the_organisation_locks_counts() {
        let (_d, s) = settings("", "");
        let w = Wish::of(&s).unwrap();
        assert_eq!((w.mode, w.beta, w.hold), (Mode::Auto, false, None));
        let (_d, s) = settings(
            "[updates]\nmode = \"auto\"\nhold = \"9.0.0\"\nchannel = \"beta\"\n",
            "locked = [\"updates.mode\", \"updates.hold\"]\n[settings.updates]\nmode = \"off\"\nhold = \"1.2.0\"\n",
        );
        let w = Wish::of(&s).unwrap();
        assert_eq!(w.mode, Mode::Off);
        assert!(w.beta);
        assert_eq!(w.hold, Some(Version::new(1, 2, 0)));
        let (_d, s) = settings("[updates]\nhold = \"new\"\n", "");
        assert!(Wish::of(&s).unwrap_err().contains("1.2.0"));
    }

    #[test]
    fn nothing_newer_than_what_is_held() {
        let hold = Version::new(1, 2, 0);
        assert!(!too_new("1.2.0", Some(&hold)));
        assert!(!too_new("1.2.0-beta.1", Some(&hold)));
        assert!(too_new("1.2.1", Some(&hold)));
        assert!(too_new("odd", Some(&hold)));
        assert!(!too_new("7.0.0", None));
    }

    #[test]
    fn each_channel_has_its_list() {
        assert_eq!(
            list_at("https://x.test/app/", false).unwrap().as_str(),
            "https://x.test/app/stable.json"
        );
        assert!(
            list_at("https://x.test", true)
                .unwrap()
                .as_str()
                .ends_with("/beta.json")
        );
        assert!(list_at("nowhere", false).is_err());
    }

    #[test]
    fn the_spare_key_is_found_by_its_number() {
        let keys = vec![minisign(1), minisign(2)];
        assert_eq!(key_for(&keys, &minisign(2)), keys.get(1));
        assert_eq!(key_for(&keys, &minisign(3)), keys.first());
        assert_eq!(key_for(&keys, "broken"), keys.first());
    }

    #[test]
    fn the_program_says_where_from_and_who_signs() {
        let s = Source::of(Some(
            &json!({ "address": "https://x.test", "pubkey": "a", "spare": "" }),
        ));
        assert_eq!(s.keys, ["a"]);
        assert_eq!(Source::of(None), Source::default());
        let list = json!({ "platforms": { "a": { "url": "u", "size": 7 } } });
        assert_eq!(size_of(&list, "u"), Some(7));
        assert_eq!(size_of(&list, "v"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_copy_that_cannot_replace_itself_says_so() {
        let at = |p: &str| stuck(Path::new(p), false);
        assert!(at("/Applications/X.app/Contents/MacOS/shell").is_none());
        assert!(
            at("/Volumes/X/X.app/Contents/MacOS/shell")
                .unwrap()
                .contains("Applications")
        );
        assert!(
            at("/private/var/folders/a/T/AppTranslocation/B/d/X.app/Contents/MacOS/shell")
                .unwrap()
                .contains("Applications")
        );
        assert!(at("/code/target/release/shell").unwrap().contains("built"));
    }
}
