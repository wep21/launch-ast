"""An opt-in ros2 launch extension. Normal launches keep the original source."""

import json
import sys

from launch.actions import IncludeLaunchDescription
from ros2launch.option import OptionExtension

from .ros import LaunchAstSource, literal_path


def _report(location, entries):
    print(json.dumps({"path": location, "entries": entries}), file=sys.stderr)


class LaunchAstOption(OptionExtension):
    """Inspect the converted root or preview explicitly reviewed child files."""

    def add_arguments(self, parser, cli_name, *, argv=None):
        parser.add_argument("--launch-ast-inspect", action="store_true",
                            help="Print the converted root inventory to stderr and continue launching")
        parser.add_argument("--launch-ast-preview", metavar="LEAF.py", action="append",
                            help="Use static argument discovery for this reviewed Python leaf (repeatable)")

    def prelaunch(self, launch_description, args):
        preview = getattr(args, "launch_ast_preview", None)
        report = getattr(args, "launch_ast_inspect", False)
        if not (report or preview):
            return (launch_description,)
        # ros2launch constructs one outer IncludeLaunchDescription. Do not
        # guess which action to replace if another plugin changed that shape.
        entities = launch_description.entities
        path = literal_path(entities[0]) if len(entities) == 1 else None
        if not path or type(launch_description.entities) is not list:
            print("launch-ast: unsupported root, keeping the ROS loader", file=sys.stderr)
            return (launch_description,)
        original = entities[0]
        source = LaunchAstSource(path, preview=preview or (), on_inspect=_report if report else None)
        entities[0] = IncludeLaunchDescription(source, launch_arguments=original.launch_arguments,
                                                condition=original.condition)
        return (launch_description,)
