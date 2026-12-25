//! JDBC addresses: which database, on which machine, and without secrets.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// A kind of database and where its driver comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Engine {
    /// `postgresql`.
    pub id: &'static str,
    /// `PostgreSQL`.
    pub name: &'static str,
    /// How the file of its driver begins.
    #[serde(skip)]
    pub jar: &'static str,
    /// Maven coordinates of the driver.
    #[serde(skip)]
    pub coords: (&'static str, &'static str),
    /// A read-only transaction there refuses every write.
    /// Proven only for PostgreSQL. MySQL and MariaDB are asked for the same,
    /// but were not tried, so a query there also has to begin like a read.
    pub holds: bool,
}

const fn engine(
    id: &'static str,
    name: &'static str,
    jar: &'static str,
    coords: (&'static str, &'static str),
    holds: bool,
) -> Engine {
    Engine {
        id,
        name,
        jar,
        coords,
        holds,
    }
}

/// The databases whose drivers are looked for by name. Others work with a
/// driver of the project that knows their address.
pub const ENGINES: &[Engine] = &[
    engine(
        "postgresql",
        "PostgreSQL",
        "postgresql-",
        ("org.postgresql", "postgresql"),
        true,
    ),
    engine(
        "mysql",
        "MySQL",
        "mysql-connector-",
        ("com.mysql", "mysql-connector-j"),
        false,
    ),
    engine(
        "mariadb",
        "MariaDB",
        "mariadb-java-client-",
        ("org.mariadb.jdbc", "mariadb-java-client"),
        false,
    ),
    engine(
        "oracle",
        "Oracle",
        "ojdbc",
        ("com.oracle.database.jdbc", "ojdbc11"),
        false,
    ),
    engine(
        "sqlserver",
        "SQL Server",
        "mssql-jdbc-",
        ("com.microsoft.sqlserver", "mssql-jdbc"),
        false,
    ),
    engine("db2", "Db2", "jcc-", ("com.ibm.db2", "jcc"), false),
    engine("h2", "H2", "h2-", ("com.h2database", "h2"), false),
    engine(
        "hsqldb",
        "HSQLDB",
        "hsqldb-",
        ("org.hsqldb", "hsqldb"),
        false,
    ),
    engine(
        "derby",
        "Derby",
        "derbyclient-",
        ("org.apache.derby", "derbyclient"),
        false,
    ),
    engine(
        "sqlite",
        "SQLite",
        "sqlite-jdbc-",
        ("org.xerial", "sqlite-jdbc"),
        false,
    ),
];

/// The database of an address.
#[must_use]
pub fn engine_of(url: &str) -> Option<Engine> {
    let id = url.strip_prefix("jdbc:")?.split(':').next()?;
    ENGINES.iter().find(|e| e.id == id).copied()
}

/// The machines an address names; none for a database in a file or in
/// memory, or when the address is not understood (then `understood` is false).
fn hosts(url: &str) -> (Vec<String>, bool) {
    let Some(rest) = url.strip_prefix("jdbc:") else {
        return (Vec::new(), false);
    };
    let (id, rest) = rest.split_once(':').unwrap_or((rest, ""));
    if id == "sqlite" {
        return (Vec::new(), true);
    }
    if matches!(id, "h2" | "hsqldb")
        && !["tcp:", "ssl:", "hsql:", "hsqls:", "http:", "https:"]
            .iter()
            .any(|p| rest.starts_with(p))
    {
        return (Vec::new(), true);
    }
    // Oracle's `thin:@host:1521:sid` has no `//`; a name for tnsnames.ora or a
    // whole description says nothing about the machine.
    let at = rest.split_once("//").map(|(_, r)| r).or_else(|| {
        rest.split_once('@')
            .map(|(_, r)| r)
            .filter(|r| r.contains(':') && !r.starts_with('('))
    });
    let Some(at) = at else {
        return (Vec::new(), false);
    };
    let list = at.split(['/', '?', ';']).next().unwrap_or("");
    let list = list.rsplit('@').next().unwrap_or("");
    let names: Vec<String> = list
        .split(',')
        .map(|h| {
            let h = h.trim();
            if let Some(v6) = h.strip_prefix('[') {
                v6.split(']').next().unwrap_or("").to_owned()
            } else {
                h.split([':', '\\']).next().unwrap_or("").to_owned()
            }
        })
        .collect();
    let good = names
        .iter()
        .all(|n| !n.is_empty() && !n.contains(['(', '=']));
    (names, good)
}

/// Whether the database is surely on this computer.
#[must_use]
pub fn is_local(url: &str) -> bool {
    let (names, good) = hosts(url);
    good && names.iter().all(|h| {
        h.eq_ignore_ascii_case("localhost")
            || h == "::1"
            || h.parse::<std::net::Ipv4Addr>()
                .is_ok_and(|a| a.is_loopback())
    })
}

