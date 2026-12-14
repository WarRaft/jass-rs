use crate::ast::*;
use std::collections::{HashMap, HashSet};

pub use parser_rs::{Diagnostic, Level};
use parser_rs::{rule, Fix};

#[path = "lint_game.rs"]
mod game;
pub use game::{hex_rawcode, rawcode_bytes_at, unsafe_rawcode};

/// What some rules need beyond the program: its source (`number-overflow`
/// reads how a number is written), the game's limits for strings
/// (`long-string`, in bytes; 0: none), which UjAPI and Reforged raise.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    pub source: Option<&'a str>,
    /// A string literal's bytes at most (vanilla: 1023).
    pub string_limit: usize,
    /// A concatenation of string literals' bytes at most (vanilla: 4092).
    pub concat_limit: usize,
    /// Strict JASS (the game's own): `redundant-null` isn't said (its
    /// nulls are needed: `handle-leak`, [`crate::leak`]).
    pub strict: bool,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options { source: None, string_limit: 1023, concat_limit: 4092, strict: false }
    }
}

/// Runs every lint rule over a parsed program and returns the diagnostics
/// found, sorted by source line.
pub fn lint(program: &Program) -> Vec<Diagnostic> {
    lint_with(program, &Options::default())
}

/// [`lint`], with `options`.
pub fn lint_with(program: &Program, options: &Options) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    game::check(program, options, &mut diags);
    check_duplicate_top_level_names(program, &mut diags);
    check_declaration_order(program, &mut diags);
    check_calls_before_declarations(program, &mut diags);
    check_duplicate_global_names(program, &mut diags);
    lint_items(&program.items, &mut diags);
    crate::execute::check(program, &mut diags);
    if !options.strict {
        diags.extend(crate::leak::redundant(program));
    }
    diags.extend(crate::alive::lint(program));
    diags.extend(crate::boolean::lint(program));
    diags.extend(crate::chain::lint(program));
    if let Some(src) = options.source {
        diags.extend(crate::constant::lint(program, src));
    }
    for f in crate::inline::empty(program) {
        diags.push(Diagnostic::warning(parser_rs::rule::EMPTY_FUNCTION, format!("function '{}' has nothing in it", f.sig.name), f.sig.line));
    }
    diags.sort_by_key(|d| d.line);
    diags
}

