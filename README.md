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

This provides kc_get, kc_add, kc_update, kc_rm, kc_list, kc_run, kc_sync and kc_export. Use `kc_export NAME [NAME ...]` only when the current shell needs the value. Exports happen in order. A failed lookup leaves earlier exports in place. Run `unset NAME` for each name afterwards. A standalone process cannot set its parent's environment.

## Push entries over SSH

Install the same version of kc on both hosts. The destination needs `$HOME/.cargo/bin/kc` and access to its unlocked native store in a noninteractive SSH session. On Linux the session must reach the intended Secret Service bus. On macOS the account needs permission to read and write the default Keychain without a prompt. Check the connection with `ssh -T host '$HOME/.cargo/bin/kc doctor'`. Doctor checks only the connection and default store.

Verify the destination's SSH host key before the first push. Use a trusted host or SSH alias. kc requires strict host key checking, disables agent forwarding and requests no terminal. The receiver checks the protocol version before the source sends any values. The SSH command is fixed. Names and values travel through the encrypted stream. The receiver returns only status and history metadata.

```sh
kc sync --plan host API_TOKEN DB_PASSWORD
kc sync --dry-run host API_TOKEN DB_PASSWORD
kc sync host API_TOKEN DB_PASSWORD
kc sync history host API_TOKEN
```

Select 1 to 64 distinct names, each up to 128 characters. Values must be nonempty, single-line UTF-8 up to 64 KiB. A missing source entry stops the entire push. Deletions never propagate.

### Read-only previews

Use matching builds on both hosts. Both previews require noninteractive SSH authentication and a verified host key. They send selected names to the destination. Neither writes credentials, creates a source identity, reads sync history or saves a baseline. Treat names as sensitive metadata.

- `--plan` uses native metadata only. It counts selected source names absent from the destination and names visible on both hosts. It never requests a password. A shared name does not imply equal or readable values.
- `--dry-run` starts with the same inventory. Only unique overlaps qualify for password comparison. The source sends each readable shared value over SSH to the trusted receiver, which compares it in memory. This can transmit a value even if the destination subsequently denies access. Linux skips locked entries without requesting an unlock. See [macOS signing and Keychain access](docs/macos-signing.md).
- Use a separate preview in the opposite direction to check names unique to that host. The receiver discloses presence only for the selected names.

Both commands print aggregate counts only. For example:

```text
source-only=3 shared=4 matched=2 different=1 inaccessible=1 unchecked=0
```

`source-only` and `shared` count presence. `unchecked` counts unique overlaps left unread by a plan. `inaccessible` counts ambiguous selections and comparisons that could not run because of a denied, missing, locked or invalid value. Other comparisons continue. Previews exit 1 on differences or inaccessible entries. A missing selected source name, malformed inventory, transport failure or incompatible receiver fails the preview without a complete report. A provider may hide items from its metadata search.

A dry run checks equality only. It cannot distinguish a safe update from a conflict because that decision requires history. Never remove a preview flag unless you intend to write.

### Live push

| Destination | Result |
| --- | --- |
| Missing with no previous successful push | Create |
| Same value as the source | Match and record the baseline |
| Still matches the last successful push from this source | Update |
| Different value without a baseline, locally edited or deleted since the last push | Conflict |

A conflict blocks all credential writes in the batch and returns a nonzero exit status. Resolve one name at a time.

```sh
kc sync host API_TOKEN --resolve keep-remote
kc sync host API_TOKEN --resolve replace-remote
```

Keeping a remote value leaves the conflict open for later pushes. Replacement requires typing the name in an interactive terminal. The receiver checks the destination again before writing. A change during confirmation stops the push. Other kc processes share a lock. An external keyring client can still race a write.

The first push creates a random source identity in the native store. Each destination keeps a separate record per source and name under `kc-sync-v1`, outside the `kc list` namespace. Each record contains a random key, an HMAC-SHA-256 fingerprint of the last verified value and up to 32 outcomes. History shows Unix seconds, destination, name and outcome, oldest first. It includes matches, conflicts and resolutions. It contains no password versions. Losing the source identity or a record means an existing different value requires explicit resolution.

The receiver verifies each write before recording it. A batch can stop partway through. Check the reported outcomes and run a dry run before retrying an interrupted push. If the value was saved but its record failed, a matching retry establishes the baseline. A missing history entry alone cannot establish whether a write succeeded.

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
