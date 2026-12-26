#!/usr/bin/env python3
"""Prints the licenses of the Rust libraries inside the laptop app, from their own sources."""

import json
import re
import subprocess
import sys
from pathlib import Path

HUB = Path(__file__).resolve().parent.parent / "hub"
LICENSE = re.compile(r"(un)?licen[sc]e|copying|copyright|notice", re.IGNORECASE)
CODE = {".rs", ".py", ".go", ".c", ".h"}


def cargo(*arguments):
    return subprocess.run(["cargo", *arguments], cwd=HUB, check=True, stdout=subprocess.PIPE, text=True).stdout


# Without what only the build or the tests use.
tree = cargo("tree", "--locked", "--edges", "normal", "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
# Our own package has no source.
packages = [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used]

texts = {}
for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
    name = f"{package['name']} {package['version']}"
    # Some libraries contain others, with a license deeper inside.
    files = [
        path
        for path in sorted(Path(package["manifest_path"]).parent.rglob("*"))
        if LICENSE.match(path.name) and path.suffix not in CODE and path.is_file()
    ]
    if not files:
        sys.exit(f"{name} ({package['license']}) has no license file. Add its license by hand.")
    for path in files:
        text = path.read_text(encoding="utf-8", errors="replace").strip("\n")
        # The same license often differs only in its line breaks.
        names, _ = texts.setdefault(" ".join(text.split()), ([], text))
        if name not in names:
            names.append(name)

print("Licenses of the Rust libraries inside OxiDeck for Linux\n")
for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
    print(f"{package['name']} {package['version']}: {package['license']}")
for names, text in texts.values():
    print(f"\n{'=' * 78}\n{', '.join(names)}\n{'=' * 78}\n\n{text}")
