use launch_ast::{Action, Shares, Value, inspect, inspect_files};
use std::path::{Path, PathBuf};

#[test]
fn follows_xml_to_python_without_treating_forwarded_values_as_declarations() {
    let docs = inspect_files(
        &["examples/bringup.launch.xml".into()],
        &Shares::new(),
        true,
    )
    .unwrap();
    assert_eq!(docs.len(), 2);
    let root = &docs[0];
    assert!(!root.partial);
    assert_eq!(root.entries.len(), 2);
    assert_eq!(root.entries[0].line, 3);
    assert!(
        matches!(&root.entries[0].action, Action::Argument { choices: Some(s), .. }
        if s == r#"["true","false"]"#)
    );
    assert_eq!(root.entries[1].conditions, ["if $(var enabled)"]);
    assert!(
        matches!(&root.entries[1].action, Action::Include {launch_arguments: Some(s), ..}
        if s.contains("namespace") && s.contains("lab"))
    );
    assert_eq!(docs[1].entries.len(), 3);
}

#[test]
fn keeps_container_members_and_conditions_scoped() {
    let xml = r#"<launch>
        <group if="$(var start)">
            <node_container pkg="rclcpp_components" exec="component_container" name="container">
                <composable_node pkg="driver" plugin="driver::Source" unless="$(var disabled)"/>
            </node_container>
        </group>
        <load_composable_node target="container">
            <composable_node pkg="utils" plugin="utils::Sink"/>
        </load_composable_node>
        <autoware_node pkg="demo" exec="listener" name="a&amp;b"/>
    </launch>"#;
    let entries = inspect(xml, Path::new("demo.xml"), &Shares::new()).unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].conditions, ["if $(var start)"]);
    assert_eq!(
        entries[1].conditions,
        ["if $(var start)", "unless $(var disabled)"]
    );
    assert!(
        matches!(&entries[1].action, Action::Component { plugin, .. } if plugin.literal() == Some("driver::Source"))
    );
    assert!(entries[2].conditions.is_empty());
    assert!(
        matches!(&entries[3].action, Action::Node { name: Some(v), .. } if v.literal() == Some("a&b"))
    );
}

#[test]
fn resolves_explicit_share_paths_but_never_eval_or_environment() {
    let xml = r#"<launch>
        <include file="$(find-pkg-share config)/launch/demo.xml"/>
        <include file="$(find-pkg-share $(var robot)_config)/launch/other.xml"/>
        <node pkg="demo" exec="$(eval 'choose()')"/>
        <arg name="home" default="$(env HOME)"/>
        <custom/>
    </launch>"#;
    let shares = Shares::from([("config".into(), PathBuf::from("share/config"))]);
    let entries = inspect(xml, Path::new("demo.launch"), &shares).unwrap();
    assert!(matches!(&entries[0].action, Action::Include { source, .. }
        if source.literal() == Some("share/config/launch/demo.xml")));
    assert!(entries[1].action.is_unresolved());
    assert!(entries[2].action.is_unresolved());
    assert!(
        matches!(&entries[3].action, Action::Argument { default: Some(Value::Expression {expr}), .. }
        if expr == "$(env HOME)")
    );
    assert!(entries[4].action.is_unresolved());
}

#[test]
fn rejects_bad_xml_and_dtd() {
    for bad in [
        "<launch>",
        "<robot/>",
        "<!DOCTYPE launch><launch/>",
        "<launch><include/></launch>",
    ] {
        assert!(inspect(bad, Path::new("bad.xml"), &Shares::new()).is_err());
    }
}
