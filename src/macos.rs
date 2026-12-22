use super::*;
use security_framework::item::{ItemClass, ItemSearchOptions, Limit, SearchResult};
use security_framework::os::macos::keychain::SecKeychain;
pub(super) struct Mac {
    keychain: SecKeychain,
    account: String,
}
pub fn connect() -> Result<impl Backend> {
    Ok(Mac {
        account: account()?,
        keychain: SecKeychain::default()?,
    })
}
fn account() -> Result<String> {
    let account = std::env::var("USER")?;
    ensure!(!account.is_empty(), "Missing account");
    Ok(account)
}

fn metadata(keychain: &SecKeychain, account: &str) -> Result<Vec<Option<String>>> {
    ensure!(
        !SecKeychain::user_interaction_allowed()?,
        "Keychain interaction enabled"
    );
    let items = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .keychains(std::slice::from_ref(keychain))
        .account(account)
        .load_attributes(true)
        .limit(Limit::All)
        .search();
    decode(items, account)
}

fn decode(
    items: security_framework::base::Result<Vec<SearchResult>>,
    account: &str,
) -> Result<Vec<Option<String>>> {
    let items = match items {
        Ok(items) => items,
        Err(e) if e.code() == -25300 => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut names = Vec::new();
    for item in items {
        let attrs = item
            .simplify_dict()
            .context("Missing Keychain attributes")?;
        ensure!(
            attrs.get("acct").map(String::as_str) == Some(account),
            "Unexpected Keychain account"
        );
        let service = attrs.get("svce").context("Missing Keychain service")?;
        if let Some(name) = service.strip_prefix("env:") {
            names.push((!name.is_empty()).then(|| name.to_owned()));
        }
    }
    Ok(names)
}

impl Backend for Mac {
    fn list() -> Result<Vec<Option<String>>> {
        let _guard = SecKeychain::disable_user_interaction()?;
        metadata(&SecKeychain::default()?, &account()?)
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
