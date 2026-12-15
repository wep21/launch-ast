"""Inspect source or an existing LaunchDescription. Importing this package requires no ROS."""

from ._native import inspect, inspect_description, inspect_file

__all__ = ["inspect", "inspect_description", "inspect_file"]
