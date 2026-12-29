//! Why a build tool failed, in words that say what to do about it.

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::Tool;

/// What a person can do about a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Give the build tool a sign-in for a server.
    SignIn,
    /// Work online again.
    Online,
    /// Choose another JDK.
    Jdk,
}

/// A failure that is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    /// What is wrong and what helps, in one or two sentences.
    pub text: String,
    /// What a button can do.
    pub act: Option<Act>,
}

fn find(re: &str, text: &str) -> Option<Vec<String>> {
    let c = Regex::new(re).ok()?.captures(text)?;
    Some(
        c.iter()
            .skip(1)
            .map(|m| m.map_or(String::new(), |m| m.as_str().to_owned()))
            .collect(),
    )
}

/// The server a line speaks of: its id (Maven) and its host.
fn server(line: &str) -> (Option<String>, Option<String>) {
    let id = find(r"(?:from/to|from|to|access) ([\w.\-]+) \(https?://", line)
        .and_then(|v| v.into_iter().next());
    let host = find(r"https?://(?:[^/\s'\x22@]*@)?([\w.\-]+(?::\d+)?)", line)
        .and_then(|v| v.into_iter().next());
    (id, host)
}

fn named(line: &str) -> String {
    match server(line) {
        (Some(id), Some(host)) => format!("The server “{id}” ({host})"),
        (_, Some(host)) => format!("The server {host}"),
        _ => "A server of the build".to_owned(),
    }
}

