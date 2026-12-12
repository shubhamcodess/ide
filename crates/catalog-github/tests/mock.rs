#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A mocked GitHub API: no network, counts requests and honours ETags.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use catalog_github::{CatalogError, Filter, GitHubSource};
use core_secrets::Secret;
use serde_json::json;

struct Mock {
    base: String,
    hits: Arc<AtomicUsize>,
    repos: Arc<Mutex<Vec<serde_json::Value>>>,
}

fn repo(i: usize) -> serde_json::Value {
    let org = if i.is_multiple_of(2) {
        "acme"
    } else {
        "globex"
    };
    json!({
        "full_name": format!("{org}/svc-{i:03}"), "name": format!("svc-{i:03}"),
        "owner": {"login": org}, "default_branch": "main",
        "topics": if i.is_multiple_of(5) { vec!["payments"] } else { vec![] },
        "archived": i.is_multiple_of(17), "pushed_at": "2026-12-01T00:00:00Z", "size": i,
        "language": if i.is_multiple_of(3) { "Kotlin" } else { "Java" },
        "clone_url": format!("https://github.example/{org}/svc-{i:03}.git"),
        "ssh_url": null, "private": true, "fork": false, "description": null
    })
}

fn serve(count: usize, token: &'static str) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let repos = Arc::new(Mutex::new((0..count).map(repo).collect::<Vec<_>>()));
    let (h, r, b) = (Arc::clone(&hits), Arc::clone(&repos), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let (mut auth, mut inm) = (String::new(), None);
            loop {
                let mut hdr = String::new();
                if reader.read_line(&mut hdr).unwrap() == 0 || hdr.trim().is_empty() {
                    break;
                }
                let (k, v) = hdr.split_once(':').unwrap();
                match k.to_ascii_lowercase().as_str() {
                    "authorization" => auth = v.trim().to_owned(),
                    "if-none-match" => inm = Some(v.trim().to_owned()),
                    _ => {}
                }
            }
            h.fetch_add(1, Ordering::SeqCst);
            let respond = |stream: &mut std::net::TcpStream,
                           status: &str,
                           headers: &str,
                           body: &str| {
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                    body.len()
                );
            };
            if auth != format!("Bearer {token}") {
                respond(&mut stream, "401 Unauthorized", "", "{}");
                continue;
            }
            let page: usize = path
                .split("&page=")
                .nth(1)
                .and_then(|p| p.parse().ok())
                .unwrap_or(1);
            let all = r.lock().unwrap().clone();
            let chunk: Vec<_> = all
                .iter()
                .skip((page - 1) * 100)
                .take(100)
                .cloned()
                .collect();
            let body = serde_json::to_string(&chunk).unwrap();
            let etag = format!("\"{:x}\"", body.len() * 31 + chunk.len());
            let mut headers = format!(
                "ETag: {etag}\r\nX-RateLimit-Remaining: 4999\r\nContent-Type: application/json\r\n"
            );
            if page * 100 < all.len() {
                headers.push_str(&format!(
                    "Link: <{b}/user/repos?page={}>; rel=\"next\"\r\n",
                    page + 1
                ));
            }
            if inm.as_deref() == Some(etag.as_str()) {
                respond(
                    &mut stream,
                    "304 Not Modified",
                    &headers.replace("Content-Type: application/json\r\n", ""),
                    "",
                );
            } else {
                respond(&mut stream, "200 OK", &headers, &body);
            }
        }
    });
    Mock { base, hits, repos }
}

#[test]
fn sync_pages_etags_filters_and_errors() {
    let mock = serve(230, "t0ken");
    let tmp = tempfile::tempdir().unwrap();
    let source = GitHubSource::new(&format!("{}/", mock.base), tmp.path().join("cache/gh.json"));
    let token = Secret::new("t0ken");

    let (repos, report) = source.sync(&token).unwrap();
    assert_eq!(repos.len(), 230);
    assert_eq!((report.pages, report.not_modified), (3, 0));
    assert_eq!(report.rate_remaining, Some(4999));

    // Unchanged: every page is a 304.
    let (repos, report) = source.sync(&token).unwrap();
    assert_eq!((repos.len(), report.not_modified), (230, 3));

    // One new repo changes only the last page.
    mock.repos.lock().unwrap().push(repo(230));
    let (repos, report) = source.sync(&token).unwrap();
    assert_eq!((repos.len(), report.not_modified), (231, 2));
    assert_eq!(source.cached().len(), 231);

    let f = Filter {
        owner: Some("ACME".into()),
        language: Some("kotlin".into()),
        archived: Some(false),
        ..Filter::default()
    };
    let n = repos.iter().filter(|r| f.matches(r)).count();
    assert!(n > 0 && n < 231);
    let topic = Filter {
        topic: Some("payments".into()),
        name: Some("svc-01".into()),
        ..Filter::default()
    };
    assert!(
        repos
            .iter()
            .filter(|r| topic.matches(r))
            .all(|r| r.full_name.contains("svc-01"))
    );

    let before = mock.hits.load(Ordering::SeqCst);
    assert!(matches!(
        source.sync(&Secret::new("wrong")),
        Err(CatalogError::Unauthorized(401))
    ));
    assert_eq!(mock.hits.load(Ordering::SeqCst), before + 1);
    assert_eq!(source.cached().len(), 231, "failed sync keeps the cache");
}
