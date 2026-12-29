//! Library crate root shared by the desktop binary (`main.rs`) and integration tests.

pub mod commands;
pub mod core;

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

/// Set while the current process is handing over to an elevated replacement.
pub static HANDING_OFF_TO_ELEVATED: AtomicBool = AtomicBool::new(false);
static JOB_HANDLE: AtomicIsize = AtomicIsize::new(0);

pub fn setup_job_object() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, GetCurrentProcess());
            JOB_HANDLE.store(job, Ordering::SeqCst);
            core::manager::set_job_handle(job as usize);
        }
    }
}

/// Toggles `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` on the process job object.
/// Used during elevation handoff so an exiting parent never kills the elevated child.
pub fn set_job_kill_on_close(enabled: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let job = JOB_HANDLE.load(Ordering::SeqCst);
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = if enabled {
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK
            } else {
                JOB_OBJECT_LIMIT_BREAKAWAY_OK
            };
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = enabled;
}
