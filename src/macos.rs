use super::*;
use security_framework::os::macos::keychain::SecKeychain;
struct Mac {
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
