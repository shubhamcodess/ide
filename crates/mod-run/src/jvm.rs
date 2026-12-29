//! The command line: dev JVM profile (§12.3), shared class-data archives,
//! framework overrides, the debug agent, and the memory a launch is expected
//! to take.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mod_toolchains::Jdk;
use sha2::{Digest, Sha256};

use crate::profile::{Kind, Profile};

/// Heap when the profile names none.
pub const DEFAULT_HEAP_MB: u32 = 256;
/// Metaspace cap under the dev profile.
pub const METASPACE_MB: u32 = 192;
/// Code cache under the dev profile.
pub const CODE_CACHE_MB: u32 = 48;
/// Threads, GC structures, direct buffers and the JVM itself.
pub const NATIVE_OVERHEAD_MB: u32 = 80;

/// The JDK a profile runs on and why.
///
/// `newest` (the default) takes an installed JDK 25 or later when there is
/// one, so the dev profile can use compact object headers, else the JDK the
/// repository asks for. `repo` always takes the repository's JDK; a number
/// takes the newest JDK of that major version.
#[must_use]
pub fn runtime(
    profile: &Profile,
    jdks: &[Jdk],
    root: &Path,
    // The person chose the JDK of the repository: that one, not the newest.
    chosen: bool,
    repo: impl Fn() -> Option<Jdk>,
) -> Option<(Jdk, &'static str)> {
    let usable: Vec<&Jdk> = jdks.iter().filter(|j| !j.jre_only).collect();
    let newest_of = |pred: &dyn Fn(&Jdk) -> bool| {
        usable
            .iter()
            .filter(|j| pred(j))
            .max_by_key(|j| mod_toolchains::jdk::version_parts(&j.version))
            .map(|j| (*j).clone())
    };
    let wanted = mod_toolchains::requirements(root).first().map(|r| r.major);
    let usual = if chosen || profile.kind == crate::profile::Kind::Build {
        "repo"
    } else {
        "newest"
    };
    match profile.runtime.as_deref().unwrap_or(usual) {
        "repo" => repo().map(|j| (j, "the repository's JDK")),
        "newest" => newest_of(&|j| j.major >= 25 && wanted.is_none_or(|w| j.major >= w))
            .map(|j| (j, "JDK 25 or later for the dev profile"))
            .or_else(|| repo().map(|j| (j, "the repository's JDK"))),
        n => {
            let major: u32 = n.parse().ok()?;
            newest_of(&|j| j.major == major).map(|j| (j, "the profile's runtime"))
        }
    }
}

/// `bin/java` (or `java.exe`) of a JDK home.
#[must_use]
pub fn java_bin(home: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    home.join("bin").join(exe)
}

/// The heap cap a profile ends up with: `-Xmx` in its JVM options wins.
#[must_use]
pub fn heap_mb(profile: &Profile, physical_mb: u64) -> u32 {
    if let Some(mb) = profile.vm_args.iter().rev().find_map(|a| parse_xmx(a)) {
        return mb;
    }
    match (profile.heap_mb, profile.dev_profile) {
        (Some(h), _) => h,
        (None, true) => DEFAULT_HEAP_MB,
        // The JVM's own default: a quarter of physical memory.
        (None, false) => u32::try_from(physical_mb / 4).unwrap_or(u32::MAX),
    }
}

fn parse_xmx(arg: &str) -> Option<u32> {
    let v = arg.strip_prefix("-Xmx")?;
    let (num, unit) = v.split_at(v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len()));
    let n: u64 = num.parse().ok()?;
    let mb = match unit.to_ascii_lowercase().as_str() {
        "g" => n * 1024,
        "m" => n,
        "k" => n / 1024,
        "" => n / (1024 * 1024),
        _ => return None,
    };
    u32::try_from(mb).ok()
}

/// What a launch is expected to take at most, for the governor.
#[must_use]
pub fn projected_mb(profile: &Profile, physical_mb: u64) -> u32 {
    let heap = heap_mb(profile, physical_mb);
    let extra = if profile.dev_profile {
        METASPACE_MB + CODE_CACHE_MB + NATIVE_OVERHEAD_MB
    } else {
        256 + 240 + NATIVE_OVERHEAD_MB
    };
    heap.saturating_add(extra)
}

