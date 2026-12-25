//! Connections that a service already has: from its `application` files, its
//! variables and properties. Nothing here is shown or kept; a password stays
//! where it is and is read again each time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mod_spring::config::{canon, is_config, read};

pub(crate) const SKIP: &[&str] = &[
    "target",
    "build",
    "out",
    "node_modules",
    "bin",
    ".git",
    ".gradle",
    ".idea",
];
const DEEP: usize = 9;

/// A connection as a service would open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Key of the group of settings, `spring.datasource`.
    pub prefix: String,
    /// The profile it is for; none for what always counts.
    pub profile: Option<String>,
    /// The address, with everything filled in.
    pub url: String,
    pub user: String,
    pub password: String,
    /// Class of the driver, when named.
    pub driver: String,
    /// Names that nobody gave a value to: it cannot be opened like this.
    pub missing: Vec<String>,
    /// The file that has the address, and the module's folder.
    pub file: PathBuf,
    pub module: PathBuf,
}

/// Values from outside the files: variables and properties of a start.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub env: BTreeMap<String, String>,
    pub props: BTreeMap<String, String>,
}

impl Given {
    fn get(&self, key: &str) -> Option<&str> {
        let want = canon(key);
        self.props
            .iter()
            .find(|(k, _)| canon(k) == want)
            .or_else(|| {
                // `spring.datasource.url` is `SPRING_DATASOURCE_URL`.
                let var = want.replace('.', "");
                self.env
                    .iter()
                    .find(|(k, _)| canon(k).replace('.', "") == var && k.contains('_'))
            })
            .map(|(_, v)| v.as_str())
    }
}

/// One setting of a file.
#[derive(Debug, Clone)]
struct Setting {
    key: String,
    canon: String,
    value: String,
    profiles: Vec<String>,
    file: PathBuf,
}

/// The settings of a module, the ones that count more later.
#[derive(Debug, Clone, Default)]
pub struct Files {
    module: PathBuf,
    settings: Vec<Setting>,
}

impl Files {
    /// Every value a setting has, in any profile; also those of a list.
    pub fn values(&self, key: &str) -> Vec<String> {
        let look = Look {
            files: self,
            given: &Given::default(),
            active: Vec::new(),
        };
        self.settings
            .iter()
            .filter(|s| {
                s.canon
                    .strip_prefix(key)
                    .is_some_and(|r| r.is_empty() || r.starts_with('['))
            })
            .flat_map(|s| {
                let v = look.fill(&s.value, &mut BTreeSet::new(), 0);
                v.split(',')
                    .map(|v| v.trim().to_owned())
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .collect()
    }

    /// The module's folder.
    #[must_use]
    pub fn module(&self) -> &Path {
        &self.module
    }

    /// The name of the module's folder.
    #[must_use]
    pub fn folder(&self) -> &str {
        self.module
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
    }
}

/// Reads the `application` files of every module below `root`.
#[must_use]
pub fn read_files(root: &Path) -> Vec<Files> {
    let mut by: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut open = vec![(root.to_path_buf(), 0)];
    while let Some((dir, deep)) = open.pop() {
        let Ok(list) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if deep < DEEP && !SKIP.contains(&name.as_str()) {
                    open.push((e.path(), deep + 1));
                }
            } else if is_config(&name).is_some() {
                let path = e.path();
                let inside = path.strip_prefix(root).unwrap_or(&path);
                let parts: Vec<_> = inside.iter().map(|p| p.to_string_lossy()).collect();
                let src = parts.iter().position(|p| p == "src");
                // Tests have their own databases.
                if src.is_some_and(|i| parts.get(i + 1).is_some_and(|p| p != "main")) {
                    continue;
                }
                let module = match src {
                    Some(i) => parts
                        .iter()
                        .take(i)
                        .fold(root.to_path_buf(), |d, p| d.join(p.as_ref())),
                    None => dir
                        .parent()
                        .filter(|_| dir.ends_with("config"))
                        .unwrap_or(&dir)
                        .to_path_buf(),
                };
                by.entry(module).or_default().push(path);
            }
        }
    }
    by.into_iter()
        .map(|(module, mut files)| {
            // `config/` counts more than the folder, a profile's file more than
            // the common one, properties more than YAML.
            files.sort_by_key(|f| {
                let name = f
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (
                    is_config(&name).flatten().is_some(),
                    !f.starts_with(module.join("src")),
                    f.parent().is_some_and(|p| p.ends_with("config")),
                    name.ends_with(".properties"),
                    f.clone(),
                )
            });
            let mut settings = Vec::new();
            for f in files {
                let name = f
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let Ok(text) = std::fs::read_to_string(&f) else {
                    continue;
                };
                let c = read(
                    &text,
                    !name.ends_with(".properties"),
                    is_config(&name).flatten(),
                );
                for e in c.entries.iter().filter(|e| !e.holds) {
                    settings.push(Setting {
                        key: e.key.clone(),
                        canon: canon(&e.key),
                        value: e.value.clone(),
                        profiles: c.docs.get(e.doc).cloned().unwrap_or_default(),
                        file: f.clone(),
                    });
                }
            }
            Files { module, settings }
        })
        .collect()
}

