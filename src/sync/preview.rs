use super::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) enum Presence {
    Absent,
    Unique,
    Ambiguous,
}

pub(super) fn inventory(entries: Vec<Option<String>>, names: &[String]) -> Result<Vec<Presence>> {
    let mut found = BTreeMap::new();
    for name in entries {
        let name = name
            .filter(|n| valid(n))
            .context("Malformed credential metadata")?;
        found
            .entry(name)
            .and_modify(|state| *state = Presence::Ambiguous)
            .or_insert(Presence::Unique);
    }
    Ok(names
        .iter()
        .map(|n| found.get(n).copied().unwrap_or(Presence::Absent))
        .collect())
}

#[derive(Serialize, Deserialize)]
enum Comparison {
    Match,
    Different,
    Inaccessible,
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Counts {
    source_only: usize,
    shared: usize,
    matched: usize,
    different: usize,
    inaccessible: usize,
    unchecked: usize,
}

impl Counts {
    pub(super) fn report(self) -> Result<()> {
        println!(
            "source-only={} shared={} matched={} different={} inaccessible={} unchecked={}",
            self.source_only,
            self.shared,
            self.matched,
            self.different,
            self.inaccessible,
            self.unchecked
        );
        ensure!(
            self.inaccessible == 0 && self.different == 0,
            "Preview found differences or inaccessible entries"
        );
        Ok(())
    }
}

fn accessible(result: Result<Vec<u8>>) -> Option<Secret> {
    let value = Zeroizing::new(result.ok()?);
    check_value(&value).ok()?;
    Some(value)
}

pub(super) fn client(
    request: &Request,
    local: Vec<Presence>,
    mut out: impl Write,
    mut input: impl Read,
    mut fetch: impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Counts> {
    ensure!(
        !local.contains(&Presence::Absent),
        "Missing selected source entry"
    );
    version(&mut input)?;
    out.write_all(VERSION)?;
    send(&mut out, request)?;
    let remote: Vec<Presence> =
        read(&mut input).context("Metadata unavailable. Check receiver version and access")?;
    ensure!(
        remote.len() == request.names.len(),
        "Invalid metadata response"
    );
    let mut counts = Counts::default();
    for ((name, src), dst) in request.names.iter().zip(local).zip(remote) {
        if dst == Presence::Absent {
            counts.source_only += 1;
        } else {
            counts.shared += 1;
        }
        if dst == Presence::Ambiguous || src == Presence::Ambiguous {
            counts.inaccessible += 1;
            if request.mode == Mode::Compare && dst == Presence::Unique {
                send(&mut out, &false)?;
            }
        } else if dst == Presence::Unique {
            if request.mode == Mode::Plan {
                counts.unchecked += 1;
                continue;
            }
            let value = accessible(fetch(name));
            send(&mut out, &value.is_some())?;
            let Some(value) = value else {
                counts.inaccessible += 1;
                continue;
            };
            out.write_all(&(value.len() as u32).to_be_bytes())?;
            out.write_all(&value)?;
            out.flush()?;
            match read(&mut input)? {
                Comparison::Match => counts.matched += 1,
                Comparison::Different => counts.different += 1,
                Comparison::Inaccessible => counts.inaccessible += 1,
            }
        }
    }
    Ok(counts)
}

pub(super) fn server(
    request: &Request,
    entries: Vec<Option<String>>,
    mut input: impl Read,
    mut out: impl Write,
    mut fetch: impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<()> {
    let remote = inventory(entries, &request.names)?;
    send(&mut out, &remote)?;
    if request.mode == Mode::Plan {
        return Ok(());
    }
    for (name, dst) in request.names.iter().zip(remote) {
        if dst != Presence::Unique || !read::<bool>(&mut input)? {
            continue;
        }
        let mut incoming = Zeroizing::new(vec![0; length(&mut input, MAX_VALUE)?]);
        input.read_exact(&mut incoming)?;
        check_value(&incoming)?;
        let comparison = match accessible(fetch(name)) {
            Some(value) if value == incoming => Comparison::Match,
            Some(_) => Comparison::Different,
            None => Comparison::Inaccessible,
        };
        send(&mut out, &comparison)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn exercise(mode: Mode) -> Result<Counts> {
        let request = Request {
            mode,
            source: [0; 16],
            names: ["ONLY", "LOCKED", "DENIED", "DUP", "SAME", "DIFF"]
                .map(String::from)
                .to_vec(),
        };
        let entries = |names: &[&str]| names.iter().map(|s| Some(s.to_string())).collect();
        let remote = entries(&["LOCKED", "DENIED", "DUP", "DUP", "SAME", "DIFF"]);
        let (a, b) = UnixStream::pair()?;
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || -> Result<()> {
                let req = handshake(&b, &b)?;
                server(&req, remote, &b, &b, |name| {
                    assert!(mode == Mode::Compare);
                    match name {
                        "DENIED" => bail!("denied"),
                        "SAME" => Ok(b"same".to_vec()),
                        "DIFF" => Ok(b"other".to_vec()),
                        _ => panic!("unexpected destination read"),
                    }
                })
            });
            let counts = client(&request, vec![Presence::Unique; 6], &a, &a, |name| {
                assert!(mode == Mode::Compare);
                match name {
                    "LOCKED" => bail!("locked"),
                    "SAME" | "DENIED" | "DIFF" => Ok(b"same".to_vec()),
                    _ => panic!("unexpected source read"),
                }
            });
            drop(a);
            worker.join().unwrap()?;
            counts
        })
    }

    #[test]
    fn plan_never_reads_values() -> Result<()> {
        assert_eq!(
            exercise(Mode::Plan)?,
            Counts {
                source_only: 1,
                shared: 5,
                inaccessible: 1,
                unchecked: 4,
                ..Counts::default()
            }
        );
        Ok(())
    }

    #[test]
    fn compare_skips_unshared_and_continues_after_denial() -> Result<()> {
        assert_eq!(
            exercise(Mode::Compare)?,
            Counts {
                source_only: 1,
                shared: 5,
                matched: 1,
                different: 1,
                inaccessible: 3,
                unchecked: 0
            }
        );
        Ok(())
    }
}
