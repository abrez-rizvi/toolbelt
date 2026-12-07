use crate::error::McpaxError;
use tokio::process::Command;

#[cfg(unix)]
pub fn configure_process_group(cmd: &mut Command) {
    cmd.process_group(0);
}

#[cfg(not(unix))]
pub fn configure_process_group(_cmd: &mut Command) {}

#[cfg(windows)]
pub struct JobGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for JobGuard {}
#[cfg(windows)]
unsafe impl Sync for JobGuard {}

#[cfg(windows)]
impl JobGuard {
    pub fn attach(raw_handle: Option<std::os::windows::io::RawHandle>) -> Result<Self, McpaxError> {
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        let Some(proc_handle) = raw_handle else {
            return Err(McpaxError::transport(
                "child process handle unavailable for JobObject",
                None,
            ));
        };

        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return Err(McpaxError::transport("CreateJobObjectW failed", None));
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let set_ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set_ok == 0 {
                CloseHandle(job);
                return Err(McpaxError::transport("SetInformationJobObject failed", None));
            }

            let assign_ok = AssignProcessToJobObject(job, proc_handle as _);
            if assign_ok == 0 {
                CloseHandle(job);
                return Err(McpaxError::transport("AssignProcessToJobObject failed", None));
            }

            Ok(Self { handle: job })
        }
    }
}

#[cfg(windows)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(unix)]
pub struct JobGuard {
    pgid: Option<u32>,
}

#[cfg(unix)]
impl JobGuard {
    pub fn attach_pid(pid: Option<u32>) -> Self {
        Self { pgid: pid }
    }
}

#[cfg(unix)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.pgid {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &format!("-{pgid}")])
                .status();
        }
    }
}
