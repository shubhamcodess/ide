//! What configuration keys there are: the metadata inside the libraries of a
//! build, read from the jars on this disk.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use crate::facts::Span;

/// Larger entries are no metadata.
const LARGEST: u64 = 16 * 1024 * 1024;

/// Where a key is declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// In a library.
    Library(PathBuf),
    /// In this repository: the file and the place.
    Own(String, Span),
}

/// A configuration key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// `spring.datasource.url`.
    pub name: String,
    /// Java type, as written.
    pub ty: String,
    /// What it does.
    pub doc: String,
    /// Default, as text.
    pub default: Option<String>,
    /// Not to be used any more: the reason and what to use, if said.
    pub gone: Option<(String, Option<String>)>,
    /// Values it takes, with their meaning.
    pub values: Vec<(String, String)>,
    /// Where it is declared.
    pub origin: Origin,
}

impl Property {
    /// Whether anything may stand below the key.
    #[must_use]
    pub fn open(&self) -> bool {
        ["Map<", "List<", "Set<", "Collection<", "Properties", "[]"]
            .iter()
            .any(|w| self.ty.contains(w))
            || self.ty == "Map"
    }
}

fn words(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn plain(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => Some(a.iter().filter_map(plain).collect::<Vec<_>>().join(",")),
        v => Some(v.to_string()),
    }
}

/// Reads one metadata file.
#[must_use]
pub fn parse(json: &Value, jar: &Path) -> Vec<Property> {
    let mut out: Vec<Property> = json["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = p["name"].as_str()?.to_owned();
            let d = &p["deprecation"];
            let gone = (d.is_object() || p["deprecated"] == true).then(|| {
                (
                    words(d, "reason"),
                    d["replacement"].as_str().map(str::to_owned),
                )
            });
            Some(Property {
                name,
                ty: words(p, "type"),
                doc: words(p, "description"),
                default: p.get("defaultValue").and_then(plain),
                gone,
                values: Vec::new(),
                origin: Origin::Library(jar.to_path_buf()),
            })
        })
        .collect();
    let at: HashMap<String, usize> = out
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), i))
        .collect();
    for h in json["hints"].as_array().into_iter().flatten() {
        let name = h["name"].as_str().unwrap_or_default();
        let name = name.strip_suffix(".values").unwrap_or(name);
        if let Some(p) = at.get(name).and_then(|i| out.get_mut(*i)) {
            p.values = h["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| Some((plain(&v["value"])?, words(v, "description"))))
                .collect();
        }
    }
    out
}

fn entry(jar: &Path, name: &str) -> Option<Vec<u8>> {
    let file = std::fs::File::open(jar).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let mut e = zip.by_name(name).ok()?;
    if e.size() > LARGEST {
        return None;
    }
    let mut out = Vec::new();
    (&mut e).take(LARGEST).read_to_end(&mut out).ok()?;
    Some(out)
}

/// The metadata of jars, each read once while it is used.
#[derive(Debug, Default)]
pub struct Jars {
    read: Mutex<HashMap<PathBuf, Arc<Vec<Property>>>>,
    enums: Mutex<HashMap<String, Arc<Vec<String>>>>,
}

