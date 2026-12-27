//! The memory limit of a reader process, enforced from outside it.
//!
//! A small file can make the engine use many times its size, and no check of the file alone
//! catches every such file. Each system has its own means:
//!
//! - **macOS** has no limit a process can be given, so the shell looks at the reader's physical
//!   footprint (what Activity Monitor shows) every few milliseconds while it works, and kills it
//!   above the limit. The reader can pass the limit by what it allocates between two looks.
//! - **Windows**: a job object. An allocation that would pass the limit fails, which ends the
//!   reader. The job also ends it when the shell is gone, and allows it no child process.
//! - **Linux**: `RLIMIT_DATA`, set on the reader by the shell. An allocation that would pass the
//!   limit fails, as on Windows. It counts private writable memory, not files mapped for reading.
//!
//! A reader reads its file only when it is asked the first question, and the limit is in place
//! before that.

use std::io;
use std::process::Child;
#[cfg(target_os = "macos")]
use std::time::Duration;

/// What one reader may use. The largest files that pass the check stay well below it.
pub const LIMIT: u64 = 512 << 20;

/// How often a working reader is looked at.
#[cfg(target_os = "macos")]
pub const LOOK: Duration = Duration::from_millis(4);
/// How often one that does nothing is; a question wakes the watch at once.
#[cfg(target_os = "macos")]
pub const LOOK_IDLE: Duration = Duration::from_secs(1);

/// What a process uses now.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    /// Processor time so far; it stands still while the process does nothing.
    pub time: u64,
    /// The most it used at any moment, as the system noted it.
    pub peak: u64,
}

/// The usage of a process that was not reaped yet, `None` when the system does not say.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn usage(child: &Child) -> Option<Usage> {
    let pid = libc::c_int::try_from(child.id()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the buffer is a `rusage_info_v4`, which is what this flavor writes, and lives for
    // the call; all zeros is a valid value of it.
    let info = unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast()) != 0 {
            return None;
        }
        info.assume_init()
    };
    Some(Usage {
        bytes: info.ri_phys_footprint,
        time: info.ri_user_time.wrapping_add(info.ri_system_time),
        peak: info.ri_lifetime_max_phys_footprint,
    })
}

/// Keeps the limit in place as long as it lives.
#[cfg(target_os = "macos")]
pub struct Guard;

#[cfg(target_os = "macos")]
impl Guard {
    /// Nothing to set: `host` watches the process with [`usage`].
    pub fn put(_child: &Child, _limit: u64) -> io::Result<Guard> {
        Ok(Guard)
    }
}

#[cfg(target_os = "linux")]
pub struct Guard;

#[cfg(target_os = "linux")]
impl Guard {
    #[allow(unsafe_code)]
    pub fn put(child: &Child, limit: u64) -> io::Result<Guard> {
        let pid = libc::pid_t::try_from(child.id()).map_err(io::Error::other)?;
        let limit = libc::rlimit {
            rlim_cur: limit,
            rlim_max: limit,
        };
        // SAFETY: `limit` lives for the call and no old limit is asked for.
        let set = unsafe {
            libc::prlimit(
                pid,
                libc::RLIMIT_DATA,
                &raw const limit,
                std::ptr::null_mut(),
            )
        };
        if set == 0 {
            Ok(Guard)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Whether the reader ended because an allocation failed: Rust aborts then.
    #[allow(clippy::unused_self)]
    pub fn was_reached(&self, ended: std::process::ExitStatus) -> bool {
        use std::os::unix::process::ExitStatusExt;
        ended.signal() == Some(libc::SIGABRT)
    }
}

/// The job the reader is in. Closing it ends the reader.
#[cfg(windows)]
pub struct Guard {
    job: std::os::windows::io::OwnedHandle,
    limit: u64,
}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Guard {
    pub fn put(child: &Child, limit: u64) -> io::Result<Guard> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = usize::try_from(limit).map_err(io::Error::other)?;
        let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
        // SAFETY: the job handle is new and owned here from the first line on; `limits` is the
        // structure this class asks for, with its size, and lives for the call; the process
        // handle belongs to `child`, which outlives the call.
        let job = unsafe {
            let job = OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0);
            let raw = HANDLE(job.as_raw_handle());
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )?;
            AssignProcessToJobObject(raw, HANDLE(child.as_raw_handle()))?;
            job
        };
        Ok(Guard { job, limit })
    }

    /// Whether the reader came close to the limit before it ended: the allocation that failed is
    /// not part of its peak.
    pub fn was_reached(&self, _ended: std::process::ExitStatus) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            QueryInformationJobObject,
        };
        let mut seen = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let Ok(size) = u32::try_from(size_of_val(&seen)) else {
            return false;
        };
        // SAFETY: the job handle is open, and `seen` is the structure this class fills, with its
        // size.
        let asked = unsafe {
            QueryInformationJobObject(
                Some(HANDLE(self.job.as_raw_handle())),
                JobObjectExtendedLimitInformation,
                (&raw mut seen).cast(),
                size,
                None,
            )
        };
        asked.is_ok() && seen.PeakProcessMemoryUsed as u64 >= self.limit / 2
    }
}
