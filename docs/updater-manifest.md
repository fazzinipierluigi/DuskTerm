# Updater manifest format

The self-updater reads one JSON manifest and one detached signature from a configurable URL.
This document is the complete format. The code is `crates/modules/updater/src/manifest.rs`.
The format was approved by the owner on 2026-11-26 on the condition that every key is
documented here.

## Files

| File | Content |
| --- | --- |
| `<manifest url>` | The manifest, UTF-8 JSON, for example `https://example.invalid/latest.json`. |
| `<manifest url>.sig` | The signature: exactly 64 raw bytes (not hex, not base64), for example `https://example.invalid/latest.json.sig`. |

The client sends a plain GET for each file and nothing else: no query string, no cookies, no
identifiers.

## Keys

### Top level

| Key | Required | Type | Must contain |
| --- | --- | --- | --- |
| `version` | yes | string | The release version, exactly `X.Y.Z`: three groups of ASCII digits separated by dots, each fitting in a 32-bit unsigned number and without leading zeros, as in semver (`0.2.0` is accepted, `01.2.0` is refused). No `v` prefix, no pre-release or build suffix (`1.2.0-rc1` is refused). It is the same string as the release tag. |
| `targets` | yes | object | At least one entry. Each key is a Rust target triple, each value an artifact object (below). |

### Artifact object (each value of `targets`)

| Key | Required | Type | Must contain |
| --- | --- | --- | --- |
| `url` | yes | string | The absolute URL of the binary for that target. It must start with `https://`. `http://` is accepted only for a loopback host (`127.0.0.1`, `localhost`, `[::1]`), which is how tests use a local feed: the host must be followed only by an optional `:` and port digits, then `/` or the end, and a user name (`@`) is refused. |
| `sha256` | yes | string | The SHA-256 of the file: exactly 64 lowercase hexadecimal characters. |
| `size` | yes | integer | The exact file size in bytes, greater than zero. A download that is shorter or longer is refused, and the client never reads more than one byte past it. A size over 536870912 (512 MiB) is refused before downloading. |

### Target names

A build looks only at the key that matches its own target (`TARGET` in `manifest.rs`):

| Target key | Build |
| --- | --- |
| `x86_64-unknown-linux-gnu` | Linux x86-64 |
| `x86_64-pc-windows-msvc` | Windows x86-64, MSVC toolchain |
| `x86_64-pc-windows-gnu` | Windows x86-64, GNU toolchain |

Other keys are allowed and ignored by builds that do not match them. A build for any other
platform has `TARGET = "unsupported"` and never finds an update.

### Optional keys

There are no optional keys in this format. Unknown keys, at the top level and inside an
artifact object, are ignored. This lets a later format add optional keys without stopping older
builds from updating. An unknown key never relaxes a rule above: `url`, `sha256` and `size` are
always checked.

## Example

```json
{
  "version": "1.2.0",
  "targets": {
    "x86_64-unknown-linux-gnu": {
      "url": "https://example.invalid/releases/1.2.0/duskterm-x86_64-unknown-linux-gnu",
      "sha256": "0f343b0931126a20f133d67c2b018a3b5c7a1e4d9f0e8b7a6c5d4e3f2a1b0c9d",
      "size": 31457280
    },
    "x86_64-pc-windows-msvc": {
      "url": "https://example.invalid/releases/1.2.0/duskterm-x86_64-pc-windows-msvc.exe",
      "sha256": "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809",
      "size": 29360128
    },
    "x86_64-pc-windows-gnu": {
      "url": "https://example.invalid/releases/1.2.0/duskterm-x86_64-pc-windows-gnu.exe",
      "sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
      "size": 30408704
    }
  }
}
```

The test `documented_example_parses` in `crates/modules/updater/tests/manifest.rs` reads this
block, signs it with a test key and checks that `verify_manifest` accepts it.

## Signature

- Algorithm: ed25519 (RFC 8032), through `ed25519-dalek` 3.0.0.
- Signed message: the exact bytes of the manifest file as served, with no canonicalization.
  Reformatting the JSON, changing line endings or adding a trailing newline after signing
  invalidates the signature. Sign the file you upload, then do not edit it.
- Signature file: the 64-byte signature `R || S`, raw.

### Computing it

```sh
cargo xtask updater-sign --key release path/to/latest.json   # writes path/to/latest.json.sig
cargo xtask updater-sign --key dev path/to/latest.json       # for test feeds
```

`updater-sign` reads `.private/updater-<name>.key`, refuses a key file readable by other users,
refuses a key that does not match the public key embedded for that name, signs the manifest,
checks that the signed manifest passes `verify_manifest`, and only then writes `<manifest>.sig`.

### Verifying it

`verify_manifest(bytes, signature, key)` runs in this order:

1. `verify_strict` of the signature over the exact bytes with the embedded `PUBLIC_KEY`. On
   failure it returns `UpdateError::Signature`, and nothing in the bytes is parsed.
2. Parse the JSON and check every rule in the tables above (`UpdateError::Manifest` on failure).

Then `pick(manifest, TARGET, current)` returns the artifact only when `version` is strictly
newer than the running version; an equal or older version returns nothing, so a manifest can
never downgrade a build. Versions compare numerically by major, then minor, then patch
(`1.10.0` is newer than `1.9.9`).

## Checks and settings

The module `updater` is off by default until the public feed exists. Its settings are in
`[module_settings.updater]`:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `url` | string | empty | The manifest URL. Empty turns every check off: nothing is fetched. |
| `check_on_start` | boolean | `true` | "Automatic Updates": check at start when the last check is at least 86400 seconds old. |
| `last_check` | integer | absent | Unix seconds of the last check that reached the feed. |

"Check for updates" (the palette and the Application page) checks at once. Every check and
download runs off the UI thread; a network read that waits more than 30 s (check) or 60 s
(download) fails. An available update asks first, then downloads, verifies, replaces the
binary and restarts it with the same arguments. A binary that a package manager owns or that
is not writable only gets a notice with the artifact URL.

## Signing keys

There are two key pairs, both generated on 2026-11-26:

| Name | Private key | Public key constant | Use |
| --- | --- | --- | --- |
| `dev` | `.private/updater-dev.key` | `DEV_PUBLIC_KEY` | Development builds and local test feeds. |
| `release` | `.private/updater-release.key` | `RELEASE_PUBLIC_KEY` | Published releases. |

- A private key file holds the raw 32-byte ed25519 seed, mode 0600, in `.private/`, which is
  git-ignored. Private keys are never committed, printed, logged or put in reports.
- `cargo xtask updater-keygen --name dev|release` creates a key and prints only its public key
  as a Rust array. It refuses to overwrite an existing key file.
- **The owner must back up `.private/updater-release.key` offline** (for example on an
  encrypted USB key kept apart from this machine). If it is lost, every shipped binary can never
  verify another update, and users would have to reinstall by hand.

### Switching to the release key

Builds embed the development public key. Before the first release, change this one line in
`crates/modules/updater/src/manifest.rs`:

```rust
pub const PUBLIC_KEY: [u8; 32] = DEV_PUBLIC_KEY;
```

to:

```rust
pub const PUBLIC_KEY: [u8; 32] = RELEASE_PUBLIC_KEY;
```

`cargo xtask release-check` fails with "development key embedded" while `PUBLIC_KEY` is the
development key, so a release cannot ship with it by mistake.
