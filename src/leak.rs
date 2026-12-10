//! Locals left holding handles. The game's VM lets go of a function's
//! parameters' handles at its return, not its locals': a local of a type
//! going back to `handle` that still holds one when its function returns
//! keeps the object's id from ever being given again (the game's leak).
//!
//! - Strict JASS (the game's own, a map's `war3map.j`): such a local is an
//!   error, `handle-leak` ([`leaks`]): nothing builds it again to null
//!   it.
//! - jass-vm (every other file): wc3-build's `null_handles` nulls them in
//!   the game's JASS it makes, and wc3-run's VM lets go of everything, so
//!   the code's own nulls right before a return or the function's end are
//!   `redundant-null` ([`redundant_nulls`]), which the fix of the name
//!   removes.

use std::collections::{HashMap, HashSet};

use crate::ast::{Expr, ExprKind, FunctionDecl, Stmt};

/// A local's state on a way through its function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    No,
    Yes,
}

type State = HashMap<String, Held>;

fn join(a: &State, b: &State) -> State {
    let mut out = a.clone();
    for (k, v) in b {
        if *v == Held::Yes {
            out.insert(k.clone(), Held::Yes);
        }
    }
    out
}

/// Each local of `f` of a handle's type (`handle(type)`) that may still
/// hold one where the function returns or ends: (its name, its type, its
/// declaration's line, the line of the first return it's held at, or
/// `None` for the function's end).
pub fn leaks(f: &FunctionDecl, handle: &dyn Fn(&str) -> bool) -> Vec<(String, String, usize, Option<usize>)> {
    let mut locals: HashMap<String, (String, usize)> = HashMap::new();
    each(&f.body, &mut |s| {
        if let Stmt::Local { type_name, is_array: false, name, line, .. } = s
            && handle(type_name)
        {
            locals.entry(name.clone()).or_insert((type_name.clone(), *line));
        }
    });
    if locals.is_empty() {
        return Vec::new();
    }
    let mut at: HashMap<String, Option<usize>> = HashMap::new();
    let mut state = State::new();
    let mut flow = Flow { locals: &locals, at: &mut at, exits: Vec::new() };
    let end = flow.block(&f.body, &mut state);
    if let Some(end) = end {
        flow.exit(&end, None);
    }
    let mut out: Vec<(String, String, usize, Option<usize>)> = at.into_iter().map(|(n, r)| (n.clone(), locals[&n].0.clone(), locals[&n].1, r)).collect();
    out.sort_by_key(|(_, _, l, _)| *l);
    out
}

struct Flow<'a> {
    locals: &'a HashMap<String, (String, usize)>,
    /// Each local found held, where first.
    at: &'a mut HashMap<String, Option<usize>>,
    /// The states at the `exitwhen`s of the loops being walked.
    exits: Vec<Vec<State>>,
}

impl Flow<'_> {
    fn exit(&mut self, s: &State, line: Option<usize>) {
        for (k, v) in s {
            if *v == Held::Yes {
                self.at.entry(k.clone()).or_insert(line);
            }
        }
    }

    fn set(&self, s: &mut State, name: &str, value: Option<&Expr>) {
        if self.locals.contains_key(name) {
            let held = value.is_some_and(|v| !matches!(v.kind, ExprKind::Null));
            s.insert(name.to_string(), if held { Held::Yes } else { Held::No });
        }
    }

    /// The state after `body` (`None`: no way goes past it, a return).
    fn block(&mut self, body: &[Stmt], s: &mut State) -> Option<State> {
        for st in body {
            match st {
                Stmt::Local { name, initializer, .. } => self.set(s, name, initializer.as_ref()),
                Stmt::Set { name, index: None, value, op: None, .. } => self.set(s, name, Some(value)),
                Stmt::Return { line, .. } => {
                    // What it returns is read before the VM lets go: a local
                    // returned is held all the same.
                    self.exit(s, Some(*line));
                    return None;
                }
                Stmt::If { branches, else_branch, .. } => {
                    let mut after: Option<State> = None;
                    for (_, b) in branches {
                        let mut here = s.clone();
                        if let Some(a) = self.block(b, &mut here) {
                            after = Some(after.map_or(a.clone(), |x| join(&x, &a)));
                        }
                    }
                    let mut here = s.clone();
                    let rest = match else_branch {
                        Some(b) => self.block(b, &mut here),
                        None => Some(here),
                    };
                    if let Some(a) = rest {
                        after = Some(after.map_or(a.clone(), |x| join(&x, &a)));
                    }
                    *s = after?;
                }
                Stmt::Loop { body, .. } => {
                    // Twice round: what the first leaves held seen by the second.
                    self.exits.push(Vec::new());
                    let mut here = s.clone();
                    for _ in 0..2 {
                        let start = here.clone();
                        match self.block(body, &mut here) {
                            Some(a) => here = join(&start, &a),
                            None => break,
                        }
                    }
                    let outs = self.exits.pop().unwrap_or_default();
                    let mut it = outs.into_iter();
                    *s = it.next()?;
                    for o in it {
                        *s = join(s, &o);
                    }
                }
                Stmt::ExitWhen { .. } => {
                    if let Some(e) = self.exits.last_mut() {
                        e.push(s.clone());
                    }
                }
                Stmt::Debug { stmt, .. } => {
                    let mut here = s.clone();
                    if let Some(a) = self.block(std::slice::from_ref(stmt), &mut here) {
                        *s = join(s, &a);
                    }
                }
                _ => {}
            }
        }
        Some(s.clone())
    }
}

