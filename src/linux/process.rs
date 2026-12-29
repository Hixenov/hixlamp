//! Which processes a session belongs to, read from /proc.

use crate::session::Process;
use std::fs;

/// These start everything, so their windows say nothing about a session.
const SHELLS: [&str; 4] = ["systemd", "plasmashell", "kwin_wayland", "krunner"];

struct Status {
    name: String,
    parent: u32,
    /// In clock ticks since the start of the system.
    started: u64,
}

fn status(pid: u32) -> Option<Status> {
    parse(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// See proc_pid_stat(5). The name can contain spaces and brackets itself.
fn parse(stat: &str) -> Option<Status> {
    let (start, rest) = stat.rsplit_once(") ")?;
    let fields: Vec<&str> = rest.split_ascii_whitespace().collect();
    // Ended, but its parent has not noticed yet
    if matches!(*fields.first()?, "Z" | "X") {
        return None;
    }
    Some(Status {
        name: start.split_once('(')?.1.to_owned(),
        parent: fields.get(1)?.parse().ok()?,
        started: fields.get(19)?.parse().ok()?,
    })
}

pub fn is_alive(process: &Process) -> bool {
    status(process.pid).is_some_and(|status| status.started == process.started)
}

/// The agent that called this process, and everything it was started from.
pub fn callers() -> (Option<Process>, Vec<Process>) {
    let mut agent = None;
    let mut family = Vec::new();
    let mut next = status(std::process::id()).map(|status| status.parent);
    while let Some(pid) = next.filter(|pid| *pid > 1) {
        let Some(status) = status(pid) else { break };
        if SHELLS.contains(&status.name.as_str()) {
            break;
        }
        let process = Process { pid, started: status.started };
        if agent.is_none() && matches!(status.name.as_str(), "claude" | "node") {
            agent = Some(process);
        }
        family.push(process);
        next = Some(status.parent);
    }
    (agent.or(family.first().copied()), family)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_with_brackets() {
        let stat = "42 (a) (b c) S 7 42 42 0 -1 4194304 1 2 3 4 5 6 7 8 20 0 1 0 98765 1000 1";
        let status = parse(stat).unwrap();
        assert_eq!((status.name.as_str(), status.parent, status.started), ("a) (b c", 7, 98765));
        assert!(parse(&stat.replace(" S ", " Z ")).is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn finds_its_own_callers() {
        let (agent, family) = callers();
        assert!(is_alive(&agent.unwrap()));
        assert!(family.iter().all(is_alive));
        assert!(!is_alive(&Process { started: 1, ..family[0] }));
    }
}