/// The rules of each function, at the top level, in vJASS's libraries and
/// scopes and as its structs' and modules' methods.
fn lint_items(items: &[TopLevel], diags: &mut Vec<Diagnostic>) {
    for item in items {
        match item {
            TopLevel::Function(f) => {
                check_signature(&f.sig, "function", diags);
                check_keywords(&f.body, diags);
                check_function(f, None, diags);
            }
            TopLevel::Native(sig) => check_signature(sig, "native", diags),
            // Zinc blocks are linted by Zinc's own rules.
            TopLevel::Zinc(block) => diags.extend(zinc_rs::lint(&block.program)),
            TopLevel::Stmt(s) => diags.push(Diagnostic::error(rule::STATEMENT_OUTSIDE_FUNCTION, top_level_stmt_message(s), s.line())),
            TopLevel::Library(l) => lint_items(&l.items, diags),
            TopLevel::StaticIf { .. } => lint_items(&item.static_if_items().cloned().collect::<Vec<_>>(), diags),
            TopLevel::Struct(StructDecl { members, .. }) | TopLevel::Module(TypeDecl { members, .. }) => {
                if let TopLevel::Struct(st) = item
                    && st.extends.as_deref() == Some("array")
                {
                    check_array_struct(st, diags);
                }
                let bare = bare_members(item, members);
                for m in all_members(members) {
                    if let StructMember::Method(MethodDecl { sig, body: Some(body), .. }) = m {
                        let f = FunctionDecl { sig: sig.clone(), body: body.clone() };
                        check_signature(&f.sig, "method", diags);
                        check_keywords(&f.body, diags);
                        check_function(&f, Some(&bare), diags);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What a struct `extends array` can't have of its own (`array-struct`;
/// what its modules give it is `names`'s, which sees them): a member's
/// default value, an array member, `onDestroy`. A static member's value is
/// a global's: allowed.
fn check_array_struct(st: &StructDecl, diags: &mut Vec<Diagnostic>) {
    use crate::array_struct as says;
    for m in all_members(&st.members) {
        match m {
            StructMember::Field(g) if !g.modifiers.is_static => {
                if g.initializer.is_some() {
                    diags.push(Diagnostic::error(rule::ARRAY_STRUCT, says::default_value(&st.name, &g.name, None), g.line));
                }
                if g.is_array {
                    diags.push(Diagnostic::error(rule::ARRAY_STRUCT, says::array_member(&st.name, &g.name, None), g.line));
                }
            }
            StructMember::Method(me) if !me.sig.modifiers.is_static && me.sig.name == "onDestroy" => {
                diags.push(Diagnostic::error(rule::ARRAY_STRUCT, says::on_destroy(&st.name, None), me.sig.line));
            }
            _ => {}
        }
    }
}

fn check_duplicate_global_names(program: &Program, diags: &mut Vec<Diagnostic>) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for item in &program.items {
        let decls = match item {
            TopLevel::Globals(decls) => decls.as_slice(),
            TopLevel::Global(d) => std::slice::from_ref(d),
            _ => continue,
        };
        {
            for d in decls {
                if let Some(&first) = seen.get(&d.name) {
                    diags.push(Diagnostic::error(rule::DUPLICATE_DECLARATION, 
                        format!(
                            "duplicate global variable '{}' (first declared at line {first})",
                            d.name
                        ),
                        d.line,
                    ));
                } else {
                    seen.insert(d.name.clone(), d.line);
                }
            }
        }
    }
}

/// Why a statement can't stand at the top level, and what to do instead.
fn top_level_stmt_message(s: &Stmt) -> String {
    let keyword = match s {
        Stmt::Local { .. } => {
            return "'local' outside a function: drop 'local' to declare a global, \
                    or move it into a function"
                .to_string();
        }
        Stmt::Set { .. } => "set",
        Stmt::Call { .. } => "call",
        Stmt::If { .. } => "if",
        Stmt::Loop { .. } => "loop",
        Stmt::ExitWhen { .. } => "exitwhen",
        Stmt::Return { .. } => "return",
        Stmt::Debug { stmt, .. } => return top_level_stmt_message(stmt),
        Stmt::SetMember { .. } => "set",
        Stmt::CallMethod { .. } => "call",
        Stmt::StaticIf { .. } => "static if",
    };
    format!("'{keyword}' statement outside a function: move it into a function")
}

/// The functions the build merges when there are several, as the game
/// knows them: `main` and `config`, each taking and returning nothing.
pub const MERGED_FUNCTIONS: [&str; 2] = ["main", "config"];

/// Is `sig` a function the build merges with the others of its name
/// ([`MERGED_FUNCTIONS`])?
pub fn is_merged(sig: &FunctionSig) -> bool {
    MERGED_FUNCTIONS.contains(&sig.name.as_str()) && sig.params.is_empty() && sig.returns.is_none()
}

/// `duplicate-declaration`, and `merged-function`: `main` and `config`
/// may be declared any number of times, and the build merges them into
/// one, each one's statements in their order; the game reads one.
fn check_duplicate_top_level_names(program: &Program, diags: &mut Vec<Diagnostic>) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for item in &program.items {
        let (name, line) = match item {
            TopLevel::Function(f) => (&f.sig.name, f.sig.line),
            TopLevel::Native(sig) => (&sig.name, sig.line),
            _ => continue,
        };
        let first = seen.get(name).copied();
        if let (Some(first), TopLevel::Function(f)) = (first, item)
            && is_merged(&f.sig)
            && program.items.iter().any(|i| matches!(i, TopLevel::Function(g) if g.sig.line == first && is_merged(&g.sig)))
        {
            diags.push(Diagnostic::error(
                rule::MERGED_FUNCTION,
                format!("another '{name}' (the first at line {first}): the build merges them into one, the game reads one"),
                line,
            ));
            continue;
        }
        // Another function of the name with other parameters: an overload
        // (jass-vm's; the game has none, `function-overload`).
        let params = |i: &TopLevel| match i {
            TopLevel::Function(f) => Some(f.sig.params.iter().map(|p| p.type_name.clone()).collect::<Vec<_>>()),
            _ => None,
        };
        let mine = params(item);
        let same_params = program.items.iter().any(|i| matches!(i, TopLevel::Function(g) if g.sig.name == *name && g.sig.line != line && Some(g.sig.params.iter().map(|p| p.type_name.clone()).collect::<Vec<_>>()) == mine && g.sig.line < line));
        // `main` and `config`: the game's to call, never overloads.
        let entry = matches!(name.as_str(), "main" | "config");
        if first.is_some() && mine.is_some() && !same_params && !entry && program.items.iter().any(|i| matches!(i, TopLevel::Function(g) if g.sig.name == *name && g.sig.line == first.unwrap_or(0))) {
            diags.push(Diagnostic::error(
                rule::FUNCTION_OVERLOAD,
                format!("another '{name}' with other parameters (the first at line {}): an overload, which the game doesn't have (the build names each its own)", first.unwrap_or(0)),
                line,
            ));
            continue;
        }
        if let Some(first) = first {
            diags.push(Diagnostic::error(rule::DUPLICATE_DECLARATION, 
                format!("duplicate function '{name}' (first declared at line {first})"),
                line,
            ));
        } else {
            seen.insert(name.clone(), line);
        }
    }
}

/// `declaration-after-function` and `global-outside-globals`: the game
/// reads declarations (`type`, `globals`, `native`) only before the first
/// function, and variables only inside `globals`. This toolchain accepts
/// both anywhere at the top level. An empty `globals` block has no line to
/// report and declares nothing, so it isn't reported.
/// `call-before-declaration`: the game knows a function (or a native) only
/// from its declaration down, so a call of one, or `function X`, above it
/// doesn't read; a function calling itself does. The top level only:
/// vJASS's libraries and structs are ordered by JassHelper, and a build
/// orders the functions of jass-vm.
fn check_calls_before_declarations(program: &Program, diags: &mut Vec<Diagnostic>) {
    let mut declared: HashMap<&str, (usize, usize)> = HashMap::new();
    for (i, item) in program.items.iter().enumerate() {
        let sig = match item {
            TopLevel::Function(f) => &f.sig,
            TopLevel::Native(sig) => sig,
            _ => continue,
        };
        declared.entry(sig.name.as_str()).or_insert((i, sig.line));
    }
    let mut check = |i: usize, name: &str, line: usize, span: Option<parser_rs::Span>, what: &str| {
        if let Some(&(at, decl_line)) = declared.get(name)
            && at > i
        {
            let d = Diagnostic::error(
                rule::CALL_BEFORE_DECLARATION,
                format!("'{name}' is {what} above its declaration (line {decl_line}): the game knows a function only from there down"),
                line,
            );
            diags.push(match span {
                Some(s) => d.at(s),
                None => d,
            });
        }
    };
    for (i, item) in program.items.iter().enumerate() {
        let mut exprs: Vec<&Expr> = Vec::new();
        let mut calls: Vec<(&str, usize)> = Vec::new();
        match item {
            TopLevel::Function(f) => stmts_exprs(&f.body, &mut exprs, &mut calls),
            TopLevel::Globals(decls) => exprs.extend(decls.iter().filter_map(|d| d.initializer.as_ref())),
            TopLevel::Global(d) => exprs.extend(d.initializer.as_ref()),
            _ => continue,
        }
        for (name, line) in calls {
            check(i, name, line, None, "called");
        }
        while let Some(e) = exprs.pop() {
            match &e.kind {
                ExprKind::Call(name, _) => check(i, name, e.span.start_line, Some(e.span), "called"),
                ExprKind::FuncRef(name) => check(i, name, e.span.start_line, Some(e.span), "named by 'function'"),
                _ => {}
            }
            exprs.extend(e.children());
        }
    }
}

/// Every expression of `body`'s statements (nested ones too), and the
/// calls written as statements (`call F()`: a name and a line).
fn stmts_exprs<'a>(body: &'a [Stmt], exprs: &mut Vec<&'a Expr>, calls: &mut Vec<(&'a str, usize)>) {
    for s in body {
        match s {
            Stmt::Local { initializer, .. } => exprs.extend(initializer.as_ref()),
            Stmt::Set { index, value, .. } => {
                exprs.extend(index.as_ref());
                exprs.push(value);
            }
            Stmt::SetMember { target, index, value, .. } => {
                exprs.push(target);
                exprs.extend(index.as_ref());
                exprs.push(value);
            }
            Stmt::Call { name, args, line, .. } => {
                calls.push((name, *line));
                exprs.extend(args);
            }
            Stmt::CallMethod { call, .. } => exprs.push(call),
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                for (cond, b) in branches {
                    exprs.push(cond);
                    stmts_exprs(b, exprs, calls);
                }
                if let Some(b) = else_branch {
                    stmts_exprs(b, exprs, calls);
                }
            }
            Stmt::Loop { body, .. } => stmts_exprs(body, exprs, calls),
            Stmt::ExitWhen { cond, .. } => exprs.push(cond),
            Stmt::Return { value, .. } => exprs.extend(value.as_ref()),
            Stmt::Debug { stmt, .. } => stmts_exprs(std::slice::from_ref(stmt), exprs, calls),
        }
    }
}

fn check_declaration_order(program: &Program, diags: &mut Vec<Diagnostic>) {
    let mut first_function: Option<usize> = None;
    for item in &program.items {
        let (what, line) = match item {
            TopLevel::Function(f) => {
                first_function.get_or_insert(f.sig.line);
                continue;
            }
            TopLevel::Global(d) => {
                diags.push(Diagnostic::error(
                    rule::GLOBAL_OUTSIDE_GLOBALS,
                    format!("global '{}' is declared outside 'globals ... endglobals', where the game doesn't read it", d.name),
                    d.line,
                ));
                (format!("global '{}'", d.name), d.line)
            }
            TopLevel::Globals(decls) => match decls.first() {
                Some(d) => ("'globals' block".to_string(), d.line),
                None => continue,
            },
            TopLevel::Native(sig) => (format!("native '{}'", sig.name), sig.line),
            TopLevel::TypeDef { name, line, .. } => (format!("type '{name}'"), *line),
            // vJASS's are gathered by JassHelper wherever they are.
            TopLevel::Stmt(_)
            | TopLevel::Zinc(_)
            | TopLevel::Library(_)
            | TopLevel::StaticIf { .. }
            | TopLevel::Struct(_)
            | TopLevel::Interface(_)
            | TopLevel::Module(_)
            | TopLevel::FunctionInterface(_)
            | TopLevel::Keyword { .. }
            | TopLevel::Hook { .. } => continue,
        };
        if let Some(f) = first_function {
            diags.push(Diagnostic::error(
                rule::DECLARATION_AFTER_FUNCTION,
                format!("{what} comes after a function (line {f}): the game reads declarations only before the first function"),
                line,
            ));
        }
    }
}

/// `implicit-keyword`: an assignment without `set`, a call without
/// `call`, a local without `local`. This toolchain reads them; the game
/// requires the keyword.
fn check_keywords(body: &[Stmt], diags: &mut Vec<Diagnostic>) {
    for s in body {
        match s {
            Stmt::Set { keyword: false, name, line, .. } => diags.push(Diagnostic::error(
                rule::IMPLICIT_KEYWORD,
                format!("the assignment to '{name}' leaves out 'set', which the game requires"),
                *line,
            )),
            Stmt::Call { keyword: false, name, line, .. } => diags.push(Diagnostic::error(
                rule::IMPLICIT_KEYWORD,
                format!("the call of '{name}' leaves out 'call', which the game requires"),
                *line,
            )),
            Stmt::Local { keyword: false, name, line, .. } => diags.push(Diagnostic::error(
                rule::IMPLICIT_KEYWORD,
                format!("the local '{name}' leaves out 'local', which the game requires"),
                *line,
            )),
            Stmt::SetMember { keyword: false, line, .. } => diags.push(Diagnostic::error(
                rule::IMPLICIT_KEYWORD,
                "the assignment to a member leaves out 'set', which the game requires",
                *line,
            )),
            Stmt::CallMethod { keyword: false, line, .. } => diags.push(Diagnostic::error(
                rule::IMPLICIT_KEYWORD,
                "the call of a method leaves out 'call', which the game requires",
                *line,
            )),
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                for (_, b) in branches {
                    check_keywords(b, diags);
                }
                if let Some(b) = else_branch {
                    check_keywords(b, diags);
                }
            }
            Stmt::Loop { body, .. } => check_keywords(body, diags),
            Stmt::Debug { stmt, .. } => check_keywords(std::slice::from_ref(stmt), diags),
            _ => {}
        }
    }
}

