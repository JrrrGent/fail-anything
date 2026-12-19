use anyhow::{Context, Result, ensure};
use std::io::{self, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const LIMIT: usize = 16 * 1024;

pub struct Output {
    pub status: ExitStatus,
    pub timeout: bool,
    pub elapsed: u64,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub non_utf8: bool,
}

// Keep the tail (usually the exception) and drain the pipe even past the limit.
fn drain(mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<(String, bool, bool)>> {
    let (send, recv) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            let mut out = vec![];
            let mut buf = [0; 8192];
            let mut truncated = false;
            loop {
                let n = pipe.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                if out.len() > LIMIT {
                    out.drain(..out.len() - LIMIT);
                    truncated = true;
                }
            }
            let text = String::from_utf8_lossy(&out);
            let lossy = matches!(text, std::borrow::Cow::Owned(_));
            Ok((text.into_owned(), truncated, lossy))
        })();
        let _ = send.send(result);
    });
    recv
}

pub fn run(cmd: &mut Command, timeout_ms: u64, memory_mb: Option<u64>) -> Result<Output> {
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    ensure!(
        memory_mb.is_none_or(|m| (8..=65536).contains(&m)),
        "memory must be 8..65536 MiB"
    );
    let start = Instant::now();
    let (mut child, group) =
        platform::spawn(cmd, memory_mb).context("starting isolated command")?;
    let stdout = drain(child.stdout.take().unwrap());
    let stderr = drain(child.stderr.take().unwrap());
    let (status, timeout) = loop {
        if let Some(status) = child.try_wait()? {
            break (status, false);
        }
        if start.elapsed() >= Duration::from_millis(timeout_ms) {
            group.stop()?;
            break (child.wait()?, true);
        }
        thread::sleep(Duration::from_millis(5));
    };
    drop(group);
    let elapsed = start.elapsed().as_millis() as u64;
    let (stdout, a, lossy_out) = stdout
        .recv_timeout(Duration::from_secs(2))
        .context("stdout remained open after exit")??;
    let (stderr, b, lossy_err) = stderr
        .recv_timeout(Duration::from_secs(2))
        .context("stderr remained open after exit")??;
    Ok(Output {
        status,
        timeout,
        elapsed,
        stdout,
        stderr,
        truncated: a || b,
        non_utf8: lossy_out || lossy_err,
    })
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::Child;

    pub struct Group(i32);
    impl Group {
        pub fn stop(&self) -> io::Result<()> {
            // The child is group leader. Never address the calling process group.
            if unsafe { libc::kill(-self.0, libc::SIGKILL) } == -1 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::ESRCH) {
                    return Err(err);
                }
            }
            Ok(())
        }
    }
    impl Drop for Group {
        fn drop(&mut self) {
            let _ = self.stop();
        }
    }

    pub fn spawn(cmd: &mut Command, memory: Option<u64>) -> io::Result<(Child, Group)> {
        cmd.process_group(0);
        if let Some(mb) = memory {
            let limit = (mb * 1024 * 1024) as libc::rlim_t;
            let limits = libc::rlimit {
                rlim_cur: limit,
                rlim_max: limit,
            };
            // Only async-signal-safe work between fork and exec.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::setrlimit(libc::RLIMIT_AS, &limits) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let child = cmd.spawn()?;
        let group = Group(child.id() as i32);
        Ok((child, group))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    };
    use std::process::Child;
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*},
    };

    // KILL_ON_JOB_CLOSE also cleans up descendants on parent termination.
    pub struct Group(OwnedHandle);
    impl Group {
        pub fn stop(&self) -> io::Result<()> {
            check(unsafe { TerminateJobObject(self.0.as_raw_handle(), 124) })
        }
    }
    fn check(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn resume(pid: u32) -> io::Result<()> {
        // std::process doesn't expose the primary thread handle on stable Rust.
        // A newly created suspended process has one initial thread.
        unsafe {
            let raw = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(raw);
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            check(Thread32First(snapshot.as_raw_handle(), &mut entry))?;
            loop {
                if entry.th32OwnerProcessID == pid {
                    let raw = OpenThread(
                        THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                        0,
                        entry.th32ThreadID,
                    );
                    if raw.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    let thread = OwnedHandle::from_raw_handle(raw);
                    if GetProcessIdOfThread(thread.as_raw_handle()) != pid {
                        return Err(io::Error::other("thread owner changed"));
                    }
                    if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                        return Err(io::Error::last_os_error());
                    }
                    return Ok(());
                }
                check(Thread32Next(snapshot.as_raw_handle(), &mut entry))?;
            }
        }
    }

    pub fn spawn(cmd: &mut Command, memory: Option<u64>) -> io::Result<(Child, Group)> {
        // Assign before user code can spawn grandchildren. Every raw handle is
        // checked before transferring ownership to OwnedHandle.
        unsafe {
            let raw = CreateJobObjectW(null(), null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(raw);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if let Some(mb) = memory {
                limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                limits.ProcessMemoryLimit = (mb * 1024 * 1024) as usize;
            }
            check(SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            let mut child = cmd
                .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
                .spawn()?;
            if let Err(e) = check(AssignProcessToJobObject(
                job.as_raw_handle(),
                child.as_raw_handle(),
            ))
            .and_then(|_| resume(child.id()))
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            Ok((child, Group(job)))
        }
    }
}
