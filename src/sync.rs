use super::*;
use anyhow::bail;
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeSet, io::Read, process::Stdio};

mod preview;
mod state;
use state::Snapshot;
#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "macos"))]
pub(super) fn test_native(b: &dyn Backend) -> Result<()> {
    tests::native(b)
}

const MAX_NAMES: usize = 64;
const MAX_VALUE: usize = 64 * 1024;
const MAX_FRAME: usize = 16 * 1024;
const VERSION: &[u8] = b"kc-sync-v1\n";
type Source = [u8; 16];
type Secret = Zeroizing<Vec<u8>>;

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub(super) struct Args {
    #[command(subcommand)]
    command: Option<History>,
    /// SSH destination or configured alias
    #[arg(required = true)]
    host: Option<String>,
    #[arg(required = true)]
    names: Vec<String>,
    /// Count selected names by presence without reading passwords
    #[arg(long, conflicts_with_all = ["dry_run", "resolve"])]
    plan: bool,
    /// Compare only shared values without prompts or writes
    #[arg(long)]
    dry_run: bool,
    /// Resolve one conflict, with confirmation for replacement
    #[arg(long, value_enum, conflicts_with = "dry_run")]
    resolve: Option<Resolution>,
}

#[derive(Subcommand)]
enum History {
    /// Show recent destination outcomes for this source and name
    History { host: String, name: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum Resolution {
    KeepRemote,
    ReplaceRemote,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Mode {
    Push,
    Plan,
    Compare,
    Keep,
    Replace,
    History,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    source: Source,
    mode: Mode,
    names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Status {
    Create,
    Update,
    Match,
    Conflict,
    Kept,
    Replaced,
    Blocked,
    Changed,
    Failed,
}

impl Request {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.names.is_empty() && self.names.len() <= MAX_NAMES,
            "Select 1 to {MAX_NAMES} names"
        );
        if matches!(self.mode, Mode::History | Mode::Keep | Mode::Replace) {
            ensure!(self.names.len() == 1, "Select exactly one name");
        }
        let mut seen = BTreeSet::new();
        for name in &self.names {
            ensure!(
                name.len() <= 128 && valid(name) && seen.insert(name),
                "Invalid or repeated name"
            );
        }
        Ok(())
    }
}

fn send(out: &mut impl Write, data: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= MAX_FRAME, "Sync frame too large");
    out.write_all(&(bytes.len() as u32).to_be_bytes())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

fn length(input: &mut impl Read, limit: usize) -> Result<usize> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    ensure!((1..=limit).contains(&size), "Invalid sync frame size");
    Ok(size)
}

fn read<T: DeserializeOwned>(input: &mut impl Read) -> Result<T> {
    let mut bytes = vec![0; length(input, MAX_FRAME)?];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Invalid sync response"))
}

fn check_value(value: &[u8]) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= MAX_VALUE
            && !value.iter().any(|c| matches!(c, 0 | b'\r' | b'\n'))
            && std::str::from_utf8(value).is_ok(),
        "Expected a single UTF-8 line up to 64 KiB"
    );
    Ok(())
}

fn source(b: &dyn Backend, mode: Mode) -> Result<Source> {
    let slot = Entry::Sync("source");
    if let Some(bytes) = b.read(slot)? {
        return bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid source identity"));
    }
    let mut id = [0; 16];
    if !matches!(mode, Mode::History) {
        getrandom::fill(&mut id)?;
        b.write(slot, &id, false)?;
        ensure!(
            b.read(slot)?.as_deref() == Some(id.as_slice()),
            "Source identity verification failed"
        );
    }
    Ok(id)
}

impl Args {
    pub(super) fn preview(&self) -> bool {
        self.plan || self.dry_run
    }
}
fn validate_host(host: &str) -> Result<()> {
    ensure!(
        !host.is_empty()
            && !host.starts_with('-')
            && host.len() <= 255
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_@:%[]".contains(&c)),
        "Invalid SSH destination"
    );
    Ok(())
}