/// `implicit-signature`: `takes` / `returns` left out. This toolchain
/// reads them as `takes nothing` / `returns nothing`; the game requires
/// them written.
fn check_signature(sig: &FunctionSig, what: &str, diags: &mut Vec<Diagnostic>) {
    let missing = match (sig.has_takes, sig.has_returns) {
        (true, true) => return,
        (false, false) => "'takes nothing returns nothing'",
        (false, true) => "'takes nothing'",
        (true, false) => "'returns nothing'",
    };
    diags.push(Diagnostic::error(
        rule::IMPLICIT_SIGNATURE,
        format!("{what} '{}' leaves out {missing}, which the game requires", sig.name),
        sig.line,
    ));
}

/// The names a type's methods may write bare for `this`'s members: its
/// own that aren't static. `None`: any name may be one, as it has members
/// from elsewhere (a parent, a module it implements, the struct a module
/// is put in).
type BareMembers<'a> = Option<HashSet<&'a str>>;

fn bare_members<'a>(item: &TopLevel, members: &'a [StructMember]) -> BareMembers<'a> {
    let TopLevel::Struct(st) = item else { return None };
    if st.extends.as_deref().is_some_and(|e| e != "array") {
        return None;
    }
    let mut own = HashSet::new();
    for m in all_members(members) {
        match m {
            StructMember::Field(g) if g.modifiers.is_delegate => return None,
            StructMember::Field(g) if !g.modifiers.is_static => {
                own.insert(g.name.as_str());
            }
            StructMember::Method(me) if !me.sig.modifiers.is_static => {
                own.insert(me.sig.name.as_str());
            }
            StructMember::Implement { .. } => return None,
            _ => {}
        }
    }
    Some(own)
}

