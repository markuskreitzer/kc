use super::*;
use secret_service::{
    EncryptionType,
    blocking::{Item, SecretService},
};
use std::collections::HashMap;
struct Linux {
    service: SecretService<'static>,
    host: String,
}
pub fn connect() -> Result<impl Backend> {
    let host = fs::read_to_string("/proc/sys/kernel/hostname")?
        .trim()
        .split('.')
        .next()
        .unwrap()
        .to_owned();
    ensure!(!host.is_empty(), "Missing hostname");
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
