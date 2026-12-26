//! Adds OxiDeck to the hooks of Claude Code and Codex, next to what is already there.

use crate::config::{home, write_atomically};
use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Seconds a request for permission may wait.
const CLAUDE_WAIT: u64 = 60 * 60;
const CODEX_WAIT: u64 = 10 * 60;
const QUICK: u64 = 5;
/// The most Codex accepts for its last events.
const LAST: u64 = 3;

/// Event, matcher and timeout.
type Hook = (&'static str, Option<&'static str>, u64);

const CLAUDE: &[Hook] = &[
    ("UserPromptSubmit", None, QUICK),
    ("PreToolUse", Some("AskUserQuestion"), QUICK),
    ("PostToolUse", Some("AskUserQuestion|ExitPlanMode"), QUICK),
    ("PermissionRequest", Some("*"), CLAUDE_WAIT),
    ("Notification", Some("idle_prompt"), QUICK),
    ("Stop", None, QUICK),
    ("StopFailure", None, QUICK),
    ("SessionEnd", None, QUICK),
];

const CODEX: &[Hook] = &[
    ("UserPromptSubmit", None, QUICK),
    ("PreToolUse", Some("^request_user_input$"), QUICK),
    ("PostToolUse", None, QUICK),
    ("PermissionRequest", None, CODEX_WAIT),
    ("Stop", None, QUICK),
    ("Interrupt", None, LAST),
    ("SessionEnd", None, LAST),
];

/// The settings file of each installed agent, with its hooks.
fn files() -> Result<Vec<(PathBuf, &'static str, &'static [Hook])>> {
    let home = home()?;
    let folder = |variable: &str, name: &str| {
        std::env::var_os(variable).map_or_else(|| home.join(name), PathBuf::from)
    };
    let claude = folder("CLAUDE_CONFIG_DIR", ".claude");
    let codex = folder("CODEX_HOME", ".codex");
    let mut files = vec![
        (claude.join("settings.json"), "claude", CLAUDE),
        (codex.join("hooks.json"), "codex", CODEX),
    ];
    files.retain(|(path, ..)| path.parent().is_some_and(Path::is_dir));
    Ok(files)
}

/// Adds the hooks, or brings them up to date. Returns the changed files.
pub fn install(deck: &Path) -> Result<Vec<PathBuf>> {
    change(|settings, agent, hooks| {
        remove_from(settings);
        add_to(settings, agent, hooks, deck);
    })
}

/// Points hooks that are already there to `deck`. Agents without them stay without them.
pub fn update(deck: &Path) -> Result<Vec<PathBuf>> {
    change(|settings, agent, hooks| {
        if has_ours(settings) {
            remove_from(settings);
            add_to(settings, agent, hooks, deck);
        }
    })
}

pub fn uninstall() -> Result<Vec<PathBuf>> {
    change(|settings, _, _| remove_from(settings))
}

fn change(edit: impl Fn(&mut Value, &str, &[Hook])) -> Result<Vec<PathBuf>> {
    let mut changed = Vec::new();
    for (path, agent, hooks) in files()? {
        let old = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".into(),
            Err(error) => return Err(error).with_context(|| path.display().to_string()),
        };
        let before: Value = serde_json::from_str(&old)
            .with_context(|| format!("{} is not valid JSON", path.display()))?;
        let mut after = before.clone();
        edit(&mut after, agent, hooks);
        if after == before {
            continue;
        }
        // The file may be a link into a folder with settings, which must stay a link.
        let target = path.canonicalize().unwrap_or(path);
        let backup = target.with_extension("json.before-oxideck");
        if target.exists() && !backup.exists() {
            fs::copy(&target, backup)?;
        }
        write_atomically(
            &target,
            &format!("{}\n", serde_json::to_string_pretty(&after)?),
        )?;
        changed.push(target);
    }
    Ok(changed)
}

fn add_to(settings: &mut Value, agent: &str, hooks: &[Hook], deck: &Path) {
    if !settings["hooks"].is_object() {
        settings["hooks"] = json!({});
    }
    let command = format!("'{}' hook {agent}", deck.display());
    for (event, matcher, timeout) in hooks {
        let mut group = Map::new();
        if let Some(matcher) = matcher {
            group.insert("matcher".into(), json!(matcher));
        }
        let hook = json!({"type": "command", "command": command, "timeout": timeout});
        group.insert("hooks".into(), json!([hook]));
        let groups = &mut settings["hooks"][*event];
        if !groups.is_array() {
            *groups = json!([]);
        }
        // Last, because Codex remembers the trusted hooks by their position.
        groups
            .as_array_mut()
            .expect("just made one")
            .push(group.into());
    }
}

/// Removes only our own hooks.
fn remove_from(settings: &mut Value) {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut emptied = Vec::new();
    for (event, groups) in events.iter_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        let before = groups.len();
        groups.retain(|group| !is_ours(group));
        if groups.is_empty() && before > 0 {
            emptied.push(event.clone());
        }
    }
    for event in emptied {
        events.shift_remove(&event);
    }
}

fn has_ours(settings: &Value) -> bool {
    settings["hooks"].as_object().is_some_and(|events| {
        events
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .any(is_ours)
    })
}

fn is_ours(group: &Value) -> bool {
    let command = group["hooks"][0]["command"].as_str().unwrap_or_default();
    ["claude", "codex"]
        .iter()
        .any(|agent| command.ends_with(&format!("/deck' hook {agent}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_whether_its_hooks_are_there() {
        let mut settings = json!({
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "oxi agent-event"}]}]},
        });
        assert!(!has_ours(&json!({})));
        assert!(!has_ours(&settings));

        add_to(&mut settings, "codex", CODEX, Path::new("/bin/deck"));
        assert!(has_ours(&settings));
    }

    #[test]
    fn other_hooks_and_settings_stay_as_they_are() {
        let before = json!({
            "model": "opus",
            "hooks": {
                "Stop": [{"hooks": [{"type": "command", "command": "oxi agent-event"}]}],
                "SessionStart": [{"matcher": "startup", "hooks": []}],
            },
        });
        let mut settings = before.clone();

        for _ in 0..2 {
            remove_from(&mut settings);
            add_to(&mut settings, "claude", CLAUDE, Path::new("/bin/deck"));
        }

        assert_eq!(settings["model"], "opus");
        assert_eq!(settings["hooks"]["Stop"][0], before["hooks"]["Stop"][0]);
        assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(
            settings["hooks"]["Stop"][1]["hooks"][0]["command"],
            "'/bin/deck' hook claude"
        );

        remove_from(&mut settings);
        assert_eq!(settings, before);
    }
}
