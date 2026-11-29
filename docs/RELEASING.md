# Releasing DuskTerm

Steps for the owner. Commands run from the repository root on the owner's machine.

## Once: keys and the GitHub secret

Two signing keys exist in `.private/` (git-ignored, mode 0600):

- `.private/updater-ci.key`: the CI key. The release workflow signs every update feed with it.
- `.private/updater-release.key`: the recovery key. It stays offline and is used only if the CI
  key is lost or must be replaced.

1. **Back up both files off this machine**, for example as attachments in a password manager or
   on an encrypted USB key kept apart from this computer. Losing both means every installed
   DuskTerm can never update again.
2. **Put the CI key in the GitHub secrets.** The secret is the base64 of the 32-byte file:

   ```sh
   base64 -w0 .private/updater-ci.key | gh secret set UPDATER_SIGNING_KEY
   ```

   The command reads the value from the pipe, so the key never appears on screen or in the
   shell history.
3. **Check it is there:**

   ```sh
   gh secret list
   ```

   `UPDATER_SIGNING_KEY` must be listed. The release workflow fails with "the
   UPDATER_SIGNING_KEY secret is required" without it, and with "UPDATER_SIGNING_KEY is not the
   key whose public half the app trusts" if a different key was pasted.

No other secret is needed: minisign is no longer used.

## One tag at a time

Releases run one at a time, so two tags never race on the canary feed. GitHub keeps only one
waiting run: with three tags pushed close together, the middle one is cancelled and never
released. Push a tag, wait for its release run to start, then push the next.

## A stable release (`X.Y.Z`, from `main`)

1. On `develop`: set `version` in `Cargo.toml` (`[workspace.package]`) to `X.Y.Z`, run
   `cargo update -w`, and add a `## X.Y.Z` section to `CHANGELOG.md`. Commit and push
   `develop`, and wait for CI to be green.
2. Merge `develop` into `main` and push `main`:

   ```sh
   git checkout main && git merge --ff-only develop && git push origin main
   ```

3. Wait for CI on `main` to be green, then tag that commit and push the tag:

   ```sh
   git tag X.Y.Z && git push origin X.Y.Z
   ```

The workflow checks the tag (format, on `main`, same version as `Cargo.toml`, green CI),
builds, signs the feed, publishes the release as **latest**, and moves the canary feed forward
when it is newer.

## A pre-release (`X.Y.Z-aN`, `X.Y.Z-bN`, `X.Y.Z-rcN`, from `develop`)

1. On `develop`: set `version` to the pre-release, for example `0.2.0-rc1`, run
   `cargo update -w`, add a `## 0.2.0-rc1` section to `CHANGELOG.md`, commit, push, wait for
   green CI.
2. Tag the `develop` commit and push the tag:

   ```sh
   git tag 0.2.0-rc1 && git push origin 0.2.0-rc1
   ```

The release is a GitHub **pre-release**: the stable channel and the README links never see it.
The canary channel gets it.

## If the CI key is lost or leaked

Installed builds trust the old CI key and the recovery key. The way out is one release whose
feed the recovery key signs, and which trusts a new CI key.

1. Generate a new CI key: move the old `.private/updater-ci.key` aside, then
   `cargo xtask updater-keygen --name ci`. Put the printed public key in `CI_PUBLIC_KEY`
   (`crates/modules/updater/src/manifest.rs`) and, as 64 hex characters, in
   `packaging/release/ci-public-key.hex`. Commit.
2. Replace the secret with the new key (step 2 of "Once"), and back the new key up.
3. Release as usual. The workflow signs the feed with the new key, which installed builds do
   not trust yet.
4. Sign that release's `update.json` with the recovery key and replace the signature, on the
   release and, when the canary feed moved to it, on `canary` too:

   ```sh
   V=X.Y.Z; mkdir -p "target/recover-$V" && cd "target/recover-$V"
   gh release download "$V" -p update.json
   cargo xtask updater-sign --key release update.json
   gh release upload "$V" update.json.sig --clobber
   gh release upload canary update.json update.json.sig --clobber   # only if canary is on $V
   ```

From the next release on, the new CI key signs feeds the updated builds trust.

If the recovery key is lost instead, generate a new one the same way (`--name release`, update
`RELEASE_PUBLIC_KEY`) and ship it in a normal release: the CI key still signs it.
