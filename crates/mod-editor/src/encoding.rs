//! How a file's characters are kept as bytes (ADR-0054).
//!
//! Text is UTF-8 everywhere in the program; a file is read from and written
//! back in its own encoding. That is what its byte order mark says, else UTF-8
//! when it is valid, else what the person chose for it, else Western: every
//! byte has a character there, so such a file is saved as it was. A choice is
//! kept for the file, also over restarts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use encoding_rs::Encoding as Table;

pub(crate) const LATIN1: &str = "ISO-8859-1";
const WESTERN: &str = "windows-1252";

/// An encoding by name, and whether the file starts with a byte order mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Encoding {
    pub(crate) name: &'static str,
    pub(crate) bom: bool,
}

impl Default for Encoding {
    fn default() -> Self {
        Self {
            name: "UTF-8",
            bom: false,
        }
    }
}

/// A file's text and how it was read.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub(crate) text: String,
    pub(crate) encoding: Encoding,
    /// Some bytes have no character in this encoding: saving would lose them.
    pub(crate) broken: bool,
}

/// An encoding by its name: any name the web knows, and `UTF-8 BOM`.
pub(crate) fn named(name: &str) -> Option<Encoding> {
    let plain = |name| Encoding { name, bom: false };
    match name.to_ascii_lowercase().as_str() {
        "utf-8 bom" => Some(Encoding {
            name: "UTF-8",
            bom: true,
        }),
        "utf-16le" => Some(Encoding {
            name: "UTF-16LE",
            bom: true,
        }),
        "utf-16be" => Some(Encoding {
            name: "UTF-16BE",
            bom: true,
        }),
        // The web reads this name as windows-1252; Java and editors do not.
        "iso-8859-1" => Some(plain(LATIN1)),
        _ => Table::for_label(name.as_bytes())
            .filter(|t| *t != encoding_rs::REPLACEMENT)
            .map(|t| plain(t.name())),
    }
}

/// What the first bytes say.
fn mark(bytes: &[u8]) -> Option<(Encoding, usize)> {
    Table::for_bom(bytes).map(|(t, n)| {
        (
            Encoding {
                name: t.name(),
                bom: true,
            },
            n,
        )
    })
}

/// Whether these bytes are no text in any encoding known for them.
pub(crate) fn binary(bytes: &[u8], chosen: Option<&Encoding>) -> bool {
    let wide = |e: &Encoding| e.name.starts_with("UTF-16");
    bytes.iter().take(8000).any(|b| *b == 0)
        && !mark(bytes).is_some_and(|(e, _)| wide(&e))
        && !chosen.is_some_and(wide)
}

/// Reads `bytes` by their mark, as UTF-8, as `chosen`, or as Western.
pub(crate) fn decode(bytes: &[u8], chosen: Option<&Encoding>) -> Decoded {
    let (encoding, body) = match (mark(bytes), chosen) {
        (Some((e, n)), _) => (e, bytes.get(n..).unwrap_or_default()),
        (None, Some(c)) => (
            Encoding {
                name: c.name,
                bom: false,
            },
            bytes,
        ),
        (None, None) => {
            if let Ok(t) = std::str::from_utf8(bytes) {
                return Decoded {
                    text: t.to_owned(),
                    encoding: Encoding::default(),
                    broken: false,
                };
            }
            // 0x80..0x9f are letters and quotes in windows-1252, nothing in ISO-8859-1.
            let name = if bytes.iter().any(|b| (0x80..0xa0).contains(b)) {
                WESTERN
            } else {
                LATIN1
            };
            (Encoding { name, bom: false }, bytes)
        }
    };
    let (text, broken) = if encoding.name == LATIN1 {
        (body.iter().map(|b| char::from(*b)).collect(), false)
    } else {
        let table = Table::for_label(encoding.name.as_bytes()).unwrap_or(encoding_rs::UTF_8);
        let (t, broken) = table.decode_without_bom_handling(body);
        (t.into_owned(), broken)
    };
    Decoded {
        text,
        encoding,
        broken,
    }
}

/// The text as bytes, or the first character the encoding does not have.
pub(crate) fn encode(text: &str, e: &Encoding) -> Result<Vec<u8>, char> {
    Ok(match e.name {
        "UTF-8" => {
            let mut out = if e.bom {
                b"\xef\xbb\xbf".to_vec()
            } else {
                Vec::new()
            };
            out.extend_from_slice(text.as_bytes());
            out
        }
        "UTF-16LE" | "UTF-16BE" => {
            let little = e.name == "UTF-16LE";
            let mark = e.bom.then_some(0xfeff_u16);
            mark.into_iter()
                .chain(text.encode_utf16())
                .flat_map(|u| {
                    if little {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    }
                })
                .collect()
        }
        LATIN1 => text
            .chars()
            .map(|c| u8::try_from(u32::from(c)).map_err(|_| c))
            .collect::<Result<_, _>>()?,
        name => {
            let table = Table::for_label(name.as_bytes()).unwrap_or(encoding_rs::UTF_8);
            let (out, _, missing) = table.encode(text);
            if missing {
                let lost = |c: &char| table.encode(c.encode_utf8(&mut [0; 4])).2;
                return Err(text.chars().find(lost).unwrap_or('?'));
            }
            out.into_owned()
        }
    })
}

