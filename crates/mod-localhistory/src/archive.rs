//! A stretch of history as one file, to take to another computer: a tar with
//! a manifest and each content once, compressed.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::MAX_FILE;
use crate::store::{S, Seen, Store};

const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST: u64 = 256 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    /// From the folder that was exported.
    path: String,
    at: i64,
    cause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    what: Option<String>,
    /// SHA-256 of the content; none: the file was gone.
    #[serde(default)]
    content: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Mark {
    path: String,
    at: i64,
    name: String,
}
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: u32,
    versions: Vec<Entry>,
    #[serde(default)]
    labels: Vec<Mark>,
}

/// Files that are there to hold something secret.
fn secret(path: &str, text: Option<&[u8]>) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ends = [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".truststore",
        ".kdbx",
        ".ppk",
    ];
    name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || matches!(
            name.as_str(),
            ".netrc" | ".npmrc" | ".pgpass" | "credentials"
        )
        || ends.iter().any(|e| name.ends_with(e))
        || text.is_some_and(|t| {
            t.windows(16).any(|w| w == b"PRIVATE KEY-----")
                || t.windows(4).any(|w| matches!(w, b"ghp_" | b"AKIA"))
        })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn add<W: std::io::Write>(tar: &mut tar::Builder<W>, name: &str, data: &[u8]) -> S<()> {
    let mut head = tar::Header::new_gnu();
    head.set_size(data.len() as u64);
    head.set_mode(0o600);
    tar.append_data(&mut head, name, data)
        .map_err(|x| x.to_string())
}

#[derive(Debug, Serialize)]
pub(crate) struct Exported {
    versions: usize,
    files: usize,
    /// Files that look like secrets and stayed here.
    left_out: Vec<String>,
}

