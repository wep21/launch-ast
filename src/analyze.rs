use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ruff_python_ast::{Expr, ExprCall, Operator, Stmt};
use ruff_python_parser::parse_module;
use ruff_text_size::Ranged;

use crate::{Action, Entry, Shares, Value};

// Model only the straight-line Python needed to assemble a launch description.
// Bind actions when constructed, but emit only those in the returned description.
#[derive(Clone)]
enum Term {
    Symbol(String),
    Text(String),
    Sequence(Vec<Term>),
    Description(Vec<Entry>),
    Actions(Vec<Entry>),
    Unknown { line: usize, code: String },
}

impl Term {
    // Avoid exponential copies from repeated "xs = xs + xs". An oversized
    // binding becomes symbolic when used, just like an unsupported expression.
    fn expandable(&self, remaining: &mut usize, depth: usize) -> bool {
        if depth == 0 || *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        match self {
            Self::Sequence(items) => items.iter().all(|e| e.expandable(remaining, depth - 1)),
            Self::Actions(items) | Self::Description(items) => {
                if items.len() > *remaining {
                    return false;
                }
                *remaining -= items.len();
                true
            }
            Self::Text(text) => text.len() <= 64 * 1024,
            _ => true,
        }
    }

    fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    fn entries(self) -> Option<Vec<Entry>> {
        match self {
            Self::Actions(entries) | Self::Description(entries) => Some(entries),
            Self::Unknown { line, code } => Some(vec![Entry::unknown(
                line,
                "dynamic or unsupported action",
                code,
            )]),
            _ => None,
        }
    }

    fn sequence(self) -> Option<Vec<Entry>> {
        let Self::Sequence(items) = self else {
            return None;
        };
        let mut out = Vec::new();
        for item in items {
            out.extend(item.entries()?);
        }
        Some(out)
    }
}

impl Entry {
    fn unknown(line: usize, reason: &str, expression: String) -> Self {
        Self {
            line,
            conditions: vec![],
            action: Action::Unresolved {
                reason: reason.into(),
                expression,
            },
        }
    }
}

struct Scope<'a> {
    source: &'a str,
    path: &'a Path,
    shares: &'a Shares,
    newlines: Vec<usize>,
    names: HashMap<String, Rc<RefCell<Term>>>,
}

pub(super) fn inspect(source: &str, path: &Path, shares: &Shares) -> Result<Vec<Entry>, String> {
    let mut scope = Scope {
        source,
        path,
        shares,
        newlines: source
            .match_indices('\n')
            .map(|(offset, _)| offset)
            .collect(),
        names: HashMap::new(),
    };
    let module = parse_module(source)
        .map_err(|e| format!("line {}: {}", scope.line(&e.location), e.error))?;
    let mut generator = None;
    let mut result = Vec::new();
    scope.names.insert(
        "__file__".into(),
        RefCell::new(Term::Text(path.display().to_string())).into(),
    );
    for stmt in module.suite() {
        if let Stmt::FunctionDef(func) = stmt {
            if func.name.as_str() == "generate_launch_description" {
                generator = Some(func);
            }
            scope.names.remove(func.name.as_str());
        } else {
            scope.statement(stmt, &mut result);
        }
    }
    let func = generator.ok_or("missing generate_launch_description()")?;
    if func.is_async || !func.decorator_list.is_empty() || !func.parameters.is_empty() {
        result.push(Entry::unknown(
            scope.line(func),
            "unsupported generator signature",
            func.name.to_string(),
        ));
        return Ok(result);
    }

    for stmt in &func.body {
        if let Stmt::Return(ret) = stmt {
            if let Some(value) = &ret.value
                && let Term::Description(entries) = scope.eval(value)
            {
                result.extend(entries);
            } else {
                result.push(scope.unresolved(stmt, "cannot resolve returned LaunchDescription"));
            }
            return Ok(result);
        }
        scope.statement(stmt, &mut result);
    }
    result.push(Entry::unknown(
        scope.line(func),
        "no static return",
        func.name.to_string(),
    ));
    Ok(result)
}

