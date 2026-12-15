"""Optional integration check. Runs only the bundled logging example."""

import argparse
import contextlib
import io
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from xml.sax.saxutils import quoteattr

from launch import LaunchContext, LaunchDescription
from launch.actions import DeclareLaunchArgument, GroupAction, IncludeLaunchDescription, OpaqueFunction
from launch.conditions import IfCondition, UnlessCondition
from launch.launch_description_sources import AnyLaunchDescriptionSource
from launch.substitutions import EnvironmentVariable, IfElseSubstitution, LaunchConfiguration
from ros2launch.command.launch import LaunchCommand
from ros2launch.option import get_option_extensions

from launch_ast import inspect_description, inspect_file
from launch_ast.ros import LaunchAstSource

ROOT = Path(__file__).resolve().parents[1]
CHILD = ROOT / "benchmarks" / "child.launch.py"


@contextlib.contextmanager
def count_generators():
    calls = []
    previous = sys.getprofile()

    def count(frame, event, arg):
        if event == "call" and frame.f_code.co_name == "generate_launch_description":
            calls.append(Path(frame.f_code.co_filename).resolve())

    sys.setprofile(count)
    try:
        yield calls
    finally:
        sys.setprofile(previous)


def check_live():
    def fail(_context):
        raise AssertionError("the callback must never run")

    desc = LaunchDescription([
        GroupAction([
            DeclareLaunchArgument("topic", default_value="hello"),
            IncludeLaunchDescription(str(CHILD), launch_arguments=[("namespace", "lab\t\x00")]),
            OpaqueFunction(function=fail),
        ], condition=IfCondition(LaunchConfiguration("enabled"))),
    ])
    with count_generators() as calls:
        entries = inspect_description(desc)
    assert not calls
    assert [item["kind"] for item in entries] == ["argument", "include", "unresolved"]
    assert all(item["conditions"] == ["if $(var enabled)"] for item in entries)
    assert entries[1]["source"] == str(CHILD)
    assert json.loads(entries[1]["launch_arguments"]) == {"namespace": "lab\t\x00"}
    nested = LaunchDescription([GroupAction([desc], condition=UnlessCondition("false"))])
    assert inspect_description(nested)[0]["conditions"] == ["unless false", "if $(var enabled)"]
    conditional = IfElseSubstitution(LaunchConfiguration("flag"), "left", "right")
    desc = LaunchDescription([
        DeclareLaunchArgument("side", default_value=conditional),
        DeclareLaunchArgument("id", default_value=EnvironmentVariable("ID", default_value="demo")),
    ])
    assert [e["default"] for e in inspect_description(desc)] == [
        {"expr": "$(if $(var flag) left right)"}, {"expr": "$(env ID demo)"}
    ]

    # A recursive object graph must fail rather than exhaust the native stack.
    recursive = LaunchDescription()
    recursive.add_entity(recursive)
    try:
        inspect_description(recursive)
    except ValueError:
        pass
    else:
        raise AssertionError("expected a recursion error")


def check_nodes():
    from launch_ros.actions import ComposableNodeContainer, Node
    from launch_ros.descriptions import ComposableNode

    desc = LaunchDescription([
        Node(package="demo", executable="listener", name="foo", namespace=LaunchConfiguration("ns")),
        ComposableNodeContainer(
            package="rclcpp_components", executable="component_container", name="container",
            namespace="", composable_node_descriptions=[
                ComposableNode(package="demo", plugin="demo::Driver", name="driver"),
            ],
        ),
    ])
    entries = inspect_description(desc)
    assert [entry["kind"] for entry in entries] == ["node", "node", "component"]
    assert entries[0]["name"] == "foo" and entries[0]["namespace"] == {"expr": "$(var ns)"}
    assert entries[2]["plugin"] == "demo::Driver"


def arguments(desc):
    return [(a.name, a.description, None if a.default_value is None else
             [token.describe() for token in a.default_value]) for a in desc.get_launch_arguments()]


def check_preview(path):
    original = AnyLaunchDescriptionSource(str(path)).get_launch_description(LaunchContext())
    with count_generators() as calls:
        desc = LaunchAstSource(path, preview=[CHILD]).get_launch_description(LaunchContext())
        before = inspect_description(desc)
        names = arguments(desc)
        after = inspect_description(desc)
        chain = desc.get_launch_arguments_with_include_launch_description_actions()[1][1]
    assert not calls and names == arguments(original)
    assert before == after and chain[0] is desc.entities[1]
    assert [item["kind"] for item in before] == ["argument", "include"]
    assert before[1]["source"] == inspect_file(path)[0]["entries"][1]["source"]
    with count_generators() as calls:
        desc.entities[1].get_sub_entities()
    assert calls == [CHILD], "full introspection must still return the real child"

    dynamic = ROOT / "examples" / "dynamic.launch.py"
    for leaf, trusted in [(dynamic, [dynamic]), (CHILD, [dynamic])]:
        parent = path.with_name("fallback.xml")
        parent.write_text(f'<launch><include file={quoteattr(str(leaf))}/></launch>', encoding="utf-8")
        with count_generators() as calls:
            desc = LaunchAstSource(parent, preview=trusted).get_launch_description(LaunchContext())
            arguments(desc)
        assert calls == [leaf], "dynamic and unlisted children must use ROS"

    # A missing required argument must fail the same way before the child runs.
    missing = path.with_name("missing.xml")
    missing.write_text(f'<launch><include file={quoteattr(str(CHILD))}/></launch>', encoding="utf-8")
    failures = []
    for source in (AnyLaunchDescriptionSource(str(missing)), LaunchAstSource(missing, preview=[CHILD])):
        try:
            IncludeLaunchDescription(source).execute(LaunchContext())
        except RuntimeError as exc:
            failures.append(str(exc))
    assert len(failures) == 2 and failures[0] == failures[1] and "namespace" in failures[0]


def check_command(path):
    assert "launch_ast" in get_option_extensions()
    for flags, expected in [
        ([], 2),
        (["--launch-ast-inspect"], 2),
        (["--launch-ast-preview", str(CHILD)], 1),
        (["--launch-ast-preview", str(CHILD), "--launch-ast-inspect"], 1),
    ]:
        command = LaunchCommand()
        parser = argparse.ArgumentParser()
        command.add_arguments(parser, "ros2")
        args = parser.parse_args([*flags, str(path)])
        err = io.StringIO()
        with count_generators() as calls, contextlib.redirect_stderr(err):
            status = command.main(parser=parser, args=args)
        assert status == 0 and calls == [CHILD] * expected, (status, calls, err.getvalue())
        reports = [json.loads(row) for row in err.getvalue().splitlines() if row.startswith("{")]
        if "--launch-ast-inspect" in flags:
            assert reports[0]["entries"][1]["source"] == str(CHILD)
        else:
            assert not reports


if __name__ == "__main__":
    options = argparse.ArgumentParser()
    options.add_argument("--nodes", action="store_true", help="also check launch_ros objects")
    args = options.parse_args()
    check_live()
    if args.nodes:
        check_nodes()
    with TemporaryDirectory() as tmp:
        xml = Path(tmp) / "parent.launch.xml"
        xml.write_text(
            '<launch><arg name="robot" default="r"/>'
            f'<include file={quoteattr(str(CHILD))}><arg name="namespace" value="lab"/></include></launch>',
            encoding="utf-8",
        )
        check_preview(xml)
        check_command(xml)
    print("ROS object, argument fallback and launch command checks passed")
