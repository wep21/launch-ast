use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use launch_ast::{Action, Entry, Shares, Value, inspect, inspect_files};

fn analyze(source: &str) -> Vec<Entry> {
    inspect(source, Path::new("launch/example.py"), &Shares::new()).unwrap()
}

#[test]
fn emits_only_returned_actions_with_values_at_construction_time() {
    let entries = analyze(
        r#"
from launch import LaunchDescription as LD
from launch_ros import actions as ros
from launch.actions import DeclareLaunchArgument as Arg
PKG = 'demo' + '_nodes_cpp'
def helper():
    return ros.Node(package='unused', executable='unused')
def generate_launch_description():
    exe = 'talker'
    node = ros.Node(package=PKG, executable=exe)
    exe = 'listener'
    unused = ros.Node(package=PKG, executable=exe)
    arg = Arg('topic', default_value='', description='チャンネル')
    ld = LD()
    alias = ld
    alias.add_action(arg)
    ld.add_action(node)
    return ld
    ld.add_action(unused)
"#,
    );
    assert_eq!(entries.len(), 2);
    assert!(matches!(&entries[0].action, Action::Argument {
        name, default: Some(default), description: Some(description), ..
    } if name.literal() == Some("topic") && default.literal() == Some("") && description.literal() == Some("チャンネル")));
    assert_eq!(entries[1].line, 10);
    assert!(
        matches!(&entries[1].action, Action::Node { package: Some(pkg), executable, .. }
        if pkg.literal() == Some("demo_nodes_cpp") && executable.literal() == Some("talker"))
    );
}

#[test]
fn preserves_group_conditions_and_dynamic_substitutions() {
    let entries = analyze(
        r#"
import launch
import launch.actions as a
import launch_ros.actions
from launch.substitutions import LaunchConfiguration
def generate_launch_description():
    ns = LaunchConfiguration("robot")
    nodes = []
    nodes.append(launch_ros.actions.Node(package="p", executable="n", namespace=ns, condition=inner))
    group = a.GroupAction(actions=[*nodes], condition=outer)
    return launch.LaunchDescription([group])
"#,
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].conditions, ["outer", "inner"]);
    assert!(
        matches!(&entries[0].action, Action::Node { namespace: Some(Value::Expression {expr}), .. }
        if expr == "LaunchConfiguration(\"robot\")")
    );
}

#[test]
fn collects_composable_nodes_inside_a_container() {
    let entries = analyze(
        r#"
from launch import LaunchDescription
from launch_ros.actions import ComposableNodeContainer
from launch_ros.descriptions import ComposableNode
def generate_launch_description():
    return LaunchDescription([ComposableNodeContainer(
        package='rclcpp_components', executable='component_container', condition=enabled,
        composable_node_descriptions=[ComposableNode(package='p', plugin='p::Driver')])])
"#,
    );
    assert_eq!(entries.len(), 2);
    assert!(matches!(entries[0].action, Action::Node { .. }));
    assert!(
        matches!(&entries[1].action, Action::Component { plugin, .. } if plugin.literal() == Some("p::Driver"))
    );
    assert_eq!(entries[1].conditions, ["enabled"]);
}

#[test]
fn opaque_function_and_unknown_calls_are_explicit_without_import_or_execution() {
    let entries = analyze(
        r#"
from launch import LaunchDescription
from launch.actions import OpaqueFunction
from missing_module import Node
raise RuntimeError("never import this file")
def generate_launch_description():
    return LaunchDescription([Node(executable="wrong"), OpaqueFunction(function=f)])
"#,
    );
    assert_eq!(entries.len(), 3);
    assert!(
        entries
            .iter()
            .all(|entry| matches!(entry.action, Action::Unresolved { .. }))
    );
}

