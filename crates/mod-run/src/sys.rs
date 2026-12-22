//! Small probes of the machine: physical memory, process memory and CPU,
//! free ports.

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::time::Duration;

/// Physical memory in MB, if it can be read (shared with the
/// language-server module through `mod-toolchains`).
#[must_use]
pub fn physical_mb() -> Option<u64> {
    mod_toolchains::machine::physical_mb()
}

/// Memory and CPU of one process tree.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    /// Resident memory of the process and its children, in MB.
    pub rss_mb: u64,
    /// CPU percent as the OS reports it (on Linux and macOS `ps` gives the
    /// average since the process started).
    pub cpu: Option<f64>,
}

/// Usage of each requested process and its descendants.
#[must_use]
pub fn usage(pids: &[u32]) -> HashMap<u32, Usage> {
    let mut out = HashMap::new();
    if pids.is_empty() {
        return out;
    }
    if cfg!(unix) {
        let Ok(o) = Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,rss=,%cpu="])
            .output()
        else {
            return out;
        };
        let rows = parse_ps(&String::from_utf8_lossy(&o.stdout));
        for &pid in pids {
            out.insert(pid, tree_usage(&rows, pid));
        }
    } else if cfg!(windows) {
        let Ok(o) = Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
        else {
            return out;
        };
        let mem = parse_tasklist(&String::from_utf8_lossy(&o.stdout));
        for &pid in pids {
            if let Some(kb) = mem.get(&pid) {
                out.insert(
                    pid,
                    Usage {
                        rss_mb: kb / 1024,
                        cpu: None,
                    },
                );
            }
        }
    }
    out
}

/// Resident memory, in MB, of `root`'s process tree without the trees of
/// `exclude`: what the IDE's other processes use (the daemon itself,
/// language servers, build jobs). Zero where it cannot be read (Windows,
/// where `tasklist` has no parent ids).
#[must_use]
pub fn others_mb(root: u32, exclude: &[u32]) -> u64 {
    if !cfg!(unix) {
        return 0;
    }
    let Ok(o) = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,rss=,%cpu="])
        .output()
    else {
        return 0;
    };
    let rows = parse_ps(&String::from_utf8_lossy(&o.stdout));
    others_of(&rows, root, exclude)
}

fn others_of(rows: &[(u32, u32, u64, f64)], root: u32, exclude: &[u32]) -> u64 {
    let all = tree_kb(rows, root);
    let skipped: u64 = exclude.iter().map(|&p| tree_kb(rows, p)).sum();
    all.saturating_sub(skipped) / 1024
}

fn tree_kb(rows: &[(u32, u32, u64, f64)], root: u32) -> u64 {
    let mut stack = vec![root];
    let mut seen = Vec::new();
    let mut kb = 0;
    while let Some(p) = stack.pop() {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p);
        for &(pid, ppid, rss, _) in rows {
            if pid == p {
                kb += rss;
            } else if ppid == p {
                stack.push(pid);
            }
        }
    }
    kb
}

/// `(pid, ppid, rss_kb, cpu)` rows.
fn parse_ps(text: &str) -> Vec<(u32, u32, u64, f64)> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((
                f.next()?.parse().ok()?,
                f.next()?.parse().ok()?,
                f.next()?.parse().ok()?,
                f.next()?.replace(',', ".").parse().ok()?,
            ))
        })
        .collect()
}

fn tree_usage(rows: &[(u32, u32, u64, f64)], root: u32) -> Usage {
    let mut stack = vec![root];
    let mut seen = Vec::new();
    let (mut kb, mut cpu, mut found) = (0u64, 0f64, false);
    while let Some(p) = stack.pop() {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p);
        for &(pid, ppid, rss, c) in rows {
            if pid == p {
                kb += rss;
                cpu += c;
                found = true;
            } else if ppid == p {
                stack.push(pid);
            }
        }
    }
    Usage {
        rss_mb: kb / 1024,
        cpu: found.then_some(cpu),
    }
}

/// pid → memory in KB from `tasklist /FO CSV /NH`.
fn parse_tasklist(text: &str) -> HashMap<u32, u64> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split("\",\"").map(|c| c.trim_matches('"')).collect();
        if cols.len() >= 5
            && let Ok(pid) = cols[1].parse::<u32>()
        {
            let digits: String = cols[4].chars().filter(char::is_ascii_digit).collect();
            if let Ok(kb) = digits.parse::<u64>() {
                m.insert(pid, kb);
            }
        }
    }
    m
}

/// A port nothing listens on right now (the OS picks it).
#[must_use]
pub fn free_port() -> Option<u16> {
    let l = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    l.local_addr().ok().map(|a| a.port())
}

/// Whether something accepts connections on a local port.
#[must_use]
pub fn port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

