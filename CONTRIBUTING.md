# Contributing to kc

For a bug fix, include a minimal example with dummy data. For a new backend, describe the target platform, storage provider and how users select it. An issue is useful for discussing a new dependency or a change to the CLI before writing code.

## Submit a pull request

1. Fork [kc](https://github.com/markuskreitzer/kc) and clone your fork.
2. Create a branch from current master with `git switch -c add-provider master`.
3. Make one focused change. Update the help, README and tests for user-visible behavior. Include Cargo.lock when dependencies change.
4. Run the checks below. Inspect the staged diff for private information.
5. Commit and push your branch with `git push -u origin HEAD`. Open a pull request from your branch to `markuskreitzer/kc:master`. Fill in the template with results and any checks you could not run.

Never include real credentials, registry contents, environment dumps or private host details in issues, tests or pull requests. Report sensitive vulnerabilities privately to the maintainer.

## Add a backend

- Implement `Backend` in a module under `src/`. See `src/linux.rs` and `src/macos.rs`. Keep prompts, validation, verification, output formatting and mutation locking in the shared CLI.
- Implement the [list contract](README.md#list-contract) in `Backend::list`. Return one `Some(name)` per matching item, including duplicates, and `None` for missing names. Pass invalid names to shared validation. Return an error if the search or an attribute read fails. Never request a value, authenticate, or silently skip denied items. The shared formatter owns stdout, JSON, sorting and exit status.
- Gate platform dependencies in Cargo.toml. Connect the module in `src/main.rs`. For an additional provider on an existing OS, document explicit selection and preserve the native default. Never silently switch stores.
- Document how a name maps to a service, account, host or collection. Explain access controls, unlock steps, migration and what `kc doctor` checks.
- Return false from `exists` only for a missing item. Reject ambiguous matches. Report locked, denied and unavailable stores without exposing values.
- Keep creation and replacement distinct. Create must refuse existing entries. Update must require an exact match and preserve the item on failure where the provider permits. Remove only the selected entry.
- Use native secure storage. Keep secrets out of arguments, error messages, logs and files. Limit temporary copies and clear sensitive buffers where possible.

## Verify the change

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

On Linux run `bash tests/linux.sh` with uv, Python, dbus-run-session, GNOME Keyring and secret-tool installed. The harness uses uv to provide pexpect and dbus-next. It starts separate private buses for a recording provider and GNOME Keyring. The first accepts only the expected search and attribute calls. The second checks synthetic entries through creation, locking and deletion. Temporary homes are cleaned up on exit. Never run the session or Python drivers directly.

For SSH sync run `KC_TEST_SSH=1 bash tests/linux.sh` with OpenSSH client, sshd and ssh-keygen installed. This adds a loopback-only server with temporary keys, a forced receiver command and separate private buses and homes. It checks host key rejection, dry runs, rotation, batch conflicts, confirmation, history and deletion detection. The harness stops the server and removes the fixtures. The macOS private Keychain test exercises the receiver with the same framed protocol. Rust unit tests cover malformed and interrupted transfers, concurrent changes, partial writes and retries.

On macOS, run `bash tests/macos.sh` with approval for temporary Keychain testing. It creates a private file Keychain under a temporary home, checks scoped attribute queries with interaction disabled, locks the fixture and compares the default Keychain and search list. The harness deletes the temporary directory on exit. Denial tests inject Security.framework status codes. Shared formatter tests supply duplicates.

The file Keychain backend uses [Keychain Services interaction controls](https://developer.apple.com/documentation/security/keychains) with an explicit search list. The interaction API is deprecated and applies to this legacy file store. See [Apple TN3137](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains) before changing Keychain implementations. Never skip items requiring authentication to suppress prompts.

For another backend, supply a repeatable test with an isolated store and synthetic values. Cover add, duplicate add, missing update, replacement, removal, missing reads, locked or unavailable storage and ambiguous matches where supported. Check that get refuses terminal output, pipes exact single-line values and run passes values only to the child. Include cleanup steps and state which platforms you tested.
