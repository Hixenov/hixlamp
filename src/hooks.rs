//! Adds our hooks to Claude Code's settings and takes them out again.
//! Everything else in the settings stays as it is.

use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const EVENTS: [(&str, Option<&str>); 10] = [
    ("UserPromptSubmit", None),
    ("PreToolUse", Some("AskUserQuestion|ExitPlanMode")),
    ("PermissionRequest", None),
    ("Notification", Some("permission_prompt|elicitation_dialog|elicitation_url_dialog")),
    ("PostToolUse", None),
    ("PostToolUseFailure", None),
    ("Stop", None),
    ("StopFailure", None),
    ("Interrupt", None),
    ("SessionEnd", None),
];

pub fn settings_file() -> Option<PathBuf> {
    let folder = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => std::env::home_dir()?.join(".claude"),
    };
    Some(folder.join("settings.json"))
}

pub fn is_connected(settings: &Path) -> bool {
    fs::read(settings)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|root| {
            groups(&root).any(|group| hooks_of(group).is_some_and(|hooks| hooks.iter().any(is_ours)))
        })
}

/// Returns where the previous settings were saved, if there were any.
pub fn connect(settings: &Path, program: &Path) -> Result<Option<PathBuf>, String> {
    let old = read(settings)?;
    let mut root = match &old {
        Some(text) => parse(text)?,
        None => json!({}),
    };
    remove(&mut root);
    add(&mut root, program)?;
    let backup = match &old {
        Some(text) => {
            let backup = settings.with_file_name("settings.before-hixlamp.json");
            fs::write(&backup, text)
                .map_err(|e| format!("Не удалось сохранить копию настроек: {e}"))?;
            Some(backup)
        }
        None => None,
    };
    write(settings, &root, old.as_deref())?;
    Ok(backup)
}

pub fn disconnect(settings: &Path) -> Result<(), String> {
    let Some(old) = read(settings)? else {
        return Ok(());
    };
    let mut root = parse(&old)?;
    remove(&mut root);
    write(settings, &root, Some(&old))
}

fn read(settings: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(settings) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Не удалось прочитать настройки Claude Code: {e}")),
    }
}

fn parse(text: &str) -> Result<Value, String> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| format!("Настройки Claude Code не разобрать, поэтому они не тронуты: {e}"))?;
    if root.is_object() {
        Ok(root)
    } else {
        Err("Настройки Claude Code устроены необычно, поэтому они не тронуты.".into())
    }
}

fn write(settings: &Path, root: &Value, old: Option<&str>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Не удалось записать настройки Claude Code: {e}");
    let mut text = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    if old.is_none_or(|old| old.ends_with('\n')) {
        text.push('\n');
    }
    // Follow a link to the real file, so that a dotfiles setup stays intact.
    let target = fs::canonicalize(settings).unwrap_or_else(|_| settings.to_owned());
    if let Some(folder) = target.parent() {
        fs::create_dir_all(folder).map_err(fail)?;
    }
    let draft = target.with_file_name(format!("settings.hixlamp-{}.tmp", std::process::id()));
    fs::write(&draft, text).map_err(fail)?;
    fs::rename(&draft, &target).map_err(|e| {
        let _ = fs::remove_file(&draft);
        fail(e)
    })
}

fn add(root: &mut Value, program: &Path) -> Result<(), String> {
    let odd = || "Раздел hooks в настройках Claude Code устроен необычно, он не тронут.".to_string();
    let root = root.as_object_mut().ok_or_else(odd)?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(odd)?;
    for (event, matcher) in EVENTS {
        let mut group = Map::new();
        if let Some(matcher) = matcher {
            group.insert("matcher".into(), matcher.into());
        }
        group.insert(
            "hooks".into(),
            json!([{
                "type": "command",
                "command": program.to_string_lossy(),
                "args": ["--hook"],
                "timeout": 5,
            }]),
        );
        hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(odd)?
            .push(group.into());
    }
    Ok(())
}