/// Heap in use, in MB, from the tools of the JDK (its `bin`) that runs the process.
/// `jstat` is asked first; until the first collection it can say zero for
/// everything, and then `jcmd` looks at the heap itself.
#[must_use]
pub fn heap_used_mb(bin: &std::path::Path, pid: u32) -> Option<u64> {
    let ask = |tool: &str, args: &[&str]| {
        let out = Command::new(bin.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX)))
            .args(args)
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let pid = pid.to_string();
    ask("jstat", &["-gc", &pid])
        .and_then(|t| parse_jstat(&t))
        .or_else(|| ask("jcmd", &[&pid, "GC.heap_info"]).and_then(|t| parse_heap_info(&t)))
}

/// The used size of `GC.heap_info`, one figure per generation or one for the
/// whole heap, as each collector words it (`used 47K`, `used 4M`, `47K used`).
fn parse_heap_info(text: &str) -> Option<u64> {
    let kb = |t: &str| -> Option<u64> {
        let t = t.trim_end_matches(',');
        let (n, unit) = t.split_at(t.len().checked_sub(1)?);
        let n: u64 = n.parse().ok()?;
        match unit {
            "K" => Some(n),
            "M" => Some(n * 1024),
            "G" => Some(n * 1024 * 1024),
            _ => None,
        }
    };
    let mut used = 0;
    for line in text.lines().map(str::trim_start) {
        // Class metadata is not heap; lines in percent repeat part of a generation.
        if line.contains('%') || line.starts_with("Metaspace") || line.starts_with("class space") {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(i) = words.iter().position(|w| *w == "used") else {
            continue;
        };
        let after = words.get(i + 1).and_then(|w| kb(w));
        used += after
            .or_else(|| i.checked_sub(1).and_then(|b| kb(words[b])))
            .unwrap_or(0);
    }
    (used > 0).then(|| used.div_ceil(1024))
}

fn parse_jstat(text: &str) -> Option<u64> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head: Vec<&str> = lines.next()?.split_whitespace().collect();
    let vals: Vec<&str> = lines.next()?.split_whitespace().collect();
    let get = |name: &str| -> f64 {
        head.iter()
            .position(|h| *h == name)
            .and_then(|i| vals.get(i))
            .and_then(|v| v.replace(',', ".").parse().ok())
            .unwrap_or(0.0)
    };
    let used_kb = get("S0U") + get("S1U") + get("EU") + get("OU");
    if used_kb <= 0.0 {
        return None;
    }
    // Rounded up; jstat reports KB as decimals.
    Some(((used_kb / 1024.0).ceil()).max(0.0) as u64)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parses_probes() {
        let rows =
            parse_ps("  10     1  2048  1.5\n  11    10  1024  0.5\n  12    99  4096  9.0\n");
        let u = tree_usage(&rows, 10);
        assert_eq!(u.rss_mb, 3);
        assert!((u.cpu.unwrap() - 2.0).abs() < 1e-9);
        assert_eq!(tree_usage(&rows, 77).cpu, None);
        let big = parse_ps("1 0 4096 0\n2 1 102400 0\n3 2 204800 0\n4 1 51200 0\n");
        assert_eq!(others_of(&big, 1, &[2]), (4096 + 51200) / 1024);
        let t = parse_tasklist("\"java.exe\",\"4242\",\"Console\",\"1\",\"123,456 K\"\n");
        assert_eq!(t[&4242], 123_456);
        let j = "    S0C    S1C    S0U    S1U      EC       EU        OC         OU       MC     MU\n 0.0   0.0    0.0    0.0   8192.0   2048.0    20480.0     1024.0  9000.0 8000.0\n";
        assert_eq!(parse_jstat(j), Some(3));
        assert_eq!(
            parse_jstat(&j.replace("2048.0", "0.0").replace("1024.0", "0.0")),
            None
        );
    }

    #[test]
    fn heap_info_of_each_collector() {
        for (text, mb) in [
            (
                "7:\nDefNew     total 19648K, used 3145K [0x0, 0x1)\n eden space 17472K,  18% used [0x0)\nTenured    total 43712K, used 1070K [0x0)\n Metaspace       used 9000K, committed 9100K\n  class space    used 900K, committed 950K\n",
                Some(5),
            ),
            (
                "7:\ngarbage-first heap   total reserved 131072K, committed 131072K, used 4734K [0x0)\n",
                Some(5),
            ),
            (
                "7:\nZHeap            used 4M, capacity 128M, max capacity 128M\n",
                Some(4),
            ),
            (
                "7:\nShenandoah Heap\n 128M max, 128M soft max, 128M committed, 3328K used\n",
                Some(4),
            ),
            ("7:\nno such process\n", None),
        ] {
            assert_eq!(parse_heap_info(text), mb, "{text}");
        }
    }

    #[test]
    fn ports() {
        let p = free_port().unwrap();
        assert!(!port_open(p));
        let l = TcpListener::bind(("127.0.0.1", p)).unwrap();
        assert!(port_open(p));
        drop(l);
    }
}
