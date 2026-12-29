//! Which processes a session belongs to, and which window is in front.

use crate::session::Process;
use std::collections::HashMap;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Starts everything, so its windows say nothing about a session.
const SHELL: &str = "explorer.exe";

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// When a running process was started. `None` once it has ended.
fn started(pid: u32) -> Option<u64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let handle = Handle(handle);
        let mut times = [FILETIME::default(); 4];
        let [start, exit, kernel, user] = &mut times;
        if GetProcessTimes(handle.0, start, exit, kernel, user) == 0 {
            return None;
        }
        let ticks = |time: &FILETIME| (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64;
        (ticks(&times[1]) == 0).then(|| ticks(&times[0]))
    }
}

pub fn is_alive(process: &Process) -> bool {
    started(process.pid) == Some(process.started)
}

/// Process id → parent id and program name.
fn snapshot() -> HashMap<u32, (u32, String)> {
    let mut all = HashMap::new();
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == INVALID_HANDLE_VALUE {
            return all;
        }
        let handle = Handle(handle);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(handle.0, &mut entry);
        while more != 0 {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
            all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
            more = Process32NextW(handle.0, &mut entry);
        }
    }
    all
}

/// The agent that called this process, and everything it was started from.
pub fn callers() -> (Option<Process>, Vec<Process>) {
    let all = snapshot();
    let mut agent = None;
    let mut family: Vec<Process> = Vec::new();
    let mut pid = std::process::id();
    let mut child_started = u64::MAX;
    while let Some((parent, _)) = all.get(&pid) {
        let Some((_, name)) = all.get(parent) else { break };
        let Some(start) = started(*parent) else { break };
        // A parent younger than its child is a stranger with a reused id.
        if name == SHELL || start > child_started || family.iter().any(|p| p.pid == *parent) {
            break;
        }
        let process = Process { pid: *parent, started: start };
        if agent.is_none() && matches!(name.as_str(), "claude.exe" | "node.exe") {
            agent = Some(process);
        }
        family.push(process);
        child_started = start;
        pid = *parent;
    }
    (agent.or(family.first().copied()), family)
}

pub fn in_front() -> Option<u32> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    (pid != 0).then_some(pid)
}

/// Time since the last key press or mouse movement.
pub fn idle() -> Duration {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return Duration::ZERO;
        }
        Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_its_own_callers() {
        let (agent, family) = callers();
        assert!(!family.is_empty());
        assert!(is_alive(&agent.unwrap()));
        assert!(family.iter().all(is_alive));
    }

    #[test]
    fn an_ended_or_reused_process_is_not_alive() {
        let mut child = std::process::Command::new("cmd").args(["/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let process = Process { pid: child.id(), started: started(child.id()).unwrap() };
        assert!(is_alive(&process));
        assert!(!is_alive(&Process { started: process.started + 1, ..process }));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!is_alive(&process));
    }
}
