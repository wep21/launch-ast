"""The analyzer reports the opaque action and never calls configure()."""

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument, LogInfo, OpaqueFunction
from launch.substitutions import LaunchConfiguration


def configure(context):
    return [LogInfo(msg=LaunchConfiguration("message").perform(context))]


def generate_launch_description():
    return LaunchDescription([
        DeclareLaunchArgument("message", default_value="hello"),
        OpaqueFunction(function=configure),
    ])
