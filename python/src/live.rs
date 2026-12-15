//! Snapshot trusted ROS objects without visiting actions, invoking callbacks,
//! resolving substitutions or asking includes to load their children.

use core_ast::{Action, Entry, Value};
use pyo3::exceptions::{PyAttributeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyString, PyTuple};
use pythonize::pythonize;

/// Snapshot an already constructed launch.LaunchDescription. Line 0 means
/// that the source location is unknown. Includes are reported as edges only.
#[pyfunction]
pub fn inspect_description<'py>(description: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let entities = attr(description, "entities")?
        .ok_or_else(|| PyTypeError::new_err("expected a LaunchDescription with entities"))?;
    let mut entries = Vec::new();
    walk(&entities, &mut Vec::new(), &mut entries, 0)?;
    Ok(pythonize(description.py(), &entries)?)
}

fn attr<'py>(obj: &Bound<'py, PyAny>, key: &str) -> PyResult<Option<Bound<'py, PyAny>>> {
    match obj.getattr(key) {
        Ok(v) if v.is_none() => Ok(None),
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_instance_of::<PyAttributeError>(obj.py()) => Ok(None),
        Err(e) => Err(e),
    }
}

fn class(obj: &Bound<'_, PyAny>) -> PyResult<String> {
    obj.get_type().name()?.extract()
}

fn sequence(obj: &Bound<'_, PyAny>) -> bool {
    obj.is_instance_of::<PyList>() || obj.is_instance_of::<PyTuple>()
}

fn render(value: Value) -> String {
    match value {
        Value::Literal(text) => text,
        Value::Expression { expr } => expr,
    }
}

fn value(obj: &Bound<'_, PyAny>, depth: usize) -> PyResult<Value> {
    if depth > 64 {
        return Err(PyValueError::new_err("recursive substitution"));
    }
    if obj.is_instance_of::<PyString>() {
        return Ok(Value::Literal(obj.extract()?));
    }
    if sequence(obj) {
        let mut joined = String::new();
        let mut literal = true;
        for item in obj.try_iter()? {
            let part = value(&item?, depth + 1)?;
            literal &= part.literal().is_some();
            joined.push_str(&render(part));
        }
        return Ok(if literal {
            Value::Literal(joined)
        } else {
            Value::Expression { expr: joined }
        });
    }
    let name = class(obj)?;
    let arg = |key| -> PyResult<String> { Ok(render(value(&obj.getattr(key)?, depth + 1)?)) };
    let expr = match name.as_str() {
        "TextSubstitution" => return Ok(Value::Literal(obj.getattr("text")?.extract()?)),
        "LaunchConfiguration" => format!("$(var {})", arg("variable_name")?),
        "EnvironmentVariable" => {
            let key = arg("name")?;
            if let Some(default) = attr(obj, "default_value")? {
                let default = render(value(&default, depth + 1)?);
                format!("$(env {key} {default})")
            } else {
                format!("$(env {key})")
            }
        }
        "IfElseSubstitution" => format!(
            "$(if {} {} {})",
            arg("condition")?,
            arg("if_value")?,
            arg("else_value")?
        ),
        "FindPackageShare" => format!("$(find-pkg-share {})", arg("package")?),
        "ThisLaunchFileDir" => "$(dirname)".into(),
        "ThisLaunchFile" => "$(filename)".into(),
        "PathJoinSubstitution" => {
            let mut parts = Vec::new();
            for item in obj.getattr("substitutions")?.try_iter()? {
                parts.push(render(value(&item?, depth + 1)?));
            }
            format!("PathJoinSubstitution({parts:?})")
        }
        _ => format!("<{name}>"),
    };
    Ok(Value::Expression { expr })
}

fn field(obj: &Bound<'_, PyAny>, key: &str) -> PyResult<Option<Value>> {
    attr(obj, key)?.map(|v| value(&v, 0)).transpose()
}

fn condition(obj: &Bound<'_, PyAny>) -> PyResult<String> {
    let name = class(obj)?;
    let predicate = field(obj, "_IfCondition__predicate_expression")?;
    Ok(match (name.as_str(), predicate) {
        ("IfCondition", Some(v)) => format!("if {}", render(v)),
        ("UnlessCondition", Some(v)) => format!("unless {}", render(v)),
        _ => name,
    })
}

fn unresolved(kind: &str) -> Action {
    Action::Unresolved {
        reason: "dynamic or unsupported live action".into(),
        expression: kind.into(),
    }
}

