//! Makes a plugin of what the person has (ADR-0136): a folder that this app,
//! Claude Code and Copilot can read, to give to others.

use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::peer::fail;
use crate::plugins::{R, off_thread};
use crate::{hook_book, hook_bring, rules, skills};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Ask {
    /// The folder it is put into, below its name.
    into: PathBuf,
    name: String,
    about: String,
    version: String,
    author: String,
    /// Folders of skills, and ids of hooks and instructions.
    skills: Vec<PathBuf>,
    hooks: Vec<String>,
    texts: Vec<String>,
}

/// Whether a text names a folder of this person, which others do not have.
fn is_of_here(text: &str) -> bool {
    crate::reach::user_home().is_some_and(|h| text.contains(h.to_string_lossy().as_ref()))
        || text.contains("~/")
}

pub(crate) async fn make(ctx: &ModuleContext, q: Ask) -> R<Value> {
    if !skills::good_name(&q.name) {
        return Err(fail(
            "its name is made of small letters, digits and single hyphens",
        ));
    }
    if !q.into.is_absolute() || !q.into.is_dir() {
        return Err(fail("the folder to put it in is not there"));
    }
    let to = q.into.join(&q.name);
    if to.exists() {
        return Err(fail(format!("{} is there already", to.display())));
    }
    let mut notes: Vec<Value> = Vec::new();
    let mut events = json!({});
    let mut count = 0;
    for (id, v) in hook_book::own(ctx) {
        if !q.hooks.contains(&id) {
            continue;
        }
        let name = v["name"].as_str().or_else(|| v["run"].as_str());
        let what = name.unwrap_or("a hook").to_owned();
        match hook_bring::theirs(&v) {
            Ok((event, groups)) => {
                count += 1;
                if !events[event].is_array() {
                    events[event] = json!([]);
                }
                if let Some(l) = events[event].as_array_mut() {
                    l.extend(groups);
                }
                if v["run"].as_str().is_some_and(is_of_here) {
                    notes.push(json!({ "what": what, "why": "its command names a file of this computer, which others do not have" }));
                }
            }
            Err(why) => {
                notes.push(json!({ "what": what, "why": format!("it was left out: {why}") }))
            }
        }
    }
    let texts = rules::to_give(ctx, &q.texts);
    if count == 0 && texts.is_empty() && q.skills.is_empty() {
        return Err(fail(if notes.is_empty() {
            "choose what goes into it".to_owned()
        } else {
            format!(
                "nothing is left to put into it: {}",
                notes[0]["why"].as_str().unwrap_or_default()
            )
        }));
    }
    let mut about = json!({
        "name": q.name, "description": q.about.trim(),
        "version": if q.version.trim().is_empty() { "1.0.0" } else { q.version.trim() },
    });
    if !q.author.trim().is_empty() {
        about["author"] = json!({ "name": q.author.trim() });
    }
    let (at, name, from) = (to.clone(), q.name.clone(), q.skills);
    let notes = off_thread(move || {
        skills::placed(&at, &name, |part| {
            let put = |file: &str, text: String| {
                let to = part.join(file);
                to.parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&to, text))
                    .map_err(|e| format!("{file}: {e}"))
            };
            let pretty = |v: &Value| serde_json::to_string_pretty(v).map_err(|e| e.to_string());
            put(".claude-plugin/plugin.json", pretty(&about)? + "\n")?;
            if count > 0 {
                let v = json!({ "hooks": events });
                put("hooks/hooks.json", pretty(&v)? + "\n")?;
            }
            for (id, text) in texts {
                put(&format!("instructions/{id}.md"), text)?;
            }
            for dir in &from {
                skill(dir, part)?;
            }
            Ok(())
        })?;
        // It has to be one that can be added.
        crate::plugins::look(&at)?;
        Ok(notes)
    })
    .await?;
    Ok(json!({ "dir": to, "notes": notes }))
}

fn skill(dir: &Path, part: &Path) -> Result<(), String> {
    let name = dir.file_name().unwrap_or_default();
    if !dir.is_absolute() || !dir.join("SKILL.md").is_file() {
        return Err(format!("there is no skill in {}", dir.display()));
    }
    let files = crate::plugins::files_in(dir)?;
    let to = part.join("skills").join(name);
    if to.exists() {
        return Err(format!(
            "two of the skills are called {}",
            name.to_string_lossy()
        ));
    }
    skills::copy_files(dir, files.iter().map(String::as_str), &to)
}