impl Jars {
    /// The keys a jar brings.
    #[must_use]
    pub fn of(&self, jar: &Path) -> Arc<Vec<Property>> {
        let lock = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = lock().get(jar) {
            return Arc::clone(p);
        }
        let found = entry(jar, "META-INF/spring-configuration-metadata.json")
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| parse(&v, jar))
            .unwrap_or_default();
        let found = Arc::new(found);
        lock().insert(jar.to_path_buf(), Arc::clone(&found));
        found
    }

    /// The constants of a type that is an enum in one of the jars.
    #[must_use]
    pub fn constants(&self, ty: &str, first: Option<&Path>, jars: &[PathBuf]) -> Arc<Vec<String>> {
        let lock = || self.enums.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(c) = lock().get(ty) {
            return Arc::clone(c);
        }
        let found = Arc::new(constants(ty, first, jars));
        lock().insert(ty.to_owned(), Arc::clone(&found));
        found
    }

    /// Forgets all of it.
    pub fn clear(&self) {
        self.enums
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

/// The constants of an enum in one of the jars, the likely one first.
fn constants(ty: &str, first: Option<&Path>, jars: &[PathBuf]) -> Vec<String> {
    let mut name = ty.replace('.', "/");
    // `a.b.Outer.Inner` or `a.b.Outer$Inner`.
    if !ty.contains('$') {
        let parts: Vec<&str> = ty.split('.').collect();
        if let Some(i) = parts.iter().position(|p| p.starts_with(char::is_uppercase)) {
            let (pack, class) = parts.split_at(i);
            name = format!("{}/{}", pack.join("/"), class.join("$"));
        }
    }
    let file = format!("{name}.class");
    // The jar whose name has a part of the package comes before the rest.
    first
        .into_iter()
        .chain(jars.iter().map(PathBuf::as_path))
        .find_map(|j| entry(j, &file))
        .and_then(|b| enum_constants(&b))
        .unwrap_or_default()
}

/// Reads the names of an enum's constants from its class file.
fn enum_constants(b: &[u8]) -> Option<Vec<String>> {
    let u2 = |i: usize| {
        Some(usize::from(u16::from_be_bytes([
            *b.get(i)?,
            *b.get(i + 1)?,
        ])))
    };
    let u4 = |i: usize| Some((u2(i)? << 16) | u2(i + 2)?);
    let count = u2(8)?;
    let mut names: HashMap<usize, &[u8]> = HashMap::new();
    let (mut i, mut n) = (10, 1);
    while n < count {
        match b.get(i)? {
            1 => {
                let len = u2(i + 1)?;
                names.insert(n, b.get(i + 3..i + 3 + len)?);
                i += 3 + len;
            }
            7 | 8 | 16 | 19 | 20 => i += 3,
            15 => i += 4,
            5 | 6 => {
                i += 9;
                n += 1;
            }
            _ => i += 5,
        }
        n += 1;
    }
    i += 6;
    i += 2 + 2 * u2(i)?;
    let fields = u2(i)?;
    i += 2;
    let mut out = Vec::new();
    for _ in 0..fields {
        // ACC_ENUM
        if u2(i)? & 0x4000 != 0 {
            out.push(String::from_utf8_lossy(names.get(&u2(i + 2)?)?).into_owned());
        }
        let attributes = u2(i + 6)?;
        i += 8;
        for _ in 0..attributes {
            i += 6 + u4(i + 2)?;
        }
    }
    Some(out)
}

/// What is wrong with a value of a type, if anything; `None` too for types not known.
#[must_use]
pub fn wrong(ty: &str, value: &str) -> Option<&'static str> {
    let v = value.trim();
    if v.is_empty() || v.contains("${") || v.contains("#{") || v.starts_with('@') {
        return None;
    }
    let digits = |s: &str| {
        let s = s.strip_prefix(['-', '+']).unwrap_or(s).replace('_', "");
        !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
    };
    let unit = |units: &[&str]| {
        let n = v.trim_start_matches(['-', '+']);
        let cut = n.find(|c: char| !c.is_ascii_digit()).unwrap_or(n.len());
        let (n, u) = n.split_at(cut);
        !n.is_empty() && (u.is_empty() || units.contains(&u.trim().to_lowercase().as_str()))
    };
    let simple = ty.rsplit('.').next().unwrap_or(ty);
    match simple {
        "Boolean" | "boolean" => (!matches!(
            v.to_lowercase().as_str(),
            "true" | "false" | "on" | "off" | "yes" | "no" | "1" | "0"
        ))
        .then_some("true or false"),
        "Integer" | "int" | "Int" | "Long" | "long" | "Short" | "short" => {
            (!digits(v) && !v.starts_with("0x")).then_some("a whole number")
        }
        "Double" | "double" | "Float" | "float" => v.parse::<f64>().is_err().then_some("a number"),
        "Duration" => (!unit(&["ns", "us", "ms", "s", "m", "h", "d"])
            && !v.to_uppercase().trim_start_matches('-').starts_with('P'))
        .then_some("a time such as 30s, 5m or PT30S"),
        "DataSize" => (!unit(&["b", "kb", "mb", "gb", "tb"])).then_some("a size such as 10MB"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn values_are_checked_by_type() {
        assert!(wrong("java.lang.Integer", "80a").is_some());
        assert!(wrong("java.lang.Integer", "${P:80}").is_none());
        assert!(wrong("java.time.Duration", "30s").is_none());
        assert!(wrong("java.time.Duration", "PT5M").is_none());
        assert!(wrong("java.time.Duration", "30x").is_some());
        assert!(wrong("org.springframework.util.unit.DataSize", "10MB").is_none());
        assert!(wrong("java.lang.Boolean", "maybe").is_some());
        assert!(wrong("java.lang.String", "x").is_none());
    }
}
