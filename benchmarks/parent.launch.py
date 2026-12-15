"""A small, deterministic include chain for launch argument discovery."""

import os

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument, IncludeLaunchDescription
from launch.launch_description_sources import PythonLaunchDescriptionSource
from launch.substitutions import LaunchConfiguration


def generate_launch_description():
    child = os.path.join(os.path.dirname(__file__), "child.launch.py")
    return LaunchDescription([
        DeclareLaunchArgument("robot", default_value="rover"),
        DeclareLaunchArgument("sim", default_value="false"),
        IncludeLaunchDescription(
            PythonLaunchDescriptionSource(child),
            launch_arguments={"namespace": LaunchConfiguration("robot")}.items(),
        ),
    ])