/// Dev JVM options (§12.3). Profile options come after these and win.
#[must_use]
pub fn dev_flags(profile: &Profile, major: u32, physical_mb: u64) -> Vec<String> {
    if !profile.dev_profile {
        return Vec::new();
    }
    let heap = heap_mb(profile, physical_mb);
    let mut f = vec![
        "-XX:+UseSerialGC".to_owned(),
        format!("-Xms{}m", heap.min(64)),
        format!("-Xmx{heap}m"),
        format!("-XX:MaxMetaspaceSize={METASPACE_MB}m"),
        "-Xss512k".to_owned(),
        format!("-XX:ReservedCodeCacheSize={CODE_CACHE_MB}m"),
        "-XX:TieredStopAtLevel=1".to_owned(),
        // Give memory back when the heap is mostly empty.
        "-XX:MinHeapFreeRatio=10".to_owned(),
        "-XX:MaxHeapFreeRatio=30".to_owned(),
        // A profile then names the method that worked, not the next place the
        // JVM could stop at; it costs memory for debug tables only.
        "-XX:+UnlockDiagnosticVMOptions".to_owned(),
        "-XX:+DebugNonSafepoints".to_owned(),
    ];
    if major >= 25 {
        f.push("-XX:+UseCompactObjectHeaders".to_owned());
    }
    f
}

/// Why a launch gets no shared class-data archive of its own.
pub const CDS_DIRS: &str = "class-data sharing for the app was skipped: the classpath has class directories, and the JVM only archives classes loaded from jars (the JDK's own archive is still used)";

/// Shared class-data archive options: one archive per runtime and classpath,
/// created on the first run and reused by every later run with the same
/// classpath (JDK 19+). The JVM refuses to archive classes loaded from a
/// non-empty directory, so a classpath with class directories (a module's
/// own output) gets none; the JDK's default archive still applies.
///
/// # Errors
/// Why there is no archive for this launch.
pub fn cds_flags(
    dir: &Path,
    jdk: &Jdk,
    classpath: &[PathBuf],
) -> Result<Vec<String>, &'static str> {
    if jdk.major < 19 {
        return Err("class-data sharing for the app needs JDK 19 or later");
    }
    if classpath
        .iter()
        .any(|p| std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some()))
    {
        return Err(CDS_DIRS);
    }
    let mut h = Sha256::new();
    h.update(jdk.home.to_string_lossy().as_bytes());
    h.update(jdk.version.as_bytes());
    for p in classpath {
        h.update(b"\0");
        h.update(p.to_string_lossy().as_bytes());
    }
    let key: String = h
        .finalize()
        .iter()
        .take(10)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = dir.join(format!("{key}.jsa"));
    Ok(vec![
        format!("-XX:SharedArchiveFile={}", file.to_string_lossy()),
        "-XX:+AutoCreateSharedArchive".to_owned(),
        // An archive that does not match is ignored, never fatal.
        "-Xshare:auto".to_owned(),
    ])
}

/// Framework overrides for Spring and Kafka (opt-out per profile).
#[must_use]
pub fn framework_props(profile: &Profile) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if !profile.framework_tuning {
        return m;
    }
    let mut put = |k: &str, v: &str| {
        m.insert(k.to_owned(), v.to_owned());
    };
    if matches!(profile.kind, Kind::SpringBoot | Kind::KafkaStreams) {
        put("spring.main.lazy-initialization", "true");
        put("spring.jmx.enabled", "false");
        put("server.tomcat.threads.max", "20");
        put("server.tomcat.threads.min-spare", "2");
        put("spring.task.execution.pool.max-size", "4");
        put("spring.kafka.producer.buffer-memory", "4194304");
        put(
            "spring.kafka.consumer.properties.fetch.max.bytes",
            "5242880",
        );
        put(
            "spring.kafka.consumer.properties.max.partition.fetch.bytes",
            "1048576",
        );
        put(
            "spring.kafka.streams.properties.statestore.cache.max.bytes",
            "1048576",
        );
        put("spring.kafka.streams.properties.num.stream.threads", "1");
        if profile.web == Some(false) {
            put("spring.main.web-application-type", "none");
        }
    }
    m
}

/// The JDWP agent for debugging: the run manager starts the JVM, the
/// debugger attaches to this port.
#[must_use]
pub fn debug_agent(port: u16, suspend: bool) -> String {
    format!(
        "-agentlib:jdwp=transport=dt_socket,server=y,suspend={},address=127.0.0.1:{port}",
        if suspend { "y" } else { "n" }
    )
}

