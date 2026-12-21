use super::{Evidence, Network};
use anyhow::{Result, ensure};
use std::{fs, path::Path, process::Command};

const BWRAP: &str = "/usr/bin/bwrap";

fn launch(root: &Path, policy: Evidence, cmd: &Command, status_fd: i32) -> Result<Command> {
    let mut wrapper = Command::new(BWRAP);
    wrapper.env_clear();
    for (name, value) in cmd.get_envs() {
        if let Some(value) = value {
            wrapper.env(name, value);
        }
    }
    wrapper
        .args([
            "--die-with-parent",
            "--new-session",
            "--unshare-user",
            "--disable-userns",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--cap-drop",
            "ALL",
            "--json-status-fd",
        ])
        .arg(status_fd.to_string());
    if policy.network == Network::Isolated {
        wrapper.arg("--unshare-net");
    }
    // Start from an empty filesystem. Never bind /, /home or the host temp directory.
    for path in [
        "/usr",
        "/bin",
        "/lib",
        "/lib64",
        "/sbin",
        "/etc/ld.so.cache",
        "/etc/hosts",
        "/etc/nsswitch.conf",
    ] {
        let path = Path::new(path);
        if path.is_dir() && path.is_symlink() {
            wrapper.arg("--symlink").arg(fs::read_link(path)?).arg(path);
        } else if path.exists() {
            wrapper.arg("--ro-bind").arg(path).arg(path);
        }
    }
    if policy.network == Network::Host && Path::new("/etc/resolv.conf").is_file() {
        wrapper.args(["--ro-bind", "/etc/resolv.conf", "/etc/resolv.conf"]);
    }
    wrapper.args(["--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"]);
    wrapper.arg("--ro-bind").arg(root).arg(root);
    for name in ["project", "home", "events"] {
        let path = root.join(name);
        if name == "events" && !path.exists() {
            continue;
        }
        ensure!(
            path.symlink_metadata()?.is_dir(),
            "sandbox directory changed"
        );
        if name != "project" || !policy.read_only {
            wrapper.arg("--bind").arg(&path).arg(&path);
        }
    }
    wrapper
        .arg("--chdir")
        .arg(root.join("project"))
        .arg("--")
        .arg(cmd.get_program())
        .args(cmd.get_args());
    Ok(wrapper)
}

#[cfg(target_os = "linux")]
pub(super) fn run(
    root: &Path,
    policy: Evidence,
    cmd: &Command,
    timeout: u64,
    memory: Option<u64>,
) -> Result<super::Output> {
    use super::process;
    use std::{
        io::{Read, Seek},
        os::{fd::AsRawFd, unix::process::CommandExt},
    };
    ensure!(
        Path::new(BWRAP).is_file(),
        "sandbox requires bubblewrap at {BWRAP} with --disable-userns and --json-status-fd"
    );
    let mut status = tempfile::tempfile()?;
    let fd = status.as_raw_fd();
    ensure!(fd > 2, "no file descriptor available for bubblewrap status");
    let mut wrapper = launch(root, policy, cmd, fd)?;
    // SAFETY: fcntl is async-signal-safe. Keep this single anonymous status
    // file across exec in the child only. It stays open until collection below.
    unsafe {
        wrapper.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let out = process::run(&mut wrapper, timeout, memory)?;
    status.rewind()?;
    let mut text = String::new();
    status.take(16 * 1024).read_to_string(&mut text)?;
    ensure!(
        confirmed(&text, out.timeout)?,
        "bubblewrap could not confirm sandbox execution. Check user namespaces, bubblewrap flags, timeout and runtime location (/usr or the project copy). {}",
        out.stderr.trim()
    );
    Ok(out)
}

fn confirmed(text: &str, timeout: bool) -> Result<bool> {
    let records: Vec<serde_json::Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let started = records
        .iter()
        .any(|v| v["child-pid"].as_u64().is_some_and(|id| id > 0));
    let finished = records.iter().any(|v| v["exit-code"].as_u64().is_some());
    Ok(started && (finished || timeout))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_requires_launch_evidence_even_on_timeout() -> Result<()> {
        let start = r#"{"child-pid":123}"#;
        let exit = r#"{"exit-code":1}"#;
        assert!(!confirmed("", true)?);
        assert!(!confirmed(exit, false)?);
        assert!(!confirmed(start, false)?);
        assert!(confirmed(start, true)?);
        assert!(confirmed(&format!("{start}\n{exit}\n"), false)?);
        assert!(confirmed("invalid", false).is_err());
        Ok(())
    }
    #[test]
    fn mount_plan_keeps_host_roots_out_and_arguments_literal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for name in ["home", "project", "events"] {
            fs::create_dir(root.join(name))?;
        }
        for network in [Network::Host, Network::Isolated] {
            for read_only in [true, false] {
                let policy = Evidence {
                    backend: super::super::Backend::Bubblewrap,
                    network,
                    read_only,
                };
                let mut cmd = Command::new("/usr/bin/python3");
                cmd.args(["a b.py", "--bind", "/"]);
                let wrapper = launch(root, policy, &cmd, 8)?;
                let args: Vec<_> = wrapper.get_args().collect();
                let (flags, rest) = args.split_at(args.iter().position(|s| *s == "--").unwrap());
                assert_eq!(rest, ["--", "/usr/bin/python3", "a b.py", "--bind", "/"]);
                assert_eq!(
                    flags.iter().any(|s| *s == "--unshare-net"),
                    network == Network::Isolated
                );
                assert!(flags.iter().any(|s| *s == "--disable-userns"));
                for pair in flags.windows(2) {
                    if pair[0] == "--bind" {
                        assert!(Path::new(pair[1]).starts_with(root));
                    }
                    if pair[0] == "--ro-bind" {
                        assert!(!["/", "/home", "/tmp", "/etc"].iter().any(|s| pair[1] == *s));
                    }
                }
                assert_eq!(
                    flags
                        .windows(2)
                        .any(|p| p[0] == "--bind" && p[1] == root.join("project")),
                    !read_only
                );
            }
        }
        Ok(())
    }
}