/// Reads the output of a failed run. `None` when it is none of the known
/// failures: then the tool's own words are the best there are.
#[must_use]
pub fn explain(output: &[String], tool: Tool, java: Option<u32>) -> Option<Trouble> {
    let line = |any: &[&str]| {
        let all = || output.iter().filter(|l| any.iter().any(|a| l.contains(a)));
        // The line that names the server says the most.
        all()
            .find(|l| l.contains("://"))
            .or_else(|| all().next())
            .map(String::as_str)
    };
    let trouble = |text: String, act| Some(Trouble { text, act });
    let runs = java.map_or(String::new(), |j| format!(" It ran with Java {j}."));
    if let Some(l) = output.iter().find_map(|l| {
        find(r"Unsupported class file major version (\d+)", l)
            .and_then(|v| v[0].parse::<u32>().ok())
    }) {
        let which = match tool {
            Tool::Gradle => "The Gradle of this project",
            Tool::Maven => "A plugin of this build",
        };
        return trouble(
            format!(
                "{which} is too old for Java {}. Choose an older JDK, or update it.",
                l.saturating_sub(44)
            ),
            Some(Act::Jdk),
        );
    }
    if let Some(n) = output.iter().find_map(|l| {
        find(
            r"(?:release version |invalid target release: |invalid source release: )(\d+)(?: not supported)?",
            l,
        )
        .map(|v| v[0].clone())
    }) {
        return trouble(
            format!("The build needs Java {n} or newer.{runs} Choose or install such a JDK."),
            Some(Act::Jdk),
        );
    }
    if let Some(n) = output.iter().find_map(|l| {
        find(
            r"requires JVM (\d+) or later|requires Java (\d+) or later",
            l,
        )
        .map(|v| v.concat())
    }) {
        return trouble(
            format!("The build tool needs Java {n} or newer.{runs} Choose or install such a JDK."),
            Some(Act::Jdk),
        );
    }
    if let Some(n) = output.iter().find_map(|l| {
        find(
            r"Cannot find a Java installation .*languageVersion=(\d+)",
            l,
        )
        .map(|v| v[0].clone())
    }) {
        return trouble(
            format!("The build asks for a JDK {n}, and there is none on this computer."),
            Some(Act::Jdk),
        );
    }
    if let Some(l) = line(&[
        "PKIX path building failed",
        "unable to find valid certification path",
        "SSLHandshakeException",
    ]) {
        return trouble(
            format!(
                "{} has a certificate the JDK does not know. Many companies have one of their own: it belongs into the trust store of the JDK, or choose the JDK your company gives out.",
                named(l)
            ),
            Some(Act::Jdk),
        );
    }
    if let Some(l) = line(&[
        "status code: 401",
        "status code 401",
        "status code: 403",
        "status code 403",
        "401 Unauthorized",
        "403 Forbidden",
        "Not authorized",
    ]) {
        let how = match tool {
            Tool::Maven => server(l).0.map_or(
                "Maven takes it from the servers in its settings file".to_owned(),
                |id| format!("Maven takes it from the entry of servers with the id {id} in its settings file"),
            ),
            Tool::Gradle => {
                "Gradle takes it from what the build names under credentials, mostly values in your own gradle.properties"
                    .to_owned()
            }
        };
        let refused = if l.contains("403") {
            "refuses this sign-in, or asks for one"
        } else {
            "asks for a sign-in"
        };
        return trouble(format!("{} {refused}. {how}.", named(l)), Some(Act::SignIn));
    }
    if let Some(l) = line(&[
        "in offline mode",
        "No cached version",
        "is not available for offline",
    ]) {
        let what = find(
            r"(?:artifact |version of |cached version of )([\w.\-]+:[\w.\-]+(?::[\w.\-]+)+)",
            l,
        )
        .map_or("Something the build needs".to_owned(), |v| v[0].clone());
        return trouble(
            format!("{what} is not on this computer, and Work offline is on."),
            Some(Act::Online),
        );
    }
    if let Some(l) = line(&[
        "Connection refused",
        "UnknownHostException",
        "No such host is known",
        "Name or service not known",
        "nodename nor servname",
        "Unknown host",
        "Connect timed out",
        "connect timed out",
        "Connection timed out",
        "Network is unreachable",
        "No route to host",
        "Could not connect to",
    ]) {
        return trouble(
            format!(
                "{} cannot be reached. Is the network there, and the VPN if the server is your company's? Behind a proxy the build tool needs it in its own settings.",
                named(l)
            ),
            None,
        );
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn of(text: &str, tool: Tool) -> Trouble {
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        explain(&lines, tool, Some(17)).unwrap()
    }

    #[test]
    fn a_private_server_asks_for_a_sign_in() {
        let t = of(
            "[ERROR] Could not transfer artifact a:b:pom:1 from/to company (https://repo.example.com/maven): status code: 401, reason phrase: Unauthorized (401)",
            Tool::Maven,
        );
        assert_eq!(t.act, Some(Act::SignIn));
        assert!(
            t.text.contains("“company” (repo.example.com)") && t.text.contains("id company"),
            "{}",
            t.text
        );
        let t = of(
            "Received status code 401 from server\n> Could not GET 'http://me:word@repo.example.com:81/x.pom'. Received status code 403 from server: Forbidden",
            Tool::Gradle,
        );
        assert_eq!(t.act, Some(Act::SignIn));
        assert!(
            t.text.contains("repo.example.com:81") && !t.text.contains("word"),
            "{}",
            t.text
        );
    }

    #[test]
    fn a_wrong_jdk_is_said_with_its_number() {
        let t = of("> Unsupported class file major version 69", Tool::Gradle);
        assert!(t.text.contains("too old for Java 25"), "{}", t.text);
        let t = of(
            "[ERROR] Fatal error compiling: error: release version 26 not supported -> [Help 1]",
            Tool::Maven,
        );
        assert!(t.text.contains("needs Java 26") && t.text.contains("Java 17"));
        let t = of(
            "Gradle requires JVM 17 or later to run. Your build is currently configured to use JVM 11.",
            Tool::Gradle,
        );
        assert!(t.text.contains("needs Java 17") && t.act == Some(Act::Jdk));
    }

    #[test]
    fn no_network_and_work_offline_are_told_apart() {
        let t = of(
            "Could not transfer artifact a:b:pom:1 from/to company (http://10.0.0.1/maven): Connect to 10.0.0.1 failed: Connection refused",
            Tool::Maven,
        );
        assert!(t.act.is_none() && t.text.contains("cannot be reached"));
        let t = of(
            "Cannot access company (http://x.example.com) in offline mode and the artifact a:b:jar:1.0 has not been downloaded from it before.",
            Tool::Maven,
        );
        assert_eq!(t.act, Some(Act::Online));
        assert!(t.text.starts_with("a:b:jar:1.0 "), "{}", t.text);
    }

    #[test]
    fn what_is_not_known_is_left_to_the_tool() {
        assert!(explain(&["[ERROR] a test failed".into()], Tool::Maven, None).is_none());
    }
}