/// What people chose, by whole path.
#[derive(Debug, Default)]
struct Chosen {
    kept_in: Option<PathBuf>,
    files: BTreeMap<String, String>,
}

static CHOSEN: Mutex<Option<Chosen>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Chosen) -> T) -> T {
    let mut c = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner);
    f(c.get_or_insert_with(Chosen::default))
}

/// Reads the choices of earlier runs, and keeps later ones in `file`.
pub(crate) fn remember_in(file: PathBuf) {
    let old: BTreeMap<String, String> = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    with(|c| {
        c.files.extend(old);
        c.kept_in = Some(file);
    });
}

pub(crate) fn chosen(full: &Path) -> Option<Encoding> {
    with(|c| {
        c.files
            .get(full.to_string_lossy().as_ref())
            .and_then(|n| named(n))
    })
}

/// Sets or, with `None`, forgets the encoding a file is read with.
pub(crate) fn choose(full: &Path, name: Option<&str>) {
    with(|c| {
        let key = full.to_string_lossy().into_owned();
        let changed = match name {
            Some(n) => c.files.insert(key, n.to_owned()).as_deref() != Some(n),
            None => c.files.remove(&key).is_some(),
        };
        if changed
            && let Some(file) = &c.kept_in
            && let Ok(b) = serde_json::to_vec(&c.files)
            && let Err(e) = crate::files::atomic_write(file, &b)
        {
            tracing::warn!("the chosen encodings were not kept: {e}");
        }
    });
}

/// The choice goes with a file, or with the files of a folder.
pub(crate) fn moved(from: &Path, to: &Path) {
    let hits: Vec<(PathBuf, String)> = with(|c| {
        c.files
            .iter()
            .filter(|(k, _)| Path::new(k).starts_with(from))
            .map(|(k, v)| (PathBuf::from(k), v.clone()))
            .collect()
    });
    for (old, name) in hits {
        let rest = old.strip_prefix(from).unwrap_or(Path::new(""));
        let new = if rest.as_os_str().is_empty() {
            to.to_owned()
        } else {
            to.join(rest)
        };
        choose(&new, Some(&name));
        choose(&old, None);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_encoding_gives_its_bytes_back() {
        for (name, text) in [
            ("UTF-8", "añ€😀\r\n"),
            ("UTF-8 BOM", "añ€😀"),
            ("UTF-16LE", "añ€😀"),
            ("UTF-16BE", "añ€😀"),
            ("ISO-8859-1", "añ"),
            ("windows-1252", "añ€"),
            ("ISO-8859-15", "añ€"),
            ("windows-1251", "Привет"),
            ("Shift_JIS", "日本"),
            ("GB18030", "中文😀"),
            ("EUC-KR", "한국"),
        ] {
            let e = named(name).unwrap();
            let bytes = encode(text, &e).unwrap();
            let d = decode(&bytes, Some(&e));
            assert_eq!(
                (d.text.as_str(), d.broken, &d.encoding),
                (text, false, &e),
                "{name}"
            );
        }
        assert_eq!(encode("a€", &named("ISO-8859-1").unwrap()), Err('€'));
        assert_eq!(encode("a日", &named("windows-1252").unwrap()), Err('日'));
        assert_eq!(named("nonsense"), None);
    }

    #[test]
    fn it_is_found_without_a_choice() {
        let name = |b: &[u8]| decode(b, None).encoding.name;
        assert_eq!(name(b"plain"), "UTF-8");
        assert_eq!(name("é".as_bytes()), "UTF-8");
        assert_eq!(name(b"caf\xe9"), LATIN1);
        assert_eq!(name(b"\x80 5"), WESTERN);
        assert_eq!(decode(b"\x80 5", None).text, "€ 5");
        assert_eq!(decode(b"\xff\xfea\0", None).text, "a");
        assert!(!binary(b"\xff\xfea\0", None) && binary(b"a\0", None));
        // All 256 bytes come back, whatever was guessed.
        let all: Vec<u8> = (0..=255).collect();
        let d = decode(&all, None);
        assert_eq!(encode(&d.text, &d.encoding).unwrap(), all);
        assert!(decode(b"\xff", named("UTF-8").as_ref()).broken);
    }
}