/// Takes out our hooks, and whatever is left empty by that.
fn remove(root: &mut Value) {
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut changed = false;
    hooks.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let before = groups.len();
        groups.retain_mut(|group| {
            let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = list.len();
            list.retain(|hook| !is_ours(hook));
            list.len() == before || !list.is_empty()
        });
        let emptied = groups.is_empty() && before > 0;
        changed |= emptied;
        !emptied
    });
    if changed && hooks.is_empty() {
        root.as_object_mut().unwrap().shift_remove("hooks");
    }
}

fn groups(root: &Value) -> impl Iterator<Item = &Value> {
    root.get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|hooks| hooks.values())
        .filter_map(Value::as_array)
        .flatten()
}

fn hooks_of(group: &Value) -> Option<&Vec<Value>> {
    group.get("hooks")?.as_array()
}

fn is_ours(hook: &Value) -> bool {
    let program = hook.get("command").and_then(Value::as_str).unwrap_or("");
    let name = program.rsplit(['\\', '/']).next().unwrap_or("");
    (name.eq_ignore_ascii_case("hixlamp.exe") || name == "hixlamp")
        && hook
            .get("args")
            .and_then(Value::as_array)
            .is_some_and(|args| args.iter().any(|arg| arg == "--hook"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_dir;

    const PROGRAM: &str = r"C:\Users\Some One\.hixlamp\hixlamp.exe";
    const FOREIGN: &str = r#"{
  "zeta": 1.0,
  "model": "opus",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "say done"
          }
        ]
      }
    ],
    "SessionStart": []
  },
  "alpha": "привет"
}
"#;

    #[test]
    fn connecting_and_disconnecting_gives_back_the_same_file() {
        let file = temp_dir("same-file").join("settings.json");
        fs::write(&file, FOREIGN).unwrap();
        let backup = connect(&file, Path::new(PROGRAM)).unwrap().unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), FOREIGN);
        assert!(is_connected(&file));

        let root: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(root["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
        assert_eq!(root["hooks"]["Stop"][1]["hooks"][0]["command"], PROGRAM);
        assert_eq!(root["hooks"]["Stop"][1]["hooks"][0]["args"], json!(["--hook"]));
        assert_eq!(root["hooks"]["PreToolUse"][0]["matcher"], "AskUserQuestion|ExitPlanMode");
        for (event, _) in EVENTS {
            assert!(root["hooks"][event].is_array(), "{event}");
        }

        disconnect(&file).unwrap();
        assert!(!is_connected(&file));
        assert_eq!(fs::read_to_string(&file).unwrap(), FOREIGN);
    }

    #[test]
    fn connecting_twice_adds_nothing_twice() {
        let file = temp_dir("twice").join("settings.json");
        fs::write(&file, "{}").unwrap();
        connect(&file, Path::new(r"D:\old\HixLamp.exe")).unwrap();
        connect(&file, Path::new(PROGRAM)).unwrap();
        let root: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(root["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(root["hooks"]["Stop"][0]["hooks"][0]["command"], PROGRAM);
        disconnect(&file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
    }

    #[test]
    fn a_hook_sharing_our_group_stays() {
        let mut root = json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": PROGRAM, "args": ["--hook"]},
            {"type": "command", "command": "/usr/bin/hixlamp", "args": ["--hook"]},
            {"type": "command", "command": "other.exe"}
        ]}]}});
        remove(&mut root);
        assert_eq!(root, json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": "other.exe"}
        ]}]}}));
    }

    #[test]
    fn missing_settings_are_created() {
        let file = temp_dir("missing").join("new").join("settings.json");
        assert_eq!(disconnect(&file), Ok(()));
        assert!(!file.exists());
        assert_eq!(connect(&file, Path::new(PROGRAM)), Ok(None));
        assert!(is_connected(&file));
    }

    #[test]
    fn settings_that_make_no_sense_are_not_touched() {
        for (i, text) in ["{ // comment\n}", "[]", r#"{"hooks": []}"#, r#"{"hooks": {"Stop": 5}}"#, ""]
            .iter()
            .enumerate()
        {
            let dir = temp_dir(&format!("odd-{i}"));
            let file = dir.join("settings.json");
            fs::write(&file, text).unwrap();
            assert!(connect(&file, Path::new(PROGRAM)).is_err(), "{text}");
            assert_eq!(fs::read_to_string(&file).unwrap(), *text);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "{text}");
        }
    }
}
