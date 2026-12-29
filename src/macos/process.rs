//! Which processes a session belongs to.

use crate::session::Process;
use libc::{c_int, c_void};

/// Starts everything, so it says nothing about a session.
const LAUNCHD: u32 = 1;

fn info<T>(pid: u32, flavor: c_int) -> Option<T> {
    let size = size_of::<T>() as c_int;
    let mut info = std::mem::MaybeUninit::<T>::zeroed();
    let read = unsafe { libc::proc_pidinfo(pid as c_int, flavor, 0, info.as_mut_ptr().cast::<c_void>(), size) };
    // Plain numbers, for which zeros are fine as well
    (read == size).then(|| unsafe { info.assume_init() })
}

/// When a process was started, in microseconds. macOS tells this only about
/// the user's own processes.
fn started(pid: u32) -> Option<u64> {
    let info: libc::proc_bsdinfo = info(pid, libc::PROC_PIDTBSDINFO)?;
    (info.pbi_status != libc::SZOMB).then_some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

pub fn is_alive(process: &Process) -> bool {
    started(process.pid) == Some(process.started)
}

/// The agent that called this process, and everything it was started from.
pub fn callers() -> (Option<Process>, Vec<Process>) {
    let mut agent = None;
    let mut family = Vec::new();
    // Terminal starts shells through login, which belongs to root. The short
    // form tells the parent of such processes too.
    let short = |pid| info::<libc::proc_bsdshortinfo>(pid, libc::PROC_PIDT_SHORTBSDINFO);
    let mut next = short(std::process::id()).map(|info| info.pbsi_ppid);
    while let Some(pid) = next.filter(|pid| *pid > LAUNCHD) {
        let Some(info) = short(pid) else { break };
        let process = Process { pid, started: started(pid).unwrap_or(0) };
        let name = info.pbsi_comm.map(|c| c as u8);
        let name = name.split(|c| *c == 0).next().unwrap_or_default();
        if agent.is_none() && matches!(name, b"claude" | b"node") {
            agent = Some(process);
        }
        family.push(process);
        next = Some(info.pbsi_ppid);
    }
    (agent.or(family.first().copied()), family)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_its_own_callers() {
        let (agent, family) = callers();
        assert!(is_alive(&agent.unwrap()));
        assert_eq!(family[0].pid, std::os::unix::process::parent_id());
        assert!(!is_alive(&Process { started: 1, ..family[0] }));
    }
}
