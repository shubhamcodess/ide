//! How a person or their organisation wants code to be: used where the
//! repository says nothing itself (`.editorconfig`, a formatter profile).

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::format::Profile;

const FORMAT: &str = "org.eclipse.jdt.core.formatter.";
const PROBLEM: &str = "org.eclipse.jdt.core.compiler.problem.";

/// The names of the settings page, and what the Java compiler calls them.
const WARNINGS: &[(&str, &[&str])] = &[
    ("unused_import", &["unusedImport"]),
    ("unused_local", &["unusedLocal"]),
    ("unused_private", &["unusedPrivateMember"]),
    ("unused_parameter", &["unusedParameter"]),
    ("dead_code", &["deadCode"]),
    ("deprecated", &["deprecation"]),
    ("raw_type", &["rawTypeReference"]),
    ("unchecked", &["uncheckedTypeOperation"]),
    (
        "not_closed",
        &["unclosedCloseable", "potentiallyUnclosedCloseable"],
    ),
    ("null_use", &["nullReference", "potentialNullReference"]),
    ("missing_override", &["missingOverrideAnnotation"]),
    ("fall_through", &["fallthroughCase"]),
    ("missing_case", &["incompleteEnumSwitch"]),
    ("empty_block", &["undocumentedEmptyBlock"]),
    ("hidden_field", &["localVariableHiding", "fieldHiding"]),
    ("needless_cast", &["unnecessaryTypeCheck"]),
    ("no_effect", &["noEffectAssignment"]),
    ("equals_without_hash", &["missingHashCodeMethod"]),
];

/// Indentation when nothing else says one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    /// Spaces, not tabs.
    pub spaces: bool,
    /// How many columns.
    pub size: u32,
}

impl Default for Indent {
    fn default() -> Self {
        Self {
            spaces: true,
            size: 4,
        }
    }
}

/// Reads settings by their key.
pub type Read<'a> = &'a dyn Fn(&str) -> Option<Value>;

fn texts(v: Option<Value>) -> Option<Vec<String>> {
    let list: Vec<String> = v?
        .as_array()?
        .iter()
        .filter_map(|x| x.as_str())
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect();
    (!list.is_empty()).then_some(list)
}

/// `code.indent`: `tab`, or how many spaces.
#[must_use]
pub fn indent(read: Read<'_>) -> Indent {
    let v = read("code.indent");
    let usual = Indent::default();
    match v.as_ref().and_then(Value::as_str) {
        Some("tab") => Indent {
            spaces: false,
            ..usual
        },
        Some(n) => Indent {
            size: n
                .parse()
                .ok()
                .filter(|n| (1..=16).contains(n))
                .unwrap_or(usual.size),
            ..usual
        },
        None => usual,
    }
}

/// Keys for the Java compiler and formatter: the person's first, then those
/// of the repository, which win.
#[must_use]
pub fn java_keys(read: Read<'_>, profile: Option<&Profile>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // A profile file is whole: nothing is mixed into it.
    if profile.is_none_or(|p| p.xml.is_none()) {
        let i = indent(read);
        let mut key = |k: &str, v: String| out.push((format!("{FORMAT}{k}"), v));
        if read("code.indent").is_some() {
            key(
                "tabulation.char",
                if i.spaces { "space" } else { "tab" }.to_owned(),
            );
            key("tabulation.size", i.size.to_string());
        }
        let width = read("code.width").and_then(|v| v.as_u64());
        if let Some(w) = width.filter(|w| (40..=400).contains(w)) {
            key("lineSplit", w.to_string());
            key("comment.line_length", w.to_string());
        }
    }
    let warnings = read("code.java.warnings");
    for (name, keys) in WARNINGS {
        let level = warnings
            .as_ref()
            .and_then(|w| w.get(name))
            .and_then(Value::as_str)
            .filter(|l| matches!(*l, "ignore" | "info" | "warning" | "error"));
        if let Some(level) = level {
            out.extend(
                keys.iter()
                    .map(|k| (format!("{PROBLEM}{k}"), level.to_owned())),
            );
        }
    }
    out.extend(profile.into_iter().flat_map(|p| p.prefs.iter().cloned()));
    out
}

