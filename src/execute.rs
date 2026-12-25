//! `ExecuteFunc`'s name worked out as the map is built: what each call
//! names, when its argument's value can be told without running it (a
//! literal; `+` of those; a constant global, a local set once, of those;
//! `F.name` and `S.m.name` of a function and a struct's method of the
//! file: JassHelper's name of it, `s__S_m`), so it's a call of that
//! function like any other; a local set more than once, each time to a
//! told value, calls one of those (`either`) (go to definition,
//! references, rename, unused). One whose value is told only as the game
//! runs is `dynamic-execute-func`'s error: nothing can say what it
//! calls (so no function of no parameters can be told unused).

use std::collections::HashMap;

use parser_rs::{Diagnostic, Span};

use crate::ast::{Expr, ExprKind, FunctionDecl, Program, Stmt, StructMember, TopLevel};

/// One `ExecuteFunc` call: the name its argument comes to, if that's told
/// as the map is built, and the argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: Option<String>,
    /// The string the name is written as, when it's one literal (where it
    /// is, its quotes left out): a reference there, renamed with the
    /// function.
    pub literal: Option<Span>,
    /// When it isn't told: the text it surely begins and ends with
    /// (`"RaceMethods_" + id`: that and nothing).
    pub ends: (String, String),
    /// When it isn't told but its local is only ever set to told values:
    /// those, one of which it calls.
    pub either: Vec<String>,
    /// When it's a global, not a constant one (no local of the name), or a
    /// field (`spell.onEnd`: `.onEnd`), or an element of either: the
    /// project says what it holds ([`assignments`] of every file), so
    /// `dynamic-execute-func` is the project's to say.
    pub global: Option<String>,
    /// The argument.
    pub arg: Span,
    pub line: usize,
}

/// A value worked out: the string, and the literal it is when it's one.
struct Value {
    text: String,
    literal: Option<Span>,
}

/// Every `ExecuteFunc` call of `program`, in its functions and methods.
pub fn calls(program: &Program) -> Vec<Call> {
    let mut constants: HashMap<&str, &Expr> = HashMap::new();
    each_global(&program.items, &mut |g| {
        if g.is_constant
            && !g.is_array
            && let Some(e) = &g.initializer
        {
            constants.insert(&g.name, e);
        }
    });
    let named = Named::of(&program.items);
    let fields = fields(program);
    let mut out = Vec::new();
    each_function(&program.items, &mut |params, body| {
        let mut f = Locals::of(body);
        f.declared.extend(params.iter().map(|p| p.name.as_str()));
        f.named = &named;
        walk(body, &mut |name, args, line| {
            if name != "ExecuteFunc" || args.len() != 1 {
                return;
            }
            let v = value(&args[0], &constants, &f, 0);
            let told = v.is_some();
            let either = if told { Vec::new() } else { either(&args[0], &constants, &f) };
            // A field named alone in its struct's own code is a field.
            let global = holder(&args[0]).map(|n| if fields.contains(n.as_str()) && !f.declared.contains(n.as_str()) { format!(".{n}") } else { n }).filter(|n| !told && either.is_empty() && !f.declared.contains(n.as_str()) && !constants.contains_key(n.as_str()));
            let ends = if told || !either.is_empty() { Default::default() } else { (end(&args[0], true, &constants, &f), end(&args[0], false, &constants, &f)) };
            out.push(Call { ends, either, global, name: v.as_ref().map(|v| v.text.clone()), literal: v.and_then(|v| v.literal), arg: args[0].span, line });
        });
    });
    out
}

/// JassHelper's names of `program`'s structs' methods (`s__S_m`): functions
/// of the built script, for `ExecuteFunc("s__S_m")`.
pub fn lowered(program: &Program) -> Vec<String> {
    Named::of(&program.items).methods.into_iter().map(|(s, m)| format!("s__{s}_{m}")).collect()
}

/// What keeps the value `e` reads: a global (its name) or a field (`.` and
/// its name, any struct's), an element's its array's.
fn holder(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Var(n) => Some(n.clone()),
        ExprKind::Member(_, n) => Some(format!(".{n}")),
        ExprKind::ArrayAccess(n, _) => Some(n.clone()),
        ExprKind::Index(a, _) => holder(a),
        _ => None,
    }
}

