//! The agents known by name (ADR-0093): where they are on this computer,
//! where they can be got, and how a person signs in to them.
//!
//! Nothing here reads or stores a password or a token. Each vendor's own
//! program does that, in a folder that is told to it for each account.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Whose agent it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    /// Claude Code, through the adapter of the ACP project.
    Claude,
    /// Codex, through the adapter of the ACP project.
    Codex,
    /// GitHub Copilot's CLI, which speaks ACP itself.
    Copilot,
    /// IBM Bob, which speaks ACP itself.
    Bob,
    /// Any other program that speaks ACP.
    Other,
}

/// The oldest Codex its adapter works with.
pub const CODEX_AT_LEAST: (u32, u32, u32) = (0, 166, 0);

/// The oldest Copilot that was tried with models of one's own (ADR-0148).
pub const COPILOT_AT_LEAST: (u32, u32, u32) = (1, 0, 109);

const CLAUDE_VERSION: &str = "0.119.2";
const CODEX_VERSION: &str = "2.18.0";
const COPILOT_VERSION: &str = "1.0.129";
const BOB_VERSION: &str = "2.2.0";

/// Something that can be got after a yes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    /// Its version.
    pub version: &'static str,
    /// The file, or the package.
    pub file: String,
    /// Where from.
    pub url: String,
    /// Bytes; 0 when it is not known.
    pub size: u64,
    /// Checked after the download; empty when `npm` checks it.
    pub sha256: &'static str,
    /// Under what terms.
    pub licence: &'static str,
}

impl Vendor {
    /// From its name in the settings.
    #[must_use]
    pub fn named(id: &str) -> Option<Self> {
        Some(match id {
            "claude" => Self::Claude,
            "codex" => Self::Codex,
            "copilot" => Self::Copilot,
            "bob" => Self::Bob,
            "other" => Self::Other,
            _ => return None,
        })
    }

    /// Its id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::Bob => "bob",
            Self::Other => "other",
        }
    }

    /// What people call it.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Copilot => "GitHub Copilot",
            Self::Bob => "IBM Bob",
            Self::Other => "Other",
        }
    }

    /// The variable that names the folder of an account; Bob tells of none, so
    /// it has one sign-in on a computer.
    #[must_use]
    pub fn home(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("CLAUDE_CONFIG_DIR"),
            Self::Codex => Some("CODEX_HOME"),
            Self::Copilot => Some("COPILOT_HOME"),
            Self::Bob | Self::Other => None,
        }
    }

    /// The program that speaks ACP.
    #[must_use]
    pub fn speaks(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("claude-agent-acp"),
            Self::Codex => Some("codex-acp"),
            Self::Copilot => Some("copilot"),
            Self::Bob => Some("bob"),
            Self::Other => None,
        }
    }

    /// The vendor's own program, which signs in.
    #[must_use]
    pub fn tool(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("claude"),
            Self::Codex => Some("codex"),
            Self::Copilot => Some("copilot"),
            Self::Bob => Some("bob"),
            Self::Other => None,
        }
    }

    /// The words after the program that sign in. Bob does it when it is opened,
    /// and has the person read its licence there; we never accept that for them.
    #[must_use]
    pub fn sign_in(self) -> &'static str {
        match self {
            Self::Claude => "auth login",
            Self::Codex | Self::Copilot => "login",
            Self::Bob | Self::Other => "",
        }
    }

    /// The words that say whether one is signed in; Copilot has none.
    #[must_use]
    pub fn signed(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Claude => Some(&["auth", "status"]),
            Self::Codex => Some(&["login", "status"]),
            _ => None,
        }
    }

    /// What can be got for this system.
    #[must_use]
    pub fn offer(self, os: &str, arch: &str) -> Option<Offer> {
        match self {
            Self::Claude => {
                let (name, size, sha256) = claude(os, arch)?;
                Some(Offer {
                    version: CLAUDE_VERSION,
                    file: name.to_owned(),
                    url: format!(
                        "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v{CLAUDE_VERSION}/{name}"
                    ),
                    size,
                    sha256,
                    licence: "Anthropic's commercial terms",
                })
            }
            Self::Copilot => {
                let (name, size, sha256) = copilot(os, arch)?;
                Some(Offer {
                    version: COPILOT_VERSION,
                    file: name.to_owned(),
                    url: format!(
                        "https://github.com/github/copilot-cli/releases/download/v{COPILOT_VERSION}/{name}"
                    ),
                    size,
                    sha256,
                    licence: "GitHub Copilot CLI licence",
                })
            }
            Self::Codex => Some(Offer {
                version: CODEX_VERSION,
                file: format!("@agentclientprotocol/codex-acp@{CODEX_VERSION}"),
                url: "https://registry.npmjs.org".to_owned(),
                size: 0,
                sha256: "",
                licence: "Apache-2.0",
            }),
            Self::Bob => Some(Offer {
                version: BOB_VERSION,
                file: format!("@ibm/bob@{BOB_VERSION}"),
                url: "https://registry.npmjs.org".to_owned(),
                size: 6_889_038,
                sha256: "",
                licence: "IBM's own, which Bob shows you before its first use",
            }),
            Self::Other => None,
        }
    }

    /// Whether a program of this name on the computer is the vendor's. Others
    /// have a `bob`, too: Bob's desktop app and a manager of Neovim versions.
    #[must_use]
    pub fn is_its(self, program: &Path) -> bool {
        self != Self::Bob
            || std::fs::canonicalize(program)
                .is_ok_and(|p| p.components().any(|c| c.as_os_str() == "@ibm"))
    }
}

