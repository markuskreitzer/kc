use super::*;
use std::{cell::RefCell, os::unix::net::UnixStream};

#[derive(Default)]
struct Store {
    entries: RefCell<BTreeMap<String, Vec<u8>>>,
    fail: Option<String>,
}

fn key(entry: Entry<'_>) -> String {
    match entry {
        Entry::Env(n) => n.into(),
        Entry::Sync(n) => format!("sync:{n}"),
    }
}

impl Backend for Store {
    fn list() -> Result<Vec<Option<String>>> {
        unreachable!()
    }
    fn exists(&self, n: &str) -> Result<bool> {
        Ok(self.entries.borrow().contains_key(n))
    }
    fn read(&self, entry: Entry<'_>) -> Result<Option<Vec<u8>>> {
        Ok(self.entries.borrow().get(&key(entry)).cloned())
    }
    fn write(&self, entry: Entry<'_>, v: &[u8], update: bool) -> Result<()> {
        let key = key(entry);
        ensure!(self.fail.as_ref() != Some(&key), "Injected failure");
        ensure!(
            self.entries.borrow().contains_key(&key) == update,
            "Unexpected write"
        );
        self.entries.borrow_mut().insert(key, v.to_vec());
        Ok(())
    }
    fn remove(&self, n: &str) -> Result<()> {
        self.entries.borrow_mut().remove(n);
        Ok(())
    }
}

fn request(mode: Mode, names: &[&str]) -> Request {
    Request {
        mode,
        source: [1; 16],
        names: names.iter().map(|n| n.to_string()).collect(),
    }
}

fn frame(req: &Request) -> Result<Vec<u8>> {
    let mut buf = VERSION.to_vec();
    send(&mut buf, req)?;
    for _ in &req.names {
        buf.extend_from_slice(&5u32.to_be_bytes());
        buf.extend_from_slice(b"dummy");
    }
    Ok(buf)
}

fn run(b: &dyn Backend, req: &Request) -> Result<Vec<Status>> {
    let mut buf = frame(req)?;
    buf.push(b'Y');
    let mut reply = Vec::new();
    serve(b, buf.as_slice(), &mut reply, || Ok(()))?;
    assert!(!reply.windows(5).any(|w| w == b"dummy"));
    let mut input = &reply[..];
    version(&mut input)?;
    let _: Vec<Status> = read(&mut input)?;
    let mut outcomes = Vec::new();
    while !input.is_empty() {
        outcomes.push(read(&mut input)?);
    }
    Ok(outcomes)
}

#[test]
fn cli_accepts_push_and_history() -> Result<()> {
    for args in [
        &["kc", "sync", "host", "A", "B"][..],
        &["kc", "sync", "--dry-run", "host", "A"],
        &["kc", "sync", "--plan", "host", "A"],
        &["kc", "sync", "host", "A", "--resolve", "replace-remote"],
        &["kc", "sync", "history", "host", "A"],
    ] {
        Cli::try_parse_from(args)?;
    }
    assert!(Cli::try_parse_from(["kc", "sync", "host"]).is_err());
    assert!(Cli::try_parse_from(["kc", "sync", "--plan", "--dry-run", "host", "A"]).is_err());
    assert!(
        Cli::try_parse_from([
            "kc",
            "sync",
            "--plan",
            "host",
            "A",
            "--resolve",
            "keep-remote"
        ])
        .is_err()
    );
    assert!(
        Cli::try_parse_from([
            "kc",
            "sync",
            "--dry-run",
            "host",
            "A",
            "--resolve",
            "keep-remote"
        ])
        .is_err()
    );
    Ok(())
}

#[test]
fn batches_and_history() -> Result<()> {
    let store = Store::default();
    let mut req = request(Mode::Push, &["A", "B"]);
    store.save("B", b"local", false)?;
    assert_eq!(run(&store, &req)?, [Status::Blocked, Status::Conflict]);
    assert!(!store.exists("A")?);
    req.names.remove(0);
    req.mode = Mode::Keep;
    assert_eq!(run(&store, &req)?, [Status::Kept]);
    assert!(store.get("B")? == b"local");
    req.mode = Mode::Push;
    assert_eq!(run(&store, &req)?, [Status::Conflict]);
    req.mode = Mode::Replace;
    assert_eq!(run(&store, &req)?, [Status::Replaced]);
    req.mode = Mode::Push;
    assert_eq!(run(&store, &req)?, [Status::Match]);
    store.remove("B")?;
    assert_eq!(run(&store, &req)?, [Status::Conflict]);
    assert!(!store.exists("B")?);
    let events = state::history(&store, &req.source, "B")?;
    assert_eq!(
        events.iter().map(|e| e.status).collect::<Vec<_>>(),
        [
            Status::Conflict,
            Status::Kept,
            Status::Conflict,
            Status::Replaced,
            Status::Match,
            Status::Conflict
        ]
    );
    for _ in 0..state::LIMIT + 1 {
        run(&store, &req)?;
    }
    let events = state::history(&store, &req.source, "B")?;
    assert_eq!(events.len(), state::LIMIT);
    assert!(events.iter().all(|e| e.status == Status::Conflict));
    req.source = [2; 16];
    assert!(state::history(&store, &req.source, "B")?.is_empty());
    assert_eq!(run(&store, &req)?, [Status::Create]);
    Ok(())
}

