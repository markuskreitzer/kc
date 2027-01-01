use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use std::io::{self, IsTerminal};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    process::Command,
};
use zeroize::Zeroizing;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod sync;

#[cfg(target_os = "linux")]
use linux::Linux as Native;
#[cfg(target_os = "macos")]
use macos::Mac as Native;

#[derive(Clone, Copy)]
enum Entry<'a> {
    Env(&'a str),
    Sync(&'a str),
}

trait Backend {
    fn list() -> Result<Vec<Option<String>>>
    where
        Self: Sized;
    fn preview_read(_name: &str) -> Result<Vec<u8>>
    where
        Self: Sized,
    {
        anyhow::bail!("Noninteractive read unavailable")
    }
    fn exists(&self, n: &str) -> Result<bool>;
    fn read(&self, entry: Entry<'_>) -> Result<Option<Vec<u8>>>;
    fn write(&self, entry: Entry<'_>, v: &[u8], update: bool) -> Result<()>;
    fn get(&self, n: &str) -> Result<Vec<u8>> {
        self.read(Entry::Env(n))?.context("Missing entry")
    }
    fn save(&self, n: &str, v: &[u8], update: bool) -> Result<()> {
        self.write(Entry::Env(n), v, update)
    }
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
    /// List names without reading values or requesting authentication
    List {
        /// Emit a JSON array of names and match counts
        #[arg(long)]
        json: bool,
    },
    /// Push selected entries over SSH or inspect their history
    Sync(sync::Args),
    #[command(hide = true)]
    SyncReceiveV1,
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
fn list(entries: Vec<Option<String>>, json: bool, mut out: impl Write) -> Result<()> {
    let mut counts = BTreeMap::new();
    let mut malformed = 0;
    for entry in entries {
        if let Some(name) = entry.filter(|n| valid(n)) {
            *counts.entry(name).or_insert(0usize) += 1;
        } else {
            malformed += 1;
        }
    }
    if json {
        let rows: Vec<_> = counts
            .iter()
            .map(|(name, matches)| serde_json::json!({"name": name, "matches": matches}))
            .collect();
        serde_json::to_writer(&mut out, &rows)?;
        writeln!(out)?;
    } else {
        for name in counts.keys() {
            writeln!(out, "{name}")?;
        }
    }
    out.flush()?;
    let duplicates = counts.values().filter(|&&count| count > 1).count();
    ensure!(
        duplicates == 0 && malformed == 0,
        "Credential metadata issues: duplicate names: {duplicates}, malformed entries: {malformed}"
    );
    Ok(())
}
fn lock() -> Result<File> {
    let p = std::env::home_dir()
        .context("No home directory")?
        .join(".config/kc/credentials.lock");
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
    let _lock = lock()?;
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
        Action::List { json } => return list(Native::list()?, json, io::stdout().lock()),
        Action::Sync(args) if args.preview() => return sync::preview(args),
        Action::SyncReceiveV1 => {
            return sync::receive().map_err(|_| anyhow::anyhow!("Sync receiver failed"));
        }
        _ => {}
    }
    #[cfg(target_os = "linux")]
    let b = linux::connect()?;
    #[cfg(target_os = "macos")]
    let b = macos::connect()?;
    match a {
        Action::Sync(args) => return sync::push(&b, args),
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
    fn list_formats_sorted_names_and_reports_ambiguous_metadata() {
        let entries = vec![
            Some("Z".into()),
            None,
            Some("invalid".into()),
            Some("A".into()),
            Some("A".into()),
        ];
        let mut out = Vec::new();
        let err = list(entries.clone(), false, &mut out).unwrap_err();
        assert_eq!(out, b"A\nZ\n");
        assert!(
            err.to_string()
                .contains("duplicate names: 1, malformed entries: 2")
        );
        out.clear();
        assert!(list(entries, true, &mut out).is_err());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&out).unwrap(),
            serde_json::json!([{"name":"A","matches":2},{"name":"Z","matches":1}])
        );
    }

    #[test]
    fn empty_list_is_successful() {
        let mut out = Vec::new();
        list(vec![], false, &mut out).unwrap();
        assert!(out.is_empty());
        list(vec![], true, &mut out).unwrap();
        assert_eq!(out, b"[]\n");
    }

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