#[test]
fn does_not_follow_dynamic_paths_or_confuse_a_rebound_name_with_an_import() {
    let entries = analyze(
        r#"
from launch import LaunchDescription
from launch.actions import IncludeLaunchDescription
from launch_ros.actions import Node
def generate_launch_description():
    Node = make_factory()
    return LaunchDescription([IncludeLaunchDescription(path_from_network()), Node(executable="abc")])
"#,
    );
    assert!(
        matches!(&entries[0].action, Action::Include {source: Value::Expression {expr}, ..}
        if expr == "path_from_network()")
    );
    assert!(matches!(entries[1].action, Action::Unresolved { .. }));
    assert!(entries.iter().all(|e| e.action.is_unresolved()));
}

#[test]
fn parse_errors_and_missing_generators_are_errors() {
    let path = Path::new("bad.py");
    let shares = Shares::new();
    assert!(
        inspect("x = 1\nreturn = 2", path, &shares)
            .unwrap_err()
            .contains("line 2")
    );
    assert!(
        inspect("x = 1", path, &shares)
            .unwrap_err()
            .contains("generate_launch_description")
    );
}

#[test]
fn follows_files_once_and_keeps_all_edges_in_a_cycle() {
    let dir = std::env::temp_dir().join(format!(
        "launch-ast-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let root = dir.join("root.py");
    let pkg = dir.join("pkg");
    fs::create_dir(&pkg).unwrap();
    fs::write(
        &root,
        r#"
import os
from launch import LaunchDescription
from launch.actions import IncludeLaunchDescription as Include
from launch.launch_description_sources import PythonLaunchDescriptionSource
from ament_index_python.packages import get_package_share_directory
def generate_launch_description():
    share = get_package_share_directory('demo')
    src = PythonLaunchDescriptionSource(os.path.join(share, 'child.py'))
    return LaunchDescription([Include(src), Include(src)])
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("child.py"),
        r#"
from launch import LaunchDescription
from launch.actions import IncludeLaunchDescription as Include
from launch.substitutions import ThisLaunchFileDir
def generate_launch_description():
    return LaunchDescription([Include([ThisLaunchFileDir(), '/../root.py']), Include('absent.py')])
"#,
    )
    .unwrap();
    let shares = Shares::from([("demo".into(), pkg)]);
    let docs = inspect_files(&[root.clone(), root], &shares, true).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(docs.len(), 2);
    assert!(!docs[0].partial);
    assert_eq!(docs[0].entries.len(), 2);
    assert!(docs[1].partial);
    assert_eq!(docs[1].entries.len(), 3);
    assert!(
        matches!(&docs[1].entries[2].action, Action::Unresolved {expression, ..} if expression == "absent.py")
    );
}

#[test]
fn follows_example_only_on_request_and_preserves_forwarded_arguments() {
    let paths = [PathBuf::from("examples/bringup.launch.py")];
    let shares = Shares::new();
    assert_eq!(inspect_files(&paths, &shares, false).unwrap().len(), 1);
    let docs = inspect_files(&paths, &shares, true).unwrap();
    assert_eq!(docs.len(), 2);
    assert!(docs.iter().all(|d| !d.partial));
    assert!(
        matches!(&docs[0].entries[1].action, Action::Include { launch_arguments: Some(s), .. }
        if s.contains("namespace"))
    );
    assert_eq!(docs[1].entries.len(), 3);
}

#[test]
fn cli_json_and_strict_mode_distinguish_partial_results_from_errors() {
    let run = |file: &str| {
        Command::new(env!("CARGO_BIN_EXE_launch-ast"))
            .args(["--json", "--strict", "--show-args", file])
            .output()
            .unwrap()
    };
    let valid = run("examples/pair.launch.py");
    assert!(valid.status.success());
    let docs: serde_json::Value = serde_json::from_slice(&valid.stdout).unwrap();
    assert_eq!(docs[0]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(docs[0]["entries"][0]["name"], "namespace");
    let partial = run("examples/dynamic.launch.py");
    assert_eq!(partial.status.code(), Some(2));
    let docs: serde_json::Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(docs[0]["partial"], true);
    assert_eq!(docs[0]["entries"][1]["kind"], "unresolved");
    assert_eq!(run("missing.py").status.code(), Some(1));
}