/// Every value `program` gives a global or a field (its initializer, each
/// `set` where no local hides it; an array's elements all the array's):
/// the global (a field as `.name`, any struct's), and the value when it's
/// told as the map is built (`None`: only as the game runs; `null` is `""`).
pub fn assignments(program: &Program) -> Vec<(String, Option<String>)> {
    let mut constants: HashMap<&str, &Expr> = HashMap::new();
    let mut out = Vec::new();
    let empty = Locals::none();
    each_global(&program.items, &mut |g| {
        if g.is_constant && !g.is_array && let Some(e) = &g.initializer {
            constants.insert(&g.name, e);
        }
    });
    each_global(&program.items, &mut |g| {
        if !g.is_constant && !g.is_array && g.type_name == "string" && let Some(e) = &g.initializer {
            out.push((g.name.clone(), text(e, &constants, &empty)));
        }
    });
    each_field(&program.items, &mut |g| {
        if g.type_name == "string" && let Some(e) = &g.initializer {
            out.push((format!(".{}", g.name), text(e, &constants, &empty)));
        }
    });
    let fields = fields(program);
    let named = Named::of(&program.items);
    each_function(&program.items, &mut |params, body| {
        let mut f = Locals::of(body);
        f.declared.extend(params.iter().map(|p| p.name.as_str()));
        f.named = &named;
        // `+=` makes a value no one wrote.
        fn sets<'a>(stmts: &'a [Stmt], out: &mut Vec<(String, Option<&'a Expr>)>) {
            for s in stmts {
                match s {
                    Stmt::Set { name, op, value, .. } => out.push((name.clone(), op.is_none().then_some(value))),
                    Stmt::SetMember { target, op, value, .. } => out.extend(holder(target).map(|h| (h, op.is_none().then_some(value)))),
                    Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                        branches.iter().for_each(|(_, b)| sets(b, out));
                        else_branch.iter().for_each(|b| sets(b, out));
                    }
                    Stmt::Loop { body, .. } => sets(body, out),
                    Stmt::Debug { stmt, .. } => sets(std::slice::from_ref(stmt), out),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        sets(body, &mut found);
        for (n, v) in found.into_iter().filter(|(n, _)| !f.declared.contains(n.as_str())) {
            let v = v.and_then(|v| text(v, &constants, &f));
            // A field named alone in its struct's own code, too.
            if !n.starts_with('.') && fields.contains(n.as_str()) {
                out.push((format!(".{n}"), v.clone()));
            }
            out.push((n, v));
        }
    });
    out
}

/// The functions and structs' methods `program` declares: what `F.name`
/// and `S.m.name` name.
#[derive(Default)]
struct Named<'a> {
    functions: std::collections::HashSet<&'a str>,
    methods: std::collections::HashSet<(&'a str, &'a str)>,
}

impl<'a> Named<'a> {
    fn of(items: &'a [TopLevel]) -> Self {
        let mut n = Named::default();
        fn scan<'a>(items: &'a [TopLevel], n: &mut Named<'a>) {
            for item in items {
                match item {
                    TopLevel::Function(f) => {
                        n.functions.insert(&f.sig.name);
                    }
                    TopLevel::Library(l) => scan(&l.items, n),
                    TopLevel::StaticIf { .. } => item.static_if_items().for_each(|i| scan(std::slice::from_ref(i), n)),
                    TopLevel::Struct(s) => {
                        for m in crate::ast::all_members(&s.members) {
                            if let StructMember::Method(md) = m {
                                n.methods.insert((&s.name, &md.sig.name));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        scan(items, &mut n);
        n
    }
}

/// The told values a local `e` names may hold, when every value it's set
/// to (where declared, and each `set`) is told; else none.
fn either(e: &Expr, constants: &HashMap<&str, &Expr>, locals: &Locals) -> Vec<String> {
    let ExprKind::Var(n) = &e.kind else { return Vec::new() };
    let Some(values) = locals.many.get(n.as_str()) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for v in values {
        match value(v, constants, locals, 1) {
            Some(v) if !out.contains(&v.text) => out.push(v.text),
            Some(_) => {}
            None => return Vec::new(),
        }
    }
    out
}

/// `dynamic-execute-func`: an `ExecuteFunc` whose name is told only as the
/// game runs.
pub fn check(program: &Program, diags: &mut Vec<Diagnostic>) {
    for c in calls(program).into_iter().filter(|c| c.name.is_none() && c.either.is_empty() && c.global.is_none()) {
        diags.push(
            Diagnostic::error(
                parser_rs::rule::DYNAMIC_EXECUTE_FUNC,
                "ExecuteFunc of a name told only as the game runs: which function it calls can't be known (a literal, or constants and locals set once of literals, can)",
                c.line,
            )
            .at(c.arg),
        );
    }
}

/// A function's locals set once (where declared, never `set`): each its
/// value; those set more (not arrays): every value they're set to.
struct Locals<'a> {
    once: HashMap<&'a str, &'a Expr>,
    many: HashMap<&'a str, Vec<&'a Expr>>,
    /// Every local and parameter of the function: what hides a global.
    declared: std::collections::HashSet<&'a str>,
    named: &'a Named<'a>,
}

static NO_NAMES: std::sync::LazyLock<Named<'static>> = std::sync::LazyLock::new(Named::default);

impl<'a> Locals<'a> {
    fn none() -> Self {
        Locals { once: HashMap::new(), many: HashMap::new(), declared: Default::default(), named: &NO_NAMES }
    }

    fn of(body: &'a [Stmt]) -> Self {
        let mut declared: HashMap<&'a str, Option<&'a Expr>> = HashMap::new();
        let mut set: Vec<(&'a str, Option<&'a Expr>)> = Vec::new();
        fn scan<'a>(stmts: &'a [Stmt], declared: &mut HashMap<&'a str, Option<&'a Expr>>, set: &mut Vec<(&'a str, Option<&'a Expr>)>) {
            for s in stmts {
                match s {
                    Stmt::Local { name, initializer, is_array, .. } => {
                        declared.insert(name, if *is_array { None } else { initializer.as_ref() });
                    }
                    Stmt::Set { name, index, value, .. } => set.push((name, index.is_none().then_some(value))),
                    Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                        branches.iter().for_each(|(_, b)| scan(b, declared, set));
                        else_branch.iter().for_each(|b| scan(b, declared, set));
                    }
                    Stmt::Loop { body, .. } => scan(body, declared, set),
                    Stmt::Debug { stmt, .. } => scan(std::slice::from_ref(stmt), declared, set),
                    _ => {}
                }
            }
        }
        scan(body, &mut declared, &mut set);
        let mut many: HashMap<&'a str, Vec<&'a Expr>> = HashMap::new();
        let mut broken: Vec<&'a str> = Vec::new();
        for (n, v) in &set {
            if !declared.contains_key(n) {
                continue;
            }
            match v {
                Some(v) => many.entry(n).or_default().push(v),
                None => broken.push(n),
            }
        }
        for (n, init) in &declared {
            match (many.get_mut(n), init) {
                (Some(vs), Some(init)) => vs.insert(0, init),
                // Not set where declared: read before a set, the game
                // stops the thread, so the sets are all it holds.
                _ => {}
            }
        }
        for n in broken {
            many.remove(n);
        }
        let names = declared.keys().copied().collect();
        let once = declared.into_iter().filter(|(n, _)| !set.iter().any(|(s, _)| s == n)).filter_map(|(n, e)| Some((n, e?))).collect();
        Locals { once, many, declared: names, named: &NO_NAMES }
    }
}

/// The text `e`, whose value isn't told, begins (`first`) or ends with.
fn end(e: &Expr, first: bool, constants: &HashMap<&str, &Expr>, locals: &Locals) -> String {
    match &e.kind {
        ExprKind::Binary(a, crate::ast::BinOp::Add, b) => {
            let side = if first { a } else { b };
            value(side, constants, locals, 0).map_or_else(|| end(side, first, constants, locals), |v| v.text)
        }
        _ => String::new(),
    }
}

/// [`value`]'s text, `null` as `""`: neither calls anything.
fn text(e: &Expr, constants: &HashMap<&str, &Expr>, locals: &Locals) -> Option<String> {
    match e.kind {
        ExprKind::Null => Some(String::new()),
        _ => value(e, constants, locals, 0).map(|v| v.text),
    }
}

/// `e`'s string value, if it's told as the map is built.
fn value(e: &Expr, constants: &HashMap<&str, &Expr>, locals: &Locals, depth: usize) -> Option<Value> {
    if depth > 16 {
        return None;
    }
    match &e.kind {
        ExprKind::StringLiteral(s) => {
            // Its text between the quotes, when it's written as it is (no escapes).
            let inner = Span::new(e.span.start_line, e.span.start_col + 1, e.span.end_line, e.span.end_col.saturating_sub(1));
            let plain = e.span.start_line == e.span.end_line && e.span.end_col.saturating_sub(e.span.start_col) == s.chars().count() + 2;
            Some(Value { text: s.clone(), literal: plain.then_some(inner) })
        }
        ExprKind::Binary(a, crate::ast::BinOp::Add, b) => {
            let (a, b) = (value(a, constants, locals, depth + 1)?, value(b, constants, locals, depth + 1)?);
            Some(Value { text: a.text + &b.text, literal: None })
        }
        // A local first: it hides a global of its name.
        ExprKind::Var(n) => match locals.once.get(n.as_str()) {
            Some(init) => value(init, constants, locals, depth + 1),
            None if locals.many.contains_key(n.as_str()) => None,
            None => value(constants.get(n.as_str())?, constants, &Locals::none(), depth + 1),
        },
        // `F.name`, `S.m.name`: the name the build gives it (JassHelper's).
        ExprKind::Member(o, name) if name == "name" => {
            let local = |n: &str| locals.once.contains_key(n) || locals.many.contains_key(n);
            let text = match &o.kind {
                ExprKind::Var(f) if !local(f) && locals.named.functions.contains(f.as_str()) => f.clone(),
                ExprKind::Member(s, m) => match &s.kind {
                    ExprKind::Var(s) if !local(s) && locals.named.methods.contains(&(s.as_str(), m.as_str())) => format!("s__{s}_{m}"),
                    _ => return None,
                },
                _ => return None,
            };
            Some(Value { text, literal: None })
        }
        _ => None,
    }
}

fn each_global<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a crate::ast::GlobalDecl)) {
    for item in items {
        match item {
            TopLevel::Globals(g) => g.iter().for_each(&mut *f),
            TopLevel::Global(g) => f(g),
            TopLevel::Library(l) => each_global(&l.items, f),
            TopLevel::StaticIf { .. } => each_global_refs(item.static_if_items(), f),
            _ => {}
        }
    }
}

/// The names of the structs' and modules' fields.
fn fields(program: &Program) -> std::collections::HashSet<&str> {
    let mut out = std::collections::HashSet::new();
    each_field(&program.items, &mut |g| {
        out.insert(g.name.as_str());
    });
    out
}

/// Each field of the structs and modules.
fn each_field<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a crate::ast::GlobalDecl)) {
    for item in items {
        let members = match item {
            TopLevel::Struct(s) => &s.members,
            TopLevel::Module(t) => &t.members,
            TopLevel::Library(l) => {
                each_field(&l.items, f);
                continue;
            }
            TopLevel::StaticIf { .. } => {
                item.static_if_items().for_each(|i| each_field(std::slice::from_ref(i), f));
                continue;
            }
            _ => continue,
        };
        for m in crate::ast::all_members(members) {
            if let StructMember::Field(g) = m {
                f(g);
            }
        }
    }
}