impl Scope<'_> {
    fn line(&self, node: &impl Ranged) -> usize {
        let offset = usize::from(node.start());
        self.newlines.partition_point(|&n| n < offset) + 1
    }

    fn code(&self, node: &impl Ranged) -> String {
        self.source[node.range()].to_owned()
    }

    fn unresolved(&self, stmt: &Stmt, reason: &str) -> Entry {
        Entry::unknown(self.line(stmt), reason, self.code(stmt))
    }

    fn statement(&mut self, stmt: &Stmt, diagnostics: &mut Vec<Entry>) {
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    let (key, name) = if let Some(local) = &alias.asname {
                        (local.as_str(), alias.name.as_str())
                    } else {
                        let root = alias.name.as_str().split('.').next().unwrap();
                        (root, root)
                    };
                    self.names
                        .insert(key.into(), RefCell::new(Term::Symbol(name.into())).into());
                }
            }
            Stmt::ImportFrom(import) if import.level == 0 => {
                let Some(module) = &import.module else { return };
                for alias in &import.names {
                    if alias.name.as_str() == "*" {
                        diagnostics.push(self.unresolved(stmt, "star import"));
                        continue;
                    }
                    let key = alias.asname.as_ref().unwrap_or(&alias.name);
                    self.names.insert(
                        key.to_string(),
                        RefCell::new(Term::Symbol(format!("{module}.{}", alias.name))).into(),
                    );
                }
            }
            Stmt::Assign(assign) => {
                let value = self.binding(&assign.value);
                for target in &assign.targets {
                    self.bind(target, value.clone(), stmt, diagnostics);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(expr) = &assign.value {
                    self.bind(&assign.target, self.binding(expr), stmt, diagnostics);
                }
            }
            Stmt::Expr(expr) if expr.value.is_string_literal_expr() => {}
            Stmt::Expr(expr) if self.mutate(&expr.value).is_some() => {}
            Stmt::Pass(_) => {}
            Stmt::FunctionDef(def) => {
                self.names.remove(def.name.as_str());
            }
            _ => diagnostics.push(self.unresolved(stmt, "unsupported statement")),
        }
    }

    // In Python, b = a shares a list or LaunchDescription until reassignment.
    fn binding(&self, expr: &Expr) -> Rc<RefCell<Term>> {
        if let Expr::Name(name) = expr
            && let Some(value) = self.names.get(name.id.as_str())
        {
            return value.clone();
        }
        RefCell::new(self.eval(expr)).into()
    }

    fn bind(
        &mut self,
        target: &Expr,
        value: Rc<RefCell<Term>>,
        stmt: &Stmt,
        diagnostics: &mut Vec<Entry>,
    ) {
        if let Expr::Name(name) = target {
            self.names.insert(name.id.to_string(), value);
        } else {
            diagnostics.push(self.unresolved(stmt, "unsupported assignment"));
        }
    }

    fn mutate(&mut self, expr: &Expr) -> Option<()> {
        let call = expr.as_call_expr()?;
        let attr = call.func.as_attribute_expr()?;
        let name = attr.value.as_name_expr()?.id.as_str();
        let [arg] = call.arguments.args.as_slice() else {
            return None;
        };
        let value = self.eval(arg);
        let mut target = self.names.get(name)?.borrow_mut();
        match (&mut *target, attr.attr.as_str()) {
            (Term::Description(entries), "add_action" | "add_entity") => {
                entries.extend(value.entries()?)
            }
            (Term::Sequence(items), "append") => items.push(value),
            (Term::Sequence(items), "extend") => {
                let Term::Sequence(more) = value else {
                    return None;
                };
                items.extend(more);
            }
            _ => return None,
        }
        Some(())
    }

    fn symbol(&self, expr: &Expr) -> Option<String> {
        match expr {
            Expr::Name(name) => match &*self.names.get(name.id.as_str())?.borrow() {
                Term::Symbol(s) => Some(s.clone()),
                _ => None,
            },
            Expr::Attribute(attr) => Some(format!("{}.{}", self.symbol(&attr.value)?, attr.attr)),
            _ => None,
        }
    }

    fn eval(&self, expr: &Expr) -> Term {
        self.resolve(expr).unwrap_or_else(|| Term::Unknown {
            line: self.line(expr),
            code: self.code(expr),
        })
    }

    fn resolve(&self, expr: &Expr) -> Option<Term> {
        match expr {
            Expr::Name(name) => {
                let term = self.names.get(name.id.as_str())?.borrow();
                let mut limit = 8192;
                term.expandable(&mut limit, 64).then(|| term.clone())
            }
            Expr::Attribute(_) => self.symbol(expr).map(Term::Symbol),
            Expr::StringLiteral(text) => Some(Term::Text(text.value.to_str().into())),
            Expr::List(list) => self.sequence(&list.elts),
            Expr::Tuple(tuple) => self.sequence(&tuple.elts),
            Expr::BinOp(binary) if binary.op == Operator::Add => {
                match (self.eval(&binary.left), self.eval(&binary.right)) {
                    (Term::Text(a), Term::Text(b)) => Some(Term::Text(a + &b)),
                    (Term::Sequence(mut a), Term::Sequence(b)) => {
                        a.extend(b);
                        Some(Term::Sequence(a))
                    }
                    _ => None,
                }
            }
            Expr::Call(call) => self.call(call),
            _ => None,
        }
    }

    fn sequence(&self, elts: &[Expr]) -> Option<Term> {
        let mut items = Vec::new();
        for elt in elts {
            if let Expr::Starred(star) = elt {
                let Term::Sequence(more) = self.eval(&star.value) else {
                    return None;
                };
                items.extend(more);
            } else {
                items.push(self.eval(elt));
            }
        }
        Some(Term::Sequence(items))
    }

    fn value(&self, expr: &Expr) -> Value {
        match self.eval(expr) {
            Term::Text(s) => Value::Literal(s),
            Term::Unknown { code, .. } => Value::Expression { expr: code },
            Term::Sequence(parts) => {
                // ROS substitutes adjacent tokens by concatenating their results.
                let text: Option<String> = parts.into_iter().map(Term::text).collect();
                text.map(Value::Literal)
                    .unwrap_or_else(|| Value::Expression {
                        expr: self.code(expr),
                    })
            }
            _ => Value::Expression {
                expr: self.code(expr),
            },
        }
    }

    fn call(&self, call: &ExprCall) -> Option<Term> {
        let symbol = self.symbol(&call.func)?;
        let args = &call.arguments;
        if args.keywords.iter().any(|kw| kw.arg.is_none())
            || args.args.iter().any(Expr::is_starred_expr)
        {
            return None;
        }

        let first = |key| args.find_argument_value(key, 0);
        let kw = |key| {
            args.find_keyword(key)
                .map(|k| &k.value)
                .filter(|e| !e.is_none_literal_expr())
        };
        let field = |key| kw(key).map(|expr| self.value(expr));
        let line = self.line(call);
        let entry = |action| Entry {
            line,
            conditions: Vec::new(),
            action,
        };
        let mut entries = match symbol.as_str() {
            "launch.LaunchDescription" | "launch.launch_description.LaunchDescription" => {
                let entries = match first("initial_entities") {
                    Some(expr) if !expr.is_none_literal_expr() => self.eval(expr).sequence()?,
                    _ => Vec::new(),
                };
                return Some(Term::Description(entries));
            }
            "launch.actions.GroupAction" => self.eval(first("actions")?).sequence()?,
            "launch.actions.DeclareLaunchArgument" => vec![entry(Action::Argument {
                name: self.value(first("name")?),
                default: field("default_value"),
                description: field("description"),
                choices: kw("choices").map(|e| self.code(e)),
            })],
            "launch.actions.IncludeLaunchDescription" => vec![entry(Action::Include {
                source: self.value(first("launch_description_source")?),
                launch_arguments: kw("launch_arguments").map(|e| self.code(e)),
            })],
            "launch_ros.actions.Node"
            | "launch_ros.actions.LifecycleNode"
            | "launch_ros.actions.ComposableNodeContainer"
            | "launch_ros.actions.LoadComposableNodes" => {
                let mut entries = Vec::new();
                if symbol != "launch_ros.actions.LoadComposableNodes" {
                    entries.push(entry(Action::Node {
                        package: field("package"),
                        executable: field("executable")?,
                        name: field("name"),
                        namespace: field("namespace"),
                    }));
                }
                if let Some(components) = kw("composable_node_descriptions") {
                    entries.extend(self.eval(components).sequence()?);
                }
                entries
            }
            "launch_ros.descriptions.ComposableNode" => vec![entry(Action::Component {
                package: field("package")?,
                plugin: field("plugin")?,
                name: field("name"),
            })],
            // These leaf actions cannot introduce nodes, arguments or includes.
            "launch.actions.LogInfo"
            | "launch.actions.SetEnvironmentVariable"
            | "launch.actions.SetLaunchConfiguration"
            | "launch_ros.actions.PushROSNamespace"
            | "launch_ros.actions.PushRosNamespace"
            | "launch_ros.actions.SetParameter"
            | "launch_ros.actions.SetRemap" => Vec::new(),
            "launch.launch_description_sources.PythonLaunchDescriptionSource"
            | "launch.launch_description_sources.AnyLaunchDescriptionSource" => {
                return Some(self.eval(first("launch_file_path")?));
            }
            "launch.substitutions.ThisLaunchFileDir" => {
                return Some(Term::Text(self.path.parent()?.display().to_string()));
            }
            "launch.substitutions.ThisLaunchFile" => {
                return Some(Term::Text(self.path.display().to_string()));
            }
            "launch_ros.substitutions.FindPackageShare"
            | "ament_index_python.packages.get_package_share_directory" => {
                let pkg = self
                    .eval(first("package").or_else(|| kw("package_name"))?)
                    .text()?;
                return Some(Term::Text(self.shares.get(&pkg)?.display().to_string()));
            }
            "os.path.dirname" => {
                let path = self.eval(args.find_positional(0)?).text()?;
                return Some(Term::Text(Path::new(&path).parent()?.display().to_string()));
            }
            "os.path.join" | "launch.substitutions.PathJoinSubstitution" => {
                let parts = if symbol == "os.path.join" {
                    args.args.iter().map(|e| self.eval(e)).collect()
                } else {
                    let Term::Sequence(items) = self.eval(first("substitutions")?) else {
                        return None;
                    };
                    items
                };
                let path: Option<PathBuf> = parts.into_iter().map(Term::text).collect();
                return Some(Term::Text(path?.display().to_string()));
            }
            _ => return None,
        };
        if let Some(condition) = kw("condition") {
            for item in &mut entries {
                item.conditions.insert(0, self.code(condition));
            }
        }
        Some(Term::Actions(entries))
    }
}
