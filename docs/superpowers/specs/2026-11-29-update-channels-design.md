# Update channels and CI signing: design

Date: 2026-11-29. Status: owner answers of 2026-11-29 included; awaiting approval.

## Intent

The owner wants two update channels, **stable** and **canary**, before the first public
release, and a signing system they cannot lose. Stable gets only final releases from `main`;
canary also gets release candidates, alpha and beta builds. Stable is the default. Today the
release key is offline and every `update.json` is signed by hand; the owner is afraid of losing
that key, which would leave every installed DuskTerm unable to update.

## Owner decisions (2026-11-29)

- Two channels only: `canary` and `stable`. Default `stable`.
- A canary release is made like a stable one, by pushing a tag. The tag's suffix makes it a
  pre-release: `-rcN` (release candidate), `-aN` (alpha), `-bN` (beta).
- Stable releases come only from `main`.
- Signing approach 1: an updater signing key held by CI, plus an offline recovery key. The
  owner puts the CI key in the GitHub secrets, following step-by-step instructions.
- Pre-releases of every kind (`-aN`, `-bN`, `-rcN`) come only from `develop`; `main` holds only
  stable releases.
- The first release is `0.1.0`, published on the stable channel ("semi-stable": not final in
  quality, but released as stable).
- The updater module is on by default.
- minisign on `SHA256SUMS` is dropped.

## Goals

- `X.Y.Z` tags publish stable releases; `X.Y.Z-aN`, `X.Y.Z-bN`, `X.Y.Z-rcN` tags publish
  pre-releases. Both run the same release workflow.
- Each channel has one fixed feed URL. A stable-channel install never sees a pre-release.
- CI signs each feed during the release; no manual step after pushing the tag.
- Losing either key (the CI secret or the offline one) does not stop updates.
- The updater settings show a channel choice instead of a feed URL.

## Non-goals

- Nightly or per-commit canary builds.
- Downgrades: switching from canary to stable never installs an older version.
- In-app updates for macOS and Linux aarch64 (still none, as today).
- Changing how users verify downloads by hand beyond what this design states.

## Anti-goals

- A stable-channel user receiving a pre-release, even once.
- A compromised build step (cargo, a build script, a dependency) able to read the signing key.
- A setup the owner must remember to do by hand at each release.

## Approaches considered (signing)

1. **CI key plus offline recovery key** (chosen). CI signs automatically; the app trusts both
   keys. Trade-off: whoever controls the repository's release workflow can publish updates,
   which is already true of the downloadable binaries.
2. Sigstore keyless signing. No key to lose, but a heavy client (certificate chain, TUF root,
   transparency log), dependencies likely over 1 MB, and a runtime dependency on an outside
   service.
3. Offline key plus spare keys. Solves loss, but keeps a manual signature on every release,
   which canary makes frequent.

## Design

### Versions and tags

- Valid versions: `X.Y.Z`, `X.Y.Z-aN`, `X.Y.Z-bN`, `X.Y.Z-rcN`. `X`, `Y`, `Z` as today (digits,
  no leading zeros, fit in `u32`); `N` is digits, at least 1, no leading zeros. Nothing else
  (no `v`, no `-rc.1`, no build metadata).
- Order: `X.Y.Z-aN` < `X.Y.Z-bN` < `X.Y.Z-rcN` < `X.Y.Z`; within the same kind, by `N`
  numerically (`-rc2` < `-rc10`).
- The same rule lives in `xtask` (`valid_tag`, `release-check`) and in the updater's
  `Version` (`crates/modules/updater/src/manifest.rs`), with shared test cases.
- The workspace version equals the tag, as today. Cargo accepts these as semver pre-releases.
- `release.yml` triggers on `[0-9]+.[0-9]+.[0-9]+` and `[0-9]+.[0-9]+.[0-9]+-*`; `release-check`
  rejects anything the rule above refuses.
- A stable tag must be on `origin/main` (as today). A pre-release tag must be on
  `origin/develop` and is refused on `origin/main` when `main` has no such commit: the check is
  "the tagged commit is an ancestor of `origin/develop`" for pre-releases and "of `origin/main`"
  for stable tags (owner decision).
- `CLAUDE.md` changes its tag rule to the list above.

### GitHub releases

- A pre-release tag creates a GitHub release marked **pre-release**; a stable tag creates a
  normal release marked **latest**. So `releases/latest` always points to the newest stable.
- `CHANGELOG.md` needs a section for every tag, pre-releases included, as today.