fn each_global_refs<'a>(items: impl Iterator<Item = &'a TopLevel>, f: &mut impl FnMut(&'a crate::ast::GlobalDecl)) {
    for item in items {
        each_global(std::slice::from_ref(item), f);
    }
}

/// Each function's and method's parameters and body.
fn each_function<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a [crate::ast::Param], &'a [Stmt])) {
    for item in items {
        match item {
            TopLevel::Function(FunctionDecl { sig, body }) => f(&sig.params, body),
            TopLevel::Library(l) => each_function(&l.items, f),
            TopLevel::StaticIf { .. } => {
                for i in item.static_if_items() {
                    each_function(std::slice::from_ref(i), f);
                }
            }
            TopLevel::Struct(s) => methods(&s.members, f),
            TopLevel::Module(t) => methods(&t.members, f),
            _ => {}
        }
    }
}

fn methods<'a>(members: &'a [StructMember], f: &mut impl FnMut(&'a [crate::ast::Param], &'a [Stmt])) {
    for m in crate::ast::all_members(members) {
        if let StructMember::Method(md) = m
            && let Some(body) = &md.body
        {
            f(&md.sig.params, body);
        }
    }
}

/// Every call in `stmts` (statements' and expressions'): its name, its
/// arguments, its line.
fn walk<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a str, &'a [Expr], usize)) {
    fn expr<'a>(e: &'a Expr, line: usize, f: &mut impl FnMut(&'a str, &'a [Expr], usize)) {
        if let ExprKind::Call(n, args) = &e.kind {
            f(n, args, line);
        }
        for c in e.children() {
            expr(c, line, f);
        }
    }
    for s in stmts {
        match s {
            Stmt::Call { name, args, line, .. } => {
                f(name, args, *line);
                args.iter().for_each(|a| expr(a, *line, f));
            }
            Stmt::Local { initializer, line, .. } => initializer.iter().for_each(|e| expr(e, *line, f)),
            Stmt::Set { index, value, line, .. } => {
                index.iter().for_each(|e| expr(e, *line, f));
                expr(value, *line, f);
            }
            Stmt::If { branches, else_branch, line, .. } | Stmt::StaticIf { branches, else_branch, line, .. } => {
                for (c, b) in branches {
                    expr(c, *line, f);
                    walk(b, f);
                }
                else_branch.iter().for_each(|b| walk(b, f));
            }
            Stmt::Loop { body, .. } => walk(body, f),
            Stmt::ExitWhen { cond, line } => expr(cond, *line, f),
            Stmt::Return { value, line } => value.iter().for_each(|e| expr(e, *line, f)),
            Stmt::Debug { stmt, .. } => walk(std::slice::from_ref(stmt), f),
            Stmt::SetMember { target, index, value, line, .. } => {
                expr(target, *line, f);
                index.iter().for_each(|e| expr(e, *line, f));
                expr(value, *line, f);
            }
            Stmt::CallMethod { call, line, .. } => expr(call, *line, f),
        }
    }
}

#[cfg(test)]
#[path = "execute.test.rs"]
mod tests;
