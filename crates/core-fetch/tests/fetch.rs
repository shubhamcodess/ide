#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::Path;

use core_fetch::test_server::{Route, TestServer};
use core_fetch::{FetchError, Fetcher, Format, Limits, install, sha256_bytes};

fn tar_gz(entries: &[(&str, &[u8], u32)], links: &[(&str, &str)]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    for (name, data, mode) in entries {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(*mode);
        h.set_entry_type(tar::EntryType::Regular);
        // Raw name so tests can write paths the builder would refuse.
        let raw = &mut h.as_gnu_mut().unwrap().name;
        raw.fill(0);
        raw[..name.len()].copy_from_slice(name.as_bytes());
        h.set_cksum();
        b.append(&h, *data).unwrap();
    }
    for (name, target) in links {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        h.set_mode(0o777);
        b.append_link(&mut h, name, target).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o755);
    for (name, data) in entries {
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn no_leftovers(dir: &Path) {
    let names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("staging") || n.ends_with(".part"))
        .collect();
    assert!(names.is_empty(), "left behind: {names:?}");
}

#[test]
fn download_checks_the_sha256_before_the_file_appears() {
    let srv = TestServer::start().unwrap();
    let body = b"jdk bytes".repeat(1000);
    srv.route("/jdk.tar.gz", Route::ok(body.clone()));
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("dl/jdk.tar.gz");
    let f = Fetcher::new("test");
    let allow = |t: &str| t == srv.target();
    let url = format!("{}/jdk.tar.gz", srv.base());

    // Wrong checksum: nothing appears.
    let wrong = sha256_bytes(b"other");
    let err = f
        .download(&url, &dest, &wrong, 1 << 20, &allow)
        .unwrap_err();
    assert!(matches!(err, FetchError::Checksum { .. }), "{err}");
    assert!(!dest.exists());
    no_leftovers(dest.parent().unwrap());

    // Too large: refused.
    let err = f
        .download(&url, &dest, &sha256_bytes(&body), 100, &allow)
        .unwrap_err();
    assert!(matches!(err, FetchError::TooLarge { .. }), "{err}");
    assert!(!dest.exists());

    // No checksum at all: refused before any request.
    let before = srv.hits("/jdk.tar.gz");
    assert!(f.download(&url, &dest, "", 1 << 20, &allow).is_err());
    assert_eq!(srv.hits("/jdk.tar.gz"), before);

    // Right checksum.
    let n = f
        .download(&url, &dest, &sha256_bytes(&body), 1 << 20, &allow)
        .unwrap();
    assert_eq!(n, body.len() as u64);
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    no_leftovers(dest.parent().unwrap());

    // A SHA-512, as some projects publish; a wrong one is refused as well.
    let sum = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";
    srv.route("/abc.tgz", Route::ok(b"abc".to_vec()));
    let (url, dest) = (
        format!("{}/abc.tgz", srv.base()),
        dir.path().join("abc.tgz"),
    );
    assert!(
        f.download(&url, &dest, &"0".repeat(128), 1 << 20, &allow)
            .is_err()
    );
    assert!(!dest.exists());
    assert_eq!(f.download(&url, &dest, sum, 1 << 20, &allow).unwrap(), 3);
}

#[test]
fn redirects_are_followed_and_every_hop_is_checked() {
    let srv = TestServer::start().unwrap();
    let f = Fetcher::new("test");
    srv.route("/a", Route::redirect(302, "/b"));
    srv.route("/b", Route::ok(br#"{"ok":true}"#.to_vec()));
    let allow = |t: &str| t == srv.target();
    let v = f
        .get_json(&format!("{}/a", srv.base()), 1024, &allow)
        .unwrap();
    assert_eq!(v["ok"], true);

    // A hop to a host the caller did not allow is refused before it is
    // contacted.
    let port = srv.target().rsplit(':').next().unwrap().to_owned();
    srv.route(
        "/c",
        Route::redirect(301, &format!("http://localhost:{port}/b")),
    );
    let hits = srv.hits("/b");
    let err = f
        .get_json(&format!("{}/c", srv.base()), 1024, &allow)
        .unwrap_err();
    assert!(
        matches!(err, FetchError::Denied(ref t) if t.starts_with("localhost:")),
        "{err}"
    );
    assert_eq!(srv.hits("/b"), hits);

    // Plain HTTP to a real host is refused outright.
    srv.route("/d", Route::redirect(302, "http://example.com/x"));
    let err = f
        .get_json(&format!("{}/d", srv.base()), 1024, &|_| true)
        .unwrap_err();
    assert!(matches!(err, FetchError::Insecure(_)), "{err}");

    // Errors carry the status.
    let err = f
        .get_json(&format!("{}/missing", srv.base()), 1024, &allow)
        .unwrap_err();
    assert!(matches!(err, FetchError::Http { status: 404, .. }), "{err}");

    // The first hop is checked too.
    let err = f
        .get_json(&format!("{}/b", srv.base()), 1024, &|_| false)
        .unwrap_err();
    assert!(matches!(err, FetchError::Denied(_)), "{err}");
}

#[test]
fn tar_gz_installs_with_its_top_directory_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let ar = write(
        dir.path(),
        "a.tar.gz",
        &tar_gz(
            &[
                ("jdk-21.0.5+11/bin/java", b"#!/bin/sh\n", 0o755),
                ("jdk-21.0.5+11/release", b"JAVA_VERSION=\"21.0.5\"\n", 0o644),
                ("jdk-21.0.5+11/legal/java.base/LICENSE", b"text", 0o644),
            ],
            &[(
                "jdk-21.0.5+11/legal/java.sql/LICENSE",
                "../java.base/LICENSE",
            )],
        ),
    );
    let dest = dir.path().join("jdk/temurin-21.0.5");
    install(&ar, Format::TarGz, &dest, Limits::default()).unwrap();
    assert!(dest.join("release").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dest.join("bin/java"))
            .unwrap()
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "exec bit lost: {mode:o}");
        assert_eq!(
            std::fs::read_to_string(dest.join("legal/java.sql/LICENSE")).unwrap(),
            "text"
        );
    }
    no_leftovers(dest.parent().unwrap());

    // A second install to the same place is refused and changes nothing.
    let err = install(&ar, Format::TarGz, &dest, Limits::default()).unwrap_err();
    assert!(matches!(err, FetchError::Exists(_)), "{err}");
}

