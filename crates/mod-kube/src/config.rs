//! What a kubeconfig says, without its secrets.

use serde::Serialize;
use yaml_rust2::{Yaml, YamlLoader};

/// One context of a kubeconfig: a cluster, who signs in and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Context {
    pub name: String,
    pub cluster: String,
    pub server: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// `certificate`, `token`, `password`, `command`, or nothing known.
    pub sign_in: &'static str,
    /// The program that is run on this computer to sign in, with what it is told.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// The certificate of the server is not checked.
    pub insecure: bool,
    /// The one the file is set to.
    pub current: bool,
    #[serde(skip)]
    pub user: String,
}

fn list<'a>(doc: &'a Yaml, key: &str) -> &'a [Yaml] {
    doc[key].as_vec().map_or(&[], Vec::as_slice)
}
fn text(y: &Yaml) -> String {
    match y {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        _ => String::new(),
    }
}
fn named<'a>(doc: &'a Yaml, list_key: &str, name: &str) -> Option<&'a Yaml> {
    list(doc, list_key)
        .iter()
        .find(|y| text(&y["name"]) == name)
}

/// The word after a flag that carries something secret is not shown.
fn quiet(words: &[String]) -> String {
    let secret = |w: &str| {
        let w = w.to_ascii_lowercase();
        w.starts_with('-')
            && ["token", "password", "secret", "key"]
                .iter()
                .any(|s| w.contains(s))
    };
    let mut hide = false;
    let mut out = Vec::new();
    for w in words {
        if hide {
            out.push("…".to_owned());
            hide = false;
        } else if secret(w) {
            match w.split_once('=') {
                Some((flag, _)) => out.push(format!("{flag}=…")),
                None => {
                    out.push(w.clone());
                    hide = true;
                }
            }
        } else {
            out.push(w.clone());
        }
    }
    let line = out.join(" ");
    if line.chars().count() > 300 {
        line.chars().take(300).chain(['…']).collect()
    } else {
        line
    }
}

/// Whether a command holds something secret and must not be kept.
#[must_use]
pub fn has_secret(command: &str) -> bool {
    let words: Vec<String> = command.split_whitespace().map(str::to_owned).collect();
    quiet(&words).contains('…')
        || command.contains("Bearer ")
        || command.contains("://") && {
            // `https://user:password@host`
            command
                .split("://")
                .skip(1)
                .any(|r| r.split(['/', ' ']).next().is_some_and(|h| h.contains('@')))
        }
}

/// The contexts of a kubeconfig, the one it is set to first.
///
/// # Errors
/// In plain words, when the text is no kubeconfig.
pub fn contexts(content: &str) -> Result<Vec<Context>, String> {
    let docs = YamlLoader::load_from_str(content.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("This is no valid YAML: {e}"))?;
    let Some(doc) = docs.first().filter(|d| !d["contexts"].is_badvalue()) else {
        return Err("This is no kubeconfig: it names no contexts.".to_owned());
    };
    let current = text(&doc["current-context"]);
    let mut out: Vec<Context> = list(doc, "contexts")
        .iter()
        .map(|c| {
            let of = &c["context"];
            let (cluster, user) = (text(&of["cluster"]), text(&of["user"]));
            let at = named(doc, "clusters", &cluster).map(|c| &c["cluster"]);
            let who = named(doc, "users", &user).map(|u| &u["user"]);
            let has = |key: &str| who.is_some_and(|w| !w[key].is_badvalue());
            let exec = who.map(|w| &w["exec"]).filter(|e| !e.is_badvalue());
            let mut words = Vec::new();
            if let Some(e) = exec {
                words.push(text(&e["command"]));
                words.extend(list(e, "args").iter().map(text));
            } else if let Some(cmd) = who
                .map(|w| &w["auth-provider"]["config"]["cmd-path"])
                .filter(|c| !c.is_badvalue())
            {
                words.push(text(cmd));
            }
            let name = text(&c["name"]);
            Context {
                current: name == current,
                server: at.map(|a| text(&a["server"])).unwrap_or_default(),
                insecure: at.is_some_and(|a| a["insecure-skip-tls-verify"].as_bool() == Some(true)),
                namespace: text(&of["namespace"]),
                sign_in: if !words.is_empty() {
                    "command"
                } else if has("client-certificate-data") || has("client-certificate") {
                    "certificate"
                } else if has("token") || has("tokenFile") {
                    "token"
                } else if has("username") {
                    "password"
                } else {
                    ""
                },
                command: quiet(&words),
                name,
                cluster,
                user,
            }
        })
        .filter(|c| !c.name.is_empty())
        .collect();
    if out.is_empty() {
        return Err("This kubeconfig has no context, so it leads to no cluster.".to_owned());
    }
    out.sort_by_key(|c| !c.current);
    Ok(out)
}

