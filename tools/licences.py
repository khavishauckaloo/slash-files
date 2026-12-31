#!/usr/bin/env python3
"""Write data/third-party.txt: the licence of every Rust library in the program."""
import collections
import json
import pathlib
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform=x86_64-unknown-linux-gnu"], cwd=root))
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Only what is linked in, not build tools or macros.
todo, used = [meta["resolve"]["root"]], set()
while todo:
    at = todo.pop()
    if at in used:
        continue
    used.add(at)
    for dep in nodes[at]["deps"]:
        kinds = {k["kind"] for k in dep["dep_kinds"]}
        macro = any("proc-macro" in t["kind"] for t in packages[dep["pkg"]]["targets"])
        if None in kinds and not macro:
            todo.append(dep["pkg"])
used.discard(meta["resolve"]["root"])

texts = collections.defaultdict(list)
missing = []
for p in sorted((packages[i] for i in used), key=lambda p: p["name"]):
    folder = pathlib.Path(p["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.is_file()
             and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"))]
    # Where there is a choice, the short permissive one is enough.
    mit = [f for f in files if "MIT" in f.name.upper()]
    files = mit or files
    name = f'{p["name"]} {p["version"]}'
    if not files:
        missing.append(f'{name}: {p["license"]}, {p["repository"]}')
    for f in files:
        texts[f.read_text(errors="replace").strip()].append(name)

line = "\n\n" + "-" * 72 + "\n"
out = "The program includes these Rust libraries, under the licences below."
for text, names in sorted(texts.items(), key=lambda t: t[1]):
    out += line + ", ".join(sorted(set(names))) + "\n\n" + text
if missing:
    out += line + "These come without a licence file and name their licence instead:\n\n" + "\n".join(missing)
(root / "data/third-party.txt").write_text(out + "\n")
print(len(used), "libraries,", len(missing), "without a licence file")
