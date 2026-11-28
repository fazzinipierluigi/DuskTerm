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
| `files` | no | array | Files installed beside the binary with it, each a file object (below). Absent or `[]` means none: the update replaces the binary only. Added on 2026-11-28 for the Windows `ConPTY` bundle. |

### File object (each item of `files`)

| Key | Required | Type | Must contain |
| --- | --- | --- | --- |
| `name` | yes | string | The file name in the binary's directory. Exactly one of `conpty.dll`, `OpenConsole.exe`, `LICENSE-ConPTY.txt`, with that case (`EXTRA_FILES` in `manifest.rs`). It is a plain name, never a path: `/`, `\`, `:`, `.`, `..` and any other name make the whole manifest invalid, so nothing is downloaded. A name may appear only once in a list. |
| `url` | yes | string | As `url` of the artifact object. |
| `sha256` | yes | string | As `sha256` of the artifact object. |
| `size` | yes | integer | As `size` of the artifact object. |

Unknown keys inside a file object are ignored, as everywhere else.

### Target names

A build looks only at the key that matches its own target (`TARGET` in `manifest.rs`):

| Target key | Build |
| --- | --- |
| `x86_64-unknown-linux-gnu` | Linux x86-64 |
| `x86_64-pc-windows-msvc` | Windows x86-64, MSVC toolchain |
| `x86_64-pc-windows-gnu` | Windows x86-64, GNU toolchain |
| `aarch64-pc-windows-msvc` | Windows ARM64, MSVC toolchain (since 2026-11-28) |

Other keys are allowed and ignored by builds that do not match them. A build for any other
platform has `TARGET = "unsupported"` and never finds an update.

### Optional keys

`files` is the only optional key. Unknown keys, at the top level, inside an artifact object and
inside a file object, are ignored. This lets a later format add optional keys without stopping
older builds from updating. An unknown key never relaxes a rule above: `url`, `sha256` and
`size` are always checked.

Builds from before 2026-11-28 do not know `files` and ignore it (their parser has no
`deny_unknown_fields`): they still update, replacing the binary only, and the new binary
receives the files at its next update. A new file name cannot be added to `files` without
stopping the builds that reject it; a later file needs a new key instead.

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
      "size": 29360128,
      "files": [
        {
          "name": "conpty.dll",
          "url": "https://example.invalid/releases/1.2.0/x86_64-pc-windows-msvc/conpty.dll",
          "sha256": "2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a",
          "size": 1086464
        },
        {
          "name": "OpenConsole.exe",
          "url": "https://example.invalid/releases/1.2.0/x86_64-pc-windows-msvc/OpenConsole.exe",
          "sha256": "3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b",
          "size": 1245184
        },
        {
          "name": "LICENSE-ConPTY.txt",
          "url": "https://example.invalid/releases/1.2.0/x86_64-pc-windows-msvc/LICENSE-ConPTY.txt",
          "sha256": "4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c",
          "size": 1141
        }
      ]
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
block, signs it with a test key and checks that `verify_manifest` accepts it, with the three
files of the Windows MSVC target.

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

The signature covers the `files` lists like every other byte: a changed name, hash, size or URL
fails step 1.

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

### Installing extra files

With `files`, `download_update` downloads the binary and then each file into temporary files
beside the binary, checking each size and SHA-256. A file that fails deletes every download
before it: the install directory is unchanged. Only when all of them pass does `apply_update`
install them:

1. Every new file is staged beside the binary with its permissions (the existing file's, or
   the binary's for a new file), and every stale `<name>.old` is removed. A failure here
   changes nothing.
2. In order, the binary first: an existing file is renamed to `<name>.old` (a running
   `duskterm.exe` or `OpenConsole.exe` is renamed, never overwritten), then the new file is
   moved in. A file missing from the install (one from before the bundle) is just moved in.
3. If any rename fails, every file already swapped is put back, last first, and the update
   fails. When the binary can be neither replaced nor put back the error says where it is
   (`<exe>.old`) and keeps the downloads, as without `files`.

On Windows the `.old` files stay until the next start, where `cleanup_old` removes them, or
renames a `<name>.old` back when `<name>` is missing (a rollback that could not finish). Unix
removes them at once.

## Publishing

The release workflow (`.github/workflows/release.yml`) publishes the files the updater
downloads as raw release assets named `duskterm-update-<asset>-<file>`, for `linux-x86_64`
(`duskterm`), `windows-x86_64` and `windows-arm64` (`duskterm.exe` and the `ConPTY` bundle,
staged by `cargo xtask win-package --stage` from the package pinned by SHA-256 in
`xtask/src/winkit.rs`). It then runs:

```sh
cargo xtask updater-manifest --version X.Y.Z --dir dist \
  --base-url https://github.com/<owner>/<repo>/releases/download/X.Y.Z --out dist/update.json
```

which writes `update.json` in this format, with every target and the three files for each
Windows target, and fails when one is missing. `update.json` is published unsigned because the
release key never leaves the owner's machine: download it from the release, run
`cargo xtask updater-sign --key release update.json` and upload `update.json.sig` beside it.
The release's `latest.json` is a different file (a list of the archives) and is not an update
manifest.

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