/// What the Kotlin compiler and its service call the warnings one can choose a level for.
const KOTLIN_WARNINGS: &[(&str, &[&str])] = &[
    ("deprecated", &["DEPRECATION"]),
    ("unchecked", &["UNCHECKED_CAST"]),
    ("needless_cast", &["USELESS_CAST", "USELESS_IS_CHECK"]),
    ("always_same", &["SENSELESS_COMPARISON"]),
    (
        "needless_null",
        &[
            "UNNECESSARY_NOT_NULL_ASSERTION",
            "UNNECESSARY_SAFE_CALL",
            "USELESS_ELVIS",
        ],
    ),
    ("java_type", &["PLATFORM_CLASS_MAPPED_TO_KOTLIN"]),
    ("needless_else", &["REDUNDANT_ELSE_IN_WHEN"]),
    ("no_effect", &["UNUSED_EXPRESSION", "UnusedExpression"]),
    ("empty_block", &["ControlFlowWithEmptyBody"]),
    ("deprecated_alone", &["DeprecatedCallableAddReplaceWith"]),
];

/// The levels chosen for Kotlin, by the names its service uses. It has no setting for
/// them: they are put on its answers.
#[must_use]
pub fn kotlin_levels(read: Read<'_>) -> HashMap<&'static str, u8> {
    let chosen = read("code.kotlin.warnings");
    let mut out = HashMap::new();
    for (name, codes) in KOTLIN_WARNINGS {
        let level = chosen
            .as_ref()
            .and_then(|w| w.get(name))
            .and_then(Value::as_str)
            .and_then(|l| match l {
                "ignore" => Some(0),
                "error" => Some(1),
                "warning" => Some(2),
                "info" => Some(3),
                _ => None,
            });
        out.extend(
            level
                .into_iter()
                .flat_map(|l| codes.iter().map(move |c| (*c, l))),
        );
    }
    out
}

/// Diagnostics with the chosen levels; errors stay errors, and what the compiler and an
/// inspection both say is said once.
#[must_use]
pub fn with_levels(levels: &HashMap<&'static str, u8>, list: Value) -> Value {
    let Value::Array(all) = list else { return list };
    let mut said = HashSet::new();
    let kept = all.into_iter().filter_map(|mut d| {
        let level = d["code"].as_str().and_then(|c| levels.get(c)).copied();
        if let Some(l) = level.filter(|_| d["severity"] != 1) {
            if l == 0 {
                return None;
            }
            d["severity"] = json!(l);
        }
        let text = d["message"].as_str().unwrap_or_default();
        let one = format!("{}{}", d["range"], text.trim_end_matches('.'));
        said.insert(one).then_some(d)
    });
    Value::Array(kept.collect())
}

/// Puts what is chosen for imports and suggestions into the Java server's settings.
pub fn java_settings(read: Read<'_>, settings: &mut Value) {
    let java = &mut settings["java"];
    for (key, name) in [
        ("code.java.star_imports", "starThreshold"),
        ("code.java.star_static", "staticStarThreshold"),
    ] {
        if let Some(n) = read(key).and_then(|v| v.as_u64()).filter(|n| *n > 0) {
            java["sources"]["organizeImports"][name] = json!(n);
        }
    }
    for (key, name) in [
        ("code.java.import_order", "importOrder"),
        ("code.java.favourites", "favoriteStaticMembers"),
        ("code.java.hidden", "filteredTypes"),
    ] {
        if let Some(list) = texts(read(key)) {
            java["completion"][name] = json!(list);
        }
    }
    if let Some(on) = read("code.java.match_case").and_then(|v| v.as_bool()) {
        java["completion"]["matchCase"] = json!(if on { "firstLetter" } else { "off" });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn nothing_said_changes_nothing() {
        let none = |_: &str| None;
        assert!(java_keys(&none, None).is_empty());
        assert_eq!(indent(&none), Indent::default());
        let mut s = json!({ "java": { "autobuild": { "enabled": true } } });
        let was = s.clone();
        java_settings(&none, &mut s);
        assert_eq!(s, was);
    }

    #[test]
    fn the_repository_wins_over_the_person() {
        let read = |k: &str| match k {
            "code.indent" => Some(json!("2")),
            "code.width" => Some(json!(100)),
            "code.java.warnings" => Some(json!({ "not_closed": "error", "raw_type": "loud" })),
            _ => None,
        };
        let theirs = Profile {
            prefs: vec![(format!("{FORMAT}tabulation.size"), "8".into())],
            ..Profile::default()
        };
        let keys = java_keys(&read, Some(&theirs));
        let last = |k: &str| keys.iter().rev().find(|x| x.0 == k).map(|x| x.1.as_str());
        assert_eq!(last(&format!("{FORMAT}tabulation.size")), Some("8"));
        assert_eq!(last(&format!("{FORMAT}lineSplit")), Some("100"));
        assert_eq!(last(&format!("{PROBLEM}unclosedCloseable")), Some("error"));
        // A level that is none is left out.
        assert_eq!(last(&format!("{PROBLEM}rawTypeReference")), None);
        let file = Profile {
            xml: Some("team.xml".into()),
            ..Profile::default()
        };
        assert!(
            java_keys(&read, Some(&file))
                .iter()
                .all(|k| k.0.starts_with(PROBLEM))
        );
    }

    #[test]
    fn imports_and_suggestions_reach_the_server() {
        let read = |k: &str| match k {
            "code.java.star_imports" => Some(json!(5)),
            "code.java.import_order" => Some(json!(["java", " ", "com"])),
            "code.java.match_case" => Some(json!(false)),
            _ => None,
        };
        let mut s = json!({ "java": {} });
        java_settings(&read, &mut s);
        assert_eq!(s["java"]["sources"]["organizeImports"]["starThreshold"], 5);
        assert_eq!(
            s["java"]["completion"]["importOrder"],
            json!(["java", "com"])
        );
        assert_eq!(s["java"]["completion"]["matchCase"], "off");
    }

    #[test]
    fn the_settings_page_has_the_same_names() {
        let page = include_str!("../../../app/ui/src/views/codeWarnings.ts");
        let (page, kotlin) = page.split_once("KOTLIN_WARNINGS").unwrap();
        for (name, _) in KOTLIN_WARNINGS {
            assert!(kotlin.contains(&format!("id: \"{name}\"")), "{name}");
        }
        assert_eq!(kotlin.matches("id: \"").count(), KOTLIN_WARNINGS.len());
        for (name, _) in WARNINGS {
            assert!(page.contains(&format!("id: \"{name}\"")), "{name}");
        }
        assert_eq!(page.matches("id: \"").count(), WARNINGS.len());
    }

    #[test]
    fn kotlin_warnings_take_the_chosen_level() {
        let l = kotlin_levels(&|k: &str| {
            (k == "code.kotlin.warnings").then(
                || json!({ "deprecated": "ignore", "no_effect": "error", "unchecked": "loud" }),
            )
        });
        let d = |code: &str, severity: u8, message: &str| json!({ "range": 1, "code": code, "severity": severity, "message": message });
        let got = with_levels(
            &l,
            json!([
                d("DEPRECATION", 2, "old"),
                d("DEPRECATION", 1, "gone"),
                d("UNUSED_EXPRESSION", 2, "Expression is unused."),
                d("UnusedExpression", 2, "Expression is unused"),
                d("UNCHECKED_CAST", 2, "x"),
            ]),
        );
        let got: Vec<_> = got
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["code"].as_str().unwrap(), d["severity"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                ("DEPRECATION", 1),
                ("UNUSED_EXPRESSION", 1),
                ("UNCHECKED_CAST", 2)
            ]
        );
    }
}
