"""Release-job checks for the update feeds, in the jobs that run no cargo.

    feeds.py verify-manifest --manifest F --dir D --version V --base-url U
        Exit 1 unless the update manifest F lists exactly the update files of D, each with the
        URL U/<name> and the SHA-256 and size of that file, for version V. The signing job runs
        this before it signs: the manifest comes from a job that builds project code.

    feeds.py newer --candidate V --current W [--or-equal]
        Exit 0 when V is newer than W (an empty W means no feed yet), or equal with --or-equal
        (a rerun repairs a half-moved feed), else 1. Exit 2 when a version cannot be read: the
        workflow fails instead of reading it as "not newer". The canary feed only moves forward.

The version grammar and order are the updater's (crates/modules/updater/src/manifest.rs);
the update files are xtask's UPDATE_ASSETS and the updater's EXTRA_FILES.
"""

import argparse
import hashlib
import json
import pathlib
import re
import sys

# (matrix asset, binary, ConPTY bundle beside it), as xtask/src/updater.rs UPDATE_ASSETS.
UPDATE_ASSETS = [
    ("linux-x86_64", "duskterm", False),
    ("windows-x86_64", "duskterm.exe", True),
    ("windows-arm64", "duskterm.exe", True),
]
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"]
EXTRA_FILES = ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]

_NUMBER = r"(0|[1-9][0-9]*)"
_VERSION = re.compile(rf"^{_NUMBER}\.{_NUMBER}\.{_NUMBER}(?:-(a|b|rc)([1-9][0-9]*))?$")
_KINDS = {"a": 0, "b": 1, "rc": 2}


class ManifestError(Exception):
    """The manifest does not describe exactly the release's update files."""


def version_key(text):
    """A sort key: pre-releases before their final version, -a < -b < -rc, then by N."""
    match = _VERSION.match(text)
    if not match:
        raise ValueError(f"not a release version: {text!r}")
    major, minor, patch, kind, n = match.groups()
    release = (int(major), int(minor), int(patch))
    if kind is None:
        return release + (1, 0, 0)
    return release + (0, _KINDS[kind], int(n))


def newer(candidate, current, or_equal=False):
    """Whether `candidate` is newer than `current` (or equal, with `or_equal`); an empty
    `current` means no feed yet."""
    if not current:
        return True
    if or_equal:
        return version_key(candidate) >= version_key(current)
    return version_key(candidate) > version_key(current)


def _expect(entry, directory, name, base_url):
    data = (directory / name).read_bytes()
    want = {"url": f"{base_url.rstrip('/')}/{name}", "sha256": hashlib.sha256(data).hexdigest(),
            "size": len(data)}
    got = {key: entry.get(key) for key in want}
    if got != want:
        raise ManifestError(f"{name}: manifest says {got}, the file is {want}")


def verify_manifest(manifest_bytes, directory, version, base_url):
    """Raises ManifestError unless the manifest matches the files in `directory` exactly."""
    directory = pathlib.Path(directory)
    try:
        manifest = json.loads(manifest_bytes)
    except ValueError as error:
        raise ManifestError(f"not JSON: {error}") from error
    if manifest.get("version") != version:
        raise ManifestError(f"version {manifest.get('version')!r} is not {version!r}")
    targets = manifest.get("targets")
    if not isinstance(targets, dict) or sorted(targets) != sorted(TARGETS):
        raise ManifestError(f"targets {sorted(targets or {})} are not {sorted(TARGETS)}")
    for (asset, binary, bundle), target in zip(UPDATE_ASSETS, TARGETS):
        entry = targets[target]
        _expect(entry, directory, f"duskterm-update-{asset}-{binary}", base_url)
        files = entry.get("files", [])
        names = [item.get("name") for item in files]
        if names != (EXTRA_FILES if bundle else []):
            raise ManifestError(f"{target}: files {names} are not the expected ones")
        for item in files:
            _expect(item, directory, f"duskterm-update-{asset}-{item['name']}", base_url)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    verify = sub.add_parser("verify-manifest")
    verify.add_argument("--manifest", required=True)
    verify.add_argument("--dir", required=True)
    verify.add_argument("--version", required=True)
    verify.add_argument("--base-url", required=True)
    compare = sub.add_parser("newer")
    compare.add_argument("--candidate", required=True)
    compare.add_argument("--current", default="")
    compare.add_argument("--or-equal", action="store_true")
    args = parser.parse_args(argv)
    if args.command == "verify-manifest":
        try:
            verify_manifest(pathlib.Path(args.manifest).read_bytes(), args.dir, args.version,
                            args.base_url)
        except (ManifestError, OSError) as error:
            print(f"update manifest refused: {error}", file=sys.stderr)
            return 1
        print("update manifest matches the release files")
        return 0
    try:
        return 0 if newer(args.candidate, args.current, args.or_equal) else 1
    except ValueError as error:
        print(f"cannot compare versions: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
