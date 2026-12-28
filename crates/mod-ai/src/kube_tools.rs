//! Connections to clusters from a session: an agent finds a cluster with the
//! person's own program, keeps the connection in the IDE, and has the person
//! sign in, in a terminal that they see. No secret goes through the agent: it
//! hears whether the sign-in holds, never with what.

use std::time::{Duration, Instant};

use plugin_sdk::ModuleContext;
use serde_json::{Value, json};

use crate::does::{At, Do, R, rows, s};

/// How long a person may take to sign in before the agent hears that they
/// have not yet.
const SIGN_IN: Duration = Duration::from_secs(240);
/// Setting: more commands that may be typed to sign in, as they are.
const MORE: &str = "ai.tools.sign_in_commands";

/// Commands that sign in and do nothing else: all that `kube_sign_in` types.
const LOGINS: &[&str] = &[
    "gcloud auth login",
    "gcloud auth application-default login",
    "aws sso login",
    "az login",
    "oc login",
    "tsh login",
    "doctl auth init",
];

/// Whether a command only signs in, and brings no secret along.
fn only_signs_in(command: &str, more: &[String]) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    let known = |l: &str| {
        let l: Vec<&str> = l.split_whitespace().collect();
        !l.is_empty() && words.starts_with(&l)
    };
    let plain = command
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " ._:/=@-".contains(c));
    plain
        && !brings_secret(command)
        && (LOGINS.iter().any(|l| known(l)) || more.iter().any(|m| known(m)))
}

/// Whether a word of a command looks like a password, a token or a key.
fn brings_secret(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    let tells = ["password", "passwd", "token", "secret", "key"];
    // Elsewhere these are something harmless.
    let short = words.contains(&"login") && words.iter().any(|w| ["-p", "-u"].contains(w));
    short
        || words.iter().any(|w| {
            let w = w.trim_start_matches("--").to_lowercase();
            tells
                .iter()
                .any(|t| w == *t || w.starts_with(&format!("{t}=")))
                || w.contains("key-file")
                || w.contains("cred-file")
                || w.contains("client-secret")
        })
}

/// What signs in again where a kubeconfig has this program run.
fn login_of(runs: &str) -> Option<String> {
    let words: Vec<&str> = runs.split_whitespace().collect();
    let program = words.first()?.rsplit(['/', '\\']).next()?;
    let program = program.trim_end_matches(".exe");
    let given = |name: &str| {
        let i = words.iter().position(|w| *w == name)?;
        words.get(i + 1).copied()
    };
    Some(match program {
        "gke-gcloud-auth-plugin" | "gcloud" => "gcloud auth login".to_owned(),
        "aws" => given("--profile").map_or_else(
            || "aws sso login".to_owned(),
            |p| format!("aws sso login --profile {p}"),
        ),
        "kubelogin" | "az" => "az login".to_owned(),
        "tsh" => "tsh login".to_owned(),
        "doctl" => "doctl auth init".to_owned(),
        _ => return None,
    })
}

/// Whether an answer of a cluster means that the sign-in ran out.
pub(crate) fn signed_out(why: &str) -> bool {
    let w = why.to_lowercase();
    [
        "provide credentials",
        "unauthorized",
        "token has expired",
        "token expired",
        "expiredtoken",
        "sso session",
        "reauth",
        "invalid_grant",
        "logged in",
        "gcloud auth login",
        "az login",
        "active account",
        "refreshing your current auth",
    ]
    .iter()
    .any(|t| w.contains(t))
}

/// `gke_project_region_shop` is `shop`, an ARN what stands behind its slash.
fn short_name(context: &str) -> &str {
    if context.starts_with("gke_") {
        return context.splitn(4, '_').nth(3).unwrap_or(context);
    }
    context.rsplit('/').next().unwrap_or(context)
}

fn sounds_live(name: &str) -> bool {
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|w| matches!(w, "prod" | "production" | "prd" | "live"))
}

fn more_logins(ctx: &ModuleContext) -> Vec<String> {
    let v = ctx.setting(MORE).unwrap_or_default();
    serde_json::from_value(v).unwrap_or_default()
}

