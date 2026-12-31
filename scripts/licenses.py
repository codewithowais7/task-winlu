#!/usr/bin/env python3
"""Collects the licence of every library in the app into packaging/third-party-licenses.txt.

Run it after every change of Cargo.lock. With --check it writes nothing and fails when the file
is out of date. It stops when a library has a licence it does not know or no text of its licence.
"""

import json
import re
import subprocess
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "packaging/third-party-licenses.txt"
# The texts of those who do not ship them, by repository.
OWN = ROOT / "packaging/licenses"
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
WIDTH = 100

# A few words that only the full text of a licence has. Where one text contains another, such as
# ISC the one of 0BSD, the longer one comes first.
MARKS = [
    ("CC0-1.0", "cc0 1 0 universal"),
    ("MPL-2.0", "mozilla public license version 2 0"),
    ("LGPL-2.1", "gnu lesser general public license version 2 1 february 1999"),
    ("GPL-2.0-only", "gnu general public license version 2 june 1991"),
    ("OFL-1.1", "sil open font license version 1 1"),
    ("Ubuntu-font-1.0", "ubuntu font licence version 1 0"),
    ("Unicode-3.0", "unicode license v3 copyright and permission notice"),
    ("Apache-2.0 WITH LLVM-exception", "llvm exceptions to the apache 2 0 license"),
    ("Apache-2.0", "terms and conditions for use reproduction and distribution"),
    ("BSL-1.0", "boost software license version 1 0"),
    ("Unlicense", "this is free and unencumbered software released into the public domain"),
    ("BSD-3-Clause", "may be used to endorse or promote products derived from this software"),
    ("BSD-2-Clause", "redistribution and use in source and binary forms"),
    ("Zlib", "must not be misrepresented you must not claim that you wrote the original software"),
    ("ISC", "with or without fee is hereby granted provided that"),
    ("0BSD", "with or without fee is hereby granted"),
    ("MIT", "to any person obtaining a copy of this software and associated documentation files"),
]
# Which one the app takes where a library offers several.
PREFERRED = ["MIT", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "BSL-1.0", "Apache-2.0"]
CONTAINS = {
    "Apache-2.0 WITH LLVM-exception": "Apache-2.0",
    "BSD-3-Clause": "BSD-2-Clause",
    "ISC": "0BSD",
}

ALL = re.compile("")
NAMES = re.compile(r"(?i)licen[cs]e|copying|copyright|notice|^fonts/.*\.txt$")
OTHER_FILES = re.compile(r"(?i)\.(rs|py|sh|toml|json|xml|ya?ml|html|svg|png|ttf|in|cmake)$|^(tests?|benches|examples|assets)/")


def words(text):
    """The text without line breaks and signs, to compare it with others."""
    return " ".join(re.findall(r"\w+", text.lower()))


def kinds(text):
    """The licences whose full text is in `text`."""
    plain = words(text)
    found = [name for name, mark in MARKS if mark in plain]
    return [name for name in found if name not in [CONTAINS.get(x) for x in found]]


def files(folder, name=NAMES):
    """Every file of `folder` that is about licences: its name, what it contains, and its text."""
    for path in sorted(folder.rglob("*")):
        shown = path.relative_to(folder).as_posix()
        if path.is_file() and name.search(shown) and not OTHER_FILES.search(shown):
            text = path.read_text(encoding="utf-8").replace("\r\n", "\n").strip("\n")
            yield shown, kinds(text), text


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def libraries():
    """What becomes part of the app on any system, but not what only helps to build it."""
    used = set()
    for target in TARGETS:
        tree = cargo("tree", "--locked", "--edges=normal", "--prefix=none", "--format={p}", f"--target={target}")
        used |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(cargo("metadata", "--locked", "--format-version=1"))["packages"]
    return [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used]


def choices(expression):
    """`(A OR B) AND C` as [[A, B], [C]]."""
    expression = re.sub(r" ?/ ?", " OR ", expression)
    if " AND " in expression and " OR " in expression and not re.fullmatch(r"\([^()]+\)( AND [^()]+)+", expression):
        raise ValueError(f"cannot read the licence {expression}")
    return [part.strip("()").split(" OR ") for part in expression.split(" AND ")]


def texts(package):
    """The files of this library that belong to the licence it is used under."""
    repository = (package["repository"] or "").removesuffix(".git").split("/")[4:5]
    found = list(files(Path(package["manifest_path"]).parent))
    if repository and (OWN / repository[0]).is_dir():
        found += files(OWN / repository[0], ALL)

    have = {x for _, kinds, _ in found for x in kinds}
    unused = {"CC0-1.0"}  # It gives everything away and asks for nothing.
    for offered in choices(package["license"]):
        taken = next((x for x in PREFERRED + offered if x in offered and x in have), None)
        if not taken:
            raise ValueError(f"ships no text of {' or '.join(offered)}. Add it to {OWN.relative_to(ROOT)}/{''.join(repository)}")
        unused |= set(offered) - {taken}
    # What a library took from others stays, whatever the licence of the library itself.
    return [f for f in found if re.search("(?i)third.?party", f[0]) or not f[1] or set(f[1]) - unused]


def wrap(text):
    for line in text.expandtabs(4).splitlines():
        indent = line[: len(line) - len(line.lstrip())]
        yield from textwrap.wrap(line, WIDTH, subsequent_indent=indent, break_on_hyphens=False) or [""]


def main():
    groups = {}
    faults = []

    def add(who, found):
        if not found:
            faults.append(f"{who}: no licence found")
        for name, kinds, text in found:
            group = groups.setdefault(words(text), (", ".join(kinds) or name, text, []))
            if who not in group[2]:
                group[2].append(who)

    for package in sorted(libraries(), key=lambda p: (p["name"].lower(), p["version"])):
        who = f"{package['name']} {package['version']}"
        try:
            add(who, texts(package))
        except ValueError as e:
            faults.append(f"{who}: {e}")
    add("the Rust standard library", list(files(OWN / "rust", ALL)))
    add("the typeface Inter", list(files(ROOT / "packaging/fonts", ALL)))
    if faults:
        sys.exit("\n".join(faults))

    out = [
        "Task Winlu is built from the work of many people. These are the licences of what is part of it.",
        "",
        "The source code of a library is at https://crates.io/crates/NAME/VERSION, the one of Rust at",
        "https://github.com/rust-lang/rust, and the one of Inter at https://github.com/rsms/inter.",
    ]
    for name, text, who in groups.values():
        out += ["", "=" * 80, *textwrap.wrap(", ".join(who), WIDTH, break_on_hyphens=False), name, "=" * 80, "", *wrap(text)]
    new = "\n".join(line.rstrip() for line in out) + "\n"

    if "--check" not in sys.argv:
        OUT.write_text(new, encoding="utf-8", newline="\n")
        print(f"{OUT.relative_to(ROOT)}: {len(groups)} texts, {len(new.encode()) // 1024} KB")
    elif not OUT.exists() or OUT.read_text(encoding="utf-8") != new:
        sys.exit(f"{OUT.relative_to(ROOT)} is out of date. Run scripts/licenses.py and commit what it writes.")


if __name__ == "__main__":
    main()
