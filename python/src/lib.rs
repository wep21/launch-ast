//! Optional in-process bindings. Python is detached during Rust analysis.

use std::path::{Path, PathBuf};

use core_ast::Shares;
use pyo3::{exceptions::PyValueError, prelude::*};
use pythonize::pythonize;

/// Inspect Python source in memory and return a list of entries.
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

#[pymodule]
fn launch_ast(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(inspect, module)?)?;
    module.add_function(wrap_pyfunction!(inspect_file, module)?)?;
    Ok(())
}
