//! One small file per session. Hooks write them, the tray app reads them.
//! They hold a state, a time and process ids, never any text from the chat.

use crate::session::{Phase, Process, Session};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::{fs, io};

/// The program's own folder. `HIXLAMP_HOME` moves it, for trying things out.
pub fn home() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HIXLAMP_HOME") {
        return Some(home.into());
    }
    if cfg!(target_os = "linux") {
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        let state = state.filter(|state| state.is_absolute());
        return Some(state.or_else(|| Some(std::env::home_dir()?.join(".local/state")))?.join("hixlamp"));
    }
    Some(std::env::home_dir()?.join(".hixlamp"))
}

pub fn sessions_dir() -> Option<PathBuf> {
    Some(home()?.join("sessions"))
}

pub fn save(dir: &Path, session: &Session) -> io::Result<()> {
    let process = |p: &Process| json!([p.pid, p.started]);
    let text = json!({
        "phase": session.phase.name(),
        "stamp": session.stamp,
        "agent": session.agent.as_ref().map(process),
        "family": session.family.iter().map(process).collect::<Vec<_>>(),
    })
    .to_string();
    fs::create_dir_all(dir)?;
    // Written aside and renamed, so the tray app never reads half a file.
    let draft = dir.join(format!("{}.{}.tmp", session.id, std::process::id()));
    fs::write(&draft, text)?;
    fs::rename(&draft, dir.join(format!("{}.json", session.id))).inspect_err(|_| {
        let _ = fs::remove_file(&draft);
    })
}

pub fn remove(dir: &Path, id: &str) {
    let _ = fs::remove_file(dir.join(format!("{id}.json")));
}

/// Every readable session. Anything else in the folder is skipped.
pub fn load(dir: &Path) -> Vec<Session> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| read(&entry.path()))
        .collect()
}

fn read(path: &Path) -> Option<Session> {
    if path.extension()? != "json" {
        return None;
    }
    let value: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let process = |value: &Value| {
        Some(Process {
            pid: value.get(0)?.as_u64()?.try_into().ok()?,
            started: value.get(1)?.as_u64()?,
        })
    };
    Some(Session {
        id: path.file_stem()?.to_str()?.to_owned(),
        phase: Phase::from_name(value.get("phase")?.as_str()?)?,
        stamp: value.get("stamp")?.as_u64()?,
        agent: value.get("agent").and_then(process),
        family: value
            .get("family")?
            .as_array()?
            .iter()
            .filter_map(process)
            .collect(),
    })
}

#[cfg(test)]
pub(crate) fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hixlamp-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_survive_a_round_trip() {
        let dir = temp_dir("round-trip").join("sessions");
        assert!(load(&dir).is_empty());
        let mut session = Session {
            id: "abc-1".into(),
            phase: Phase::Working,
            stamp: 1_798_000_000_123_456_789,
            agent: Some(Process { pid: 7, started: 134_000_000_000_000_001 }),
            family: vec![Process { pid: 7, started: 5 }, Process { pid: 9, started: 3 }],
        };
        save(&dir, &session).unwrap();
        assert_eq!(load(&dir), [session.clone()]);
        session.phase = Phase::Finished;
        session.agent = None;
        save(&dir, &session).unwrap();
        assert_eq!(load(&dir), [session]);
        remove(&dir, "abc-1");
        remove(&dir, "never-there");
        assert!(load(&dir).is_empty());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "no drafts left behind");
    }

    #[test]
    fn broken_files_are_skipped() {
        let dir = temp_dir("broken");
        fs::write(dir.join("a.json"), "{\"phase\": \"work").unwrap();
        fs::write(dir.join("b.json"), "[]").unwrap();
        fs::write(dir.join("c.json"), r#"{"phase":"dancing","stamp":1,"family":[]}"#).unwrap();
        fs::write(dir.join("d.txt"), "hello").unwrap();
        assert!(load(&dir).is_empty());
    }
}