/// Whether a body names a member bare (`x`, `x[i]`, `set x = ..`, `f()`):
/// a static method's local `this` is the one it's of.
fn names_bare_member(f: &FunctionDecl, locals: &[&Stmt], bare: &BareMembers) -> bool {
    let mut names = HashSet::new();
    for s in &f.body {
        collect_bare_names(s, &mut names);
    }
    let own = |n: &str| f.sig.params.iter().any(|p| p.name == n) || locals.iter().any(|l| matches!(l, Stmt::Local { name, .. } if name == n));
    names.iter().any(|n| !own(n) && bare.as_ref().is_none_or(|b| b.contains(n.as_str())))
}

fn collect_bare_names(s: &Stmt, out: &mut HashSet<String>) {
    fn expr(e: &Expr, out: &mut HashSet<String>) {
        if let ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) | ExprKind::Call(n, _) = &e.kind {
            out.insert(n.clone());
        }
        for c in e.children() {
            expr(c, out);
        }
    }
    fn sets(s: &Stmt, out: &mut HashSet<String>) {
        match s {
            Stmt::Set { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                branches.iter().flat_map(|(_, b)| b).chain(else_branch.iter().flatten()).for_each(|s| sets(s, out));
            }
            Stmt::Loop { body, .. } => body.iter().for_each(|s| sets(s, out)),
            Stmt::Debug { stmt, .. } => sets(stmt, out),
            _ => {}
        }
    }
    sets(s, out);
    let (mut exprs, mut calls) = (Vec::new(), Vec::new());
    stmts_exprs(std::slice::from_ref(s), &mut exprs, &mut calls);
    out.extend(calls.into_iter().map(|(n, _)| n.to_string()));
    for e in exprs {
        expr(e, out);
    }
}