/// The whole `java` argument list after the program name.
#[must_use]
pub fn direct_args(
    flags: &[String],
    vm_args: &[String],
    props: &BTreeMap<String, String>,
    classpath: &[PathBuf],
    main: &str,
    args: &[String],
) -> Vec<String> {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut a: Vec<String> = flags.to_vec();
    a.extend(vm_args.iter().cloned());
    a.extend(props.iter().map(|(k, v)| format!("-D{k}={v}")));
    a.push("-cp".to_owned());
    a.push(
        classpath
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep),
    );
    a.push(main.to_owned());
    a.extend(args.iter().cloned());
    a
}

/// Whether a JDK can checkpoint and restore with CRaC (Linux only).
#[must_use]
pub fn crac_capable(jdk: &Jdk) -> bool {
    cfg!(target_os = "linux")
        && (jdk.home.join("lib").join("criu").exists()
            || std::fs::read_to_string(jdk.home.join("release"))
                .is_ok_and(|r| r.contains("CRaC") || r.contains("CRAC")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn p() -> Profile {
        Profile {
            name: "a".into(),
            root: "/r".into(),
            main: Some("A".into()),
            dev_profile: true,
            framework_tuning: true,
            ..Profile::default()
        }
    }

    #[test]
    fn heap_and_projection() {
        assert_eq!(heap_mb(&p(), 16_000), 256);
        let mut q = p();
        q.vm_args = vec!["-Xmx1g".into()];
        assert_eq!(heap_mb(&q, 16_000), 1024);
        q.vm_args = vec!["-Xmx512m".into(), "-Xmx300m".into()];
        assert_eq!(heap_mb(&q, 16_000), 300);
        assert_eq!(projected_mb(&p(), 16_000), 256 + 192 + 48 + 80);
        let mut off = p();
        off.dev_profile = false;
        assert_eq!(heap_mb(&off, 16_000), 4000);
    }

    #[test]
    fn dev_flags_follow_the_runtime() {
        let f = dev_flags(&p(), 21, 16_000);
        assert!(f.contains(&"-Xmx256m".to_owned()) && f.contains(&"-XX:+UseSerialGC".to_owned()));
        assert!(!f.iter().any(|x| x.contains("CompactObjectHeaders")));
        assert!(
            dev_flags(&p(), 25, 16_000)
                .iter()
                .any(|x| x.contains("CompactObjectHeaders"))
        );
        let mut off = p();
        off.dev_profile = false;
        assert!(dev_flags(&off, 25, 16_000).is_empty());
    }

    #[test]
    fn cds_only_for_jar_classpaths() {
        let tmp = tempfile::tempdir().unwrap();
        let jar = tmp.path().join("a.jar");
        std::fs::write(&jar, b"PK").unwrap();
        let classes = tmp.path().join("classes");
        std::fs::create_dir_all(classes.join("a")).unwrap();
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let jdk = |major| Jdk {
            home: PathBuf::from("/j"),
            version: format!("{major}.0.1"),
            major,
            implementor: None,
            vendor: None,
            jre_only: false,
            sources: Vec::new(),
        };
        let cds = tmp.path().join("cds");
        let ok = cds_flags(&cds, &jdk(21), &[jar.clone(), empty]).unwrap();
        assert!(ok[0].starts_with("-XX:SharedArchiveFile=") && ok[0].ends_with(".jsa"));
        assert_eq!(
            cds_flags(&cds, &jdk(21), &[jar.clone(), classes]),
            Err(CDS_DIRS)
        );
        assert!(cds_flags(&cds, &jdk(17), &[jar]).is_err());
    }

    #[test]
    fn framework_defaults() {
        let mut s = p();
        assert!(
            framework_props(&s).is_empty(),
            "plain mains get no Spring settings"
        );
        s.kind = Kind::SpringBoot;
        s.web = Some(false);
        let m = framework_props(&s);
        assert_eq!(m["spring.main.web-application-type"], "none");
        assert_eq!(m["spring.main.lazy-initialization"], "true");
        s.framework_tuning = false;
        assert!(framework_props(&s).is_empty());
    }

    #[test]
    fn args_put_profile_options_after_the_dev_profile() {
        let a = direct_args(
            &["-Xmx256m".into()],
            &["-Xmx512m".into()],
            &BTreeMap::from([("server.port".into(), "8080".into())]),
            &[PathBuf::from("/c"), PathBuf::from("/d.jar")],
            "com.A",
            &["--x".into()],
        );
        let sep = if cfg!(windows) { ";" } else { ":" };
        assert_eq!(
            a,
            vec![
                "-Xmx256m",
                "-Xmx512m",
                "-Dserver.port=8080",
                "-cp",
                &format!("/c{sep}/d.jar"),
                "com.A",
                "--x"
            ]
        );
    }
}