struct Look<'a> {
    files: &'a Files,
    given: &'a Given,
    active: Vec<String>,
}

impl Look<'_> {
    fn setting(&self, want: &str) -> Option<&Setting> {
        let counts = |s: &&Setting| s.canon == want;
        // The last active profile wins, then what is for all.
        self.active
            .iter()
            .rev()
            .find_map(|p| {
                self.files
                    .settings
                    .iter()
                    .rfind(|s| counts(s) && s.profiles.contains(p))
            })
            .or_else(|| {
                self.files
                    .settings
                    .iter()
                    .rfind(|s| counts(s) && s.profiles.is_empty())
            })
    }

    fn value(&self, key: &str, missing: &mut BTreeSet<String>, deep: usize) -> Option<String> {
        let raw = match self.given.get(key) {
            Some(v) => v.to_owned(),
            None => self.setting(&canon(key))?.value.clone(),
        };
        Some(self.fill(&raw, missing, deep))
    }

    /// Replaces `${NAME:default}`.
    fn fill(&self, raw: &str, missing: &mut BTreeSet<String>, deep: usize) -> String {
        let mut out = String::new();
        let mut rest = raw;
        while let Some(at) = rest.find("${") {
            out.push_str(rest.get(..at).unwrap_or(""));
            let inner = rest.get(at + 2..).unwrap_or("");
            let Some(end) = closing(inner) else {
                out.push_str(rest.get(at..).unwrap_or(""));
                return out;
            };
            let body = inner.get(..end).unwrap_or("");
            let (name, default) = body
                .split_once(':')
                .map_or((body, None), |(n, d)| (n, Some(d)));
            let name = name.trim();
            let known = self
                .given
                .env
                .get(name)
                .or_else(|| self.given.props.get(name))
                .cloned()
                .or_else(|| {
                    (deep < 8)
                        .then(|| self.value(name, missing, deep + 1))
                        .flatten()
                });
            match (known, default) {
                (Some(v), _) => out.push_str(&v),
                (None, Some(d)) => out.push_str(&self.fill(d, missing, deep + 1)),
                (None, None) => {
                    missing.insert(name.to_owned());
                }
            }
            rest = inner.get(end + 1..).unwrap_or("");
        }
        out.push_str(rest);
        out
    }
}

