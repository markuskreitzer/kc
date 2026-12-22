use super::*;
use security_framework::os::macos::keychain::SecKeychain;
struct Mac {
    keychain: SecKeychain,
    account: String,
}
pub fn connect() -> Result<impl Backend> {
    open_default()
}
fn open_default() -> Result<Mac> {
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

fn service_name(service: &str) -> Option<&str> {
    service.strip_prefix("env:").filter(|name| valid(name))
}

pub fn names() -> Result<BTreeSet<String>> {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    let mac = open_default()?;
    let results = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .keychains(&[mac.keychain])
        .account(&mac.account)
        .load_attributes(true)
        .limit(Limit::All)
        .search();
    let items = match results {
        Ok(items) => items,
        Err(e) if e.code() == -25300 => return Ok(BTreeSet::new()),
        Err(e) => return Err(e.into()),
    };
    let mut names = BTreeSet::new();
    for item in items {
        if let Some(attrs) = item.simplify_dict()
            && let Some(name) = attrs.get("svce").and_then(|s| service_name(s))
        {
            names.insert(name.to_owned());
        }
    }
    Ok(names)
}

#[test]
fn filters_services() {
    assert_eq!(service_name("env:TEST_1"), Some("TEST_1"));
    for service in ["TEST", "other:TEST", "env:", "env:bad", "env:1X"] {
        assert_eq!(service_name(service), None);
    }
}