/// A small file that goes in front of the real one: it chooses the context and
/// the namespace, and holds no secret.
#[must_use]
pub fn overlay(c: &Context, namespace: &str) -> String {
    let mut of = serde_json::json!({"cluster": c.cluster, "user": c.user});
    if !namespace.is_empty() {
        of["namespace"] = serde_json::json!(namespace);
    }
    // JSON is YAML too.
    serde_json::json!({
        "apiVersion": "v1",
        "kind": "Config",
        "current-context": c.name,
        "contexts": [{"name": c.name, "context": of}],
    })
    .to_string()
}

/// A name the cluster may have given: nothing that `kubectl` takes for a flag.
#[must_use]
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':'))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const TWO: &str = r#"
apiVersion: v1
kind: Config
current-context: prod
clusters:
- name: a
  cluster: {server: "https://a.example.com", insecure-skip-tls-verify: true}
- name: b
  cluster: {server: "https://b.example.com"}
users:
- name: cert
  user: {client-certificate-data: AAA, client-key-data: BBB}
- name: cloud
  user:
    exec:
      command: aws
      args: [eks, get-token, --cluster-name, shop, --token, hidden-word]
contexts:
- name: test
  context: {cluster: a, user: cert, namespace: shop}
- name: prod
  context: {cluster: b, user: cloud}
"#;

    #[test]
    fn contexts_are_told_without_secrets() {
        let all = contexts(TWO).unwrap();
        assert_eq!(all[0].name, "prod");
        assert!(all[0].current);
        assert_eq!(all[0].sign_in, "command");
        assert_eq!(
            all[0].command,
            "aws eks get-token --cluster-name shop --token …"
        );
        assert_eq!(
            (all[1].sign_in, all[1].insecure, all[1].namespace.as_str()),
            ("certificate", true, "shop")
        );
        let told = serde_json::to_string(&all).unwrap();
        assert!(!told.contains("BBB") && !told.contains("hidden-word"));
    }

    #[test]
    fn what_is_no_kubeconfig_is_said() {
        assert!(contexts("a: 1").unwrap_err().contains("no kubeconfig"));
        assert!(contexts("contexts: []").unwrap_err().contains("no context"));
        assert!(contexts("a: [").unwrap_err().contains("YAML"));
    }

    #[test]
    fn an_overlay_chooses_and_holds_no_secret() {
        let c = &contexts(TWO).unwrap()[1];
        let o = overlay(c, "other");
        let back = YamlLoader::load_from_str(&o).unwrap();
        assert_eq!(back[0]["current-context"].as_str(), Some("test"));
        assert_eq!(
            back[0]["contexts"][0]["context"]["namespace"].as_str(),
            Some("other")
        );
        assert!(!o.contains("AAA"));
    }

    #[test]
    fn commands_with_secrets_are_known() {
        assert!(!has_secret(
            "aws eks update-kubeconfig --name shop --region eu-west-1"
        ));
        assert!(has_secret("tool login --password abc"));
        assert!(has_secret("curl https://me:abc@host/config"));
        assert!(!has_secret("curl https://host/config@2"));
        assert!(is_name("shop-1.2") && !is_name("--all") && !is_name("a b"));
    }
}
