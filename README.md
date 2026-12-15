# launch-ast

Inspect ROS 2 Python and XML launch files **without executing them**. The Rust
CLI and library use [Ruff's Python parser](https://docs.rs/ruff_python_parser/)
and [roxmltree](https://docs.rs/roxmltree/) to find argument declarations,
includes, nodes and composable nodes. Optional PyO3 bindings also read a
`LaunchDescription` that ROS has already constructed.

For actual launches there is an experimental [ROS 2 plugin](#ros-2-integration).
Its flags are opt-in. The ROS launch service still runs the original actions.

## Try it

The CLI requires Rust 1.98 or newer. Python and ROS are optional.

```sh
cargo build --release --locked
target/release/launch-ast --follow examples/bringup.launch.py
target/release/launch-ast --follow examples/bringup.launch.xml
target/release/launch-ast --show-args --json examples/pair.launch.py
```

In the Python example the parent condition stays on the include. The child is
inspected once, even when multiple includes point to it. Paths are shortened.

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
| `--follow` | Visit local Python and XML includes breadth-first. Preserve repeated edges and stop cycles by canonical file path. |
| `--share PKG=DIR` | Resolve a package explicitly. Repeat for additional packages. No ROS environment is consulted. |
| `--show-args` | Show argument declarations and unresolved entries. The output is grouped by source file. |
| `--json` | Write an array of documents with `path`, `partial` and ordered `entries`. |
| `--strict` | Return exit code 2 after printing a partial inventory. Other successful inspections return 0. Usage, input and parse errors return 1. |

Pass multiple input files in one call to share the visited set. Relative include
paths are interpreted relative to the including file as a static convention.
Includes must resolve to `.py`, `.xml` or `.launch` files under an input
directory or a mapped share.
Missing and out-of-scope includes produce diagnostics when following is enabled.

The XML reader recognizes `<launch>` documents, groups, declarations,
includes, nodes, containers and components. Nested `<arg>` and `<let>` under
an include are forwarded values. It resolves `$(dirname)` and explicit
`$(find-pkg-share PKG)` mappings. Other substitutions such as `$(var ...)`,
`$(env ...)` and `$(eval ...)` remain symbolic. DTDs are disabled.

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

Both functions accept `shares={"package_name": "/path/to/share"}`. Set
`path="example.launch.xml"` when passing XML text to `inspect`. Static analysis
runs with the GIL released. The Rust API exposes `inspect` and
`inspect_files` in [src/lib.rs](src/lib.rs).

## ROS 2 integration

Install the extension for the Python interpreter and CPU architecture used by
`ros2`. Run `ros2 launch --help` to check that the options appear. The
following reads an existing description directly. ROS converts the XML to
Python objects once.

```python
from pathlib import Path
from launch import LaunchContext
from launch.launch_description_sources import AnyLaunchDescriptionSource
from launch_ast import inspect_description

path = Path("examples/bringup.launch.xml").resolve()
ld = AnyLaunchDescriptionSource(str(path)).get_launch_description(LaunchContext())
print(inspect_description(ld))
```

`inspect_description(ld)` walks known containers and records includes as
edges. It skips callback execution, substitution evaluation and child loading.
Unknown actions such as `OpaqueFunction` produce `unresolved` entries. Live
entries use line 0. Use trusted objects only. Loading a Python root executes
its module, and Python properties can run code. A few fields, including
unexpanded paths and node names, rely on private ROS attributes that can vary
between versions.

The wheel registers a `ros2launch.option` extension. **These commands launch
the supplied file.** Use the standalone CLI for static inspection.

```sh
ros2 launch --launch-ast-inspect /path/to/bringup.launch.xml
# The bundled example only logs the forwarded namespace.
ros2 launch --launch-ast-inspect --launch-ast-preview "$PWD/benchmarks/child.launch.py" \
    "$PWD/benchmarks/parent.launch.py"
```

- `--launch-ast-inspect` prints the converted root inventory as JSON on stderr.
- `--launch-ast-preview LEAF.py` is repeatable. It lets ROS check the parent's
  required arguments using static declarations for a reviewed, directly
  included Python file. Only use it when importing the child and generating
  its description are deterministic and free of side effects. Static analysis
  cannot prove that property. The real child is still loaded at execution.
- Preview requires a literal include path and an inventory containing only
  unconditional argument entries with literal names, defaults and descriptions,
  without choices. Nested includes, dynamic declarations and unsupported actions
  fall back to ROS. The plugin leaves `--show-args` and `--print` to ROS.

In Python, use `launch_ast.ros.LaunchAstSource(path, preview=[child])` in place
of `AnyLaunchDescriptionSource` to opt into the same discovery behavior.
An optional `on_inspect(path, entries)` callback receives the converted root.

## What the result means

For Python files the analyzer follows bindings and the return value of
`generate_launch_description()`. It handles explicit imports and aliases,
string and list concatenation, `append`, `extend`, `add_action`, groups,
containers, and common path expressions. An unused constructor or a node in an
uncalled helper does not become a reported node.

- Each source entry has a one-based line and a `kind` of `argument`, `node`,
  `component`, `include` or `unresolved`.
- Literal values are strings. An object such as `{"expr": "LaunchConfiguration('ns')"}`
  preserves a runtime expression. A missing default is `null`, distinct from `""`.
  Conditions, choices and forwarded launch arguments preserve source or symbolic text.
- `partial` flags unsupported statements or actions, unresolved identifiers
  that affect the inventory, and requested includes that could not be followed.
  Try `examples/dynamic.launch.py` to see how `OpaqueFunction` is reported.
- The result describes declarations. It does not apply launch argument values,
  merge duplicate declarations, evaluate control flow or decide which nodes run.
  A complete inventory can still contain symbolic defaults and conditional nodes.
  Treat the result as a best-effort aid. Use ROS for runtime semantics.
- Inputs are UTF-8 Python or XML source. YAML, arbitrary helper calls, Python
  control flow and general mutation are outside this prototype's scope.

## Verify and measure

```sh
cargo test --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
# After building the release CLI and installing the Python extension
.venv/bin/python python/check.py
.venv/bin/python benchmarks/measure.py
# Optional, with launch, launch_xml and ros2launch available in this Python
.venv/bin/python python/check_ros.py  # add --nodes to also check launch_ros
.venv/bin/python benchmarks/measure.py --ros-xml
```

See [benchmark notes](benchmarks/README.md) for Python 3.11 and 3.14 results
and the optional comparison with ROS 2 argument discovery.
