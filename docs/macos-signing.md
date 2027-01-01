# Keeping a consistent kc identity on macOS

Keychain access is specific to each item. The file Keychain can recognize an updated executable by its code signing requirement. An ad hoc signature normally identifies a particular build by its code hash. Changing the executable can invalidate that identity even at the same path.

For a personal Mac, use a trusted Apple Development signing identity with its private key in Keychain. Use a consistent signing team, certificate type and explicit identifier for every build. For distribution outside the Mac App Store, evaluate Developer ID Application signing and notarization separately.

## Check a candidate before installing

Only sign code you have reviewed and built from a trusted checkout. Authorizing a signing key grants that code an identity that may already have access to saved credentials. Keep the signing key protected. Choose the certificate fingerprint locally from `security find-identity -v -p codesigning` and set `KC_SIGNING_IDENTITY` to that fingerprint. Never use the ad hoc identity `-`.

```sh
(
  set -eu
  : "${KC_SIGNING_IDENTITY:?Select a trusted signing identity}"
  test "$KC_SIGNING_IDENTITY" != -
  stage=$(mktemp -d)
  trap 'rm -rf "$stage"' EXIT
  cargo install --locked --path . --root "$stage"
  candidate="$stage/bin/kc"
  codesign --force --sign "$KC_SIGNING_IDENTITY" --identifier dev.kreitzer.kc "$candidate"
  codesign --verify --strict --verbose=2 "$candidate"
  codesign -dr - "$candidate"
  current="$HOME/.cargo/bin/kc"
  requirement=$(codesign -dr - "$current" 2>&1 | sed -n 's/^designated => //p')
  test -n "$requirement"
  codesign --verify --strict -R "=$requirement" "$candidate"
)
```

This comparison discards the candidate and leaves the installed executable unchanged. An initial transition from ad hoc signing normally fails the last check. Review that transition separately. A future update should satisfy the installed signed version’s requirement before replacement. Repeat the check when renewing or changing certificates. A plain Cargo reinstall can replace a signed binary with an ad hoc build.

## Existing credentials

Signing does not grant access to existing items or change their access control lists. A user may need to approve a trusted signed executable once per item. Test two distinct signed builds against a disposable item in a private test Keychain before relying on permission continuity. Do not broaden access to all applications. An unlocked Keychain can still deny a read.

Use `kc sync --plan` to compare names without requesting passwords. A dry run can report inaccessible entries when noninteractive access is unavailable. Neither preview should require entering a login password.

See [Apple’s code signing requirements](https://developer.apple.com/library/archive/technotes/tn2206/) and [Keychain application permissions](https://support.apple.com/guide/mac-help/kychn002/mac).