type File = (&'static str, u64, &'static str);

fn claude(os: &str, arch: &str) -> Option<File> {
    Some(match (os, arch) {
        ("macos", "aarch64") => (
            "claude-agent-acp-darwin-arm64.zip",
            226_015_072,
            "0a17566de066e66845f328516ac9aa0bb9831c9abc3232efdf8762359d4ef294",
        ),
        ("macos", "x86_64") => (
            "claude-agent-acp-darwin-x64.zip",
            230_904_803,
            "f6fe77f61ccb7c2e723fcd554c1c244cdce3332d2817c32ccbc7a6eb61d52021",
        ),
        ("linux", "aarch64") => (
            "claude-agent-acp-linux-arm64.tar.gz",
            243_112_545,
            "aabd21e155e23adcc9ee79eb832ea5da3f7a5abf163638472b762c7c2a47cf64",
        ),
        ("linux", "x86_64") => (
            "claude-agent-acp-linux-x64.tar.gz",
            244_059_212,
            "ab2a823c1f5d6c724b2fdea075ee8c7998f4a0507357d574c94f01cd71d36979",
        ),
        ("windows", "aarch64") => (
            "claude-agent-acp-windows-arm64.zip",
            251_653_307,
            "b74218b2e38484a026759e90464b0dbea2b882cc331461e4b9a494006cea40eb",
        ),
        ("windows", "x86_64") => (
            "claude-agent-acp-windows-x64.zip",
            253_987_216,
            "527cb9598971dd7121bb8dd374cde7ef70e192356e8454d59f73b2ddae9fff31",
        ),
        _ => return None,
    })
}

fn copilot(os: &str, arch: &str) -> Option<File> {
    Some(match (os, arch) {
        ("macos", "aarch64") => (
            "copilot-darwin-arm64.tar.gz",
            172_653_518,
            "27bfe735803d9b3aabfe1d56a56467e25b651314219c57f7c4657742d6cf1397",
        ),
        ("macos", "x86_64") => (
            "copilot-darwin-x64.tar.gz",
            181_439_134,
            "43244295147a8cd36826374d5869d2b81bbf54feab27632fc54ac0dc0c6dc4db",
        ),
        ("linux", "aarch64") => (
            "copilot-linux-arm64.tar.gz",
            182_604_262,
            "cf54443fc1a324fa72eb1a5a94f22f622252b54bf43af7c9d8e892f155ea6701",
        ),
        ("linux", "x86_64") => (
            "copilot-linux-x64.tar.gz",
            188_981_323,
            "b505a3226876543e5f24a20fe00916b80ece8d349a78e7ab6d37dcb368bddf87",
        ),
        ("windows", "aarch64") => (
            "copilot-win32-arm64.zip",
            163_368_998,
            "38eafa7874dab54bb5558056cce5fb1c1247f7197f7aeef54d9f633ce874c8a0",
        ),
        ("windows", "x86_64") => (
            "copilot-win32-x64.zip",
            160_369_635,
            "28efe3638a107a8046ac2ca6ee93d05f1e9fa65051748d2fc0b2d62df94b3eae",
        ),
        _ => return None,
    })
}

