//! Static inventory of ROS 2 Python and XML launch descriptions.
//!
//! No Python interpreter, ROS installation or package imports are involved.
//! Runtime-dependent values remain expressions. Unmodelled actions are visible
//! in the result so a consumer can choose to fall back to ROS.

mod analyze;
mod graph;
mod xml;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

pub use graph::{Document, inspect_files};
use serde::Serialize;

/// Explicit package-share paths for FindPackageShare and get_package_share_directory.
pub type Shares = BTreeMap<String, PathBuf>;

/// Inspect one UTF-8 source in memory. The file path is used to resolve __file__
/// and ThisLaunchFileDir(). No file is read by this function.
pub fn inspect(source: &str, path: &Path, shares: &Shares) -> Result<Vec<Entry>, String> {
    if is_xml(path) {
        xml::inspect(source, path, shares)
    } else {
        analyze::inspect(source, path, shares)
    }
}

fn is_xml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("xml" | "launch")
    )
}

/// A decoded string, or a source expression that cannot be resolved statically.
/// JSON uses a string for a literal and {"expr": "..."} for an expression.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Value {
    Literal(String),
    Expression { expr: String },
}

impl Value {
    pub fn literal(&self) -> Option<&str> {
        match self {
            Self::Literal(text) => Some(text),
            Self::Expression { .. } => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(text) => write!(f, "{text:?}"),
            Self::Expression { expr } => write!(f, "<{expr}>"),
        }
    }
}

/// Source lines are one-based. Live objects without a location use zero.
/// Conditions are outermost first and never evaluated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub line: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<String>,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Argument {
        name: Value,
        default: Option<Value>,
        description: Option<Value>,
        /// Original Python expression or a serialized list of choices.
        choices: Option<String>,
    },
    Node {
        package: Option<Value>,
        executable: Value,
        name: Option<Value>,
        namespace: Option<Value>,
    },
    Component {
        package: Value,
        plugin: Value,
        name: Option<Value>,
    },
    Include {
        source: Value,
        /// Forwarded arguments, as source text or a symbolic representation.
        launch_arguments: Option<String>,
    },
    Unresolved {
        reason: String,
        expression: String,
    },
}

impl Action {
    /// True if this entry leaves the static inventory incomplete. Conditions
    /// and symbolic defaults do not prevent us from identifying an action.
    pub fn is_unresolved(&self) -> bool {
        match self {
            Self::Argument { name, .. } => name.literal().is_none(),
            Self::Node {
                package,
                executable,
                ..
            } => {
                executable.literal().is_none()
                    || package.as_ref().is_some_and(|p| p.literal().is_none())
            }
            Self::Component {
                package, plugin, ..
            } => package.literal().is_none() || plugin.literal().is_none(),
            Self::Include { source, .. } => source.literal().is_none(),
            Self::Unresolved { .. } => true,
        }
    }
}
