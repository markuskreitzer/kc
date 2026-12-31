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

fn without_ui<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let _guard = if SecKeychain::user_interaction_allowed()? {
        Some(SecKeychain::disable_user_interaction()?)
    } else {
        None
    };
    ensure!(
        !SecKeychain::user_interaction_allowed()?,
        "Keychain interaction enabled"
    );
    operation()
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

fn service(entry: Entry<'_>) -> String {
    match entry {
        Entry::Env(n) => format!("env:{n}"),
        Entry::Sync(n) => format!("kc-sync-v1:{n}"),
    }
}

impl Backend for Mac {
    fn list() -> Result<Vec<Option<String>>> {
        without_ui(|| metadata(&SecKeychain::default()?, &account()?))
    }
    fn preview_read(name: &str) -> Result<Vec<u8>> {
        without_ui(|| connect()?.get(name))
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
    fn read(&self, entry: Entry<'_>) -> Result<Option<Vec<u8>>> {
        match self
            .keychain
            .find_generic_password(&service(entry), &self.account)
        {
            Ok((password, _)) => Ok(Some(password.to_vec())),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn write(&self, entry: Entry<'_>, v: &[u8], update: bool) -> Result<()> {
        let service = service(entry);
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

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::base::Error;
    use security_framework::os::macos::keychain::CreateOptions;

    #[test]
    fn search_errors() {
        for code in [-25293, -25308, -25291] {
            assert!(decode(Err(Error::from_code(code)), "fixture").is_err());
        }
        assert!(
            decode(Err(Error::from_code(-25300)), "fixture")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    #[ignore = "Run bash tests/macos.sh"]
    fn private_keychain() -> Result<()> {
        let home = std::env::home_dir().unwrap();
        ensure!(
            std::env::var_os("KC_TEST_HOME").as_deref() == Some(home.as_os_str()),
            "Use tests/macos.sh"
        );
        let path = home.join("fixture.keychain");
        let initial = SecKeychain::user_interaction_allowed()?;
        without_ui(|| {
            ensure!(
                !SecKeychain::user_interaction_allowed()?,
                "UI enabled in preview"
            );
            Ok(())
        })?;
        assert_eq!(SecKeychain::user_interaction_allowed()?, initial);
        let _guard = SecKeychain::disable_user_interaction()?;
        let keychain = CreateOptions::new().password("synthetic").create(&path)?;
        let account = "fixture";
        let render = |json| -> Result<(bool, Vec<u8>)> {
            let entries = metadata(&keychain, account)?;
            let mut out = Vec::new();
            let ok = list(entries, json, &mut out).is_ok();
            Ok((ok, out))
        };
        assert_eq!(render(true)?, (true, b"[]\n".to_vec()));
        keychain.add_generic_password("env:OTHER", "different", b"dummy")?;
        keychain.add_generic_password("other:Z", account, b"dummy")?;
        assert_eq!(render(false)?, (true, vec![]));
        let mac = Mac {
            keychain: keychain.clone(),
            account: account.into(),
        };
        let _lock = lock()?;
        assert!(mac.save("Z", b"missing", true).is_err());
        mac.save("Z", b"dummy", false)?;
        assert!(mac.save("Z", b"dummy", false).is_err());
        mac.save("Z", b"replacement", true)?;
        assert!(without_ui(|| mac.get("Z"))? == b"replacement");
        assert!(without_ui(|| mac.get("MISSING")).is_err());
        assert!(!SecKeychain::user_interaction_allowed()?);
        keychain.add_generic_password("env:A", account, b"dummy")?;
        assert_eq!(render(false)?, (true, b"A\nZ\n".to_vec()));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&render(true)?.1)?,
            serde_json::json!([{"name":"A","matches":1},{"name":"Z","matches":1}])
        );
        mac.remove("Z")?;
        assert!(!mac.exists("Z")?);
        drop(_lock);
        sync::test_native(&mac)?;
        assert_eq!(render(false)?, (true, b"A\n".to_vec()));
        for service in ["env:", "env:invalid"] {
            keychain.add_generic_password(service, account, b"dummy")?;
        }
        assert_eq!(render(false)?, (false, b"A\n".to_vec()));
        ensure!(
            Command::new("/usr/bin/security")
                .arg("lock-keychain")
                .arg(&path)
                .status()?
                .success(),
            "Lock failed"
        );
        assert_eq!(render(false)?, (false, b"A\n".to_vec()));
        assert!(without_ui(|| mac.get("A")).is_err());
        assert!(!SecKeychain::user_interaction_allowed()?);
        Ok(())
    }
}
