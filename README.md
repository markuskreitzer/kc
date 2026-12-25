# kc

Keep single-line environment secrets in Linux Secret Service or macOS Keychain. Give a command only the entries it needs.

## Install

Use current stable Rust with Cargo and a system linker. Linux needs a user D-Bus session with an unlocked Secret Service provider such as GNOME Keyring. On macOS install Xcode Command Line Tools.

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

macOS uses the default Keychain, generic password service `env:NAME` and account `$USER`. Check these identifiers before using an existing helper's entries.

## List contract

Run `kc list` for one name per line or `kc list --json` for a sorted array such as `[{"name":"API_TOKEN","matches":1}]`. Both formats use ascending ASCII order and include each valid name once. Check the exit status before using the output. Names are sensitive metadata. Listing never requests secret values or authentication.

| Result | Standard output | Exit |
| --- | --- | --- |
| Complete, unambiguous search | Sorted names or JSON | 0 |
| No matches | Empty text or `[]` | 0 |
| Duplicate names | Unique names, with counts in JSON | 1 |
| Missing or invalid name attributes | Valid names only | 1 |
| Backend unavailable, search failed or attributes inaccessible | No output, including in JSON mode | 1 |

Diagnostics go to standard error. Duplicate and malformed entries produce aggregate counts. A name must match `[A-Z_][A-Z0-9_]*`. An entry can be visible while its value is locked. A successful list does not guarantee access to a value.

### Linux

The native provider searches all Secret Service collections for `service=env` and the current short `host`. It reads only the `name` field from each returned item's attributes. It includes locked matches when the provider exposes their metadata. It never calls Unlock, Prompt, OpenSession, GetSecret or GetSecrets. No default collection is required for listing. Providers can hide entries from search without reporting an error. kc cannot detect those omissions.

External additions and deletions appear on the next search. Search and attribute reads are separate calls. If an entry disappears and its attributes cannot be read, retry the command. Ambiguous entries cannot be read, updated or removed by name.

### macOS

Listing searches only the default file Keychain. It requests all matching generic password attributes for the exact `$USER` account and selects services beginning with `env:`. It never requests password data. External changes appear on the next search. An empty suffix is a missing name. Other services are outside the search scope.

kc disables Keychain interaction before opening the default Keychain. A locked Keychain can expose readable attributes. Reported access errors stop listing before output. Security.framework reports no matches as item-not-found. Items silently hidden by the system cannot be distinguished from absent items. A single file Keychain normally rejects duplicate service and account pairs.

### Migration

Both platforms ignore `~/.config/codex/secret-env-names` and leave it untouched. No import is needed for existing entries with matching attributes. Names that exist only in the file disappear from listings. Add, update and remove serialize on `~/.config/kc/credentials.lock`. Avoid concurrent writes with older clients that use another lock. A rollback to an index-based client can show stale names.

The target OS selects the Backend implementation at build time. See [CONTRIBUTING.md](CONTRIBUTING.md) for the provider interface.

## Read a secret through a pipe

Use `kc get NAME` or `kc_get NAME` with a trusted program that reads standard input. For example, to sign in to GitHub Container Registry with a stored token, use `kc get GHCR_TOKEN | docker login ghcr.io --username YOUR_USERNAME --password-stdin`. Docker may save credentials. Check its credential store first.

Get refuses terminal output and adds no newline. Redirection and captured output can still expose the value. Avoid files, logs and commands that echo input. Use `set -o pipefail` in Bash or Zsh to detect a failed lookup in a pipeline.

For automated imports, `kc add --stdin NAME` accepts two matching lines from a trusted producer. It refuses interactive terminal input. Use the normal hidden prompt for manual entry.

## Contribute

See [CONTRIBUTING.md](CONTRIBUTING.md) for pull requests, backend requirements and isolated tests.