#[test]
fn unsafe_archives_are_refused_and_leave_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let cases: Vec<(&str, Vec<u8>, Format)> = vec![
        (
            "dotdot.tar.gz",
            tar_gz(&[("../evil", b"x", 0o644)], &[]),
            Format::TarGz,
        ),
        (
            "abs.tar.gz",
            tar_gz(&[("/tmp/evil", b"x", 0o644)], &[]),
            Format::TarGz,
        ),
        (
            "link.tar.gz",
            tar_gz(&[("a/f", b"x", 0o644)], &[("a/escape", "../../../etc")]),
            Format::TarGz,
        ),
        ("slip.zip", zip_of(&[("../evil", b"x")]), Format::Zip),
    ];
    for (name, bytes, format) in cases {
        let ar = write(dir.path(), name, &bytes);
        let dest = out.join(name.replace('.', "_"));
        let err = install(&ar, format, &dest, Limits::default());
        assert!(err.is_err(), "{name} was accepted");
        assert!(!dest.exists(), "{name} left its destination");
        no_leftovers(&out);
    }
    assert!(!dir.path().join("evil").exists());
}

#[test]
fn zip_installs_and_limits_hold() {
    let dir = tempfile::tempdir().unwrap();
    let ar = write(
        dir.path(),
        "s.zip",
        &zip_of(&[
            ("server/plugins/a.jar", b"jar"),
            ("server/bin/run", b"#!/bin/sh\n"),
        ]),
    );
    let dest = dir.path().join("lsp/s");
    install(&ar, Format::Zip, &dest, Limits::default()).unwrap();
    assert_eq!(std::fs::read(dest.join("plugins/a.jar")).unwrap(), b"jar");

    let small = Limits {
        max_bytes: 5,
        max_entries: 100,
    };
    let err = install(&ar, Format::Zip, &dir.path().join("lsp/t"), small).unwrap_err();
    assert!(matches!(err, FetchError::TooLarge { .. }), "{err}");
    let few = Limits {
        max_bytes: 1 << 20,
        max_entries: 1,
    };
    let err = install(&ar, Format::Zip, &dir.path().join("lsp/u"), few).unwrap_err();
    assert!(matches!(err, FetchError::TooLarge { .. }), "{err}");
    assert!(!dir.path().join("lsp/t").exists() && !dir.path().join("lsp/u").exists());
    no_leftovers(&dir.path().join("lsp"));
}
