# Install kc for the user

1. Read README.md. Check the OS, shell, existing kc commands, Rust and Cargo. Use the master branch. Preserve existing shell functions and binaries.
2. On Linux check for a session bus and Secret Service. On macOS check for Xcode Command Line Tools. If a backend is missing or locked, report it. Never use plaintext storage.
3. Run `cargo test --locked` and `cargo install --locked --path .`. Do not force an overwrite of an unrelated executable. Check `$HOME/.cargo/bin/kc --help` and `$HOME/.cargo/bin/kc doctor`. Report the path and backend status. If needed, add Cargo's bin directory to the session PATH.
4. Offer the optional shell functions in README.md. Check for conflicts before editing startup files. Keep shell changes reversible and avoid duplicate initialization.
5. On macOS compare the service and account conventions in any existing helper code with src/macos.rs before assuming compatibility. Do not enumerate credentials. Test with a new disposable entry only with permission.

## Safety

Never request a real secret in chat. The user enters values directly in a terminal. Never log secrets, put them in arguments, display environment dumps or enable tracing. Get explicit permission before listing names or using, replacing, exporting or deleting real credentials. Keep credentials and machine-specific data out of Git.

## Development

Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked`. On Linux run `cargo build --release --locked && bash tests/linux.sh`. The test needs uv, Python, dbus-run-session, gnome-keyring-daemon and secret-tool. It uses a temporary home, a private bus and dummy values. Run only the tests/linux.sh harness. Never run its session or Python drivers against a user session. Follow the README list contract for backend changes.

On macOS, run `bash tests/macos.sh` with permission for disposable Keychain testing. Use the harness only. Never change the login Keychain, default Keychain or search list for tests.

For pull requests and new storage providers, follow [CONTRIBUTING.md](CONTRIBUTING.md). Target master and use the pull request template.