pub(crate) fn export(
    store: &Store,
    folder: &str,
    to: &Path,
    since: i64,
    secrets: bool,
) -> S<Exported> {
    let io = |x: std::io::Error| format!("{}: {x}", to.display());
    let mut left = std::collections::BTreeSet::new();
    let mut contents = BTreeMap::new();
    let mut versions = Vec::new();
    let relative = |p: &str| {
        p.strip_prefix(folder)
            .map(|r| r.trim_start_matches('/'))
            .filter(|r| !r.is_empty())
            // One file: under its own name.
            .unwrap_or_else(|| p.rsplit('/').next().unwrap_or(p))
            .to_owned()
    };
    let part = to.with_extension("part");
    let done = (|| {
        let mut tar = tar::Builder::new(std::fs::File::create(&part).map_err(io)?);
        let all = store.all(folder, since)?;
        // One version that looks like a secret keeps the whole file here.
        if !secrets {
            for v in &all {
                if !left.contains(&v.path) && secret(&v.path, store.bytes(v.id)?.as_deref()) {
                    left.insert(v.path.clone());
                }
            }
        }
        for v in all {
            if left.contains(&v.path) {
                continue;
            }
            let content = match store.bytes(v.id)? {
                None => None,
                Some(bytes) => {
                    let hash = hex(&Sha256::digest(&bytes));
                    if contents.insert(hash.clone(), ()).is_none() {
                        let data = zstd::bulk::compress(&bytes, 3).map_err(|x| x.to_string())?;
                        add(&mut tar, &format!("contents/{hash}.zst"), &data)?;
                    }
                    Some(hash)
                }
            };
            versions.push(Entry {
                path: relative(&v.path),
                at: v.at,
                cause: v.cause,
                what: v.what,
                content,
            });
        }
        let labels = store
            .labels(folder)?
            .into_iter()
            .filter(|l| l.at >= since)
            .map(|l| Mark {
                path: l
                    .path
                    .strip_prefix(folder)
                    .map_or_else(String::new, |r| r.trim_start_matches('/').to_owned()),
                at: l.at,
                name: l.name,
            })
            .collect();
        let files: std::collections::BTreeSet<&str> =
            versions.iter().map(|v| v.path.as_str()).collect();
        let (n, files) = (versions.len(), files.len());
        let manifest = Manifest {
            format: FORMAT,
            versions,
            labels,
        };
        let text = serde_json::to_vec(&manifest).map_err(|x| x.to_string())?;
        add(&mut tar, MANIFEST, &text)?;
        tar.into_inner().and_then(|f| f.sync_all()).map_err(io)?;
        std::fs::rename(&part, to).map_err(io)?;
        Ok(Exported {
            versions: n,
            files,
            left_out: left.iter().map(|p| relative(p)).collect(),
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// Only what stays under the folder it goes to.
fn plain(path: &str) -> bool {
    path.split('/')
        .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['\\', ':', '\0']))
}

/// Takes an archive in, its files under `folder`; how many versions were new.
pub(crate) fn import(store: &mut Store, folder: &str, from: &Path) -> S<usize> {
    let io = |x: std::io::Error| format!("{}: {x}", from.display());
    let mut tar = tar::Archive::new(std::fs::File::open(from).map_err(io)?);
    let mut contents: HashMap<String, Vec<u8>> = HashMap::new();
    let mut manifest: Option<Manifest> = None;
    for entry in tar.entries().map_err(io)? {
        let mut entry = entry.map_err(io)?;
        let name = entry.path().map_err(io)?.to_string_lossy().into_owned();
        if name == MANIFEST {
            let mut text = Vec::new();
            entry
                .by_ref()
                .take(MAX_MANIFEST)
                .read_to_end(&mut text)
                .map_err(io)?;
            manifest = Some(
                serde_json::from_slice(&text).map_err(|x| format!("not a history archive: {x}"))?,
            );
        } else if let Some(hash) = name
            .strip_prefix("contents/")
            .and_then(|n| n.strip_suffix(".zst"))
        {
            // Kept compressed until it is needed.
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(MAX_FILE + 1024 * 1024)
                .read_to_end(&mut data)
                .map_err(io)?;
            contents.insert(hash.to_owned(), data);
        }
    }
    let manifest = manifest.ok_or("not a history archive: it has no manifest")?;
    if manifest.format != FORMAT {
        return Err(format!(
            "this archive is of format {}, which is not known here",
            manifest.format
        ));
    }
    let mut taken = 0;
    let mut batch = Vec::new();
    let mut held = 0;
    for v in manifest.versions {
        if !plain(&v.path) {
            return Err(format!("the archive names a file outside: {}", v.path));
        }
        let text = match &v.content {
            None => None,
            Some(hash) => {
                let data = contents.get(hash).ok_or("the archive is not complete")?;
                let cap = usize::try_from(MAX_FILE).unwrap_or(usize::MAX);
                let bytes = zstd::bulk::decompress(data, cap).map_err(|x| x.to_string())?;
                if hex(&Sha256::digest(&bytes)) != *hash {
                    return Err("the archive is damaged".to_owned());
                }
                held += bytes.len();
                Some(bytes)
            }
        };
        let seen = Seen {
            path: format!("{folder}/{}", v.path),
            text,
            cause: v.cause,
            action: None,
            what: v.what,
        };
        batch.push((seen, v.at));
        if held > 32 * 1024 * 1024 {
            taken += store.take_in(&batch, &[])?;
            batch.clear();
            held = 0;
        }
    }
    let labels: Vec<_> = manifest
        .labels
        .into_iter()
        .filter(|l| l.path.is_empty() || plain(&l.path))
        .map(|l| {
            let path = if l.path.is_empty() {
                folder.to_owned()
            } else {
                format!("{folder}/{}", l.path)
            };
            (path, l.at, l.name)
        })
        .collect();
    taken += store.take_in(&batch, &labels)?;
    Ok(taken)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn seen(path: &str, text: Option<&str>) -> Seen {
        Seen {
            path: path.into(),
            text: text.map(|t| t.as_bytes().to_vec()),
            cause: "saved".into(),
            ..Seen::default()
        }
    }

    #[test]
    fn goes_to_another_place_without_secrets_and_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Store::open(&dir.path().join("a.db")).unwrap();
        a.keep(
            &[
                seen("/w/x/A.java", Some("1")),
                seen("/w/x/.env", Some("P=1")),
            ],
            1,
        )
        .unwrap();
        a.keep(
            &[seen("/w/x/A.java", Some("2")), seen("/other", Some("o"))],
            2,
        )
        .unwrap();
        a.keep(
            &[seen("/w/x/k.txt", Some("-----BEGIN PRIVATE KEY-----"))],
            2,
        )
        .unwrap();
        a.keep(&[seen("/w/x/A.java", None)], 3).unwrap();
        a.label("/w/x", "good", 2).unwrap();
        let file = dir.path().join("h.tar");
        let done = export(&a, "/w/x", &file, 0, false).unwrap();
        assert_eq!((done.versions, done.files), (3, 1));
        assert_eq!(done.left_out, [".env", "k.txt"]);
        let mut b = Store::open(&dir.path().join("b.db")).unwrap();
        assert_eq!(import(&mut b, "/home/y", &file).unwrap(), 3);
        assert_eq!(import(&mut b, "/home/y", &file).unwrap(), 0);
        let v = b.of_file("/home/y/A.java", i64::MAX, 9).unwrap();
        assert_eq!(
            v.iter().map(|v| (v.at, v.gone)).collect::<Vec<_>>(),
            [(3, true), (2, false), (1, false)]
        );
        assert_eq!(b.bytes(v[1].id).unwrap().unwrap(), b"2");
        assert_eq!(b.labels("/home/y/A.java").unwrap().len(), 1);
    }

    #[test]
    fn nothing_goes_outside() {
        for bad in ["../a", "/a", "a//b", "a/../../b", "c:\\x", ""] {
            assert!(!plain(bad), "{bad}");
        }
        assert!(plain("src/A.java"));
    }
}