impl Do<'_> {
    /// Says beside an error of a cluster what to do about a sign-in.
    pub(crate) fn sign_in_hint(why: String) -> String {
        if signed_out(&why) {
            format!(
                "{why}\n\nThe sign-in to this cluster has run out. Tell the person, call `kube_sign_in` \
                 with this cluster, and go on after it."
            )
        } else {
            why
        }
    }

    pub(crate) async fn kube_test(&self, at: Option<&At>) -> R<String> {
        let at = at.ok_or("which cluster? `kube_clusters` lists them")?;
        let v = self
            .ask("kube.test", json!({ "connection": at.name }))
            .await?;
        Ok(format!(
            "Connected to {}, version {}. {}",
            at.name,
            v["version"].as_str().unwrap_or("not told"),
            if v["sees_pods"] == true {
                "The person may list pods."
            } else {
                "The person is signed in but may not list pods in this namespace: another namespace or a role is needed."
            }
        ))
    }

    /// Finds the cluster and keeps the connection.
    pub(crate) async fn kube_connect(&self) -> R<String> {
        let command = self.text("command").trim();
        if brings_secret(command) {
            return Err(
                "no password, token or key may go through here: the person signs in themself, \
                        see `kube_sign_in`"
                    .to_owned(),
            );
        }
        let (file, found) = (self.text("file"), self.text("found"));
        let (from, contexts) = if found.is_empty() {
            let ask = match (command, file) {
                ("", "") => json!({}),
                ("", f) => json!({ "path": f }),
                (c, _) => json!({ "command": c }),
            };
            let v = self.ask("kube.look", ask).await?;
            let from = match (v["pending"].as_str(), v["path"].as_str()) {
                (Some(id), _) => json!({ "pending": id }),
                (_, Some(p)) => json!({ "path": p }),
                _ => json!({ "usual": true }),
            };
            (from, rows(&v, "contexts").to_vec())
        } else {
            (json!({ "pending": found }), Vec::new())
        };
        let mut context = self.text("context").to_owned();
        if context.is_empty() && contexts.len() == 1 {
            context = s(&contexts[0], "name").to_owned();
        }
        let there = found.is_empty() && !contexts.iter().any(|c| s(c, "name") == context);
        if context.is_empty() || there {
            let list: Vec<Value> = contexts
                .iter()
                .map(|c| json!({ "context": c["name"], "namespace": c["namespace"], "signs_in_with": c["sign_in"] }))
                .collect();
            if list.is_empty() {
                return Err(
                    "no cluster was found there. Ask the person where it runs, and use the \
                            command that fetches its kubeconfig."
                        .to_owned(),
                );
            }
            return Ok(format!(
                "Nothing is saved yet. Ask the person which one they mean, then call this again with \
                 `context`{}.\n{}",
                from["pending"]
                    .as_str()
                    .map_or_else(String::new, |id| format!(" and `found`: \"{id}\"")),
                json!(list)
            ));
        }
        let name = match self.text("name").trim() {
            "" => short_name(&context),
            n => n,
        };
        let production = self.yes("production") || sounds_live(name) || sounds_live(&context);
        let connection = json!({
            "name": name, "context": context, "namespace": self.text("namespace"),
            "production": production, "command": command,
        });
        self.ask(
            "kube.save",
            json!({ "connection": connection, "from": from }),
        )
        .await?;
        if let Some(id) = from["pending"].as_str() {
            let _ = self.ask("kube.look", json!({ "forget": id })).await;
        }
        let state = match self.ask("kube.test", json!({ "connection": name })).await {
            Ok(_) => "It answers.".to_owned(),
            Err(e) => format!("It does not answer yet: {}", Self::sign_in_hint(e)),
        };
        Ok(format!(
            "Saved as `{name}`{}. It is in the Kubernetes panel of the person, too. {state}",
            if production {
                ", marked as production"
            } else {
                ""
            }
        ))
    }

    /// The command that the person signs in with; checked before anybody is asked.
    pub(crate) async fn login_command(&self, at: Option<&At>) -> R<String> {
        let more = more_logins(self.ctx);
        let given = self.text("command").trim();
        if !given.is_empty() {
            return if only_signs_in(given, &more) {
                Ok(given.to_owned())
            } else {
                Err(format!(
                    "`{given}` is not a command that only signs in, or it holds a secret. Known: {}. \
                     For another one, ask the person to type it in a terminal.",
                    LOGINS.join(", ")
                ))
            };
        }
        let at = at.ok_or("name the cluster, or the `command` that signs in")?;
        let list = self.ask("kube.list", json!({})).await?;
        let all = rows(&list, "connections");
        let of = all.iter().find(|c| s(c, "name") == at.name);
        let runs = of.map(|c| s(c, "runs")).unwrap_or_default();
        login_of(runs).filter(|c| only_signs_in(c, &more)).ok_or_else(|| {
            "it is not known what signs in to this cluster. Ask the person, and give it as `command`."
                .to_owned()
        })
    }

    /// Types the command, waits for the person, and says whether it holds now.
    pub(crate) async fn kube_sign_in(&self, at: Option<&At>) -> R<String> {
        let command = self.login_command(at).await?;
        let id = self.terminal().await?;
        let v = self
            .ask("terminal.run", json!({ "id": id, "text": command }))
            .await?;
        let mut from = v["from"].as_u64().unwrap_or(0);
        let began = Instant::now();
        loop {
            let q = json!({ "id": id, "from": from, "wait_ms": 20_000 });
            let v = self.ask("terminal.said", q).await?;
            from = v["next"].as_u64().unwrap_or(from);
            if v["busy"] != true || v["ended"] == true {
                break;
            }
            if began.elapsed() > SIGN_IN {
                return Ok(format!(
                    "[terminal {id}]\nThe person has not finished signing in. Ask them to, and call \
                     `kube_test` when they say that it is done."
                ));
            }
        }
        // What the terminal said stays there: some programs print codes.
        let Some(at) = at else {
            return Ok(format!(
                "[terminal {id}]\n`{command}` has ended. Go on with the connection."
            ));
        };
        match self.kube_test(Some(at)).await {
            Ok(t) => Ok(format!("[terminal {id}]\nSigned in. {t}")),
            Err(e) => Err(format!(
                "[terminal {id}]\nThe command has ended, but the cluster still does not answer: {e}"
            )),
        }
    }

    pub(crate) async fn kube_forward(&self, at: Option<&At>) -> R<String> {
        let at = at.ok_or("which cluster?")?;
        let v = self
            .ask(
                "kube.forward",
                json!({
                    "connection": at.name, "namespace": self.given("namespace"),
                    "kind": self.text("kind"), "name": self.text("name"),
                    "port": self.args.get("port"), "local": self.args.get("local"),
                }),
            )
            .await?;
        Ok(format!(
            "{v}\nIt goes on until the person ends it in the Kubernetes panel."
        ))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_sign_in_is_typed() {
        for ok in [
            "gcloud auth login",
            "gcloud auth login --no-launch-browser",
            "aws sso login --profile shop-dev",
            "az login --tenant example.org",
        ] {
            assert!(only_signs_in(ok, &[]), "{ok}");
        }
        for no in [
            "gcloud auth login; rm -rf x",
            "gcloud auth login && ls",
            "gcloud projects delete x",
            "gcloud auth loginx",
            "oc login --token=abc",
            "oc login -u me -p made-up",
            "az login --client-secret made-up",
            "gcloud auth login --cred-file=x",
            "aws sso login $(x)",
            "aws sso login\nls",
        ] {
            assert!(!only_signs_in(no, &[]), "{no}");
        }
        let mine = ["corp-login".to_owned()];
        assert!(only_signs_in("corp-login --cluster a", &mine));
        assert!(!only_signs_in("corp-loginx", &mine));
        assert!(!only_signs_in("ls", &[String::new()]));
    }

    #[test]
    fn the_program_of_a_kubeconfig_says_what_signs_in() {
        let of = |r: &str| login_of(r).unwrap();
        assert_eq!(of("/opt/bin/gke-gcloud-auth-plugin"), "gcloud auth login");
        assert_eq!(
            of("aws eks get-token --profile dev"),
            "aws sso login --profile dev"
        );
        assert_eq!(of("C:\\bin\\kubelogin.exe get-token"), "az login");
        assert!(login_of("own-thing").is_none() && login_of("").is_none());
        assert_eq!(short_name("gke_p_europe-west1_shop_a"), "shop_a");
        assert_eq!(short_name("arn:aws:eks:eu:1:cluster/shop"), "shop");
        assert!(sounds_live("shop-prod") && !sounds_live("product"));
        assert!(signed_out(
            "error: You must be logged in to the server (Unauthorized)"
        ));
        assert!(!signed_out("connection refused"));
    }
}
