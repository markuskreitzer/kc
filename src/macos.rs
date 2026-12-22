use super::*;
use security_framework::os::macos::keychain::SecKeychain;
use std::{collections::BTreeSet, path::PathBuf};
pub(super) struct Mac {
    keychain: SecKeychain,
    account: String,
}
pub fn connect() -> Result<impl Backend> {
    let account = std::env::var("USER")?;
    ensure!(!account.is_empty(), "Missing account");
    Ok(Mac {
        keychain: SecKeychain::default()?,
        account,
    })
}
impl Backend for Mac {
    fn list() -> Result<Vec<Option<String>>> {
        Ok(names()?.into_iter().map(Some).collect())
    }
    fn exists(&self, n: &str) -> Result<bool> {
        match self
            .keychain
            .find_generic_password(&format!("env:{n}"), &self.account)
        {
            Ok(_) => Ok(true),
            Err(e) if e.code() == -25300 => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    fn get(&self, n: &str) -> Result<Vec<u8>> {
        Ok(self
            .keychain
            .find_generic_password(&format!("env:{n}"), &self.account)?
            .0
            .to_vec())
    }
    fn save(&self, n: &str, v: &[u8], update: bool) -> Result<()> {
        let service = format!("env:{n}");
        if update {
            self.keychain
                .find_generic_password(&service, &self.account)?
                .1
                .set_password(v)?
        } else {
            self.keychain
                .add_generic_password(&service, &self.account, v)?
        }
        Ok(())
    }
    fn remove(&self, n: &str) -> Result<()> {
        self.keychain
            .find_generic_password(&format!("env:{n}"), &self.account)?
            .1
            .delete();
        ensure!(!self.exists(n)?, "Deletion failed");
        Ok(())
    }
}

pub(super) fn registry() -> Result<PathBuf> {
    Ok(std::env::home_dir()
        .context("No home directory")?
        .join(".config/codex/secret-env-names"))
}
pub(super) fn names() -> Result<BTreeSet<String>> {
    let data = match fs::read_to_string(registry()?) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    ensure!(data.lines().all(valid), "Invalid name in registry");
    Ok(data.lines().map(String::from).collect())
}
pub(super) fn write_names(all: BTreeSet<String>) -> Result<()> {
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
    Ok(())
}
