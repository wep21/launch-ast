# launch-ast

Inspect ROS 2 Python launch files **without importing or executing them**. A small
Rust library and CLI use [Ruff's Python parser](https://docs.rs/ruff_python_parser/)
to find argument declarations, includes, nodes and composable nodes. Optional
PyO3 bindings expose the same analysis to Python.

This is a prototype for launch introspection. It does not start processes,
evaluate runtime conditions or replace `LaunchService`.

## Try it

The CLI requires Rust 1.98 or newer. Python and ROS are optional.

```sh
cargo build --release --locked
target/release/launch-ast --follow examples/bringup.launch.py
target/release/launch-ast --show-args --json examples/pair.launch.py
```

The parent condition stays on the include. The child is inspected once, even
when multiple includes point to it. Paths in this example are shortened.

```text
…/bringup.launch.py
    13  arg "enabled" = "true" choices=["true", "false"]
    15  include "…/pair.launch.py" args={"namespace": "lab"}.items() [IfCondition(LaunchConfiguration("enabled"))]
…/pair.launch.py
    16  arg "namespace" = "demo"  "Node namespace"
    12  node "demo_nodes_cpp"/"talker" namespace=<LaunchConfiguration("namespace")>
    13  node "demo_nodes_cpp"/"listener" namespace=<LaunchConfiguration("namespace")>
```

For a source checkout of Nav2, point the analyzer at its package share.

```sh
target/release/launch-ast --follow --share nav2_bringup=./nav2_bringup \
    ./nav2_bringup/launch/bringup_launch.py
```

| Option | Behavior |
| --- | --- |
| `--follow` | Visit local Python includes breadth-first. Preserve repeated edges and stop cycles by canonical file path. |
| `--share PKG=DIR` | Resolve a package explicitly. Repeat for additional packages. No ROS environment is consulted. |
| `--show-args` | Show argument declarations and unresolved entries. The output is grouped by source file. |
| `--json` | Write an array of documents with `path`, `partial` and ordered `entries`. |
| `--strict` | Return exit code 2 after printing a partial inventory. Other successful inspections return 0. Usage, input and parse errors return 1. |

Pass multiple input files in one call to share the visited set. Relative include
paths are interpreted relative to the including file as a static convention.
Only Python files under an input directory or a mapped share can be followed.
Missing and out-of-scope includes produce diagnostics when following is enabled.

## Python

Build the optional extension from a checkout with [uv](https://docs.astral.sh/uv/).
The wheel targets CPython's 3.10+ stable ABI.

```sh
uv venv --managed-python --python 3.14
uv pip install ./python
.venv/bin/python -c 'import launch_ast; print(launch_ast.inspect_file("examples/pair.launch.py"))'
```

```python
from pathlib import Path
import launch_ast

path = Path("examples/bringup.launch.py")
docs = launch_ast.inspect_file(path, follow=True)
for doc in docs:
    if doc["partial"]:
        print("Needs runtime inspection", doc["path"])
    for entry in doc["entries"]:
        if entry["kind"] == "argument":
            print(entry["name"], entry["default"])

# For editors and other in-memory consumers, get just one list of entries.
entries = launch_ast.inspect(path.read_text(encoding="utf-8"), path=str(path.resolve()))
```

Both functions accept `shares={"package_name": "/path/to/share"}`. The native
analysis runs with the GIL released. The Rust API exposes `inspect` and
`inspect_files` in [src/lib.rs](src/lib.rs).

## What the result means

The analyzer follows bindings and the return value of
`generate_launch_description()`. It handles explicit imports and aliases,
string and list concatenation, `append`, `extend`, `add_action`, groups,
containers, and common path expressions. An unused constructor or a node in an
uncalled helper does not become a reported node.

- Each entry has a one-based source line and a `kind` of `argument`, `node`,
  `component`, `include` or `unresolved`.
- Literal values are strings. An object such as `{"expr": "LaunchConfiguration('ns')"}`
  preserves a runtime expression. A missing default is `null`, distinct from `""`.
  Conditions, choices and forwarded launch arguments retain Python source.
- `partial` flags unsupported statements or actions, unresolved identifiers
  that affect the inventory, and requested includes that could not be followed.
  Try `examples/dynamic.launch.py` to see how `OpaqueFunction` is reported.
- The result describes declarations. It does not apply launch argument values,
  merge duplicate declarations, evaluate control flow or decide which nodes run.
  A complete inventory can still contain symbolic defaults and conditional nodes.
  Treat the result as a best-effort aid. Use ROS for runtime semantics.
- Inputs are UTF-8 Python source. XML, YAML, arbitrary helper calls, Python
  control flow and general mutation are outside this prototype's scope.

## Verify and measure

```sh
cargo test --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
# After building the release CLI and installing the Python extension
.venv/bin/python python/check.py
.venv/bin/python benchmarks/measure.py
```

See [benchmark notes](benchmarks/README.md) for Python 3.11 and 3.14 results
and the optional comparison with ROS 2 argument discovery.