fn include(obj: &Bound<'_, PyAny>) -> PyResult<Action> {
    let source = obj.getattr("launch_description_source")?;
    // The public location before expansion can contain Python object addresses.
    // Preserve the original substitution list without forcing expansion.
    let path = field(&source, "_LaunchDescriptionSource__location")?.unwrap_or_else(|| {
        Value::Expression {
            expr: "<unknown source>".into(),
        }
    });
    let mut pairs = Vec::new();
    for pair in obj.getattr("launch_arguments")?.try_iter()? {
        let pair = pair?;
        let name = render(value(&pair.get_item(0)?, 0)?);
        let val = render(value(&pair.get_item(1)?, 0)?);
        pairs.push(format!(
            "{}: {}",
            serde_json::json!(name),
            serde_json::json!(val)
        ));
    }
    Ok(Action::Include {
        source: path,
        launch_arguments: (!pairs.is_empty()).then(|| format!("{{{}}}", pairs.join(", "))),
    })
}

fn walk(
    objects: &Bound<'_, PyAny>,
    conditions: &mut Vec<String>,
    entries: &mut Vec<Entry>,
    depth: usize,
) -> PyResult<()> {
    if depth > 64 {
        return Err(PyValueError::new_err("recursive launch description"));
    }
    if !sequence(objects) {
        // Do not consume an iterator that belongs to the running launch.
        return Err(PyTypeError::new_err(
            "expected a list or tuple of launch entities",
        ));
    }
    for obj in objects.try_iter()? {
        let obj = obj?;
        let kind = class(&obj)?;
        let outer = conditions.len();
        if let Some(predicate) = attr(&obj, "condition")? {
            conditions.push(condition(&predicate)?);
        }
        let mut emit = |action| {
            entries.push(Entry {
                line: 0,
                conditions: conditions.clone(),
                action,
            })
        };
        match kind.as_str() {
            "DeclareLaunchArgument"
            | "DeclareBooleanLaunchArgument"
            | "DeclareBooleanLaunchArg" => {
                let choices = attr(&obj, "choices")?
                    .map(|items| items.extract::<Vec<String>>())
                    .transpose()?;
                emit(Action::Argument {
                    name: value(&obj.getattr("name")?, 0)?,
                    default: field(&obj, "default_value")?,
                    description: field(&obj, "description")?,
                    choices: choices.map(|items| serde_json::json!(items).to_string()),
                });
            }
            "IncludeLaunchDescription" => emit(include(&obj)?),
            "Node" | "LifecycleNode" | "ComposableNodeContainer" => {
                // node_name is the *resolved* ROS name and raises before execution.
                emit(Action::Node {
                    package: field(&obj, "node_package")?,
                    executable: value(&obj.getattr("node_executable")?, 0)?,
                    name: field(&obj, "_Node__node_name")?,
                    namespace: field(&obj, "_Node__node_namespace")?,
                });
            }
            "ComposableNode" | "ComposableLifecycleNode" => emit(Action::Component {
                package: value(&obj.getattr("package")?, 0)?,
                plugin: value(&obj.getattr("node_plugin")?, 0)?,
                name: field(&obj, "node_name")?,
            }),
            "GroupAction"
            | "LaunchDescription"
            | "LoadComposableNodes"
            | "LogInfo"
            | "SetEnvironmentVariable"
            | "SetLaunchConfiguration"
            | "PushROSNamespace"
            | "PushRosNamespace"
            | "SetParameter"
            | "SetRemap" => {}
            _ => emit(unresolved(&kind)),
        }
        // Inspect known containers only. Generic get_sub_entities() on an
        // IncludeLaunchDescription would import the included Python module.
        let child_key = match kind.as_str() {
            "LaunchDescription" => Some("entities"),
            "GroupAction" => Some("_GroupAction__actions"),
            "ComposableNodeContainer" => {
                Some("_ComposableNodeContainer__composable_node_descriptions")
            }
            "LoadComposableNodes" => Some("_LoadComposableNodes__composable_node_descriptions"),
            _ => None,
        };
        if let Some(key) = child_key {
            match attr(&obj, key)? {
                Some(items) if sequence(&items) => walk(&items, conditions, entries, depth + 1)?,
                None if kind == "ComposableNodeContainer" && obj.hasattr(key)? => {}
                _ => emit(unresolved(&kind)),
            }
        }
        conditions.truncate(outer);
    }
    Ok(())
}
