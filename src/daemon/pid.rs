//! Pid file of a daemon started by hand (`llmx daemon start`).

use crate::paths;

pub fn read_pid() -> Option<i32> {
    std::fs::read_to_string(paths::pid_file()).ok()?.trim().parse().ok()
}

pub fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

pub fn write(pid: u32) -> std::io::Result<()> {
    std::fs::write(paths::pid_file(), pid.to_string())
}

pub fn clear() {
    let _ = std::fs::remove_file(paths::pid_file());
}

/// SIGTERM, then wait up to 3s for it to exit.
pub fn terminate(pid: i32) {
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..30 {
        if !alive(pid) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    clear();
}
