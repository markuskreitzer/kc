# kc

Keep single-line environment secrets in Linux Secret Service or macOS Keychain. Give a command only the entries it needs.

## Install

Use current stable Rust with Cargo and a system linker. Linux needs a user D-Bus session with an unlocked Secret Service provider such as GNOME Keyring. On macOS install Xcode Command Line Tools. Run `kc doctor` from your macOS login session.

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

This provides kc_get, kc_add, kc_update, kc_rm, kc_list, kc_run and kc_export. Use `kc_export NAME [NAME ...]` only when the current shell needs the value. Exports happen in order. A failed lookup leaves earlier exports in place. Run `unset NAME` for each name afterwards. A standalone process cannot set its parent's environment.

## Storage

Linux matches service `env`, name `NAME` and host equal to the short hostname. It rejects duplicate and locked matches. Update edits the matched item in place. A hostname change affects lookup. Reads strip trailing line feeds for compatibility with secret-tool.

macOS uses the default Keychain, generic password service `env:NAME` and account `$USER`. Check these identifiers before using an existing helper's entries. `kc list` searches generic password attributes for that account in the default Keychain and returns valid names from `env:` services in sorted order. It requests no password data and ignores any local index. In a LaunchAgent use the absolute binary path and preserve HOME and USER.

Linux uses `~/.config/codex/secret-env-names` as a local names-only index. List reads this index without checking the backend. External changes can leave it stale. The keyring and index are separate writes. If an index write fails, the keyring may already have changed.

The target OS selects the Backend implementation at build time. To add a provider, implement the trait and select it in main. There is no runtime plugin loader.

## Read a secret through a pipe

Use `kc get NAME` or `kc_get NAME` with a trusted program that reads standard input. For example, to sign in to GitHub Container Registry with a stored token, use `kc get GHCR_TOKEN | docker login ghcr.io --username YOUR_USERNAME --password-stdin`. Docker may save credentials. Check its credential store first.

Get refuses terminal output and adds no newline. Redirection and captured output can still expose the value. Avoid files, logs and commands that echo input. Use `set -o pipefail` in Bash or Zsh to detect a failed lookup in a pipeline.

For automated imports, `kc add --stdin NAME` accepts two matching lines from a trusted producer. It refuses interactive terminal input. Use the normal hidden prompt for manual entry.

## Contribute

See [CONTRIBUTING.md](CONTRIBUTING.md) for pull requests, backend requirements and isolated tests.
