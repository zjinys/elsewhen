#!/usr/bin/env python3
"""Validate package versions, optionally against a tag and a committed tree."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent


def check(read, tag=None):
    cargo = tomllib.loads(read("Cargo.toml"))["package"]["version"]
    lock = next(p["version"] for p in tomllib.loads(read("Cargo.lock"))["package"]
                if p["name"] == "elsewhen")
    pubspec = re.search(r"^version: (\d+\.\d+\.\d+)\+([1-9]\d*)$",
                        read("ui/pubspec.yaml"), re.MULTILINE)
    pkgbuild = re.search(r"^pkgver=(\d+\.\d+\.\d+)$",
                        read("packaging/linux/PKGBUILD"), re.MULTILINE)
    if not pubspec or not pkgbuild:
        raise ValueError("pubspec must have a version and positive build number; PKGBUILD must have pkgver")
    versions = {"Cargo.toml": cargo, "Cargo.lock": lock,
                "ui/pubspec.yaml": pubspec[1], "PKGBUILD": pkgbuild[1]}
    if tag is not None:
        if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
            raise ValueError(f"Invalid release tag: {tag}")
        versions["tag"] = tag[1:]
    if len(set(versions.values())) != 1:
        raise ValueError("Release versions differ: " + ", ".join(f"{k}={v}" for k, v in versions.items()))
    return cargo


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag")
    parser.add_argument("--ref", help="Read committed files rather than the working tree")
    args = parser.parse_args()
    tag = args.tag
    if tag is None and os.environ.get("GITHUB_REF_TYPE") == "tag":
        tag = os.environ["GITHUB_REF_NAME"]

    def read(path):
        if args.ref:
            return subprocess.check_output(
                ["git", "show", f"{args.ref}:{path}"], cwd=ROOT, text=True, encoding="utf-8")
        return (ROOT / path).read_text(encoding="utf-8")

    try:
        print(f"Release versions aligned: {check(read, tag)}")
    except (ValueError, KeyError, StopIteration, OSError, subprocess.CalledProcessError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
