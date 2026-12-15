# Measuring launch inspection

These are warm-process measurements on macOS arm64 with uv-managed CPython,
a release build of the same abi3 wheel, and ROS 2 `launch` 3.9.8. Each cell
reports the median time per call across nine samples of 1,000 calls each.
Times depend on the machine, filesystem and interpreter.

## Argument discovery across one include

[Parent](parent.launch.py) declares two arguments and includes
[child](child.launch.py), which declares three more. The benchmark checks
that both paths produce the same five names in the same order before timing.
The fixture only needs the core ROS 2 `launch` package.

| Operation | CPython 3.11.15 | CPython 3.14.8 |
| --- | ---: | ---: |
| ROS Python loader + `get_launch_arguments()` + names | 241.36 µs | 243.98 µs |
| `launch_ast.inspect_file(follow=True)` + names | 142.14 µs | 142.67 µs |

Both timings include reading the files. ROS executes the fixture modules and
builds launch descriptions. The Rust path statically collects declarations and
returns Python objects. Neither path starts nodes. The measurements exclude
interpreter startup, ROS imports and discovery of packages on disk. This small
fixture does not establish a speedup for launching a robot.

## Single file from Nav2

The input was [bringup_launch.py at 97507ab7](https://github.com/ros-navigation/navigation2/blob/97507ab7615d4e1c129393823eee127f2e5f6bc8/nav2_bringup/launch/bringup_launch.py)
(11,322 bytes). Includes were recorded without following them.

| Operation | CPython 3.11.15 | CPython 3.14.8 |
| --- | ---: | ---: |
| `ast.parse` on a string, syntax tree only | 1,113.25 µs | 1,183.30 µs |
| `launch_ast.inspect` on a string, including Python results | 171.53 µs | 171.17 µs |
| `launch_ast.inspect_file` with file I/O | 223.98 µs | 235.81 µs |

The first row materializes a full Python AST. The other rows return a smaller
inventory of launch metadata. The workloads and returned objects differ.

## Reproduce

From the project root, build the CLI, install the extension and run the checks.

```sh
cargo build --release --locked
uv venv --managed-python --python 3.14 .venv314
uv pip install --python .venv314/bin/python ./python
.venv314/bin/python python/check.py
.venv314/bin/python benchmarks/measure.py /path/to/nav2_bringup/launch/bringup_launch.py
```

Repeat with `3.11` and a separate environment. Omit the file to benchmark
the bundled parent. To measure argument discovery, make the ROS 2 Python
`launch` package and its dependencies importable in that interpreter and run

```sh
.venv314/bin/python benchmarks/measure.py --ros
```

Only the optional `--ros` comparison executes launch code. It always uses
the two bundled fixtures, even if a separate single-file input is supplied.