fn check_function(f: &FunctionDecl, bare: Option<&BareMembers>, diags: &mut Vec<Diagnostic>) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for p in &f.sig.params {
        seen.insert(p.name.clone(), f.sig.line);
    }

    let mut locals = Vec::new();
    collect_locals(&f.body, &mut locals);

    let mut used = HashSet::new();
    for s in &f.body {
        collect_used_vars_stmt(s, &mut used);
    }
    let implied = bare.is_some_and(|b| locals.iter().any(|l| matches!(l, Stmt::Local { name, .. } if name == "this")) && names_bare_member(f, &locals, b));
    if implied {
        used.insert("this".into());
    }

    // Locals said unused: their sets aren't said again (one thing, one problem).
    let mut unused: HashSet<&str> = HashSet::new();
    for local in &locals {
        if let Stmt::Local { name, line, .. } = local {
            if let Some(&first_line) = seen.get(name) {
                // Legal: a local is, to the game, a parameter on its stack,
                // found by name from the top: the last one of the name.
                diags.push(Diagnostic::warning(rule::DUPLICATE_DECLARATION,
                    format!(
                        "local variable '{name}' declared again (first at line {first_line}): the game finds the last one, the earlier is unreachable (a typo?)"
                    ),
                    *line,
                ));
            } else {
                seen.insert(name.clone(), *line);
                if !used.contains(name) {
                    unused.insert(name);
                    diags.push(Diagnostic::warning(rule::UNUSED_LOCAL, 
                        format!("unused local variable '{name}'"),
                        *line,
                    ));
                }
            }
        }
    }

    check_assignments(f, &locals, &unused, implied, diags);
    check_stmts(&f.body, diags);

    if f.sig.returns.is_some() && !contains_return(&f.body) {
        diags.push(Diagnostic::warning(rule::MISSING_RETURN,
            format!(
                "function '{}' returns a value but doesn't on every way through it (an 'if' without 'else', a branch without 'return')",
                f.sig.name
            ),
            f.sig.line,
        ));
    }
}

