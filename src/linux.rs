use super::*;
use secret_service::{
    EncryptionType,
    blocking::{Item, SecretService},
};
use std::collections::HashMap;
pub(super) struct Linux {
    service: SecretService<'static>,
    host: String,
}
fn short_host() -> Result<String> {
    let host = fs::read_to_string("/proc/sys/kernel/hostname")?
        .trim()
        .split('.')
        .next()
        .unwrap()
        .to_owned();
    ensure!(!host.is_empty(), "Missing hostname");
    Ok(host)
}
pub fn connect() -> Result<impl Backend> {
    let host = short_host()?;
    let service =
        SecretService::connect(EncryptionType::Dh).context("Cannot connect to Secret Service")?;
    service.get_default_collection()?;
    Ok(Linux { service, host })
}
impl Linux {
    fn attrs<'a>(&'a self, entry: Entry<'a>) -> HashMap<&'a str, &'a str> {
        let (service, n) = match entry {
            Entry::Env(n) => ("env", n),
            Entry::Sync(n) => ("kc-sync-v1", n),
        };
        HashMap::from([
            ("service", service),
            ("name", n),
            ("host", self.host.as_str()),
        ])
    }
    fn find(&self, entry: Entry<'_>) -> Result<Option<Item<'_>>> {
        let mut r = self.service.search_items(self.attrs(entry))?;
        ensure!(r.locked.len() + r.unlocked.len() <= 1, "Duplicate entries");
        ensure!(r.locked.is_empty(), "Unlock the keyring first");
        Ok(r.unlocked.pop())
    }
    fn one(&self, entry: Entry<'_>) -> Result<Item<'_>> {
        self.find(entry)?.context("Missing entry")
    }
}
impl Backend for Linux {
    fn list() -> Result<Vec<Option<String>>> {
        use zbus::zvariant::{OwnedObjectPath, OwnedValue};
        const DEST: &str = "org.freedesktop.secrets";
        let host = short_host()?;
        let scope = HashMap::from([("service", "env"), ("host", host.as_str())]);
        let bus = zbus::blocking::connection::Builder::session()?
            .method_timeout(std::time::Duration::from_secs(10))
            .build()
            .context("Cannot connect to the session bus")?;
        let reply = bus
            .call_method(
                Some(DEST),
                "/org/freedesktop/secrets",
                Some("org.freedesktop.Secret.Service"),
                "SearchItems",
                &(scope,),
            )
            .map_err(|_| anyhow::anyhow!("Cannot search Secret Service metadata"))?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            reply.body().deserialize()?;
        let mut names = Vec::new();
        for path in unlocked.into_iter().chain(locked) {
            let reply = bus
                .call_method(
                    Some(DEST),
                    path.as_str(),
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.Secret.Item", "Attributes"),
                )
                .map_err(|_| anyhow::anyhow!("Cannot read Secret Service item metadata"))?;
            let value: OwnedValue = reply.body().deserialize()?;
            let mut attrs = HashMap::<String, String>::try_from(value)?;
            ensure!(
                attrs.get("host") == Some(&host)
                    && attrs.get("service").map(String::as_str) == Some("env"),
                "Secret Service returned an item outside the requested scope"
            );
            names.push(attrs.remove("name"));
        }
        Ok(names)
    }
    fn preview_read(name: &str) -> Result<Vec<u8>> {
        let backend = Linux {
            host: short_host()?,
            service: SecretService::connect(EncryptionType::Dh)?,
        };
        backend.get(name)
    }
    fn exists(&self, n: &str) -> Result<bool> {
        Ok(self.find(Entry::Env(n))?.is_some())
    }
    fn read(&self, entry: Entry<'_>) -> Result<Option<Vec<u8>>> {
        self.find(entry)?
            .map(|item| item.get_secret().map_err(Into::into))
            .transpose()
    }
    fn write(&self, entry: Entry<'_>, v: &[u8], update: bool) -> Result<()> {
        let content_type = match entry {
            Entry::Env(_) => "text/plain",
            Entry::Sync(_) => "application/octet-stream",
        };
        if update {
            self.one(entry)?.set_secret(v, content_type)?
        } else {
            ensure!(self.find(entry)?.is_none(), "Entry exists");
            let label = match entry {
                Entry::Env(n) => format!("env:{n}"),
                Entry::Sync(n) => format!("kc-sync-v1:{n}"),
            };
            self.service.get_default_collection()?.create_item(
                &label,
                self.attrs(entry),
                v,
                false,
                content_type,
            )?;
        }
        Ok(())
    }
    fn remove(&self, n: &str) -> Result<()> {
        Ok(self.one(Entry::Env(n))?.delete()?)
    }
}
