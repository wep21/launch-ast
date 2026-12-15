# Measuring launch inspection

These are warm-process timings on macOS arm64 with uv-managed CPython,
release abi3 wheels and ROS 2 `launch` 3.9.8. Each timing cell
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

## After ROS converts an XML parent

The XML fixture declares `robot` and forwards `namespace=lab` to the bundled
[Python child](child.launch.py) via a literal path. Both discovery methods
return the same four argument names in order. Each query reads the child file
again. The preview builds temporary declarations and delegates argument
collection to ROS. The root snapshot reads just the argument and include
objects and never opens the child.

| Operation | CPython 3.11.15 | CPython 3.14.8 |
| --- | ---: | ---: |
| `inspect_description(ld)` on the root only | 1.66 µs | 1.80 µs |
| ROS `get_launch_arguments()` + names | 46.86 µs | 44.83 µs |
| Same query with `LaunchAstSource(preview=[child])` | 31.62 µs | 31.19 µs |

These times exclude XML conversion, plugin setup and launch execution.
The separate [ROS check](../python/check_ros.py) runs the logging example
through `ros2launch`. The normal path calls the child's generator twice,
once for discovery and once at execution. With preview enabled only the
execution call remains. Run this comparison on the same machine and
interpreter as the baseline. Load and filesystem caching can affect timings.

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

With `launch_xml` and its ament dependencies available, measure the converted
parent separately.

```sh
.venv314/bin/python benchmarks/measure.py --ros-xml
```

Only the optional `--ros` and `--ros-xml` comparisons execute launch code.
They always use the bundled fixtures, even if a separate input is supplied.

## XML coverage on Autoware and MoveIt 2

[compare_xml.py](compare_xml.py) compares Rust's direct XML analysis with
the objects produced by `launch_xml`. It checks declaration order, argument
names, include sources, node packages and executables, and component packages
and plugins. It skips unresolved entries and does not compare defaults,
conditions, forwarded arguments or runtime behavior. Inputs are distinct
`*.launch.xml` files after resolving symlinks.

| Source | Rust parsed | ROS converted | Matching keys |
| --- | ---: | ---: | ---: |
| [autoware_launch](https://github.com/autowarefoundation/autoware_launch/tree/3cdf4d276b7c2f5a2a9658feaf20d0c01e1e3433) | 124 | 115 | 115 |
| [autoware_core](https://github.com/autowarefoundation/autoware_core/tree/15a891d6b6f0939456b1b1b8c1b1159d708d5804) | 39 | 39 | 39 |
| [autoware_universe](https://github.com/autowarefoundation/autoware_universe/tree/984ffc68f4ef23c95352728cef66aa74022108e7) | 218 | 209 | 209 |
| [moveit2](https://github.com/moveit/moveit2/tree/10448d435b19a59d2346a0f5fed0efb9e7ac6dee) | 2 | 0 | — |

The comparison used CPython 3.14.5, `launch` and `launch_xml` 3.9.7 and
`launch_ros` 0.29.8 on macOS x86-64. The installed frontend lacked
`autoware_node` for 18 files. The two MoveIt files used a top-level
`<arg value="...">` or `$(find ...)`, which this ROS 2 frontend rejected.
Rust can inventory these files without validating them as ROS 2 launches.
For `autoware.launch.xml`, both readers found 35 arguments, 12 includes and
one node. No includes were followed and no nodes were started.

Run with trusted sources in a ROS environment. ROS loads frontend plugins.

```sh
python benchmarks/compare_xml.py /path/to/autoware_launch /path/to/autoware_core \
    /path/to/autoware_universe /path/to/moveit2
```
