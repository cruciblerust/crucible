use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

/// One process run to completion: the exit code and both streams.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub program: String,
    pub args: Vec<String>,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }

    /// The command as a person would type it.
    pub fn command_line(&self) -> String {
        if self.args.is_empty() {
            return self.program.clone();
        }

        format!("{} {}", self.program, self.args.join(" "))
    }

    /// The streams, stderr first, for a failure detail.
    pub fn output(&self) -> String {
        if self.stderr.trim().is_empty() {
            self.stdout.clone()
        } else if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else {
            format!("{}\n{}", self.stderr, self.stdout)
        }
    }
}

pub fn run(root: &Path, program: &str, args: &[String]) -> Result<CommandOutput> {
    run_with_env(root, program, args, &[])
}

pub fn run_with_env(
    root: &Path,
    program: &str,
    args: &[String],
    env: &[(String, String)],
) -> Result<CommandOutput> {
    let mut command = Command::new(program);
    command.current_dir(root).args(args);

    for (key, value) in env {
        command.env(key, value);
    }

    let output = command
        .output()
        .with_context(|| format!("could not run `{program}`"))?;

    Ok(CommandOutput {
        program: program.to_string(),
        args: args.to_vec(),
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}
