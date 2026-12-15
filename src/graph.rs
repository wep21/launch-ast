use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Action, Entry, Shares, Value, inspect};

#[derive(Debug, Serialize)]
pub struct Document {
    pub path: PathBuf,
    /// True if one or more declarations, actions or requested includes are unresolved.
    pub partial: bool,
    pub entries: Vec<Entry>,
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Inspect inputs in breadth-first order. Follow only local Python and XML includes
/// within the input directories or explicitly supplied package shares.
/// Keep all edges, even when a document was already visited or there is a cycle.
pub fn inspect_files(
    inputs: &[PathBuf],
    shares: &Shares,
    follow: bool,
) -> Result<Vec<Document>, String> {
    let mut queue = inputs
        .iter()
        .map(|p| canonical(p))
        .collect::<Result<VecDeque<_>, _>>()?;
    let mut roots: Vec<_> = queue
        .iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    let mut resolved_shares = Shares::new();
    for (name, share) in shares {
        let root = canonical(share)?;
        if !root.is_dir() {
            return Err(format!(
                "{}: expected package share directory",
                root.display()
            ));
        }
        roots.push(root.clone());
        resolved_shares.insert(name.clone(), root);
    }
    let mut seen = HashSet::new();
    let mut documents = Vec::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if !path.is_file() {
            return Err(format!("{}: not a regular file", path.display()));
        }
        let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut entries = inspect(&source, &path, &resolved_shares)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if follow {
            let mut warnings = Vec::new();
            for entry in &entries {
                let Action::Include {
                    source: Value::Literal(target),
                    ..
                } = &entry.action
                else {
                    continue;
                };
                let candidate = path.parent().unwrap().join(target);
                match resolve_include(&candidate, &roots) {
                    Ok(child) => queue.push_back(child),
                    Err(reason) => warnings.push(Entry {
                        line: entry.line,
                        conditions: entry.conditions.clone(),
                        action: Action::Unresolved {
                            reason,
                            expression: target.clone(),
                        },
                    }),
                }
            }
            entries.extend(warnings);
        }
        let partial = entries.iter().any(|entry| entry.action.is_unresolved());
        documents.push(Document {
            path,
            partial,
            entries,
        });
    }
    Ok(documents)
}

fn resolve_include(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let supported = |p: &Path| crate::is_xml(p) || p.extension().is_some_and(|ext| ext == "py");
    if !supported(path) {
        return Err("only Python and XML includes can be followed".into());
    }
    let child = canonical(path)?;
    if !roots.iter().any(|root| child.starts_with(root)) {
        return Err("include outside input directories and package shares".into());
    }
    if !child.is_file() || !supported(&child) {
        return Err("include target is not a Python or XML file".into());
    }
    Ok(child)
}