### Feeds

- **Stable feed:** `https://github.com/<repo>/releases/latest/download/update.json` (and
  `.sig`). Published as assets of each stable release.
- **Canary feed:** `https://github.com/<repo>/releases/download/canary/update.json` (and
  `.sig`): assets of one rolling GitHub release with the tag `canary`, marked pre-release, never
  latest. Every release, stable or pre-release, replaces these two assets **only if its version
  is newer than the canary feed's current version** (so a later `0.1.1` stable does not pull
  canary back from `0.2.0-rc1`). The feed's artifact URLs point to the versioned release's
  assets, not to the rolling release.
- The `canary` tag does not match the release trigger patterns, so moving it never starts a
  release. `release-check` and the tag patterns refuse it as a version.
- Both feeds keep the current manifest format (`docs/updater-manifest.md`); only the `version`
  grammar grows.

### Signing

- Two ed25519 keys are trusted by every build: the **CI key** (new, generated with
  `cargo xtask updater-keygen`, stored as the GitHub secret `UPDATER_SIGNING_KEY`, base64 of the
  32-byte seed) and the **recovery key** (the existing `.private/updater-release.key`). A
  manifest is accepted when its signature verifies with either key.
- The development key stays for local test feeds and stays refused by `release-check`.
- The owner keeps a copy of both private keys outside this machine (for example in a password
  manager). Recovering from a lost CI key: sign one manifest with the recovery key for a build
  that trusts a new CI key, then replace the secret. Rotation needs no new manifest field: a
  build signed by a still-trusted key carries the new trusted set.
- The job that holds `UPDATER_SIGNING_KEY` runs no cargo and no project code: it signs
  `update.json` with `openssl pkeyutl -sign -rawin` (raw 64-byte signature, the format the
  updater reads from `<url>.sig`), then checks the signature with `openssl pkeyutl -verify`
  before upload. The unprivileged `update-manifest` job keeps generating `update.json`.
- minisign on `SHA256SUMS` is dropped (owner decision): the step, the `MINISIGN_*` secrets and
  their docs go. GitHub build attestations cover the release files; `SHA256SUMS` stays.
- The CI key is generated on the owner's machine with `cargo xtask updater-keygen --name ci`
  (a new key name beside `dev` and `release`) into `.private/updater-ci.key`; only its public
  half enters the code. The builder writes step-by-step instructions for the owner: back up both
  private keys off the machine, and set the secret with `gh secret set UPDATER_SIGNING_KEY`
  from the base64 of the seed. The secret must exist before the first tag.

### Updater settings and UI

- `[module_settings.updater]` gets `channel = "stable" | "canary"`, default `stable`. Unknown
  values read as `stable`.
- The feed URL comes from the channel. The existing `url` key stays as an override for tests
  and mirrors, used only when set; the settings page no longer shows it.
- Settings > Application shows a "Update channel" choice (Stable, Canary) with Tabby-style
  wording and an Italian translation.
- Switching to stable while running a newer pre-release keeps the installed version until a
  stable release is newer; the page says so.
- The updater module turns on by default (owner decision) with "Automatic Updates" (daily
  check at start) on; the module comment that kept it off "until the public feed exists" goes.
- A feed that does not exist yet (HTTP 404 on `update.json`) reads as "no update", without an
  error, so a channel with no release yet stays quiet (my call).
- A build whose own version is a pre-release, with no channel saved, uses `canary`, so people
  testing an rc keep getting the next rc (my call). Every other build defaults to `stable`.

### Install script

- `install.sh --canary` installs the newest canary release: the rolling `canary` release also
  carries that version's stable-name archives (`duskterm-<asset>.tar.gz`) and its `SHA256SUMS`,
  replaced together with the canary feed. Without `--canary` it uses `releases/latest`, as now.

### First release

- `0.1.0` on the stable channel (owner decision). The version and changelog already say
  `0.1.0`; the changelog wording "first release candidate" changes to a first public preview
  released as stable.

## Constraints

- CLAUDE.md: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries,
  no telemetry, no product dependency over 1 MB.
- The publish job's exact-file-list checks stay, extended to `update.json.sig`.
- No new dependency in the updater client: ed25519 verification is already there.

## Left to the builder

- Exact UI layout of the channel row, following the existing settings rows.
- How the publish job reads the current canary feed version (download the asset; a missing
  rolling release means "no canary yet").
- Test structure, as long as the version order and the "never backwards" rule are covered.
