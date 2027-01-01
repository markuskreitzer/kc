use super::*;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const LIMIT: usize = 32;
type Fingerprint = Hmac<Sha256>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub time: u64,
    pub status: Status,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    tag: Option<[u8; 32]>,
    events: Vec<Event>,
}

fn slot(source: &Source, name: &str) -> String {
    let mut id = String::with_capacity(32 + 1 + name.len());
    for byte in source {
        use std::fmt::Write;
        write!(id, "{byte:02x}").unwrap();
    }
    id.push(':');
    id.push_str(name);
    id
}

fn record(raw: &[u8]) -> Result<Record> {
    ensure!((33..=MAX_FRAME).contains(&raw.len()), "Invalid sync record");
    let record: Record = serde_json::from_slice(&raw[32..])?;
    ensure!(
        !record.events.is_empty() && record.events.len() <= LIMIT,
        "Invalid history"
    );
    Ok(record)
}

pub(super) fn history(b: &dyn Backend, source: &Source, name: &str) -> Result<Vec<Event>> {
    match b.read(Entry::Sync(&slot(source, name)))? {
        Some(raw) => Ok(record(&Zeroizing::new(raw))?.events),
        None => Ok(Vec::new()),
    }
}

pub(super) struct Snapshot<'a> {
    name: &'a str,
    slot: String,
    current: Option<Secret>,
    raw: Option<Secret>,
    record: Record,
}

impl<'a> Snapshot<'a> {
    pub fn load(b: &dyn Backend, source: &Source, name: &'a str) -> Result<Self> {
        let slot = slot(source, name);
        let raw = b.read(Entry::Sync(&slot))?.map(Zeroizing::new);
        let record = match &raw {
            Some(bytes) => record(bytes)?,
            None => Record {
                tag: None,
                events: Vec::new(),
            },
        };
        let current = b.read(Entry::Env(name))?.map(Zeroizing::new);
        Ok(Self {
            name,
            slot,
            current,
            raw,
            record,
        })
    }

    fn fingerprint(&self, key: &[u8], value: &[u8]) -> Fingerprint {
        let mut mac = Fingerprint::new_from_slice(key).unwrap();
        mac.update(self.slot.as_bytes());
        mac.update(&[0]);
        mac.update(value);
        mac
    }

    pub fn compare(&self, incoming: &[u8]) -> Status {
        match (&self.current, &self.record.tag) {
            (None, None) => Status::Create,
            (Some(value), _) if value.as_slice() == incoming => Status::Match,
            (Some(value), Some(tag))
                if self
                    .fingerprint(&self.raw.as_ref().unwrap()[..32], value)
                    .verify_slice(tag)
                    .is_ok() =>
            {
                Status::Update
            }
            _ => Status::Conflict,
        }
    }

    pub fn unchanged(&self, b: &dyn Backend) -> Result<bool> {
        let current = b.read(Entry::Env(self.name))?.map(Zeroizing::new);
        let raw = b.read(Entry::Sync(&self.slot))?.map(Zeroizing::new);
        Ok(current == self.current && raw == self.raw)
    }

    pub fn apply(mut self, b: &dyn Backend, value: &[u8], action: Status) -> Result<Status> {
        if action == Status::Blocked {
            return Ok(action);
        }
        if !self.unchanged(b)? {
            return Ok(Status::Changed);
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_FRAME));
        bytes.resize(32, 0);
        match &self.raw {
            Some(raw) => bytes.copy_from_slice(&raw[..32]),
            None => getrandom::fill(&mut bytes)?,
        }
        if matches!(
            action,
            Status::Create | Status::Update | Status::Replaced | Status::Match
        ) {
            self.record.tag = Some(
                self.fingerprint(&bytes, value)
                    .finalize()
                    .into_bytes()
                    .into(),
            );
        }
        if self.record.events.len() == LIMIT {
            self.record.events.remove(0);
        }
        self.record.events.push(Event {
            time: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            status: action,
        });
        serde_json::to_writer(&mut *bytes, &self.record)?;
        if matches!(action, Status::Create | Status::Update | Status::Replaced) {
            b.save(self.name, value, self.current.is_some())?;
            ensure!(
                Zeroizing::new(b.get(self.name)?).as_slice() == value,
                "Write verification failed"
            );
        }
        let entry = Entry::Sync(&self.slot);
        b.write(entry, &bytes, self.raw.is_some())?;
        ensure!(
            b.read(entry)?.map(Zeroizing::new).as_ref() == Some(&bytes),
            "Record verification failed"
        );
        Ok(action)
    }
}