#[test]
fn source_identity_and_malformed_records() -> Result<()> {
    let b = Store::default();
    assert_eq!(source(&b, Mode::History)?, [0; 16]);
    assert!(b.entries.borrow().is_empty());
    let id = source(&b, Mode::Push)?;
    assert_ne!(id, [0; 16]);
    assert_eq!(source(&b, Mode::Push)?, id);
    let req = request(Mode::Push, &["A"]);
    assert_eq!(run(&b, &req)?, [Status::Create]);
    b.write(
        Entry::Sync("01010101010101010101010101010101:A"),
        b"invalid",
        true,
    )?;
    assert!(run(&b, &req).is_err());
    assert!(b.get("A")? == b"dummy");
    Ok(())
}

#[test]
fn interrupted_and_invalid_requests_do_not_write() -> Result<()> {
    let b = Store::default();
    let mut buf = frame(&request(Mode::Push, &["A", "B"]))?;
    buf.push(b'Y');
    for end in 0..buf.len() {
        assert!(serve(&b, &buf[..end], Vec::new(), || Ok(())).is_err());
    }
    buf.push(0);
    assert!(serve(&b, buf.as_slice(), Vec::new(), || Ok(())).is_err());
    for names in [&["A", "A"][..], &["a"], &["1"], &[""], &["A\n"]] {
        let buf = frame(&request(Mode::Push, names))?;
        assert!(serve(&b, buf.as_slice(), Vec::new(), || Ok(())).is_err());
    }
    for value in [b"\n".as_slice(), b"\0", b"\r", b"\xff", b""] {
        assert!(check_value(value).is_err());
    }
    assert!(check_value(&vec![b'x'; MAX_VALUE + 1]).is_err());
    assert!(b.entries.borrow().is_empty());
    Ok(())
}

#[test]
fn partial_write_and_retry() -> Result<()> {
    let mut b = Store {
        fail: Some("B".into()),
        ..Default::default()
    };
    let req = request(Mode::Push, &["A", "B", "C"]);
    assert_eq!(run(&b, &req)?, [Status::Create, Status::Failed]);
    assert!(!b.exists("C")?);
    b.fail = None;
    assert_eq!(
        run(&b, &req)?,
        [Status::Match, Status::Create, Status::Create]
    );
    b.fail = Some("sync:01010101010101010101010101010101:D".into());
    let req = request(Mode::Push, &["D"]);
    assert_eq!(run(&b, &req)?, [Status::Failed]);
    assert!(b.exists("D")?);
    b.fail = None;
    assert_eq!(run(&b, &req)?, [Status::Match]);
    Ok(())
}

#[test]
fn change_during_confirmation_aborts() -> Result<()> {
    let b = Store::default();
    b.save("A", b"before", false)?;
    let (mut client, server) = UnixStream::pair()?;
    std::thread::scope(|scope| -> Result<()> {
        let handle = scope.spawn(move || -> Result<()> {
            version(&mut client)?;
            client.write_all(&frame(&request(Mode::Replace, &["A"]))?)?;
            assert_eq!(read::<Vec<Status>>(&mut client)?, [Status::Conflict]);
            client.write_all(b"Y")?;
            client.shutdown(std::net::Shutdown::Write)?;
            assert_eq!(read::<Status>(&mut client)?, Status::Changed);
            Ok(())
        });
        let mut count = 0;
        serve(&b, &server, &server, || {
            count += 1;
            if count == 2 {
                b.save("A", b"concurrent", true)?;
            }
            Ok(())
        })?;
        handle.join().unwrap()
    })?;
    assert!(b.get("A")? == b"concurrent");
    Ok(())
}

#[cfg(target_os = "macos")]
pub(in crate::sync) fn native(b: &dyn Backend) -> Result<()> {
    let req = request(Mode::Push, &["SYNC_TEST"]);
    assert_eq!(run(b, &req)?, [Status::Create]);
    assert_eq!(run(b, &req)?, [Status::Match]);
    let mut frame = frame(&req)?;
    let pos = frame.len() - 5;
    frame[pos..].copy_from_slice(b"other");
    frame.push(b'Y');
    let mut reply = Vec::new();
    serve(b, frame.as_slice(), &mut reply, lock)?;
    assert!(b.get("SYNC_TEST")? == b"other");
    b.save("SYNC_TEST", b"local", true)?;
    assert_eq!(run(b, &req)?, [Status::Conflict]);
    assert!(b.get("SYNC_TEST")? == b"local");
    b.remove("SYNC_TEST")?;
    assert_eq!(run(b, &req)?, [Status::Conflict]);
    Ok(())
}
