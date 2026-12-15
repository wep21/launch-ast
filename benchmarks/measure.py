"""Warm-process benchmarks. Only --ros and --ros-xml load trusted ROS fixtures."""

import argparse
import ast
import platform
import statistics
import timeit
from pathlib import Path

import launch_ast


def measure(label, operation, count):
    operation()  # Warm caches and imports.
    samples = timeit.repeat(operation, number=count, repeat=9)
    median_us = statistics.median(samples) * 1e6 / count
    print(f"{label:<36} {median_us:>9.2f} us")


def measure_xml(count):
    from tempfile import TemporaryDirectory
    from xml.sax.saxutils import quoteattr

    from launch import LaunchContext
    from launch.launch_description_sources import AnyLaunchDescriptionSource
    from launch_ast.ros import LaunchAstSource

    child = Path(__file__).resolve().with_name("child.launch.py")
    with TemporaryDirectory() as tmp:
        path = Path(tmp) / "parent.launch.xml"
        path.write_text(
            '<launch><arg name="robot" default="r"/>'
            f'<include file={quoteattr(str(child))}><arg name="namespace" value="lab"/></include></launch>',
            encoding="utf-8",
        )
        original = AnyLaunchDescriptionSource(str(path)).get_launch_description(LaunchContext())
        preview = LaunchAstSource(path, preview=[child]).get_launch_description(LaunchContext())

        def names(ld):
            return [arg.name for arg in ld.get_launch_arguments()]

        if names(original) != names(preview) or names(original) != ["robot", "namespace", "rate", "frame"]:
            raise ValueError("different XML argument names or ordering")
        print("XML parent already loaded, one direct Python child")
        measure("inspect_description (root only)", lambda: launch_ast.inspect_description(original), count)
        measure("ROS get_launch_arguments + names", lambda: names(original), count)
        measure("preview get_launch_arguments + names", lambda: names(preview), count)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", nargs="?", type=Path)
    parser.add_argument("--ros", action="store_true", help="compare argument discovery on the bundled pair")
    parser.add_argument("--ros-xml", action="store_true", help="measure after loading an XML parent in ROS")
    parser.add_argument("--count", type=int, default=1000, help="calls per sample")
    args = parser.parse_args()
    if args.count < 1:
        parser.error("--count must be positive")
    if args.ros_xml:
        print(f"CPython {platform.python_version()}  {platform.machine()}")
        print(f"Median of 9 samples, {args.count} calls each")
        measure_xml(args.count)
        if not args.ros and args.file is None:
            return

    fixture = Path(__file__).resolve().with_name("parent.launch.py")
    path = (args.file or fixture).resolve()
    source = path.read_text(encoding="utf-8")
    filename = str(path)
    print(f"CPython {platform.python_version()}  {platform.machine()}  {path.name}")
    print(f"Median of 9 samples, {args.count} calls each")
    if path.suffix not in (".xml", ".launch"):
        measure("ast.parse (syntax only)", lambda: ast.parse(source, filename), args.count)
    measure("launch_ast.inspect (in memory)",
            lambda: launch_ast.inspect(source, path=filename), args.count)
    measure("launch_ast.inspect_file (one file)",
            lambda: launch_ast.inspect_file(path), args.count)

    if args.ros:
        from launch.launch_description_sources import get_launch_description_from_python_launch_file

        def native_names():
            docs = launch_ast.inspect_file(fixture, follow=True)
            if any(doc["partial"] for doc in docs):
                raise ValueError("unexpected partial analysis")
            return [entry["name"] for doc in docs for entry in doc["entries"]
                    if entry["kind"] == "argument"]

        def ros_names():
            ld = get_launch_description_from_python_launch_file(str(fixture))
            return [arg.name for arg in ld.get_launch_arguments()]

        names = native_names()
        if ros_names() != names:
            raise ValueError("different argument names or ordering")
        print(f"Bundled parent + child, identical names: {names}")
        measure("launch_ast (two files, names)", native_names, args.count)
        measure("ROS launch (two files, names)", ros_names, args.count)


if __name__ == "__main__":
    main()
