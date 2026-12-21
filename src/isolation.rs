use crate::process::{self, Output};
use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[cfg(any(test, target_os = "linux"))]
mod linux;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Args)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// Experimental OS sandbox. Isolates networking unless explicitly overridden
    #[arg(long)]
    pub sandbox: bool,
    /// Make the disposable project read-only (implies --sandbox)
    #[arg(long)]
    pub read_only: bool,
    /// Sandbox networking. Host sharing requires --sandbox on Linux
    #[arg(long, value_enum)]
    pub network: Option<Network>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    Isolated,
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Bubblewrap,
    AppContainer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    backend: Backend,
    network: Network,
    read_only: bool,
}
impl std::fmt::Display for Evidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} · {} network · {} project",
            match self.backend {
                Backend::Bubblewrap => "bubblewrap",
                Backend::AppContainer => "AppContainer",
            },
            if self.network == Network::Isolated {
                "isolated"
            } else {
                "host"
            },
            if self.read_only {
                "read-only"
            } else {
                "writable"
            }
        )
    }
}

impl Policy {
    pub fn inactive(&self) -> bool {
        *self == Self::default()
    }

    pub fn effective(&self) -> Result<Option<Evidence>> {
        if self.inactive() {
            return Ok(None);
        }
        let network = self.network.unwrap_or(Network::Isolated);
        ensure!(
            network != Network::Host || (self.sandbox && cfg!(target_os = "linux")),
            "--network host requires explicit --sandbox on Linux"
        );
        let backend = match std::env::consts::OS {
            "linux" => Backend::Bubblewrap,
            "windows" => Backend::AppContainer,
            _ => anyhow::bail!("OS sandbox unavailable on this platform. No command was launched"),
        };
        Ok(Some(Evidence {
            backend,
            network,
            read_only: self.read_only,
        }))
    }
}

pub struct Sandbox {
    pub evidence: Option<Evidence>,
    #[cfg(target_os = "linux")]
    root: std::path::PathBuf,
    #[cfg(windows)]
    container: Option<process::appcontainer::Container>,
}

impl Sandbox {
    pub fn prepare(_root: &Path, policy: &Policy) -> Result<Self> {
        let evidence = policy.effective()?;
        #[cfg(windows)]
        let container = evidence
            .map(|p| process::appcontainer::Container::new(_root, p.read_only))
            .transpose()?;
        Ok(Self {
            evidence,
            #[cfg(target_os = "linux")]
            root: _root.to_owned(),
            #[cfg(windows)]
            container,
        })
    }

    pub fn run(&self, cmd: &mut Command, timeout: u64, memory: Option<u64>) -> Result<Output> {
        if self.evidence.is_none() {
            return process::run(cmd, timeout, memory);
        }
        #[cfg(target_os = "linux")]
        return linux::run(&self.root, self.evidence.unwrap(), cmd, timeout, memory);
        #[cfg(windows)]
        return self
            .container
            .as_ref()
            .expect("prepared AppContainer")
            .run(cmd, timeout, memory);
        #[cfg(not(any(windows, target_os = "linux")))]
        anyhow::bail!("OS sandbox unavailable")
    }
}
