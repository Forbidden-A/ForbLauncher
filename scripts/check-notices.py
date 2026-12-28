#!/usr/bin/env python3
"""Fails if THIRD_PARTY_NOTICES.txt lacks a crate that's in Forb, or has one that isn't."""

import re
import subprocess
import sys
from pathlib import Path

SYSTEMS = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
]
# Programs under these can be passed on without a notice.
FREE = {"0BSD", "BSL-1.0", "CC0-1.0", "MIT-0", "Unlicense", "Zlib"}
ROOT = Path(__file__).resolve().parent.parent


def crates(system: str) -> dict[str, str]:
    """The licenses of all crates that end up in Forb, without what only runs at build time."""
    command = ["cargo", "tree", "--locked", "-p", "forb-gpui", "--target", system]
    command += ["--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}|{l}"]
    # CI asks for colours everywhere, which would end up in the names of licenses.
    command += ["--color", "never"]
    lines = subprocess.check_output(command, cwd=ROOT, text=True).splitlines()
    found = {}
    for line in lines:
        # "serde v1.0.0|MIT OR Apache-2.0 (*)".
        name, _, license = line.partition("|")
        name, version = name.split()[:2]
        if not name.startswith("forb-"):
            found[f"{name} {version.removeprefix('v')}"] = license.removesuffix(" (*)")
    return found


def needs_notice(license: str) -> bool:
    if " AND " in license:
        return True
    return not FREE & set(re.split(r" OR |/", license))


def main() -> None:
    everything = {}
    for system in SYSTEMS:
        everything |= crates(system)
    text = (ROOT / "THIRD_PARTY_NOTICES.txt").read_text()
    # A name can be at the end of a line and its version on the next one.
    words = re.sub(r"\s+", " ", text)
    named = set(re.findall(r"(?<![\w-])([a-z][\w-]* \d+\.\d+\.\d+[\w.+-]*)", words))
    missing = sorted(it for it, name in everything.items() if needs_notice(name) and it not in named)
    locked = (ROOT / "Cargo.lock").read_text()
    locked = {" ".join(it) for it in re.findall(r'name = "(.*)"\nversion = "(.*)"', locked)}
    gone = sorted(named - locked)
    for name in missing:
        print(f"missing: {name} ({everything[name]})")
    for name in gone:
        print(f"not in Forb anymore: {name}")
    if missing or gone:
        sys.exit("THIRD_PARTY_NOTICES.txt doesn't fit to Cargo.lock")


main()