/// Where a version is unpacked.
#[must_use]
pub fn dest(toolchains: &Path, vendor: Vendor, version: &str) -> PathBuf {
    toolchains.join("agents").join(vendor.id()).join(version)
}

use core_fetch::programs::program_in;
pub use core_fetch::programs::{find, path_with, version};

/// A program got by us.
#[must_use]
pub fn got(toolchains: &Path, vendor: Vendor) -> Option<PathBuf> {
    let offer = vendor.offer(std::env::consts::OS, std::env::consts::ARCH)?;
    let at = dest(toolchains, vendor, offer.version);
    let name = vendor.speaks()?;
    let mut places = vec![
        at.clone(),
        at.join("bin"),
        at.join("node_modules").join(".bin"),
    ];
    places.extend(
        std::fs::read_dir(&at)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir()),
    );
    places.iter().find_map(|d| program_in(d, name))
}

/// A program in a line for the person's shell.
#[must_use]
pub fn in_shell(program: &Path) -> String {
    let p = program.to_string_lossy();
    if cfg!(windows) {
        format!("& '{}'", p.replace('\'', "''"))
    } else if p
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+@".contains(&b))
    {
        p.into_owned()
    } else {
        format!("'{}'", p.replace('\'', r"'\''"))
    }
}

/// Reads the answer to "am I signed in".
#[must_use]
pub fn who(vendor: Vendor, ok: bool, lines: &[String]) -> Value {
    let text = lines.join("\n");
    if vendor == Vendor::Claude
        && let (Some(a), Some(b)) = (text.find('{'), text.rfind('}'))
        && let Some(v) = text
            .get(a..=b)
            .and_then(|t| serde_json::from_str::<Value>(t).ok())
    {
        return json!({
            "signed_in": v.get("loggedIn").and_then(Value::as_bool).unwrap_or(ok),
            "as": v.get("email"),
            "plan": v.get("subscriptionType"),
        });
    }
    let said = lines
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| l.to_lowercase().contains("logged in"));
    json!({ "signed_in": ok && !text.to_lowercase().contains("not logged in"), "said": said })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_offers() {
        assert_eq!(version("2.1.318 (Claude Code)"), Some((2, 1, 318)));
        assert_eq!(version("/x/.nvm/versions/node/v22.16.0"), Some((22, 16, 0)));
        assert_eq!(version("none"), None);
        for v in [Vendor::Claude, Vendor::Copilot] {
            for (os, arch) in [
                ("macos", "aarch64"),
                ("linux", "x86_64"),
                ("windows", "x86_64"),
            ] {
                let o = v.offer(os, arch).unwrap();
                assert!(core_fetch::is_sha256(o.sha256) && o.size > 0);
                assert!(core_fetch::Format::of(&o.file).is_some());
            }
            assert!(v.offer("plan9", "mips").is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn another_bob_is_not_taken_for_ibms() {
        let dir = tempfile::tempdir().unwrap();
        let ibms = dir.path().join("node_modules/@ibm/bob/dist");
        std::fs::create_dir_all(&ibms).unwrap();
        std::fs::write(ibms.join("bob.js"), "").unwrap();
        std::os::unix::fs::symlink(ibms.join("bob.js"), dir.path().join("bob")).unwrap();
        std::fs::write(dir.path().join("other"), "").unwrap();
        assert!(Vendor::Bob.is_its(&dir.path().join("bob")));
        assert!(!Vendor::Bob.is_its(&dir.path().join("other")));
        assert!(Vendor::Codex.is_its(&dir.path().join("other")));
    }

    #[test]
    fn who_is_signed_in() {
        let l = |t: &str| vec![t.to_owned()];
        let c = who(
            Vendor::Claude,
            true,
            &l(r#"{"loggedIn":true,"email":"a@b.c","subscriptionType":"max"}"#),
        );
        assert_eq!(c["signed_in"], true);
        assert_eq!(c["plan"], "max");
        assert_eq!(
            who(Vendor::Codex, true, &l("Logged in using ChatGPT"))["signed_in"],
            true
        );
        assert_eq!(
            who(Vendor::Codex, false, &l("Not logged in"))["signed_in"],
            false
        );
    }
}