/// Each `set v = null` of `f`'s own local or parameter (not an array's
/// element) right before a `return` or the function's end, only other
/// such sets between (the return not reading `v`): (its line, `v`). A
/// parameter's never was needed; a local's is the build's (for the game's
/// VM) or no one's (wc3-run's).
pub fn redundant_nulls(f: &FunctionDecl) -> Vec<(usize, String)> {
    let mut own: HashSet<&str> = f.sig.params.iter().map(|p| p.name.as_str()).collect();
    each(&f.body, &mut |s| {
        if let Stmt::Local { name, is_array: false, .. } = s {
            own.insert(name.as_str());
        }
    });
    let mut out = Vec::new();
    tails(&f.body, true, &own, &mut out);
    out.sort();
    out
}

/// The null runs of `body` before its returns (and its end when `last`:
/// the function's own body).
fn tails(body: &[Stmt], last: bool, own: &HashSet<&str>, out: &mut Vec<(usize, String)>) {
    let run = |end: usize, reads: Option<&Expr>, out: &mut Vec<(usize, String)>| {
        for st in body[..end].iter().rev() {
            match st {
                Stmt::Set { name, index: None, op: None, value, line, .. } if matches!(value.kind, ExprKind::Null) && own.contains(name.as_str()) => {
                    if reads.is_none_or(|e| !mentions(e, name)) {
                        out.push((*line, name.clone()));
                    }
                }
                _ => break,
            }
        }
    };
    for (k, st) in body.iter().enumerate() {
        match st {
            Stmt::Return { value, .. } => run(k, value.as_ref(), out),
            Stmt::If { branches, else_branch, .. } => {
                for (_, b) in branches {
                    tails(b, false, own, out);
                }
                if let Some(b) = else_branch {
                    tails(b, false, own, out);
                }
            }
            Stmt::Loop { body, .. } => tails(body, false, own, out),
            _ => {}
        }
    }
    if last && !matches!(body.last(), Some(Stmt::Return { .. })) {
        run(body.len(), None, out);
    }
}

fn mentions(e: &Expr, v: &str) -> bool {
    matches!(&e.kind, ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) if n == v) || e.children().into_iter().any(|c| mentions(c, v))
}

/// Every statement, nested ones too.
fn each<'a>(body: &'a [Stmt], f: &mut impl FnMut(&'a Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                branches.iter().for_each(|(_, b)| each(b, f));
                else_branch.iter().for_each(|b| each(b, f));
            }
            Stmt::Loop { body, .. } => each(body, f),
            Stmt::Debug { stmt, .. } => each(std::slice::from_ref(stmt), f),
            _ => {}
        }
    }
}

/// The types of `types` (name → what it extends) that go back to `handle`.
pub fn handle_types(types: &HashMap<String, String>) -> HashSet<String> {
    let mut out: HashSet<String> = HashSet::from(["handle".to_string()]);
    for name in types.keys() {
        let mut t = name.as_str();
        for _ in 0..64 {
            if t == "handle" {
                out.insert(name.clone());
                break;
            }
            match types.get(t) {
                Some(up) => t = up,
                None => break,
            }
        }
    }
    out
}

/// Every function and method of `items` (libraries', structs', modules').
fn functions(items: &[crate::ast::TopLevel], out: &mut Vec<FunctionDecl>) {
    use crate::ast::{MethodDecl, StructMember, TopLevel};
    for item in items {
        match item {
            TopLevel::Function(f) => out.push(f.clone()),
            TopLevel::Library(l) => functions(&l.items, out),
            TopLevel::StaticIf { .. } => functions(&item.static_if_items().cloned().collect::<Vec<_>>(), out),
            TopLevel::Struct(crate::ast::StructDecl { members, .. }) | TopLevel::Module(crate::ast::TypeDecl { members, .. }) => {
                for m in crate::ast::all_members(members) {
                    if let StructMember::Method(MethodDecl { sig, body: Some(body), .. }) = m {
                        out.push(FunctionDecl { sig: sig.clone(), body: body.clone() });
                    }
                }
            }
            _ => {}
        }
    }
}

/// `handle-leak` of strict JASS `program`: its types and `env`'s (the
/// game's `common.j`, the rest of the code) tell what's a handle's.
pub fn check(program: &crate::ast::Program, env: &[&crate::names::Declarations]) -> Vec<parser_rs::Diagnostic> {
    let mut types: HashMap<String, String> = HashMap::new();
    for d in env {
        types.extend(d.types.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    types.extend(crate::names::Declarations::of(program).types);
    let handles = handle_types(&types);
    let mut fs = Vec::new();
    functions(&program.items, &mut fs);
    let mut out = Vec::new();
    for f in &fs {
        for (name, ty, line, at) in leaks(f, &|t| handles.contains(t)) {
            let when = match at {
                Some(r) => format!("at the return on line {r}"),
                None => "when its function ends".into(),
            };
            out.push(parser_rs::Diagnostic::error(
                parser_rs::rule::HANDLE_LEAK,
                format!("local '{name}' ({ty}) may still hold its handle {when}: the game's VM keeps the object's id (set it to null before)"),
                line,
            ));
        }
    }
    out
}

/// `redundant-null` of jass-vm's `program`.
pub fn redundant(program: &crate::ast::Program) -> Vec<parser_rs::Diagnostic> {
    let mut fs = Vec::new();
    functions(&program.items, &mut fs);
    let mut out = Vec::new();
    for f in &fs {
        for (line, name) in redundant_nulls(f) {
            out.push(parser_rs::Diagnostic::warning(parser_rs::rule::REDUNDANT_NULL, format!("'{name}' set to null before the function leaves: the build does it where the game needs it"), line));
        }
    }
    out
}

#[cfg(test)]
#[path = "leak.test.rs"]
mod tests;