/// `unused-assignment`: a value set to a local (a parameter) that
/// nothing reads after (only sets to it, reading it, read it). A
/// handle's set to null isn't one: it lets the object's id go (the
/// game's leak of a local left holding a handle).
fn check_assignments(f: &FunctionDecl, locals: &[&Stmt], unused: &HashSet<&str>, implied: bool, diags: &mut Vec<Diagnostic>) {
    let mut types: HashMap<&str, &str> = f.sig.params.iter().map(|p| (p.name.as_str(), p.type_name.as_str())).collect();
    for l in locals {
        if let Stmt::Local { name, type_name, .. } = l {
            types.entry(name.as_str()).or_insert(type_name.as_str());
        }
    }
    let mut all = HashMap::new();
    let mut own = HashMap::new();
    let mut sets = Vec::new();
    for s in &f.body {
        count_reads_stmt(s, &mut all, &mut own, &mut sets);
    }
    for (name, line, null) in sets {
        let Some(t) = types.get(name.as_str()) else { continue };
        if unused.contains(name.as_str()) || (implied && name == "this") {
            continue;
        }
        let handle = !matches!(*t, "integer" | "real" | "boolean" | "string" | "code");
        if all.get(&name).copied().unwrap_or(0) > own.get(&name).copied().unwrap_or(0) || (null && handle) {
            continue;
        }
        diags.push(Diagnostic::warning(rule::UNUSED_ASSIGNMENT, format!("the value set to '{name}' is never read"), line));
    }
}

