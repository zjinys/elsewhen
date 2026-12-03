import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location(
    "release_version", Path(__file__).with_name("check-release-version.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


class ReleaseVersionTest(unittest.TestCase):
    def setUp(self):
        self.files = {
            "Cargo.toml": '[package]\nversion = "0.9.0"\n',
            "Cargo.lock": '[[package]]\nname = "elsewhen"\nversion = "0.9.0"\n',
            "ui/pubspec.yaml": 'version: 0.9.0+90\n',
            "packaging/linux/PKGBUILD": 'pkgver=0.9.0\n',
        }

    def test_matching_packages_and_tag(self):
        self.assertEqual(checker.check(self.files.__getitem__, "v0.9.0"), "0.9.0")

    def test_branch_build_checks_packages_without_a_tag(self):
        self.assertEqual(checker.check(self.files.__getitem__), "0.9.0")

    def test_each_stale_package_blocks_release(self):
        for path in self.files:
            with self.subTest(path=path):
                files = self.files | {path: self.files[path].replace("0.9.0", "0.8.5")}
                with self.assertRaisesRegex(ValueError, "versions differ"):
                    checker.check(files.__getitem__, "v0.9.0")

    def test_wrong_or_malformed_tag_is_rejected(self):
        for tag in ("v0.8.5", "main", "v0.9.0garbage"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                checker.check(self.files.__getitem__, tag)

    def test_missing_or_zero_android_build_number_is_rejected(self):
        for version in ("0.9.0", "0.9.0+0"):
            self.files["ui/pubspec.yaml"] = f"version: {version}\n"
            with self.assertRaises(ValueError):
                checker.check(self.files.__getitem__, "v0.9.0")


if __name__ == "__main__":
    unittest.main()
