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
    fn attrs<'a>(&'a self, n: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([
            ("service", "env"),
            ("name", n),
            ("host", self.host.as_str()),
        ])
    }
    fn find(&self, n: &str) -> Result<Option<Item<'_>>> {
        let mut r = self.service.search_items(self.attrs(n))?;
        ensure!(
            r.locked.len() + r.unlocked.len() <= 1,
            "Duplicate entries for {n}"
        );
        ensure!(r.locked.is_empty(), "Unlock the keyring first");
        Ok(r.unlocked.pop())
    }
    fn one(&self, n: &str) -> Result<Item<'_>> {
        self.find(n)?.context("Missing entry")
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
    fn exists(&self, n: &str) -> Result<bool> {
        Ok(self.find(n)?.is_some())
    }
    fn get(&self, n: &str) -> Result<Vec<u8>> {
        Ok(self.one(n)?.get_secret()?)
    }
    fn save(&self, n: &str, v: &[u8], update: bool) -> Result<()> {
        if update {
            self.one(n)?.set_secret(v, "text/plain")?
        } else {
            ensure!(!self.exists(n)?, "Entry exists");
            self.service.get_default_collection()?.create_item(
                &format!("env:{n}"),
                self.attrs(n),
                v,
                false,
                "text/plain",
            )?;
        }
        Ok(())
    }
    fn remove(&self, n: &str) -> Result<()> {
        Ok(self.one(n)?.delete()?)
    }
}