fn ssh(host: &str, batch: bool) -> Result<std::process::Child> {
    let mut command = Command::new("ssh");
    if batch {
        command.args(["-o", "BatchMode=yes"]);
    }
    let child = command
        .args([
            "-T",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ControlPath=none",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ConnectTimeout=15",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=2",
            "--",
            host,
            "exec \"$HOME/.cargo/bin/kc\" sync-receive-v1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot start ssh")?;
    Ok(child)
}

pub(super) fn preview(args: Args) -> Result<()> {
    let host = args.host.context("Missing SSH destination")?;
    validate_host(&host)?;
    let request = Request {
        source: [0; 16],
        mode: if args.plan { Mode::Plan } else { Mode::Compare },
        names: args.names,
    };
    request.validate()?;
    let local = preview::inventory(Native::list()?, &request.names)?;
    let mut child = ssh(&host, true)?;
    let result = preview::client(
        &request,
        local,
        child.stdin.take().unwrap(),
        child.stdout.take().unwrap(),
        Native::preview_read,
    );
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let counts = result?;
    ensure!(status.success(), "SSH preview failed");
    counts.report()
}

pub(super) fn push(b: &dyn Backend, args: Args) -> Result<()> {
    ensure!(!args.preview(), "Invalid push mode");
    let (host, names, mode) = match args.command {
        Some(History::History { host, name }) => (host, vec![name], Mode::History),
        None => {
            let mode = match args.resolve {
                Some(Resolution::ReplaceRemote) => Mode::Replace,
                Some(Resolution::KeepRemote) => Mode::Keep,

                None => Mode::Push,
            };
            (
                args.host.context("Missing SSH destination")?,
                args.names,
                mode,
            )
        }
    };
    validate_host(&host)?;
    let mut request = Request {
        source: [0; 16],
        mode,
        names,
    };
    request.validate()?;
    let mut values = Vec::new();
    {
        let _lock = lock()?;
        if mode != Mode::History {
            for name in &request.names {
                let value = Zeroizing::new(
                    b.get(name)
                        .map_err(|_| anyhow::anyhow!("Cannot read {name}"))?,
                );
                check_value(&value)?;
                values.push(value);
            }
        }
        request.source = source(b, mode)?;
    }
    if mode == Mode::History && request.source == [0; 16] {
        println!("No history for this source");
        return Ok(());
    }
    let mut child = ssh(&host, false)?;
    let result = exchange(
        &request,
        values,
        &host,
        child.stdin.take().unwrap(),
        child.stdout.take().unwrap(),
    );
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(
        status.success(),
        "SSH receiver failed. Check the destination before retrying"
    );
    Ok(())
}

fn exchange(
    request: &Request,
    values: Vec<Secret>,
    host: &str,
    mut out: impl Write,
    mut input: impl Read,
) -> Result<()> {
    version(&mut input)?;
    out.write_all(VERSION)?;
    send(&mut out, request)?;
    for value in values {
        out.write_all(&(value.len() as u32).to_be_bytes())?;
        out.write_all(&value)?;
    }
    out.flush()?;
    if request.mode == Mode::History {
        drop(out);
        let history: Vec<state::Event> = read(&mut input)?;
        ensure!(history.len() <= state::LIMIT, "Invalid history");
        if history.is_empty() {
            println!("No history for this source");
        }
        for event in history {
            println!(
                "{} {} {} {:?}",
                event.time, host, request.names[0], event.status
            );
        }
        return Ok(());
    }
    let preview: Vec<Status> = read(&mut input)
        .context("No valid preview. Check SSH, receiver version and credential access")?;
    ensure!(
        preview.len() == request.names.len()
            && preview.iter().all(|s| matches!(
                s,
                Status::Create | Status::Update | Status::Match | Status::Conflict
            )),
        "Invalid sync preview"
    );
    let conflict = preview.contains(&Status::Conflict);
    if conflict {
        for (name, status) in request.names.iter().zip(&preview) {
            println!("{host} {name} {status:?}");
        }
    }
    if matches!(request.mode, Mode::Replace | Mode::Keep) {
        ensure!(conflict, "No conflict to resolve");
    }
    if request.mode == Mode::Replace {
        ensure!(
            io::stdin().is_terminal(),
            "Replacement requires an interactive terminal"
        );
        let name = &request.names[0];
        let answer = rpassword::prompt_password(format!(
            "Replace {name} on {host}? Type {name} to confirm: "
        ))?;
        ensure!(answer == *name, "Cancelled");
    }
    out.write_all(b"Y")?;
    out.flush()?;
    drop(out);
    for (i, name) in request.names.iter().enumerate() {
        let status: Status = read(&mut input).with_context(|| {
            format!(
                "Unconfirmed outcome for {name} and later entries. Check history before retrying"
            )
        })?;
        if status == Status::Failed {
            bail!(
                "Unconfirmed write or history for {name}. Check the destination before retrying. {} later entries were not attempted",
                request.names.len() - i - 1
            );
        }
        if status == Status::Changed {
            bail!(
                "Destination changed during sync. Stopped at {name}. {} later entries were not attempted",
                request.names.len() - i - 1
            );
        }
        ensure!(
            status == action(request.mode, preview[i], conflict)?,
            "Unexpected sync outcome"
        );
        println!("{host} {name} {status:?}");
    }
    ensure!(
        !conflict || request.mode != Mode::Push,
        "Conflict. No credentials changed"
    );
    Ok(())
}

pub(super) fn receive() -> Result<()> {
    ensure!(
        !io::stdin().is_terminal() && !io::stdout().is_terminal(),
        "Expected pipes"
    );
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let request = handshake(&mut input, &mut out)?;
    if matches!(request.mode, Mode::Plan | Mode::Compare) {
        return preview::server(&request, Native::list()?, input, out, Native::preview_read);
    }
    #[cfg(target_os = "macos")]
    let _guard = security_framework::os::macos::keychain::SecKeychain::disable_user_interaction()?;
    #[cfg(target_os = "macos")]
    let backend = macos::connect()?;
    #[cfg(target_os = "linux")]
    let backend = linux::connect()?;
    serve_live(&backend, request, input, out, lock)
}

fn version(input: &mut impl Read) -> Result<()> {
    let mut version = [0; VERSION.len()];
    input.read_exact(&mut version)?;
    ensure!(version == VERSION, "Unsupported sync version");
    Ok(())
}

fn handshake(mut input: impl Read, mut out: impl Write) -> Result<Request> {
    out.write_all(VERSION)?;
    out.flush()?;
    version(&mut input)?;
    let request: Request = read(&mut input)?;
    request.validate()?;
    Ok(request)
}

#[cfg(test)]
fn serve<L>(
    b: &dyn Backend,
    mut input: impl Read,
    mut out: impl Write,
    acquire: impl FnMut() -> Result<L>,
) -> Result<()> {
    let request = handshake(&mut input, &mut out)?;
    serve_live(b, request, input, out, acquire)
}
fn serve_live<L>(
    b: &dyn Backend,
    request: Request,
    mut input: impl Read,
    mut out: impl Write,
    mut acquire: impl FnMut() -> Result<L>,
) -> Result<()> {
    ensure!(
        !matches!(request.mode, Mode::Plan | Mode::Compare),
        "Invalid live mode"
    );
    if request.mode == Mode::History {
        let _lock = acquire()?;
        return send(
            &mut out,
            &state::history(b, &request.source, &request.names[0])?,
        );
    }
    let mut values = Vec::new();
    for _ in &request.names {
        let mut value = Zeroizing::new(vec![0; length(&mut input, MAX_VALUE)?]);
        input.read_exact(&mut value)?;
        check_value(&value)?;
        values.push(value);
    }
    let snapshots = {
        let _lock = acquire()?;
        request
            .names
            .iter()
            .map(|name| Snapshot::load(b, &request.source, name))
            .collect::<Result<Vec<_>>>()?
    };
    let preview: Vec<_> = snapshots
        .iter()
        .zip(&values)
        .map(|(s, v)| s.compare(v))
        .collect();
    send(&mut out, &preview)?;
    ensure!(request.source != [0; 16], "Missing source identity");
    let mut ack = [0; 1];
    input.read_exact(&mut ack)?;
    ensure!(
        ack == *b"Y" && input.read(&mut ack)? == 0,
        "Invalid confirmation"
    );
    let _lock = acquire()?;
    for (i, snapshot) in snapshots.iter().enumerate() {
        if !snapshot.unchanged(b)? {
            for _ in 0..i {
                send(&mut out, &Status::Blocked)?;
            }
            return send(&mut out, &Status::Changed);
        }
    }
    let conflict = preview.contains(&Status::Conflict);
    for ((snapshot, value), status) in snapshots.into_iter().zip(values).zip(preview) {
        let action = action(request.mode, status, conflict)?;
        let outcome = snapshot.apply(b, &value, action).unwrap_or(Status::Failed);
        send(&mut out, &outcome)?;
        if outcome == Status::Failed {
            break;
        }
    }
    Ok(())
}

fn action(mode: Mode, status: Status, conflict: bool) -> Result<Status> {
    Ok(match (mode, status, conflict) {
        (Mode::Push, Status::Conflict, _) => Status::Conflict,
        (Mode::Push, _, true) => Status::Blocked,
        (Mode::Keep, Status::Conflict, _) => Status::Kept,
        (Mode::Replace, Status::Conflict, _) => Status::Replaced,
        (Mode::Keep | Mode::Replace, _, _) => bail!("No conflict"),
        _ => status,
    })
}
