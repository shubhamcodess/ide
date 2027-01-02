//! Taking notes out: the same files in a ZIP, with a password if one wants, or
//! a text to paste into another assistant.

use std::io::{Read as _, Write as _};
use std::num::NonZeroU32;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::pbkdf2;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::book::{Book, own_dir, put_own};
use crate::note::{Note, Scope, today};
use crate::{R, fail};

/// What a file with a password begins with.
const LOCKED: &[u8] = b"AGENT-NOTES-1\n";
const SALT: usize = 16;
const ROUNDS: u32 = 600_000;
/// Limits for what is read from a file of someone.
const MOST_FILES: usize = 20_000;
const MOST_LETTERS: u64 = 64 * 1024;
/// And of all notes of a file together.
const MOST_IN_ALL: usize = 64 * 1024 * 1024;

#[derive(Deserialize)]
pub(crate) struct Out {
    /// Those to take; without it all.
    #[serde(default)]
    ids: Option<Vec<String>>,
    /// `zip` or `text`.
    way: String,
    #[serde(default)]
    password: String,
    /// As a file of this computer, for the window to put where the person said.
    #[serde(default)]
    file: bool,
}

/// `cache` is where finished files wait to be moved.
pub(crate) fn out(b: &Book, p: &Out, cache: Option<&Path>) -> R<Value> {
    let mut all: Vec<&Note> = b
        .all()
        .filter(|n| p.ids.as_ref().is_none_or(|i| i.contains(&n.id)))
        .collect();
    if all.is_empty() {
        return Err(fail("there are no notes to take out"));
    }
    if p.way == "text" {
        let before = all.len();
        // It is for an assistant somewhere else.
        all.retain(|n| !n.local);
        return Ok(json!({ "text": as_text(&all), "left": before - all.len() }));
    }
    let zip = pack(&all).map_err(|e| fail(format!("the file could not be made: {e}")))?;
    let (name, bytes) = if p.password.is_empty() {
        (format!("notes-{}.zip", today()), zip)
    } else {
        (format!("notes-{}.locked", today()), lock(zip, &p.password)?)
    };
    if let Some(cache) = cache.filter(|_| p.file) {
        let dir = cache.join("notes-out");
        // One that was not taken is not left lying about.
        let _ = std::fs::remove_dir_all(&dir);
        own_dir(&dir)?;
        let at = dir.join(&name);
        put_own(&at, &bytes)?;
        return Ok(json!({ "name": name, "path": at, "notes": all.len() }));
    }
    Ok(json!({ "name": name, "data": BASE64.encode(bytes), "notes": all.len() }))
}

/// Headings say where notes count, one line is one note.
fn as_text(all: &[&Note]) -> String {
    let mut all = all.to_vec();
    all.sort_by_key(|n| {
        (
            std::cmp::Reverse(n.scope),
            &n.organisation,
            &n.project,
            n.kind,
        )
    });
    let mut out = String::from("# Notes about how I work and about my projects\n");
    let mut under = String::new();
    for n in all {
        let head = match n.scope {
            Scope::Everywhere => "Everywhere".to_owned(),
            Scope::Organisation => format!("Organisation: {}", n.organisation),
            Scope::Project => format!("Project: {}", n.project),
        };
        if head != under {
            out.push_str(&format!("\n## {head}\n\n"));
            under = head;
        }
        let words = n.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let files = if n.files.is_empty() {
            String::new()
        } else {
            format!("; {}", n.files.join(", "))
        };
        out.push_str(&format!(
            "- ({}{files}) {words}\n",
            json!(n.kind).as_str().unwrap_or_default()
        ));
    }
    out
}

fn pack(all: &[&Note]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for n in all {
        z.start_file(
            format!("notes/{}.md", n.id),
            zip::write::SimpleFileOptions::default(),
        )?;
        z.write_all(n.whole().as_bytes())?;
    }
    Ok(z.finish()?.into_inner())
}

/// The files of a ZIP that may be notes, by name.
pub(crate) fn unpack(bytes: &[u8]) -> R<Vec<(String, String)>> {
    let bad = |e: String| fail(format!("this file cannot be read: {e}"));
    let mut z =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let mut out = Vec::new();
    let mut in_all = 0;
    for i in 0..z.len().min(MOST_FILES) {
        let f = z.by_index(i).map_err(|e| bad(e.to_string()))?;
        let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
        if f.is_dir() || !name.ends_with(".md") {
            continue;
        }
        let mut text = String::new();
        if f.take(MOST_LETTERS).read_to_string(&mut text).is_ok() {
            in_all += text.len();
            if in_all > MOST_IN_ALL {
                return Err(bad("it is too large to be notes".to_owned()));
            }
            out.push((name, text));
        }
    }
    Ok(out)
}

fn key(password: &str, salt: &[u8]) -> R<LessSafeKey> {
    let mut k = [0_u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(ROUNDS).unwrap_or(NonZeroU32::MIN),
        salt,
        password.as_bytes(),
        &mut k,
    );
    UnboundKey::new(&AES_256_GCM, &k)
        .map(LessSafeKey::new)
        .map_err(|_| fail("the password could not be used"))
}

fn lock(mut bytes: Vec<u8>, password: &str) -> R<Vec<u8>> {
    let mut by_chance = [0_u8; SALT + NONCE_LEN];
    getrandom::fill(&mut by_chance).map_err(|e| fail(e.to_string()))?;
    let (salt, nonce) = by_chance.split_at(SALT);
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| fail("no nonce"))?;
    key(password, salt)?
        .seal_in_place_append_tag(nonce, Aad::from(LOCKED), &mut bytes)
        .map_err(|_| fail("the file could not be locked"))?;
    Ok([LOCKED, &by_chance, &bytes].concat())
}

/// Whether a file wants a password.
pub(crate) fn is_locked(bytes: &[u8]) -> bool {
    bytes.starts_with(LOCKED)
}
pub(crate) fn unlock(bytes: &[u8], password: &str) -> R<Vec<u8>> {
    let wrong = || fail("the password is wrong, or the file is damaged");
    let rest = bytes.strip_prefix(LOCKED).ok_or_else(wrong)?;
    let (salt, rest) = rest.split_at_checked(SALT).ok_or_else(wrong)?;
    let (nonce, rest) = rest.split_at_checked(NONCE_LEN).ok_or_else(wrong)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| wrong())?;
    let mut rest = rest.to_vec();
    Ok(key(password, salt)?
        .open_in_place(nonce, Aad::from(LOCKED), &mut rest)
        .map_err(|_| wrong())?
        .to_vec())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_locked_file_opens_with_its_password_only() {
        let n = Note {
            id: "a".into(),
            text: "Use AssertJ".into(),
            ..Note::default()
        };
        let zip = pack(&[&n]).unwrap();
        assert_eq!(
            unpack(&zip).unwrap(),
            [("notes/a.md".to_owned(), n.whole())]
        );
        let made_up = ["correct", "horse"].join(" ");
        let locked = lock(zip.clone(), &made_up).unwrap();
        assert!(is_locked(&locked) && !is_locked(&zip));
        assert!(
            !locked
                .windows(7)
                .any(|w| w == b"AssertJ" || w == b"notes/a")
        );
        assert_eq!(unlock(&locked, &made_up).unwrap(), zip);
        assert!(unlock(&locked, "another").is_err());
        let mut broken = locked.clone();
        broken[60] ^= 1;
        assert!(unlock(&broken, &made_up).is_err() && unlock(&locked[..20], &made_up).is_err());
    }
}
