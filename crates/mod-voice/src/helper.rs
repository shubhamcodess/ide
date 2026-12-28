//! The helper process: holds the model, hears sound and answers with words.
//! It is this same program, started with `voice-helper <engine> <model>`.
//!
//! On its input come messages: a letter, a length (4 bytes, little-endian)
//! and that many bytes. `b` begins ([`Begin`] as JSON), `a` is more sound
//! (16 bit, 16 kHz, one channel), `e` ends. Each is answered by one line of
//! JSON ([`Heard`]). It goes when its input is closed.

use std::ffi::CString;
use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::sound::Ear;

/// The word this program is started with to be the helper.
pub const WORD: &str = "voice-helper";
const MOST: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begin {
    pub language: Option<String>,
    /// Names the model may meet, the likely ones first.
    pub words: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    /// What will not change any more.
    pub done: String,
    /// What may still change while one speaks on.
    pub now: String,
    /// How long nobody has spoken, once somebody did.
    pub quiet_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Does the helper's work when this program was started for it.
#[must_use]
pub fn asked() -> Option<ExitCode> {
    let mut it = std::env::args_os().skip(1);
    if it.next()? != WORD {
        return None;
    }
    let (Some(dir), Some(model)) = (it.next(), it.next()) else {
        eprintln!("{WORD} needs the folder of the engine and a model");
        return Some(ExitCode::from(2));
    };
    let r = serve(
        Path::new(&dir),
        Path::new(&model),
        &mut BufReader::new(std::io::stdin().lock()),
        &mut std::io::stdout().lock(),
    );
    Some(match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    })
}

/// One message; none at the end of the input.
fn message(from: &mut impl Read) -> Result<Option<(u8, Vec<u8>)>, String> {
    let mut head = [0u8; 5];
    match from.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let [kind, len @ ..] = head;
    let len = u32::from_le_bytes(len) as usize;
    if len > MOST {
        return Err("a message is too long".to_owned());
    }
    let mut body = vec![0u8; len];
    from.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(Some((kind, body)))
}

/// A message as it goes to the helper.
#[must_use]
pub fn packed(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(kind);
    out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn answer(to: &mut impl Write, h: &Heard) -> Result<(), String> {
    let line = serde_json::to_string(h).map_err(|e| e.to_string())?;
    writeln!(to, "{line}")
        .and_then(|()| to.flush())
        .map_err(|e| e.to_string())
}

fn serve(
    dir: &Path,
    model: &Path,
    from: &mut impl Read,
    to: &mut impl Write,
) -> Result<(), String> {
    let mut engine = match Engine::open(dir, model) {
        Ok(e) => e,
        Err(error) => {
            // Said to the one who asks first, not only to the log.
            answer(
                to,
                &Heard {
                    error: Some(error.clone()),
                    ..Heard::default()
                },
            )?;
            return Err(error);
        }
    };
    let mut begin = Begin::default();
    let mut words: Vec<CString> = Vec::new();
    let mut ear = Ear::default();
    while let Some((kind, body)) = message(from)? {
        let mut hear = |sound: &[f32]| engine.hear(sound, begin.language.as_deref(), &words);
        let r = match kind {
            b'b' => {
                begin = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
                words = begin
                    .words
                    .iter()
                    .filter_map(|w| CString::new(w.as_str()).ok())
                    .collect();
                ear = Ear::default();
                Ok(Heard::default())
            }
            b'a' => ear.more(&body, &mut hear),
            b'e' => ear.end(&mut hear),
            _ => return Err("an unknown message".to_owned()),
        };
        answer(
            to,
            &r.unwrap_or_else(|e| Heard {
                error: Some(e),
                ..Heard::default()
            }),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn messages_come_as_they_were_sent() {
        let mut all = packed(b'a', &[1, 2, 3]);
        all.extend(packed(b'e', &[]));
        let mut r = all.as_slice();
        assert_eq!(message(&mut r).unwrap(), Some((b'a', vec![1, 2, 3])));
        assert_eq!(message(&mut r).unwrap(), Some((b'e', vec![])));
        assert_eq!(message(&mut r).unwrap(), None);
        let mut long: &[u8] = &[b'a', 255, 255, 255, 255];
        assert!(message(&mut long).is_err());
    }
}
