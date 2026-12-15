"""Cross-check the installed extension and a release build of the CLI."""

import json
import platform
import subprocess
import sys
from pathlib import Path

import launch_ast
from launch_ast._native import _preview_arguments


def main():
    root = Path(__file__).resolve().parents[1]
    cli = root / "target" / "release" / ("launch-ast.exe" if sys.platform == "win32" else "launch-ast")
    samples = sorted((root / "examples").glob("*.launch.*"))
    samples.append(root / "benchmarks" / "parent.launch.py")
    for file in samples:
        expected = json.loads(subprocess.check_output([cli, "--follow", "--json", file]))
        actual = launch_ast.inspect_file(file, follow=True)
        assert actual == expected, file
        assert launch_ast.inspect(file.read_text(encoding="utf-8"), path=str(file)) == actual[0]["entries"]

    dynamic = launch_ast.inspect_file(root / "examples" / "dynamic.launch.py")[0]
    assert dynamic["partial"] and dynamic["entries"][-1]["kind"] == "unresolved"

    child = root / "benchmarks" / "child.launch.py"
    assert _preview_arguments(child, {child}) == [
        ("namespace", None, "Node namespace"), ("rate", "10", None), ("frame", "base_link", None)
    ]
    assert _preview_arguments(child, set()) is None
    for sample in samples:
        assert _preview_arguments(sample, {sample}) is None

    source = """
from launch import LaunchDescription
from launch.actions import IncludeLaunchDescription
from launch.substitutions import PathJoinSubstitution
from launch_ros.substitutions import FindPackageShare

def generate_launch_description():
    path = PathJoinSubstitution([FindPackageShare('demo'), 'child.launch.py'])
    return LaunchDescription([IncludeLaunchDescription(path)])
"""
    share = root / "benchmarks"
    entry = launch_ast.inspect(source, shares={"demo": share})[0]
    assert entry["source"] == str(share / "child.launch.py")
    assert "expr" in launch_ast.inspect(source)[0]["source"]
    try:
        launch_ast.inspect_description(object())
    except TypeError:
        pass
    else:
        raise AssertionError("expected a LaunchDescription")
    try:
        launch_ast.inspect("def invalid(:")
    except ValueError as error:
        assert "line 1" in str(error)
    else:
        raise AssertionError("missing parse error")
    print(f"CPython {platform.python_version()} passed CLI parity, partial results, shares and syntax errors")


if __name__ == "__main__":
    main()
