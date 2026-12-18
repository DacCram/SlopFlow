//! Child-process lifetime: helper processes (the cleanup `llama-server`) are placed in a job
//! object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. The job handle lives as long as SlopFlow,
//! so the children die with it even after a crash, and never keep holding VRAM.

use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

/// The job handle, stored as an integer so the static is `Send + Sync`. Never closed: the OS
/// closes it when SlopFlow exits, which is what kills the children.
static JOB: OnceLock<Option<usize>> = OnceLock::new();

fn job() -> Option<HANDLE> {
    let raw = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok.is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(job.0 as usize)
    });
    raw.map(|h| HANDLE(h as *mut core::ffi::c_void))
}

/// Make the process `pid` terminate when SlopFlow exits (normally or not). Returns false if
/// the job could not be created or the process could not be assigned; the caller should then
/// still stop the child itself on shutdown.
pub fn kill_on_exit(pid: u32) -> bool {
    let Some(job) = job() else {
        return false;
    };
    unsafe {
        let Ok(proc) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = AssignProcessToJobObject(job, proc).is_ok();
        let _ = CloseHandle(proc);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigns_a_child_and_rejects_a_missing_pid() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/C", "ping -n 3 127.0.0.1 >NUL"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("spawn cmd.exe");
        assert!(kill_on_exit(child.id()));
        let _ = child.kill();
        let _ = child.wait();
        // pid 0 is the idle process: never assignable.
        assert!(!kill_on_exit(0));
    }
}
