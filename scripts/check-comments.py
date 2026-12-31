#!/usr/bin/env python3
"""Fails if a file lacks a header, or a function outside of tests a comment."""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FUNCTION = re.compile(
    r'\s*(pub(\([^)]*\))? )?((const|async|unsafe|extern "[^"]*") )*fn (?P<name>\w+)'
)
TEST = re.compile(r"\s*#\[cfg\((all\()?test\b")
TEST_MODULE = re.compile(r"\s*(pub(\([^)]*\))? )?mod \w+ \{")
BETWEEN = re.compile(r"\s*(#\[|\)\]|//(?!/))")


def missing(path: str) -> list[str]:
    """What lacks a comment in the file at `path`."""
    lines = (ROOT / path).read_text().splitlines()
    found = []
    if not any(line.startswith("//!") for line in lines[:5]):
        found.append(f"{path}:1: the file has no header")
    if Path(path).name.startswith("test_"):
        return found
    end_of_tests = None
    for index, line in enumerate(lines):
        # The names of tests say what they're about.
        if end_of_tests is not None:
            if line == end_of_tests:
                end_of_tests = None
            continue
        after = lines[index + 1] if index + 1 < len(lines) else ""
        if TEST.match(line) and TEST_MODULE.match(after):
            end_of_tests = line[: line.index("#")] + "}"
            continue
        function = FUNCTION.match(line)
        if not function:
            continue
        above = index - 1
        while above >= 0 and BETWEEN.match(lines[above]):
            above -= 1
        if not lines[above].strip().startswith("///"):
            found.append(f"{path}:{index + 1}: `{function['name']}` has no comment")
    return found


files = subprocess.check_output(["git", "ls-files", "*.rs"], cwd=ROOT, text=True)
problems = [problem for path in files.splitlines() for problem in missing(path)]
print("\n".join(problems) or "Every file and function has a comment.")
sys.exit(bool(problems))
