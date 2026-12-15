"""Compare declaration keys in trusted XML trees with the installed ROS frontend.

No includes are followed and no actions are visited. ROS frontend plugins run
while constructing launch descriptions. Use only on trusted inputs.
"""

import argparse
from collections import Counter
from pathlib import Path

from launch_xml import Parser

from launch_ast import inspect_description, inspect_file

FIELDS = {
    "argument": ("name",),
    "include": ("source",),
    "node": ("package", "executable"),
    "component": ("package", "plugin"),
}


def signature(entries):
    result = []
    for item in entries:
        kind = item["kind"]
        if kind in FIELDS:
            result.append((kind, *(item[key] for key in FIELDS[kind])))
    return result


def compare(repo):
    files = sorted({p.resolve() for p in repo.rglob("*.launch.xml")})
    if not files:
        raise ValueError(f"no *.launch.xml files in {repo}")
    skipped = Counter()
    mismatches = []
    for path in files:
        expected = signature(inspect_file(path)[0]["entries"])
        try:
            root, parser = Parser.load(str(path))
            description = parser.parse_description(root)
        except Exception as exc:
            skipped[(type(exc).__name__, str(exc))] += 1
            continue
        if signature(inspect_description(description)) != expected:
            mismatches.append(path)
    loaded = len(files) - skipped.total()
    print(f"{repo.name}  static={len(files)}  ROS={loaded}  matched={loaded - len(mismatches)}")
    for (kind, reason), count in skipped.items():
        print(f"  ROS skipped {count}  {kind}  {reason}")
    for path in mismatches:
        print(f"  declaration mismatch  {path}")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("repos", nargs="+", type=Path)
    for repo in cli.parse_args().repos:
        compare(repo)
