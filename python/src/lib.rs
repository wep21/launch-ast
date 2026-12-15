//! File inspection releases the GIL. Live object inspection needs Python.

mod live;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use core_ast::{Action, Shares, Value};
use pyo3::{exceptions::PyValueError, prelude::*};
use pythonize::pythonize;

/// Inspect source in memory. Pass a path ending in .xml or .launch for XML.
#[pyfunction(signature = (source, *, path = "<memory>", shares = None))]
fn inspect<'py>(
    py: Python<'py>,
    source: &str,
    path: &str,
    shares: Option<Shares>,
) -> PyResult<Bound<'py, PyAny>> {
    let entries = py
        .detach(|| core_ast::inspect(source, Path::new(path), &shares.unwrap_or_default()))
        .map_err(PyValueError::new_err)?;
    Ok(pythonize(py, &entries)?)
}

/// Inspect a launch file and optionally follow includes, returning the CLI JSON structure.
#[pyfunction(signature = (path, *, shares = None, follow = false))]
fn inspect_file(
    py: Python<'_>,
    path: PathBuf,
    shares: Option<Shares>,
    follow: bool,
) -> PyResult<Bound<'_, PyAny>> {
    let docs = py
        .detach(|| core_ast::inspect_files(&[path], &shares.unwrap_or_default(), follow))
        .map_err(PyValueError::new_err)?;
    Ok(pythonize(py, &docs)?)
}

type Declaration = (String, Option<String>, Option<String>);

/// Single-leaf fast path for the ROS adapter. Fall back on any unknown entry
/// or IO error. Only materialize the three fields used for argument discovery.
#[pyfunction]
fn _preview_arguments(
    py: Python<'_>,
    location: PathBuf,
    trusted: HashSet<PathBuf>,
) -> Option<Vec<Declaration>> {
    py.detach(|| {
        let path = location.canonicalize().ok()?;
        if !trusted.contains(&path) || path.extension()? != "py" || !path.is_file() {
            return None;
        }
        let source = std::fs::read_to_string(&path).ok()?;
        let entries = core_ast::inspect(&source, &path, &Shares::new()).ok()?;
        let mut declarations = Vec::with_capacity(entries.len());
        for entry in entries {
            let Action::Argument {
                name: Value::Literal(name),
                default,
                description,
                choices: None,
            } = entry.action
            else {
                return None;
            };
            if !entry.conditions.is_empty() {
                return None;
            }
            let literal = |v: Option<Value>| match v {
                None => Some(None),
                Some(Value::Literal(text)) => Some(Some(text)),
                Some(Value::Expression { .. }) => None,
            };
            declarations.push((name, literal(default)?, literal(description)?));
        }
        (!declarations.is_empty()).then_some(declarations)
    })
}

#[pymodule]
fn _native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(_preview_arguments, module)?)?;
    module.add_function(wrap_pyfunction!(inspect, module)?)?;
    module.add_function(wrap_pyfunction!(inspect_file, module)?)?;
    module.add_function(wrap_pyfunction!(live::inspect_description, module)?)?;
    Ok(())
}
