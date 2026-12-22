use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
#[cfg(target_os = "macos")]
use macos::names;
use std::io::{self, IsTerminal, Write};
use std::{collections::BTreeSet, ffi::OsString, os::unix::process::CommandExt, process::Command};
use zeroize::Zeroizing;
#[cfg(target_os = "linux")]
use {
    anyhow::Context,
    std::{
        fs::{self, File, OpenOptions},
        os::unix::fs::OpenOptionsExt,
        path::PathBuf,
    },
};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

trait Backend {
    fn exists(&self, n: &str) -> Result<bool>;
    fn get(&self, n: &str) -> Result<Vec<u8>>;
    fn save(&self, n: &str, v: &[u8], update: bool) -> Result<()>;
    fn remove(&self, n: &str) -> Result<()>;
}

#[derive(Parser)]
#[command(
    version,
    about = "Manage secrets in the system keyring",
    after_help = "For Bash or Zsh integration, use eval \"$(kc init)\". Then use kc_export NAME [NAME ...]."
)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Create a new entry using hidden prompts
    Add {
        name: String,
        /// Read two matching lines from a pipe
        #[arg(long)]
        stdin: bool,
    },
    /// Write a secret to a pipe without a trailing newline
    Get { name: String },
    /// Replace one existing entry using hidden prompts
    Update { name: String },
    /// Delete an entry after confirmation
    Rm { name: String },
    /// List environment names without values
    List,
    /// Run a command with secrets in its environment
    Run {
        #[arg(required = true)]
        names: Vec<String>,
        #[arg(last = true, required = true)]
        command: Vec<OsString>,
    },
    /// Check the native backend connection
    Doctor,
    /// Print Bash and Zsh functions
    Init,
}
fn valid(n: &str) -> bool {
    !n.is_empty()
        && n.bytes()
            .enumerate()
            .all(|(i, c)| c == b'_' || c.is_ascii_uppercase() || i > 0 && c.is_ascii_digit())
}
#[cfg(target_os = "linux")]
fn registry() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("No home directory")?
        .join(".config/codex/secret-env-names"))
}
#[cfg(target_os = "linux")]
fn names() -> Result<BTreeSet<String>> {
    let data = match fs::read_to_string(registry()?) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    ensure!(data.lines().all(valid), "Invalid name in registry");
    Ok(data.lines().map(String::from).collect())
}
#[cfg(target_os = "linux")]
fn lock() -> Result<File> {
    let p = registry()?.with_extension("lock");
    fs::create_dir_all(p.parent().unwrap())?;
    let f = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(p)?;
    f.lock()?;
    Ok(f)
}
fn edit(b: &dyn Backend, n: &str, mode: &str, piped: bool) -> Result<()> {
    ensure!(valid(n), "Expected an uppercase environment variable name");
    #[cfg(target_os = "linux")]
    let _lock = lock()?;
    #[cfg(target_os = "linux")]
    let mut all = names()?;
    let exists = b.exists(n)?;
    if mode == "add" {
        ensure!(!exists, "Entry exists. Use kc update {n}")
    } else {
        ensure!(exists, "Entry missing. Use kc add {n}")
    }
    if mode == "rm" {
        ensure!(
            rpassword::prompt_password(format!("Type {n} to delete (hidden): "))? == n,
            "Cancelled"
        );
        b.remove(n)?;
        #[cfg(target_os = "linux")]
        all.remove(n);
    } else {
        let read = |prompt: &str| -> Result<Zeroizing<String>> {
            if !piped {
                return Ok(Zeroizing::new(rpassword::prompt_password(prompt)?));
            }
            ensure!(!io::stdin().is_terminal(), "Use a pipe for --stdin");
            let mut line = Zeroizing::new(String::new());
            io::stdin().read_line(&mut line)?;
            if line.ends_with('\n') {
                line.pop();
            }
            Ok(line)
        };
        let v = read(&format!("Value for {n}: "))?;
        let confirm = read("Confirm value: ")?;
        ensure!(
            !v.is_empty() && !v.contains(['\0', '\n', '\r']) && v == confirm,
            "Values must match and be nonempty single lines"
        );
        b.save(n, v.as_bytes(), exists)?;
        ensure!(
            Zeroizing::new(b.get(n)?).as_slice() == v.as_bytes(),
            "Stored value verification failed"
        );
        #[cfg(target_os = "linux")]
        all.insert(n.to_owned());
    }
    #[cfg(target_os = "linux")]
    {
        let p = registry()?;
        let tmp = p.with_extension(format!("tmp.{}", std::process::id()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .context("Keyring changed but registry unavailable")?;
        for name in all {
            writeln!(f, "{name}")?
        }
        f.sync_all()?;
        fs::rename(tmp, p)?;
    }
    eprintln!("{mode} succeeded for {n}");
    Ok(())
}
fn value(v: &[u8]) -> Result<&str> {
    let s = std::str::from_utf8(v)?.trim_end_matches('\n');
    ensure!(!s.is_empty() && !s.contains('\0'), "Invalid stored value");
    Ok(s)
}
fn main() -> Result<()> {
    let a = Cli::parse().action;
    match a {
        Action::Get { ref name } => {
            ensure!(valid(name), "Invalid variable name");
            ensure!(
                !io::stdout().is_terminal(),
                "Refusing terminal output. Pipe kc get into a trusted command."
            );
        }
        Action::Init => {
            print!("{}", include_str!("../kc.sh"));
            return Ok(());
        }
        Action::List => {
            for n in names()? {
                println!("{n}")
            }
            return Ok(());
        }
        _ => {}
    }
    #[cfg(target_os = "linux")]
    let b = linux::connect()?;
    #[cfg(target_os = "macos")]
    let b = macos::connect()?;
    match a {
        Action::Doctor => println!("{} backend connected", std::env::consts::OS),
        Action::Get { name } => {
            let v = Zeroizing::new(b.get(&name)?);
            io::stdout().lock().write_all(value(&v)?.as_bytes())?;
        }
        Action::Add { name, stdin } => return edit(&b, &name, "add", stdin),
        Action::Update { name } => return edit(&b, &name, "update", false),
        Action::Rm { name } => return edit(&b, &name, "rm", false),
        Action::Run { names, command } => {
            let mut cmd = Command::new(&command[0]);
            cmd.args(&command[1..]);
            for n in names {
                ensure!(valid(&n), "Invalid variable name");
                let v = Zeroizing::new(b.get(&n)?);
                cmd.env(n, value(&v)?);
            }
            return Err(cmd.exec().into());
        }
        _ => unreachable!(),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_names() {
        for n in ["A", "_", "TOKEN_2"] {
            assert!(valid(n))
        }
        for n in ["", "2A", "a", "A-B", "A=B", "A\n"] {
            assert!(!valid(n))
        }
    }
    #[test]
    fn require_command_separator() {
        assert!(Cli::try_parse_from(["kc", "run", "KEY", "true"]).is_err());
        assert!(Cli::try_parse_from(["kc", "run", "KEY", "--", "true"]).is_ok());
    }
}
