"""Writes THIRD-PARTY-NOTICES.txt: the licences of the libraries that are in rustytree.exe, with the texts from their own packages.
Run it when Cargo.lock has changed: python notices.py"""
import collections, json, os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
TARGETS = "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"
NAMES = re.compile(r"(licen[sc]e|copying|notice|unlicense|copyright)", re.I)


def cargo(*a):
    return subprocess.run(["cargo", *a], cwd=HERE, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def texts(folder):
    out = []
    for n in sorted(os.listdir(folder)):
        p = os.path.join(folder, n)
        if NAMES.match(n) and os.path.isdir(p):
            out += texts(p)
        elif NAMES.match(n) and os.path.isfile(p) and not n.endswith((".rs", ".py", ".html", ".hbs", ".toml")):
            # (a link in git is a small file with a path in it on Windows)
            t = open(p, encoding="utf-8", errors="replace").read()
            if "\n" not in t.strip() and len(t) < 200 and os.path.isfile(os.path.join(folder, t.strip())):
                t = open(os.path.join(folder, t.strip()), encoding="utf-8", errors="replace").read()
            out.append("\n".join(l.rstrip() for l in t.replace("\r\n", "\n").strip("\ufeff\n ").split("\n")))
    return out


used, packages = set(), {}
for t in TARGETS:
    m = json.loads(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", t))
    packages.update((p["id"], p) for p in m["packages"])
    nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
    todo = [p["id"] for p in m["packages"] if p["name"] == "rustytree"]
    while todo:
        i = todo.pop()
        # (what only builds the program, or is run by the compiler, is not in it)
        if i in used or any("proc-macro" in x["kind"] for x in packages[i]["targets"]):
            continue
        used.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

# what these packages say of themselves, for the ones that come without a text
MIT = """Copyright (c) %s

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

by_text, lines, none = collections.OrderedDict(), [], []
for p in sorted((packages[i] for i in used if not packages[i]["name"].startswith("rustytree")), key=lambda p: (p["name"], p["version"])):
    name, folder = f"{p['name']} {p['version']}", os.path.dirname(p["manifest_path"])
    found = texts(folder)
    # a package out of a larger repository: its licence lies further up, in the checkout
    up = folder
    while not found and "checkouts" in up and os.path.basename(os.path.dirname(os.path.dirname(up))) != "checkouts":
        up = os.path.dirname(up)
        found = texts(up)
    if p["name"] == "rf-ui":
        found += [open(os.path.join(folder, "assets/icons/LICENSE-LUCIDE"), encoding="utf-8").read().strip()]
    where = p["repository"] or (p["source"] or "").removeprefix("git+").split("?")[0] or "https://crates.io/crates/" + p["name"]
    lines.append(f"{name}: {p['license'] or 'see its text'}, {where}")
    if not found:
        if "MIT" not in (p["license"] or ""):
            sys.exit(f"{name} has no licence text and is not MIT: look at it by hand")
        none.append(name)
        found = [MIT % (", ".join(p["authors"]) or f"the authors of {p['name']}")]
    for t in dict.fromkeys(found):
        by_text.setdefault(t, []).append(name)

out = ["Third-party notices for RustyTree", "", "rustytree.exe has these libraries in it. Where a library may be used under one of several licences, MIT is",
       "taken where it is offered. The texts follow; a text that several libraries share stands once.", "",
       "The Rust standard library, https://github.com/rust-lang/rust: MIT OR Apache-2.0, Copyright (c) The Rust Project Contributors", *lines]
if none:
    out += ["", "These come without a licence text in their package. They name MIT, so its usual text stands below, with the authors they name:", ", ".join(none) + "."]
for t, who in by_text.items():
    out += ["", "=" * 100, ", ".join(who), "=" * 100, "", t]
with open(os.path.join(HERE, "THIRD-PARTY-NOTICES.txt"), "w", encoding="utf-8", newline="\n") as f:
    f.write("\n".join(out) + "\n")
print(len(lines), "libraries,", len(by_text), "texts; without a text:", ", ".join(none) or "none", file=sys.stderr)