/// Lives in the memory of the service: nobody else can reach it.
#[must_use]
pub fn in_memory(url: &str) -> bool {
    url.starts_with("jdbc:h2:mem:")
        || url.starts_with("jdbc:hsqldb:mem:")
        || url.contains(":memory:")
        || url.starts_with("jdbc:derby:memory:")
}

/// Where the path of a database in a file stands in its address, and what its
/// files are called.
fn file_in(url: &str) -> Option<(std::ops::Range<usize>, &'static [&'static str])> {
    let (head, end, names): (&str, char, &[&str]) = if url.starts_with("jdbc:sqlite:") {
        ("jdbc:sqlite:", '?', &[""])
    } else if url.starts_with("jdbc:h2:") {
        ("jdbc:h2:", ';', &[".mv.db", ".h2.db"])
    } else if url.starts_with("jdbc:hsqldb:file:") {
        ("jdbc:hsqldb:", ';', &[".script"])
    } else {
        return None;
    };
    let mut from = head.len();
    if url.get(from..)?.starts_with("file:") {
        from += 5;
    }
    let rest = url.get(from..)?;
    let path = rest.split(end).next().unwrap_or("");
    // Another way to it (`tcp:`, `mem:`, `:resource:`), not the letter of a disk.
    if path.is_empty() || path.find(':').is_some_and(|i| i != 1) {
        return None;
    }
    Some((from..from + path.len(), names))
}

/// The address of a database in a file with its whole path. A service means a
/// path from the folder it runs in; the first of `folders` that has the file
/// counts. Without the file it is an error: the drivers would make an empty one.
///
/// # Errors
/// What is missing, in words.
pub fn placed(url: &str, folders: &[PathBuf], home: Option<&Path>) -> Result<String, String> {
    let Some((at, names)) = file_in(url) else {
        return Ok(url.to_owned());
    };
    let path = url.get(at.clone()).unwrap_or("");
    let there = |p: &Path| {
        names.iter().any(|n| {
            let mut f = p.as_os_str().to_owned();
            f.push(n);
            Path::new(&f).is_file()
        })
    };
    let own = path
        .strip_prefix("~/")
        .and_then(|p| home.map(|h| h.join(p)))
        .or_else(|| {
            let p = Path::new(path);
            (p.is_absolute() || p.has_root()).then(|| p.to_path_buf())
        });
    let tries: Vec<PathBuf> = match own {
        Some(p) => vec![p],
        None => {
            let p: PathBuf = Path::new(path)
                .components()
                .filter(|c| !matches!(c, std::path::Component::CurDir))
                .collect();
            folders.iter().map(|f| f.join(&p)).collect()
        }
    };
    if tries.is_empty() {
        return Err(format!("`{path}` needs its whole path here"));
    }
    match tries.iter().find(|p| there(p)) {
        Some(p) => {
            let mut out = url.to_owned();
            out.replace_range(at, &p.to_string_lossy());
            Ok(out)
        }
        None => {
            let mut folders: Vec<String> = Vec::new();
            for f in tries.iter().filter_map(|p| p.parent()) {
                let f = f.display().to_string();
                if !folders.contains(&f) {
                    folders.push(f);
                }
            }
            let name = Path::new(path)
                .file_name()
                .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
            Err(format!(
                "there is no database file `{name}` in {}",
                folders.join(" or ")
            ))
        }
    }
}