/// Reads of each variable (`all`), those in what a set to it sets
/// (`own`), and the sets: (variable, line, to null).
fn count_reads_stmt(s: &Stmt, all: &mut HashMap<String, usize>, own: &mut HashMap<String, usize>, sets: &mut Vec<(String, usize, bool)>) {
    fn expr(e: &Expr, out: &mut HashMap<String, usize>) {
        if let ExprKind::Var(n) | ExprKind::ArrayAccess(n, _) = &e.kind {
            *out.entry(n.clone()).or_default() += 1;
        }
        if matches!(e.kind, ExprKind::This) {
            *out.entry("this".into()).or_default() += 1;
        }
        for c in e.children() {
            expr(c, out);
        }
    }
    let stmts = |body: &[Stmt], all: &mut HashMap<String, usize>, own: &mut HashMap<String, usize>, sets: &mut Vec<(String, usize, bool)>| {
        for s in body {
            count_reads_stmt(s, all, own, sets);
        }
    };
    match s {
        Stmt::Set { name, index, op, value, line, .. } => {
            let mut here = HashMap::new();
            expr(value, &mut here);
            if let Some(i) = index {
                expr(i, &mut here);
            }
            if op.is_some() {
                *here.entry(name.clone()).or_default() += 1;
            }
            *own.entry(name.clone()).or_default() += here.get(name).copied().unwrap_or(0);
            for (k, v) in here {
                *all.entry(k).or_default() += v;
            }
            sets.push((name.clone(), *line, matches!(value.kind, ExprKind::Null)));
        }
        Stmt::Local { initializer: Some(e), .. } => expr(e, all),
        Stmt::Call { args, .. } => args.iter().for_each(|a| expr(a, all)),
        Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
            for (c, b) in branches {
                expr(c, all);
                stmts(b, all, own, sets);
            }
            if let Some(b) = else_branch {
                stmts(b, all, own, sets);
            }
        }
        Stmt::Loop { body, .. } => stmts(body, all, own, sets),
        Stmt::ExitWhen { cond, .. } => expr(cond, all),
        Stmt::Return { value: Some(e), .. } => expr(e, all),
        Stmt::Debug { stmt, .. } => count_reads_stmt(stmt, all, own, sets),
        Stmt::SetMember { target, index, value, .. } => {
            expr(target, all);
            if let Some(i) = index {
                expr(i, all);
            }
            expr(value, all);
        }
        Stmt::CallMethod { call, .. } => expr(call, all),
        _ => {}
    }
}

fn collect_locals<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a Stmt>) {
    for s in stmts {
        match s {
            Stmt::Local { .. } => out.push(s),
            Stmt::If {
                branches,
                else_branch,
                ..
            }
            | Stmt::StaticIf {
                branches,
                else_branch,
                ..
            } => {
                for (_, body) in branches {
                    collect_locals(body, out);
                }
                if let Some(body) = else_branch {
                    collect_locals(body, out);
                }
            }
            Stmt::Loop { body, .. } => collect_locals(body, out),
            Stmt::Debug { stmt, .. } => collect_locals(std::slice::from_ref(stmt), out),
            _ => {}
        }
    }
}

fn check_stmts(stmts: &[Stmt], diags: &mut Vec<Diagnostic>) {
    for s in stmts {
        match s {
            Stmt::Loop { body, line } => {
                if !contains_exitwhen(body) {
                    diags.push(Diagnostic::warning(rule::INFINITE_LOOP, 
                        "loop has no 'exitwhen' and may never terminate",
                        *line,
                    ));
                }
                check_stmts(body, diags);
            }
            Stmt::If {
                branches,
                else_branch,
                line,
                else_span,
                end_line,
            } => {
                for (_, body) in branches {
                    if body.is_empty() {
                        diags.push(Diagnostic::warning(rule::EMPTY_BRANCH, "empty 'then' branch", *line));
                    }
                    check_stmts(body, diags);
                }
                if let Some(body) = else_branch {
                    if body.is_empty() {
                        diags.push(empty_else(*else_span, *line, *end_line));
                    }
                    check_stmts(body, diags);
                }
            }
            Stmt::Debug { stmt, .. } => check_stmts(std::slice::from_ref(stmt), diags),
            Stmt::StaticIf { branches, else_branch, .. } => {
                for (_, body) in branches {
                    check_stmts(body, diags);
                }
                if let Some(body) = else_branch {
                    check_stmts(body, diags);
                }
            }
            _ => {}
        }
    }
}

/// An empty `else`, marked on the keyword, with a fix that deletes it:
/// every line from `else` up to `endif`.
fn empty_else(else_span: Option<Span>, if_line: usize, end_line: usize) -> Diagnostic {
    let d = Diagnostic::warning(rule::EMPTY_BRANCH, "empty 'else' branch", if_line);
    match else_span {
        Some(kw) => d.at(kw).with_fix(Fix::delete("Remove empty 'else'", Span::new(kw.start_line, 1, end_line, 1))),
        None => d,
    }
}