fn closing(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The connections of one module. With `given` it is one start with its
/// profiles; without, what every profile would open.
#[must_use]
pub fn connections(files: &Files, given: Option<&Given>) -> Vec<Found> {
    let none = Given::default();
    let own = |given: &Given| {
        let look = Look {
            files,
            given,
            active: Vec::new(),
        };
        let mut p = look
            .value("spring.profiles.active", &mut BTreeSet::new(), 0)
            .unwrap_or_default()
            .split(',')
            .map(|p| p.trim().to_owned())
            .collect::<Vec<_>>();
        p.retain(|p| !p.is_empty());
        p
    };
    let sets: Vec<Vec<String>> = match given {
        Some(g) => vec![own(g)],
        None => {
            let named: BTreeSet<String> = files
                .settings
                .iter()
                .flat_map(|s| s.profiles.iter())
                // `!prod`, `a & b`: no single profile.
                .filter(|p| !p.contains(['!', '&', '|', '(']))
                .cloned()
                .collect();
            std::iter::once(own(&none))
                .chain(named.into_iter().map(|p| vec![p]))
                .collect()
        }
    };
    let mut out: Vec<Found> = Vec::new();
    for active in sets {
        let look = Look {
            files,
            given: given.unwrap_or(&none),
            active: active.clone(),
        };
        let mut keys: BTreeMap<String, String> = files
            .settings
            .iter()
            .filter(|s| s.canon.ends_with(".url") || s.canon.ends_with(".jdbcurl"))
            .map(|s| (s.canon.clone(), s.key.clone()))
            .collect();
        keys.entry("spring.datasource.url".to_owned())
            .or_insert_with(|| "spring.datasource.url".to_owned());
        for (want, key) in keys {
            let mut missing = BTreeSet::new();
            let Some(url) = look.value(&key, &mut missing, 0) else {
                continue;
            };
            let url = url.trim().to_owned();
            if !url.starts_with("jdbc:") {
                continue;
            }
            let prefix = key.rsplit_once('.').map_or("", |(p, _)| p).to_owned();
            let mut part = |names: &[&str]| {
                names
                    .iter()
                    .find_map(|n| look.value(&format!("{prefix}.{n}"), &mut missing, 0))
                    .unwrap_or_default()
            };
            let user = part(&["username", "user"]);
            let password = part(&["password"]);
            let driver = part(&["driver-class-name"]);
            let f = Found {
                profile: active.last().cloned(),
                url,
                user,
                password,
                driver,
                missing: missing.into_iter().collect(),
                file: look
                    .setting(&want)
                    .map(|s| s.file.clone())
                    .unwrap_or_default(),
                module: files.module.clone(),
                prefix,
            };
            // Migrations use the same database, and most profiles change nothing.
            if !out.iter().any(|o| o.url == f.url && o.user == f.user) {
                out.push(f);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let f = root.join(path);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }

    #[test]
    fn what_each_profile_opens_with_everything_filled_in() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        write(
            r,
            "orders/src/main/resources/application.yml",
            "db:\n  host: localhost\nspring:\n  datasource:\n    url: jdbc:postgresql://${DB_HOST:${db.host}}:5432/orders\n    username: app\n    password: ${DB_PASSWORD}\n  flyway:\n    url: ${spring.datasource.url}\n    user: app\n---\nspring:\n  config.activate.on-profile: prod\n  datasource:\n    url: jdbc:postgresql://db.example.org/orders\n",
        );
        write(
            r,
            "orders/src/main/resources/application-local.properties",
            "spring.datasource.url=jdbc:h2:mem:orders\nspring.datasource.password=\nreports.datasource.jdbc-url=jdbc:mysql://127.0.0.1/reports\nreports.datasource.username=rep\n",
        );
        write(
            r,
            "orders/src/test/resources/application.yml",
            "spring.datasource.url: jdbc:h2:mem:t\n",
        );
        write(
            r,
            "orders/target/classes/application.yml",
            "spring.datasource.url: jdbc:h2:mem:x\n",
        );
        let files = read_files(r);
        assert_eq!(files.len(), 1);
        let all = connections(&files[0], None);
        let says: Vec<_> = all
            .iter()
            .map(|f| {
                (
                    f.profile.as_deref().unwrap_or("-"),
                    f.url.as_str(),
                    f.missing.len(),
                )
            })
            .collect();
        assert_eq!(
            says,
            [
                ("-", "jdbc:postgresql://localhost:5432/orders", 1),
                ("local", "jdbc:mysql://127.0.0.1/reports", 0),
                ("local", "jdbc:h2:mem:orders", 0),
                ("prod", "jdbc:postgresql://db.example.org/orders", 1),
            ]
        );
        assert_eq!(all[0].missing, ["DB_PASSWORD"]);
        assert!(all[0].module.ends_with("orders"));

        // A start brings its own values, and they count more.
        let g = Given {
            env: BTreeMap::from([
                ("DB_PASSWORD".to_owned(), "pw".to_owned()),
                ("DB_HOST".to_owned(), "10.0.0.5".to_owned()),
                ("SPRING_DATASOURCE_USERNAME".to_owned(), "other".to_owned()),
            ]),
            props: BTreeMap::new(),
        };
        let one = connections(&files[0], Some(&g));
        assert_eq!(one[0].url, "jdbc:postgresql://10.0.0.5:5432/orders");
        assert_eq!(
            (one[0].user.as_str(), one[0].password.as_str()),
            ("other", "pw")
        );
        assert!(one[0].missing.is_empty());
    }

    #[test]
    fn a_circle_of_names_ends() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "src/main/resources/application.properties",
            "a=${b}\nb=${a}\nspring.datasource.url=jdbc:h2:file:${a}\n",
        );
        let f = read_files(d.path());
        assert_eq!(connections(&f[0], None)[0].missing.len(), 1);
    }

    #[test]
    fn variables_alone_are_enough() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "src/main/resources/application.properties",
            "x=1\n",
        );
        let f = read_files(d.path());
        let g = Given {
            env: BTreeMap::from([(
                "SPRING_DATASOURCE_URL".to_owned(),
                "jdbc:postgresql://localhost/a".to_owned(),
            )]),
            props: BTreeMap::new(),
        };
        assert_eq!(connections(&f[0], Some(&g)).len(), 1);
        assert!(connections(&f[0], None).is_empty());
    }
}
