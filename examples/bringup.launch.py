"""A parent launch file with a conditional include."""

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument, IncludeLaunchDescription
from launch.conditions import IfCondition
from launch.launch_description_sources import PythonLaunchDescriptionSource
from launch.substitutions import LaunchConfiguration, PathJoinSubstitution, ThisLaunchFileDir


def generate_launch_description():
    child = PathJoinSubstitution([ThisLaunchFileDir(), "pair.launch.py"])
    ld = LaunchDescription()
    ld.add_action(DeclareLaunchArgument("enabled", default_value="true", choices=["true", "false"]))
    ld.add_action(
        IncludeLaunchDescription(
            PythonLaunchDescriptionSource(child),
            condition=IfCondition(LaunchConfiguration("enabled")),
            launch_arguments={"namespace": "lab"}.items(),
        )
    )
    return ld
