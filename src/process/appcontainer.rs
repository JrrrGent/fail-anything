//! A fresh Windows AppContainer profile for one disposable run.
use super::{
    Output, drain, finish,
    platform::{check, create_job},
};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    path::Path,
    process::{Command, ExitStatus},
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    Storage::FileSystem::{
        DELETE, FILE_DELETE_CHILD, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        WRITE_DAC, WRITE_OWNER,
    },
    System::Threading::*,
};

fn wide(s: &OsStr) -> Result<Vec<u16>> {
    let mut buf: Vec<_> = s.encode_wide().collect();
    ensure!(!buf.contains(&0), "embedded null in Windows command");
    buf.push(0);
    Ok(buf)
}

// Windows CRT rules, including empty arguments and trailing slashes.
fn quote(line: &mut Vec<u16>, arg: &OsStr) -> Result<()> {
    let buf = wide(arg)?;
    if buf.len() > 1 && !buf.iter().any(|ch| matches!(ch, 9 | 32 | 34)) {
        line.extend_from_slice(&buf[..buf.len() - 1]);
        return Ok(());
    }
    let mut slashes = 0;
    line.push(34);
    for &ch in &buf[..buf.len() - 1] {
        if ch == 92 {
            slashes += 1;
            continue;
        }
        let count = if ch == 34 { 2 * slashes + 1 } else { slashes };
        line.extend(std::iter::repeat_n(92, count));
        slashes = 0;
        line.push(ch);
    }
    line.extend(std::iter::repeat_n(92, 2 * slashes));
    line.push(34);
    Ok(())
}

pub struct Container(PSID, Vec<u16>);
impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: only delete a profile successfully created by this instance.
        unsafe {
            FreeSid(self.0);
            let hr = DeleteAppContainerProfile(self.1.as_ptr());
            if hr < 0 {
                eprintln!(
                    "warning: temporary AppContainer profile {} could not be removed ({hr:#x})",
                    String::from_utf16_lossy(&self.1[..self.1.len() - 1])
                );
            }
        }
    }
}

