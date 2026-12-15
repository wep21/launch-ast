use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use launch_ast::{Action, Entry, Shares, inspect_files};

const HELP: &str = "\
launch-ast [OPTIONS] FILE...

Inspect ROS 2 Python and XML launch files without running Python.

  --show-args       Print argument declarations and warnings only
  --json            Emit a JSON array of documents
  --follow          Follow Python/XML includes once per canonical path
  --share PKG=DIR   Resolve an explicit package share (repeatable)
  --strict          Exit 2 when the inventory is incomplete
  -h, --help        Print this help
  -V, --version     Print the version";

fn print_entry(out: &mut impl Write, entry: &Entry) -> io::Result<()> {
    write!(out, "  {:>4}  ", entry.line)?;
    match &entry.action {
        Action::Argument {
            name,
            default,
            description,
            choices,
        } => {
            write!(out, "arg {name}")?;
            match default {
                Some(value) => write!(out, " = {value}")?,
                None => write!(out, " (no default)")?,
            }
            if let Some(choices) = choices {
                write!(out, " choices={choices}")?;
            }
            if let Some(description) = description {
                write!(out, "  {description}")?;
            }
        }
        Action::Node {
            package,
            executable,
            name,
            namespace,
        } => {
            write!(out, "node ")?;
            if let Some(package) = package {
                write!(out, "{package}/")?;
            }
            write!(out, "{executable}")?;
            if let Some(name) = name {
                write!(out, " name={name}")?;
            }
            if let Some(namespace) = namespace {
                write!(out, " namespace={namespace}")?;
            }
        }
        Action::Component {
            package,
            plugin,
            name,
        } => {
            write!(out, "component {package}/{plugin}")?;
            if let Some(name) = name {
                write!(out, " name={name}")?;
            }
        }
        Action::Include {
            source,
            launch_arguments,
        } => {
            write!(out, "include {source}")?;
            if let Some(args) = launch_arguments {
                write!(out, " args={args}")?;
            }
        }
        Action::Unresolved { reason, expression } => write!(out, "? {reason}: {expression}")?,
    }
    for condition in &entry.conditions {
        write!(out, " [{condition}]")?;
    }
    writeln!(out)
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut inputs = Vec::new();
    let mut shares = Shares::new();
    let (mut json, mut follow, mut strict, mut show_args) = (false, false, false, false);
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(ExitCode::SUCCESS);
            }
            "-V" | "--version" => {
                println!("launch-ast {}", env!("CARGO_PKG_VERSION"));
                return Ok(ExitCode::SUCCESS);
            }
            "--json" => json = true,
            "--follow" => follow = true,
            "--strict" => strict = true,
            "--show-args" => show_args = true,
            "--share" => {
                let spec = args.next().ok_or("--share requires PKG=DIR")?;
                let (pkg, dir) = spec
                    .split_once('=')
                    .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                    .ok_or("--share requires PKG=DIR")?;
                shares.insert(pkg.to_owned(), PathBuf::from(dir));
            }
            "--" => {
                inputs.extend(args.map(PathBuf::from));
                break;
            }
            _ if arg.starts_with('-') => {
                return Err(format!("unknown option: {arg}\n{HELP}").into());
            }
            _ => inputs.push(PathBuf::from(arg)),
        }
    }
    if inputs.is_empty() {
        return Err(format!("expected a launch file\n{HELP}").into());
    }
    let mut documents = inspect_files(&inputs, &shares, follow)?;
    let partial = documents.iter().any(|doc| doc.partial);
    if show_args {
        for doc in &mut documents {
            doc.entries.retain(|entry| {
                matches!(entry.action, Action::Argument { .. }) || entry.action.is_unresolved()
            });
        }
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    if json {
        serde_json::to_writer_pretty(&mut out, &documents)?;
        writeln!(out)?;
    } else {
        for doc in documents {
            let status = if doc.partial { " [partial]" } else { "" };
            writeln!(out, "{}{status}", doc.path.display())?;
            for entry in &doc.entries {
                print_entry(&mut out, entry)?;
            }
        }
    }
    out.flush()?;
    Ok(if strict && partial {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    })
}

fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        if err
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
        {
            return ExitCode::SUCCESS;
        }
        eprintln!("launch-ast: {err}");
        ExitCode::FAILURE
    })
}
