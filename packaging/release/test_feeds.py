"""Tests for feeds.py: run with `python3 -m unittest discover -s packaging/release`."""

import hashlib
import json
import pathlib
import tempfile
import unittest

import feeds

BASE = "https://github.com/o/r/releases/download/0.2.0"


class Versions(unittest.TestCase):
    def test_version_order(self):
        order = ["1.2.3-a1", "1.2.3-a2", "1.2.3-b1", "1.2.3-rc2", "1.2.3-rc10", "1.2.3",
                 "1.2.4-a1"]
        for low, high in zip(order, order[1:]):
            self.assertLess(feeds.version_key(low), feeds.version_key(high), (low, high))

    def test_invalid_versions_are_refused(self):
        for bad in ["v1.2.3", "1.2.3-rc", "1.2.3-rc0", "1.2.3-rc.1", "01.2.3", "canary", ""]:
            with self.assertRaises(ValueError, msg=bad):
                feeds.version_key(bad)

    def test_same_version_can_be_repaired(self):
        self.assertTrue(feeds.newer("0.2.0-rc1", "0.2.0-rc1", or_equal=True))
        self.assertFalse(feeds.newer("0.1.1", "0.2.0-rc1", or_equal=True))

    def test_garbage_version_is_an_error_not_older(self):
        self.assertEqual(feeds.main(["newer", "--candidate", "0.2.0", "--current", "junk"]), 2)
        self.assertEqual(feeds.main(["newer", "--candidate", "0.2.0", "--current", "0.1.0"]), 0)
        self.assertEqual(feeds.main(["newer", "--candidate", "0.1.0", "--current", "0.2.0"]), 1)

    def test_canary_never_moves_back(self):
        self.assertFalse(feeds.newer("0.1.1", "0.2.0-rc1"))
        self.assertTrue(feeds.newer("0.2.0", "0.2.0-rc1"))
        self.assertTrue(feeds.newer("0.2.0-rc1", ""))
        self.assertFalse(feeds.newer("0.2.0-rc1", "0.2.0-rc1"))


def release_dir(tmp):
    """Every update file of a release, with distinct contents."""
    d = pathlib.Path(tmp)
    names = []
    for asset, binary, bundle in feeds.UPDATE_ASSETS:
        names.append(f"duskterm-update-{asset}-{binary}")
        if bundle:
            names += [f"duskterm-update-{asset}-{f}" for f in feeds.EXTRA_FILES]
    for name in names:
        (d / name).write_bytes(name.encode() * 3)
    return d


def entry(d, name):
    data = (d / name).read_bytes()
    return {"url": f"{BASE}/{name}", "sha256": hashlib.sha256(data).hexdigest(),
            "size": len(data)}


def good_manifest(d):
    targets = {}
    for (asset, binary, bundle), target in zip(feeds.UPDATE_ASSETS, feeds.TARGETS):
        item = entry(d, f"duskterm-update-{asset}-{binary}")
        if bundle:
            item["files"] = [dict(name=f, **entry(d, f"duskterm-update-{asset}-{f}"))
                             for f in feeds.EXTRA_FILES]
        targets[target] = item
    return {"version": "0.2.0", "targets": targets}


class Manifest(unittest.TestCase):
    def check(self, manifest, d):
        return feeds.verify_manifest(json.dumps(manifest).encode(), d, "0.2.0", BASE)

    def test_good_manifest_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = release_dir(tmp)
            self.check(good_manifest(d), d)

    def test_manifest_with_wrong_hash_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = release_dir(tmp)
            m = good_manifest(d)
            m["targets"]["x86_64-unknown-linux-gnu"]["sha256"] = "0" * 64
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)
            m = good_manifest(d)
            m["targets"]["x86_64-pc-windows-msvc"]["files"][0]["size"] += 1
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)

    def test_manifest_with_foreign_url_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = release_dir(tmp)
            m = good_manifest(d)
            m["targets"]["x86_64-unknown-linux-gnu"]["url"] = "https://evil.invalid/duskterm"
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)

    def test_manifest_with_missing_file_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = release_dir(tmp)
            m = good_manifest(d)
            del m["targets"]["aarch64-pc-windows-msvc"]
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)
            m = good_manifest(d)
            m["targets"]["x86_64-pc-windows-msvc"]["files"].pop()
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)

    def test_manifest_with_other_version_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = release_dir(tmp)
            m = good_manifest(d)
            m["version"] = "0.3.0"
            with self.assertRaises(feeds.ManifestError):
                self.check(m, d)


if __name__ == "__main__":
    unittest.main()
