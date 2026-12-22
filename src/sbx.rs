use anyhow::{bail, Context, Result};
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

pub struct Sbx {
    root: PathBuf,
}

impl Sbx {
    pub fn new(root: &Path) -> Self {
        Self { root: root.into() }
    }

    fn command(&self) -> Command {
        let mut command = Command::new("sbx");
        command.current_dir(&self.root);
        command
    }

    pub fn inventory(&self) -> Result<HashSet<String>> {
        let output = self.command().args(["ls", "--quiet"]).output()
            .context("Cannot start sbx; install Docker Sandboxes and ensure sbx is on PATH")?;
        if !output.status.success() {
            bail!("sbx ls failed: {}", String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(String::from_utf8(output.stdout)?.lines()
            .map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect())
    }

    pub fn run<I, S>(&self, args: I) -> Result<()>
    where I: IntoIterator<Item = S>, S: AsRef<OsStr> {
        // No shell interpolation, so paths and argument boundaries are preserved
        // across platforms. Inherit the terminal for interactive sessions.
        let status = self.command().args(args).status().context("Cannot execute sbx")?;
        if !status.success() {
            bail!("sbx exited unsuccessfully ({status})");
        }
        Ok(())
    }

    pub fn reopen(&self, name: &str, native: &[OsString]) -> Result<()> {
        let mut args: Vec<OsString> = ["run", "--name", name].map(OsString::from).into();
        if !native.is_empty() {
            args.push("--".into());
            args.extend_from_slice(native);
        }
        self.run(args)
    }

    pub fn start(&self, name: &str) -> Result<()> {
        self.run(["run", "-d", "--name", name])
    }

    pub fn exec(&self, name: &str, native: &[OsString], interactive: bool) -> Result<()> {
        let mut args = vec![OsString::from("exec")];
        if interactive {
            args.push("-it".into());
        }
        args.push(name.into());
        args.extend_from_slice(native);
        self.run(args)
    }
}
