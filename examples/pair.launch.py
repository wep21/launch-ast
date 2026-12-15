"""Two ROS 2 demo nodes sharing a runtime namespace."""

from launch import LaunchDescription
from launch.actions import DeclareLaunchArgument, GroupAction
from launch.substitutions import LaunchConfiguration
from launch_ros.actions import Node


def generate_launch_description():
    namespace = LaunchConfiguration("namespace")
    nodes = [
        Node(package="demo_nodes_cpp", executable="talker", namespace=namespace),
        Node(package="demo_nodes_cpp", executable="listener", namespace=namespace),
    ]
    return LaunchDescription([
        DeclareLaunchArgument("namespace", default_value="demo", description="Node namespace"),
        GroupAction(actions=nodes),
    ])
