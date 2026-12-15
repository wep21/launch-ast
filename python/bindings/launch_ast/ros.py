"""Opt-in ROS 2 integration. Only import this module inside a ROS environment."""

from pathlib import Path

from launch import LaunchDescription, LaunchDescriptionSource
from launch.actions import DeclareLaunchArgument, IncludeLaunchDescription
from launch.launch_description_sources import AnyLaunchDescriptionSource, PythonLaunchDescriptionSource
from launch.substitutions import TextSubstitution

from . import inspect_description
from ._native import _preview_arguments


def literal_path(include):
    """Read the original literal location without performing substitutions."""
    if type(include) is not IncludeLaunchDescription:
        return None
    source = include.launch_description_source
    if type(source) not in (AnyLaunchDescriptionSource, PythonLaunchDescriptionSource):
        return None
    # The public location contains object reprs until the source is loaded.
    parts = getattr(source, "_LaunchDescriptionSource__location", None)
    if not parts or not all(type(part) is TextSubstitution for part in parts):
        return None
    return "".join(part.text for part in parts)


class _ArgumentView(LaunchDescription):
    """Leave real actions in place for execution and full introspection."""

    def __init__(self, description, trusted):
        super().__init__(description.entities, deprecated_reason=description.deprecated_reason)
        self._trusted = trusted

    def _argument_include(self, original):
        location = literal_path(original)
        if not location or not location.endswith(".py"):
            return original
        args = _preview_arguments(location, self._trusted)
        if args is None:
            return original
        preview = LaunchDescription([
            DeclareLaunchArgument(name, default_value=default, description=description)
            for name, default, description in args
        ])
        return IncludeLaunchDescription(
            LaunchDescriptionSource(preview),
            condition=original.condition,
            launch_arguments=original.launch_arguments,
        )

    def get_launch_arguments_with_include_launch_description_actions(
        self, conditional_inclusion=False
    ):
        # Ask ROS to apply its own duplicate, reset, nesting and condition rules.
        # The temporary includes must never leak to the executor or callers.
        proxies = {}
        entities = []
        for action in self.entities:
            candidate = self._argument_include(action)
            if candidate is not action:
                proxies[candidate] = action
            entities.append(candidate)
        if not proxies:
            return super().get_launch_arguments_with_include_launch_description_actions(
                conditional_inclusion
            )
        results = LaunchDescription(entities).get_launch_arguments_with_include_launch_description_actions(
            conditional_inclusion
        )
        return [
            (arg, None if chain is None else [proxies.get(item, item) for item in chain])
            for arg, chain in results
        ]


class LaunchAstSource(AnyLaunchDescriptionSource):
    """Use the ROS loader and optionally inspect its result or preview direct includes.

    preview is a list of reviewed, side-effect-free Python files. on_inspect
    accepts the root filename and its inventory. Neither option changes the
    actual actions in the loaded description.
    """

    def __init__(self, path, *, preview=(), on_inspect=None):
        super().__init__(str(path))
        self._trusted = frozenset(Path(file).resolve() for file in preview)
        self._on_inspect = on_inspect

    def _get_launch_description(self, location):
        ld = super()._get_launch_description(location)
        if self._on_inspect is not None:
            self._on_inspect(location, inspect_description(ld))
        # Respect custom descriptions with their own argument-discovery policy.
        if self._trusted and type(ld) is LaunchDescription:
            return _ArgumentView(ld, self._trusted)
        return ld
