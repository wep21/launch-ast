//! Read declaration structure only. In particular, never evaluate $(eval ...),
//! environment lookups or launch configurations.
use std::path::Path;

use roxmltree::{Document, Node};

use crate::{Action, Entry, Shares, Value};

pub(super) fn inspect(text: &str, path: &Path, shares: &Shares) -> Result<Vec<Entry>, String> {
    let doc = Document::parse(text).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("launch") {
        return Err("expected a <launch> root element".into());
    }
    let mut reader = Reader {
        text,
        path,
        shares,
        newlines: text.match_indices('\n').map(|(i, _)| i).collect(),
        entries: Vec::new(),
    };
    reader.children(root, &mut vec![], 0)?;
    Ok(reader.entries)
}

struct Reader<'a> {
    text: &'a str,
    path: &'a Path,
    shares: &'a Shares,
    newlines: Vec<usize>,
    entries: Vec<Entry>,
}

impl Reader<'_> {
    fn value(&self, text: &str) -> Value {
        let dynamic = || Value::Expression { expr: text.into() };
        let mut remaining = text;
        let mut value = String::new();
        while let Some((prefix, rest)) = remaining.split_once("$(") {
            let Some((body, suffix)) = rest.split_once(')') else {
                return dynamic();
            };
            // An escaped or nested substitution needs the ROS frontend.
            if prefix.ends_with('\\') || body.contains("$(") {
                return dynamic();
            }
            value.push_str(prefix);
            let path = if body == "dirname" {
                self.path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
            } else if let Some(package) = body.strip_prefix("find-pkg-share ") {
                let Some(dir) = self.shares.get(package.trim()) else {
                    return dynamic();
                };
                dir
            } else {
                return dynamic();
            };
            value.push_str(&path.to_string_lossy());
            remaining = suffix;
        }
        value.push_str(remaining);
        Value::Literal(value)
    }

    fn children(
        &mut self,
        parent: Node<'_, '_>,
        conditions: &mut Vec<String>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 128 {
            return Err("excessive launch XML nesting".into());
        }
        for node in parent.children().filter(Node::is_element) {
            let previous = conditions.len();
            for key in ["if", "unless"] {
                if let Some(condition) = node.attribute(key) {
                    conditions.push(format!("{key} {condition}"));
                }
            }
            let line = self.newlines.partition_point(|&n| n < node.range().start) + 1;
            let tag = node.tag_name().name();
            let optional = |key: &str| node.attribute(key).map(|s| self.value(s));
            let required = |key: &str| {
                optional(key).ok_or_else(|| format!("line {line}: <{tag}> missing {key}"))
            };
            let action = match tag {
                "arg" | "bool_arg" => {
                    let choices: Vec<_> = node
                        .children()
                        .filter(|n| n.has_tag_name("choice"))
                        .filter_map(|n| n.attribute("value"))
                        .collect();
                    Some(Action::Argument {
                        name: required("name")?,
                        default: optional("default"),
                        description: optional("description"),
                        choices: (!choices.is_empty())
                            .then(|| serde_json::json!(choices).to_string()),
                    })
                }
                "include" => {
                    // Nested <arg> and <let> forward values, not declarations.
                    let args: Vec<_> = node
                        .children()
                        .filter(|n| n.has_tag_name("arg") || n.has_tag_name("let"))
                        .map(|n| &self.text[n.range()])
                        .collect();
                    Some(Action::Include {
                        source: required("file")?,
                        launch_arguments: (!args.is_empty()).then(|| args.join(" ")),
                    })
                }
                "node" | "autoware_node" | "node_container" => Some(Action::Node {
                    package: optional("pkg"),
                    executable: required("exec")?,
                    name: optional("name"),
                    namespace: optional("namespace"),
                }),
                "composable_node" => Some(Action::Component {
                    package: required("pkg")?,
                    plugin: required("plugin")?,
                    name: optional("name"),
                }),
                "group"
                | "load_composable_node"
                | "let"
                | "set_env"
                | "unset_env"
                | "push-ros-namespace"
                | "set_parameter"
                | "set_remap"
                | "log"
                | "log_info"
                | "log_warning"
                | "log_error"
                | "log_debug" => None,
                "param" | "remap" | "env" | "extra_arg"
                    if parent.has_tag_name("node_container") =>
                {
                    None
                }
                _ => Some(Action::Unresolved {
                    reason: "unsupported XML action".into(),
                    expression: format!("<{tag}>"),
                }),
            };
            if let Some(action) = action {
                self.entries.push(Entry {
                    line,
                    conditions: conditions.clone(),
                    action,
                });
            }
            if matches!(tag, "group" | "node_container" | "load_composable_node") {
                self.children(node, conditions, depth + 1)?;
            }
            conditions.truncate(previous);
        }
        Ok(())
    }
}
