//! Lombok in JDT LS (ADR-0040). Lombok works as a Java agent: it changes the
//! compiler inside the server so generated members exist while typing, with no
//! build and no annotation processing. The jar is the project's own, so the
//! members match what the build makes; projects without Lombok pay nothing.

use std::path::{Path, PathBuf};

use mod_build::Classpath;

/// The oldest Lombok that runs on the Java 21 JDT LS needs.
const MIN: (u32, u32, u32) = (1, 18, 30);

/// The version in a `lombok-1.18.38.jar` file name.
#[must_use]
pub fn version(jar: &Path) -> Option<(u32, u32, u32)> {
    let name = jar.file_name()?.to_str()?;
    let v = name.strip_prefix("lombok-")?.strip_suffix(".jar")?;
    let mut parts = v.split('.').map(|p| p.parse::<u32>().ok());
    let out = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(out)
}

/// The Lombok jar to run JDT LS with, when the classpath has Lombok: the
/// project's, or if that is too old for the server's Java, the newest one
/// beside it in the local Maven repository.
#[must_use]
pub fn agent(cp: &Classpath) -> Option<PathBuf> {
    let own = cp
        .modules
        .values()
        .flat_map(|sets| sets.values())
        .flat_map(|paths| paths.compile.iter())
        .filter(|p| p.is_file())
        .filter_map(|p| version(p).map(|v| (v, p)))
        .max()?;
    if own.0 >= MIN {
        return Some(own.1.clone());
    }
    let versions = own.1.parent()?.parent()?;
    std::fs::read_dir(versions)
        .ok()?
        .flatten()
        .map(|d| d.path())
        .filter_map(|d| {
            let jar = d.join(format!("lombok-{}.jar", d.file_name()?.to_str()?));
            let v = version(&jar)?;
            (v >= MIN && jar.is_file()).then_some((v, jar))
        })
        .max()
        .map(|(_, jar)| jar)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn jar(root: &Path, v: &str) -> PathBuf {
        let p = root.join(v).join(format!("lombok-{v}.jar"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"x").unwrap();
        p
    }

    fn cp(jar: &Path) -> Classpath {
        serde_json::from_value(serde_json::json!({
            "tool": "maven", "fingerprint": "f", "java_home": null,
            "resolved_at_ms": 0, "elapsed_ms": 0,
            "modules": { "app": { "main": { "compile": [jar], "runtime": [] } } },
        }))
        .unwrap()
    }

    #[test]
    fn reads_versions() {
        assert_eq!(
            version(Path::new("/m/lombok-1.18.38.jar")),
            Some((1, 18, 38))
        );
        assert_eq!(version(Path::new("/m/lombok-1.18.38-sources.jar")), None);
        assert_eq!(
            version(Path::new("/m/lombok-mapstruct-binding-0.2.0.jar")),
            None
        );
    }

    #[test]
    fn takes_the_projects_jar_unless_too_old() {
        let t = tempfile::tempdir().unwrap();
        let old = jar(t.path(), "1.18.20");
        assert_eq!(agent(&cp(&old)), None);
        let a = jar(t.path(), "1.18.30");
        let b = jar(t.path(), "1.18.38");
        assert_eq!(agent(&cp(&old)), Some(b));
        assert_eq!(agent(&cp(&a)), Some(a));
        assert_eq!(agent(&cp(Path::new("/none/spring-core-6.1.0.jar"))), None);
    }
}
