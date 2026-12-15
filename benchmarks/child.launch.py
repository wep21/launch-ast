"""A leaf that only needs the core launch package."""

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument, LogInfo
from launch.substitutions import LaunchConfiguration


def generate_launch_description():
    ld = LaunchDescription()
    ld.add_action(DeclareLaunchArgument("namespace", description="Node namespace"))
    ld.add_action(DeclareLaunchArgument("rate", default_value="10"))
    ld.add_action(DeclareLaunchArgument("frame", default_value="base_link"))
    ld.add_action(LogInfo(msg=LaunchConfiguration("namespace")))
    return ld