/// The address without a password in it.
#[must_use]
pub fn shown(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    // `user:password@` before the machine.
    let head = url.find("//").map_or(0, |i| i + 2);
    let end = url
        .get(head..)
        .and_then(|r| r.find(['/', '?', ';']))
        .map_or(url.len(), |i| head + i);
    let mut from = 0;
    if head > 0
        && let Some(at) = url.get(head..end).and_then(|h| h.rfind('@'))
        && let Some(colon) = url.get(head..head + at).and_then(|u| u.find(':'))
    {
        out.push_str(url.get(..=head + colon).unwrap_or(""));
        out.push('…');
        from = head + at;
    }
    let mut rest = url.get(from..).unwrap_or("");
    while let Some(eq) = rest.find('=') {
        let (name, value) = rest.split_at(eq + 1);
        out.push_str(name);
        let word = name
            .trim_end_matches('=')
            .rsplit(['?', '&', ';', ':', '('])
            .next()
            .unwrap_or("")
            .to_lowercase();
        let end = value.find(['&', ';', ')']).unwrap_or(value.len());
        let (v, after) = value.split_at(end);
        if ["password", "pwd", "secret", "token", "passphrase"]
            .iter()
            .any(|w| word.contains(w))
            && !v.is_empty()
        {
            out.push('…');
        } else {
            out.push_str(v);
        }
        rest = after;
    }
    out.push_str(rest);
    // Oracle: `thin:user/password@host`.
    if let Some(t) = out.strip_prefix("jdbc:oracle:thin:")
        && let Some((who, at)) = t.split_once('@')
        && let Some((user, pw)) = who.split_once('/')
        && !pw.is_empty()
    {
        return format!("jdbc:oracle:thin:{user}/…@{at}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_looked_for_where_the_service_runs() {
        let t = std::env::temp_dir().join(format!("placed-{}", std::process::id()));
        let (run, module) = (t.join("run"), t.join("module"));
        std::fs::create_dir_all(run.join("data")).unwrap();
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("c.db"), "").unwrap();
        std::fs::write(run.join("data/a.mv.db"), "").unwrap();
        let folders = [run.clone(), module.clone()];
        let go = |u: &str| placed(u, &folders, Some(&run));
        for (from, to) in [
            (
                "jdbc:sqlite:c.db?journal_mode=WAL",
                format!(
                    "jdbc:sqlite:{}?journal_mode=WAL",
                    module.join("c.db").display()
                ),
            ),
            (
                "jdbc:sqlite:file:./c.db",
                format!("jdbc:sqlite:file:{}", module.join("c.db").display()),
            ),
            (
                "jdbc:h2:./data/a;MODE=MySQL",
                format!("jdbc:h2:{};MODE=MySQL", run.join("data/a").display()),
            ),
            (
                "jdbc:h2:file:~/data/a",
                format!("jdbc:h2:file:{}", run.join("data/a").display()),
            ),
        ] {
            assert_eq!(go(from).unwrap(), to);
        }
        for same in [
            "jdbc:h2:tcp://db/a",
            "jdbc:h2:mem:a",
            "jdbc:sqlite::memory:",
            "jdbc:postgresql://db/a",
        ] {
            assert_eq!(go(same).unwrap(), same);
        }
        let e = go("jdbc:sqlite:gone.db").unwrap_err();
        assert!(
            e.contains("no database file `gone.db`") && e.contains("module"),
            "{e}"
        );
        assert!(
            placed("jdbc:sqlite:c.db", &[], None)
                .unwrap_err()
                .contains("whole path")
        );
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn local_only_when_every_machine_is_this_one() {
        for u in [
            "jdbc:postgresql://localhost:5432/a",
            "jdbc:postgresql://127.0.0.1/a?ssl=false",
            "jdbc:mysql://[::1]:3306/a",
            "jdbc:h2:mem:a",
            "jdbc:h2:file:./data/a",
            "jdbc:sqlite:/tmp/a.db",
            "jdbc:oracle:thin:@localhost:1521:xe",
            "jdbc:sqlserver://localhost;databaseName=a",
        ] {
            assert!(is_local(u), "{u}");
        }
        for u in [
            "jdbc:postgresql://db.example.org/a",
            "jdbc:postgresql://localhost,db2:5432/a",
            "jdbc:postgresql://localhost@db.example.org/a",
            "jdbc:postgresql:a",
            "jdbc:oracle:thin:@PROD",
            "jdbc:oracle:thin:@(DESCRIPTION=(HOST=localhost))",
            "jdbc:h2:tcp://db/a",
            "jdbc:mysql://address=(host=db)(port=1)/a",
            "nonsense",
        ] {
            assert!(!is_local(u), "{u}");
        }
    }

    #[test]
    fn a_password_in_the_address_is_not_shown() {
        for (u, want) in [
            (
                "jdbc:postgresql://h/a?user=u&password=p1&ssl=true",
                "jdbc:postgresql://h/a?user=u&password=…&ssl=true",
            ),
            ("jdbc:mysql://u:p1@h:1/a", "jdbc:mysql://u:…@h:1/a"),
            (
                "jdbc:sqlserver://h;user=u;password=p1;x=1",
                "jdbc:sqlserver://h;user=u;password=…;x=1",
            ),
            (
                "jdbc:oracle:thin:u/p1@h:1521:xe",
                "jdbc:oracle:thin:u/…@h:1521:xe",
            ),
            (
                "jdbc:h2:mem:a;DB_CLOSE_DELAY=-1",
                "jdbc:h2:mem:a;DB_CLOSE_DELAY=-1",
            ),
        ] {
            assert_eq!(shown(u), want);
        }
    }

    #[test]
    fn engines_are_known_by_their_address() {
        assert_eq!(
            engine_of("jdbc:postgresql://h/a").map(|e| e.name),
            Some("PostgreSQL")
        );
        assert!(engine_of("jdbc:other:x").is_none() && engine_of("http://h").is_none());
        assert!(in_memory("jdbc:h2:mem:a") && !in_memory("jdbc:h2:file:a"));
    }
}