struct Local(HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: All wrapped descriptors and ACLs use the LocalFree allocator.
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn win_error(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

impl Container {
    pub fn new(root: &Path, read_only: bool) -> Result<Self> {
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|e| anyhow::anyhow!("generating container name ({e})"))?;
        let name = wide(OsStr::new(&format!(
            "FailAnything.{:032x}",
            u128::from_le_bytes(id)
        )))?;
        let mut sid = null_mut();
        // SAFETY: terminated strings. Never reuse a pre-existing profile.
        let hr = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        ensure!(
            hr >= 0 && !sid.is_null(),
            "creating disposable AppContainer profile failed ({hr:#x}). Run from an ordinary Windows terminal outside other sandboxes"
        );
        let container = Self(sid, name);
        let read = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
        container
            .access(root, GRANT_ACCESS, read)
            .context("granting AppContainer read access to disposable workspace")?;
        // Override any broader inherited package permissions on the project.
        // Shared SYNCHRONIZE and READ_CONTROL bits must remain readable.
        if read_only {
            container
                .access(
                    &root.join("project"),
                    DENY_ACCESS,
                    (FILE_GENERIC_WRITE & !read)
                        | DELETE
                        | FILE_DELETE_CHILD
                        | WRITE_DAC
                        | WRITE_OWNER,
                )
                .context("protecting disposable project against writes")?;
        }
        for dir in ["home", "events", "project"] {
            let path = root.join(dir);
            if path.is_dir() && (dir != "project" || !read_only) {
                container
                    .access(&path, GRANT_ACCESS, read | FILE_GENERIC_WRITE | DELETE)
                    .with_context(|| format!("granting AppContainer access to disposable {dir}"))?;
            }
        }
        Ok(container)
    }

    // Only called on fresh private staging directories, before any workload runs.
    fn access(&self, dir: &Path, mode: ACCESS_MODE, permissions: u32) -> Result<()> {
        let path = wide(dir.as_os_str())?;
        let mut old = null_mut();
        let mut sd = null_mut();
        let mut acl = null_mut();
        let grant = EXPLICIT_ACCESS_W {
            grfAccessPermissions: permissions,
            grfAccessMode: mode,
            grfInheritance: CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                ptstrName: self.0.cast(),
                ..Default::default()
            },
        };
        // SAFETY: the SID and source descriptor outlive the ACL construction and update.
        unsafe {
            win_error(GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut old,
                null_mut(),
                &mut sd,
            ))?;
            let _source = Local(sd);
            ensure!(
                !old.is_null(),
                "workspace requires a filesystem with Windows ACLs"
            );
            win_error(SetEntriesInAclW(1, &grant, old, &mut acl))?;
            let _updated = Local(acl.cast());
            win_error(SetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null(),
            ))?;
        }
        Ok(())
    }

    fn verify(&self, process: HANDLE) -> Result<()> {
        // SAFETY: query only the suspended process. Buffer is pointer-aligned and
        // all variable-length pointers are used before the next query overwrites it.
        unsafe {
            let mut raw = null_mut();
            check(OpenProcessToken(process, TOKEN_QUERY, &mut raw))?;
            let token = OwnedHandle::from_raw_handle(raw);
            let mut buf = [0usize; 512];
            let mut len = 0;
            let mut query = |kind| -> io::Result<*const usize> {
                check(GetTokenInformation(
                    token.as_raw_handle(),
                    kind,
                    buf.as_mut_ptr().cast(),
                    size_of_val(&buf) as u32,
                    &mut len,
                ))?;
                Ok(buf.as_ptr())
            };
            ensure!(
                *query(TokenIsAppContainer)?.cast::<u32>() == 1,
                "missing AppContainer token"
            );
            let sid = (*query(TokenAppContainerSid)?.cast::<TOKEN_APPCONTAINER_INFORMATION>())
                .TokenAppContainer;
            ensure!(
                !sid.is_null() && EqualSid(sid, self.0) != 0,
                "unexpected AppContainer SID"
            );
            ensure!(
                *query(TokenCapabilities)?.cast::<u32>() == 0,
                "unexpected AppContainer capabilities"
            );
        }
        Ok(())
    }

    pub fn run(&self, cmd: &Command, timeout: u64, memory: Option<u64>) -> Result<Output> {
        let program = Path::new(cmd.get_program());
        let exe = if program.is_absolute() {
            program.to_owned()
        } else {
            let name = program.to_str().context("invalid program name")?;
            ensure!(
                program.components().count() == 1,
                "use an absolute .exe or a relative project path"
            );
            crate::find_program(name.strip_suffix(".exe").unwrap_or(name))
                .context("AppContainer executable not found on PATH")?
        };
        ensure!(
            exe.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
            "AppContainer requires a native .exe. Use node with a script instead of a .cmd shim"
        );
        let app = wide(exe.as_os_str())?;
        let cwd = wide(
            cmd.get_current_dir()
                .context("missing working directory")?
                .as_os_str(),
        )?;
        let mut line = Vec::new();
        quote(&mut line, exe.as_os_str())?;
        for arg in cmd.get_args() {
            line.push(32);
            quote(&mut line, arg)?
        }
        line.push(0);
        let mut env = Vec::new();
        for (key, value) in cmd.get_envs() {
            if let Some(value) = value {
                env.extend(wide(key)?);
                *env.last_mut().unwrap() = 61;
                env.extend(wide(value)?);
            }
        }
        env.push(0);
        let start = Instant::now();
        let job = create_job(memory)?;
        let (input, closed) = io::pipe()?;
        drop(closed);
        let (stdout, out) = io::pipe()?;
        let (stderr, err) = io::pipe()?;
        let handles = [
            input.as_raw_handle(),
            out.as_raw_handle(),
            err.as_raw_handle(),
        ];
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: self.0,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: every attribute value, buffer and handle lives through CreateProcessW.
        // No user instructions run before job assignment and token validation.
        let process = unsafe {
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
            ensure!(bytes > 0, "Windows startup attributes unavailable");
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let list = storage.as_mut_ptr().cast();
            check(InitializeProcThreadAttributeList(list, 2, 0, &mut bytes))?;
            struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
            impl Drop for Attributes {
                fn drop(&mut self) {
                    unsafe { DeleteProcThreadAttributeList(self.0) }
                }
            }
            let _guard = Attributes(list);
            for h in handles {
                check(SetHandleInformation(
                    h,
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                ))?;
            }
            for (key, value, len) in [
                (
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                    (&raw const caps).cast(),
                    size_of_val(&caps),
                ),
                (
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                    handles.as_ptr().cast(),
                    size_of_val(&handles),
                ),
            ] {
                check(UpdateProcThreadAttribute(
                    list,
                    0,
                    key as usize,
                    value,
                    len,
                    null_mut(),
                    null(),
                ))?;
            }
            let mut info = STARTUPINFOEXW {
                lpAttributeList: list,
                ..Default::default()
            };
            info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            info.StartupInfo.hStdInput = handles[0];
            info.StartupInfo.hStdOutput = handles[1];
            info.StartupInfo.hStdError = handles[2];
            check(CreateProcessW(app.as_ptr(),line.as_mut_ptr(),null(),null(),1,
                EXTENDED_STARTUPINFO_PRESENT|CREATE_SUSPENDED|CREATE_NO_WINDOW|CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),cwd.as_ptr(),&info.StartupInfo,&mut pi))
                .context("starting AppContainer. Use a runtime accessible to packaged apps, e.g. a system-wide installation")?;
            let process = OwnedHandle::from_raw_handle(pi.hProcess);
            let thread = OwnedHandle::from_raw_handle(pi.hThread);
            if let Err(error) = check(
                windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                    job.0.as_raw_handle(),
                    process.as_raw_handle(),
                ),
            ) {
                TerminateProcess(process.as_raw_handle(), 1);
                return Err(error).context("assigning AppContainer to job");
            }
            self.verify(process.as_raw_handle())
                .context("validating AppContainer")?;
            ensure!(
                ResumeThread(thread.as_raw_handle()) == 1,
                "could not resume AppContainer"
            );
            process
        };
        drop((input, out, err));
        let stdout = drain(stdout);
        let stderr = drain(stderr);
        let mut code = 0;
        // SAFETY: process is owned until after waiting and collecting its exit status.
        let timed_out = unsafe {
            let timed_out = match WaitForSingleObject(process.as_raw_handle(), timeout.try_into()?)
            {
                WAIT_OBJECT_0 => false,
                WAIT_TIMEOUT => {
                    job.stop()?;
                    ensure!(
                        WaitForSingleObject(process.as_raw_handle(), 5000) == WAIT_OBJECT_0,
                        "AppContainer did not stop"
                    );
                    true
                }
                _ => return Err(io::Error::last_os_error().into()),
            };
            check(GetExitCodeProcess(process.as_raw_handle(), &mut code))?;
            timed_out
        };
        drop(job);
        ensure!(
            timed_out || code != 0xc0000135,
            "AppContainer could not load a required DLL. Use a system-wide runtime accessible to packaged apps or a portable runtime in the project copy"
        );
        finish(start, ExitStatus::from_raw(code), timed_out, stdout, stderr)
    }
}
