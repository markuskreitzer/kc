# kc

Keep single-line environment secrets in Linux Secret Service or macOS Keychain. Give a command only the entries it needs.

## Install

Use current stable Rust with Cargo and a system linker. Linux needs a user D-Bus session with an unlocked Secret Service provider such as GNOME Keyring. On macOS install Xcode Command Line Tools. The macOS backend awaits testing on a Mac.

```sh
git clone https://github.com/markuskreitzer/kc.git
cd kc
cargo install --locked --path .
export PATH="$HOME/.cargo/bin:$PATH"
kc doctor
kc --help
```

Doctor checks the connection and default collection or keychain. It does not test individual entries. On headless Linux, start a Secret Service provider in your login session first. There is no file fallback.

## Use

```sh
kc add API_TOKEN
kc update API_TOKEN
kc list
kc run API_TOKEN -- sh -c 'test -n "$API_TOKEN"'
kc rm API_TOKEN
```

Use uppercase names with digits and underscores. The first character cannot be a digit. Add and update prompt twice without echo and verify the write. Update requires an existing entry. Removal requires typing the name. Replacing a local value does not revoke the old token at its issuer.

Use `kc run FIRST SECOND -- command args` for multiple entries. The process inherits your environment. Only use trusted names and programs. Child processes can read, print or log their environment. Avoid tracing.

For optional Bash or Zsh functions, run the following in the current shell or add it after existing helper definitions in your shell startup file.

```sh
eval "$(kc init)"
```

This provides kc_add, kc_update, kc_rm, kc_list, kc_run and kc_export. Use `kc_export NAME` only when the current shell needs the value. Run `unset NAME` afterwards. A standalone process cannot set its parent's environment.

## Storage

Linux matches service `env`, name `NAME` and host equal to the short hostname. It rejects duplicate and locked matches. Update edits the matched item in place. A hostname change affects lookup. Reads strip trailing line feeds for compatibility with secret-tool.

macOS uses the default Keychain, generic password service `env:NAME` and account `$USER`. Check these identifiers before using an existing helper's entries.

Both use `~/.config/codex/secret-env-names` as a local names-only index. List reads this index without checking the backend. External changes can leave it stale. The keyring and index are separate writes. If an index write fails, the keyring may already have changed.

The target OS selects the Backend implementation at build time. To add a provider, implement the trait and select it in main. There is no runtime plugin loader.