/// A `debug` statement doesn't count: outside debug mode it's skipped, so
/// it can't be what ends a loop.
fn contains_exitwhen(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::ExitWhen { .. } => true,
        Stmt::If {
            branches,
            else_branch,
            ..
        }
        | Stmt::StaticIf {
            branches,
            else_branch,
            ..
        } => {
            branches.iter().any(|(_, body)| contains_exitwhen(body))
                || else_branch
                    .as_ref()
                    .map(|b| contains_exitwhen(b))
                    .unwrap_or(false)
        }
        _ => false,
    })
}

/// A `debug` statement doesn't count, as in [`contains_exitwhen`].
/// Does every way through `stmts` return, as the game (pjass) sees it: a
/// `return`, an `if` with an `else` whose every branch does, or a loop
/// whose body does (a loop leaves only through `exitwhen`).
fn contains_return(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return { .. } => true,
        Stmt::If {
            branches,
            else_branch,
            ..
        }
        | Stmt::StaticIf {
            branches,
            else_branch,
            ..
        } => {
            branches.iter().all(|(_, body)| contains_return(body))
                && else_branch.as_ref().is_some_and(|b| contains_return(b))
        }
        Stmt::Loop { body, .. } => contains_return(body),
        _ => false,
    })
}

fn collect_used_vars(e: &Expr, used: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Var(name) => {
            used.insert(name.clone());
        }
        ExprKind::ArrayAccess(name, idx) => {
            used.insert(name.clone());
            collect_used_vars(idx, used);
        }
        ExprKind::Call(_, args) => {
            for a in args {
                collect_used_vars(a, used);
            }
        }
        // A static method's local `this`, read by its keyword.
        ExprKind::This => {
            used.insert("this".into());
        }
        ExprKind::Unary(_, inner) => collect_used_vars(inner, used),
        ExprKind::Binary(l, _, r) => {
            collect_used_vars(l, used);
            collect_used_vars(r, used);
        }
        ExprKind::Member(..) | ExprKind::MethodCall(..) | ExprKind::Index(..) => {
            for c in e.children() {
                collect_used_vars(c, used);
            }
        }
        ExprKind::IntLiteral(_)
        | ExprKind::RealLiteral(_)
        | ExprKind::StringLiteral(_)
        | ExprKind::BoolLiteral(_)
        | ExprKind::Null
        | ExprKind::FuncRef(_)
        | ExprKind::ThisType
        | ExprKind::Super => {}
    }
}

fn collect_used_vars_stmt(s: &Stmt, used: &mut HashSet<String>) {
    match s {
        Stmt::Local { initializer, .. } => {
            if let Some(e) = initializer {
                collect_used_vars(e, used);
            }
        }
        Stmt::Set { name, index, op, value, .. } => {
            // `+=`, `-=` read what they set.
            if op.is_some() {
                used.insert(name.clone());
            }
            if let Some(i) = index {
                collect_used_vars(i, used);
            }
            collect_used_vars(value, used);
        }
        Stmt::Call { args, .. } => {
            for a in args {
                collect_used_vars(a, used);
            }
        }
        Stmt::If {
            branches,
            else_branch,
            ..
        }
        | Stmt::StaticIf {
            branches,
            else_branch,
            ..
        } => {
            for (cond, body) in branches {
                collect_used_vars(cond, used);
                for s in body {
                    collect_used_vars_stmt(s, used);
                }
            }
            if let Some(body) = else_branch {
                for s in body {
                    collect_used_vars_stmt(s, used);
                }
            }
        }
        Stmt::Loop { body, .. } => {
            for s in body {
                collect_used_vars_stmt(s, used);
            }
        }
        Stmt::ExitWhen { cond, .. } => collect_used_vars(cond, used),
        Stmt::Return { value, .. } => {
            if let Some(e) = value {
                collect_used_vars(e, used);
            }
        }
        // Reading a variable in debug code is still a use.
        Stmt::Debug { stmt, .. } => collect_used_vars_stmt(stmt, used),
        Stmt::SetMember { target, index, value, .. } => {
            collect_used_vars(target, used);
            if let Some(i) = index {
                collect_used_vars(i, used);
            }
            collect_used_vars(value, used);
        }
        Stmt::CallMethod { call, .. } => collect_used_vars(call, used),
    }
}

#[cfg(test)]
#[path = "lint.test.rs"]
mod tests;
