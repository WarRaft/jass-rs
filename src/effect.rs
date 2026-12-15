//! What a call does besides giving its value, and whether code can be
//! dropped when nothing reads what it gives.
//!
//! A declaration says it in its doc comment: `@pure` (jassdoc's: reads
//! nothing that changes, changes nothing) or `@effect <kind>` (`read`,
//! `create`, `write`, `wait`). A function with code and neither is
//! worked out from its code ([`infer`]); a native with neither does
//! anything (`write`): a native is known only once its post (or its
//! comment) says. The game's come from the site's base
//! ([`crate::declarations`]), the map's from its own code.

use std::collections::{HashMap, HashSet};

use crate::ast::{BinOp, Expr, ExprKind, FunctionDecl, Stmt, TopLevel};
use crate::doc::Doc;

/// What a call does, least first: code that does at most [`Effect::Read`]
/// can be left out when its value isn't used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effect {
    /// Its value from its arguments alone (`Sin`, `I2S`).
    Pure,
    /// Reads the game's state, changes nothing (`GetUnitX`, `LoadInteger`).
    Read,
    /// Makes an object and gives it, nothing else (`Location`, `CreateGroup`).
    Create,
    /// Changes nothing, but may stop the thread (an unset variable read, a
    /// division by zero, an array's index perhaps negative).
    Stop,
    /// Changes the game's state (`SetUnitX`, `GetRandomInt`'s seed).
    Write,
    /// May give the thread up or run other code (`TriggerSleepAction`,
    /// `ExecuteFunc`, `TriggerEvaluate`).
    Wait,
}

impl Effect {
    pub const KINDS: [(&'static str, Effect); 5] = [("read", Effect::Read), ("create", Effect::Create), ("stop", Effect::Stop), ("write", Effect::Write), ("wait", Effect::Wait)];

    /// `@effect`'s word for it (`pure` for [`Effect::Pure`], said by `@pure`).
    pub fn name(self) -> &'static str {
        match self {
            Effect::Pure => "pure",
            Effect::Read => "read",
            Effect::Create => "create",
            Effect::Stop => "stop",
            Effect::Write => "write",
            Effect::Wait => "wait",
        }
    }

    pub fn of(word: &str) -> Option<Effect> {
        Effect::KINDS.iter().find(|(n, _)| n.eq_ignore_ascii_case(word.trim())).map(|(_, e)| *e)
    }

    /// Can code doing this go when nothing reads its value?
    pub fn droppable(self) -> bool {
        self <= Effect::Read
    }

    /// What a doc comment says: `@pure`, else `@effect <kind>`; `None`
    /// when it says neither (or a kind that isn't one).
    pub fn said(doc: &Doc) -> Option<Effect> {
        if doc.tags.iter().any(|(t, _)| t == "pure") {
            return Some(Effect::Pure);
        }
        doc.tags.iter().find(|(t, _)| t == "effect").and_then(|(_, w)| Effect::of(w.split_whitespace().next().unwrap_or("")))
    }
}

/// What code around a function knows: the effects of what it calls, and
/// which globals always have a value (reading one that hasn't stops the
/// thread).
pub trait World {
    /// A function's or native's effect, `None` when not known here.
    fn effect(&self, name: &str) -> Option<Effect>;
    /// Is a global always set: constant, an array, given a value where
    /// declared? `None` when not known here.
    fn global_set(&self, name: &str) -> Option<bool>;
}

/// Nothing known.
pub struct Nothing;

impl World for Nothing {
    fn effect(&self, _: &str) -> Option<Effect> {
        None
    }
    fn global_set(&self, _: &str) -> Option<bool> {
        None
    }
}

/// The game's declarations (the site's base): natives by their tags,
/// functions by their tags or their code, globals by their declaration.
pub struct Game {
    effects: HashMap<String, Effect>,
    globals: HashMap<String, bool>,
}

impl World for Game {
    fn effect(&self, name: &str) -> Option<Effect> {
        let e = self.effects.get(name).copied();
        if e.is_none() {
            crate::declarations::missed(name);
        }
        e
    }
    fn global_set(&self, name: &str) -> Option<bool> {
        let g = self.globals.get(name).copied();
        if g.is_none() {
            crate::declarations::missed(name);
        }
        g
    }
}

/// The game's, from the declarations given ([`crate::declarations`]):
/// made again when they change.
pub fn game() -> std::sync::Arc<Game> {
    static GAME: crate::declarations::Made<Game> = crate::declarations::Made::new();
    GAME.get(|base| {
        let mut game = Game { effects: HashMap::new(), globals: HashMap::new() };
        let mut functions = Vec::new();
        for (name, d) in &base.by_name {
            let (decl, text) = (&d.declaration, &d.text);
            let words: Vec<&str> = decl.split_whitespace().collect();
            let kind = words.iter().find(|w| matches!(**w, "native" | "function" | "type")).copied();
            match kind {
                Some("native") => {
                    let said = Effect::said(&crate::doc::parse(text));
                    game.effects.insert(name.to_string(), said.unwrap_or(Effect::Write));
                }
                Some("function") => {
                    if let Some(e) = Effect::said(&crate::doc::parse(text)) {
                        game.effects.insert(name.to_string(), e);
                    } else if let Some(code) = code_of(text)
                        && let Ok(p) = crate::parse_with(&code, crate::Dialect::Strict)
                    {
                        functions.extend(p.items.into_iter().filter_map(|i| if let TopLevel::Function(f) = i { Some(f) } else { None }));
                    }
                }
                Some(_) => {}
                None => {
                    let set = words.first() == Some(&"constant") || words.contains(&"array") || decl.contains('=');
                    game.globals.insert(name.to_string(), set);
                }
            }
        }
        let inferred = infer(&functions, &game);
        game.effects.extend(inferred);
        game
    })
}

/// A post's first ```jass block: a function's code.
fn code_of(text: &str) -> Option<String> {
    let start = text.find("```jass\n")? + "```jass\n".len();
    let end = text[start..].find("\n```")? + start;
    Some(text[start..end].to_string())
}

/// `inner` over `outer`: what one doesn't know, the other may.
pub struct Over<'a, A: World + ?Sized, B: World + ?Sized> {
    pub inner: &'a A,
    pub outer: &'a B,
}

impl<A: World + ?Sized, B: World + ?Sized> World for Over<'_, A, B> {
    fn effect(&self, name: &str) -> Option<Effect> {
        self.inner.effect(name).or_else(|| self.outer.effect(name))
    }
    fn global_set(&self, name: &str) -> Option<bool> {
        self.inner.global_set(name).or_else(|| self.outer.global_set(name))
    }
}

/// Is a global set whenever it's read: a constant, an array, one given a
/// value where declared, an argument of JassHelper's (`f__arg_this`: set
/// before each evaluation of the function that reads it).
fn always_set(g: &crate::ast::GlobalDecl) -> bool {
    g.is_constant || g.is_array || g.initializer.is_some() || g.name.starts_with("f__arg_")
}

/// A program's own functions and globals, over `outer`: each function's
/// effect from its doc comment (`src` given) or its code.
pub struct Code<'a> {
    pub effects: HashMap<String, Effect>,
    pub globals: HashMap<String, bool>,
    pub outer: &'a dyn World,
}

impl World for Code<'_> {
    fn effect(&self, name: &str) -> Option<Effect> {
        self.effects.get(name).copied().or_else(|| self.outer.effect(name))
    }
    fn global_set(&self, name: &str) -> Option<bool> {
        self.globals.get(name).copied().or_else(|| self.outer.global_set(name))
    }
}

impl<'a> Code<'a> {
    pub fn new(program: &crate::ast::Program, src: Option<&str>, outer: &'a dyn World) -> Code<'a> {
        let mut code = Code { effects: HashMap::new(), globals: HashMap::new(), outer };
        let mut functions = Vec::new();
        let lines: Option<Vec<&str>> = src.map(|s| parser_rs::lines::lines(s).collect());
        let src = lines.as_deref();
        fn walk<'p>(items: &'p [TopLevel], src: Option<&[&str]>, code: &mut Code, functions: &mut Vec<&'p FunctionDecl>) {
            for item in items {
                match item {
                    TopLevel::Globals(gs) => {
                        for g in gs {
                            code.globals.insert(g.name.clone(), always_set(g));
                        }
                    }
                    TopLevel::Global(g) => {
                        code.globals.insert(g.name.clone(), always_set(g));
                    }
                    TopLevel::Native(sig) => {
                        let said = src.and_then(|s| crate::doc::comment_above_in(s, sig.line)).and_then(|c| Effect::said(&crate::doc::parse(&c)));
                        code.effects.insert(sig.name.clone(), said.unwrap_or(Effect::Write));
                    }
                    TopLevel::Function(f) => {
                        match src.and_then(|s| crate::doc::comment_above_in(s, f.sig.line)).and_then(|c| Effect::said(&crate::doc::parse(&c))) {
                            Some(e) => {
                                code.effects.insert(f.sig.name.clone(), e);
                            }
                            None => functions.push(f),
                        }
                    }
                    TopLevel::Library(l) => walk(&l.items, src, code, functions),
                    _ => {}
                }
            }
        }
        walk(&program.items, src, &mut code, &mut functions);
        let owned: Vec<FunctionDecl> = functions.into_iter().cloned().collect();
        // Not known till worked out: a call of one of them does anything.
        for f in &owned {
            code.effects.insert(f.sig.name.clone(), Effect::Write);
        }
        let inferred = infer(&owned, &code);
        code.effects.extend(inferred);
        code
    }
}

/// The effects of `functions` from their code, over `world` (which may
/// say them too: theirs here win). A function is worked out once all it
/// calls are: one calling itself (or round) stays `write`.
pub fn infer(functions: &[FunctionDecl], world: &dyn World) -> HashMap<String, Effect> {
    let mut known: HashMap<String, Effect> = functions.iter().map(|f| (f.sig.name.clone(), Effect::Write)).collect();
    loop {
        let mut changed = false;
        for f in functions {
            let here = Known { known: &known, world };
            let e = function_effect(f, &here);
            if known.get(&f.sig.name) != Some(&e) {
                known.insert(f.sig.name.clone(), e);
                changed = true;
            }
        }
        if !changed {
            return known;
        }
    }
}

struct Known<'a> {
    known: &'a HashMap<String, Effect>,
    world: &'a dyn World,
}

impl World for Known<'_> {
    fn effect(&self, name: &str) -> Option<Effect> {
        self.known.get(name).copied().or_else(|| self.world.effect(name))
    }
    fn global_set(&self, name: &str) -> Option<bool> {
        self.world.global_set(name)
    }
}

/// A function's variables as the code reads them: its parameters, its
/// locals (arrays; set where declared), and those set for sure so far.
#[derive(Clone, Default)]
pub struct Scope {
    /// Always set: parameters, locals given a value, arrays.
    pub set: HashSet<String>,
    /// Every local and parameter (a name not here is a global).
    pub own: HashSet<String>,
    /// Locals never negative: every value they're given is
    /// ([`never_negative`]); an array's index of one only reads.
    pub nonneg: HashSet<String>,
}

impl Scope {
    /// A function's: its parameters set, its locals not yet.
    pub fn of(f: &FunctionDecl) -> Scope {
        let mut s = Scope::default();
        for p in &f.sig.params {
            s.set.insert(p.name.clone());
            s.own.insert(p.name.clone());
        }
        s.nonneg = nonneg_locals(f);
        s
    }
}

/// `f`'s integer locals given only values never negative: each the
/// largest such set (all of them, then those given a value not provably
/// so taken out till none is). An overflow past 2^31 would take more
/// operations than the game lets a thread do.
fn nonneg_locals(f: &FunctionDecl) -> HashSet<String> {
    fn gather<'a>(body: &'a [Stmt], ints: &mut HashSet<&'a str>, given: &mut Vec<(&'a str, Option<BinOp>, Option<&'a Expr>)>) {
        for st in body {
            match st {
                Stmt::Local { type_name, is_array: false, name, initializer, .. } => {
                    if type_name == "integer" {
                        ints.insert(name);
                    }
                    if let Some(e) = initializer {
                        given.push((name, None, Some(e)));
                    }
                }
                Stmt::Set { name, index: None, op, value, .. } => given.push((name, *op, Some(value))),
                // An element of an array set: not a local integer's value.
                Stmt::Set { .. } => {}
                Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                    for (_, b) in branches {
                        gather(b, ints, given);
                    }
                    if let Some(b) = else_branch {
                        gather(b, ints, given);
                    }
                }
                Stmt::Loop { body, .. } => gather(body, ints, given),
                Stmt::Debug { stmt, .. } => gather(std::slice::from_ref(stmt), ints, given),
                _ => {}
            }
        }
    }
    let mut ints = HashSet::new();
    let mut given = Vec::new();
    gather(&f.body, &mut ints, &mut given);
    // A parameter of the same name isn't a local.
    for p in &f.sig.params {
        ints.remove(p.name.as_str());
    }
    let mut nn: HashSet<String> = ints.iter().map(|s| s.to_string()).collect();
    loop {
        let bad: Vec<String> = given
            .iter()
            .filter(|(n, op, e)| nn.contains(*n) && !matches!((op, e), (None | Some(BinOp::Add), Some(e)) if never_negative(e, &nn)))
            .map(|(n, _, _)| n.to_string())
            .collect();
        if bad.is_empty() {
            return nn;
        }
        for b in bad {
            nn.remove(&b);
        }
    }
}

/// Is `e` never negative: a literal at least 0, a local of `nn`, a sum or
/// product of such, one divided by a literal above 0.
pub fn never_negative(e: &Expr, nn: &HashSet<String>) -> bool {
    match &e.kind {
        ExprKind::IntLiteral(n) => *n >= 0,
        ExprKind::Var(v) => nn.contains(v),
        ExprKind::Binary(a, BinOp::Add | BinOp::Mul, b) => never_negative(a, nn) && never_negative(b, nn),
        ExprKind::Binary(a, BinOp::Div, b) => never_negative(a, nn) && matches!(b.kind, ExprKind::IntLiteral(n) if n > 0),
        _ => false,
    }
}

fn function_effect(f: &FunctionDecl, world: &dyn World) -> Effect {
    let mut scope = Scope::of(f);
    stmts_effect(&f.body, &mut scope, world)
}

/// What statements do, one after another (`scope` learning which locals
/// they set for sure).
fn stmts_effect(stmts: &[Stmt], scope: &mut Scope, world: &dyn World) -> Effect {
    let mut out = Effect::Pure;
    for st in stmts {
        out = out.max(stmt_effect(st, scope, world));
        if out == Effect::Wait {
            break;
        }
    }
    out
}

fn stmt_effect(st: &Stmt, scope: &mut Scope, world: &dyn World) -> Effect {
    match st {
        Stmt::Local { name, initializer, is_array, .. } => {
            scope.own.insert(name.clone());
            let e = initializer.as_ref().map_or(Effect::Pure, |i| expr_effect(i, scope, world));
            if initializer.is_some() || *is_array {
                scope.set.insert(name.clone());
            } else {
                scope.set.remove(name);
            }
            e
        }
        Stmt::Set { name, index, op, value, .. } => {
            if !scope.own.contains(name) {
                return Effect::Write;
            }
            let mut e = expr_effect(value, scope, world);
            if let Some(i) = index {
                e = e.max(index_effect(i, scope, world));
            }
            if op.is_some() && !scope.set.contains(name) {
                e = e.max(Effect::Stop);
            }
            if index.is_none() {
                scope.set.insert(name.clone());
            }
            e
        }
        Stmt::Call { name, args, .. } => call_effect(name, args, scope, world),
        Stmt::If { branches, else_branch, .. } => {
            let mut e = Effect::Pure;
            for (cond, body) in branches {
                e = e.max(expr_effect(cond, scope, world));
                e = e.max(stmts_effect(body, &mut scope.clone(), world));
            }
            if let Some(body) = else_branch {
                e = e.max(stmts_effect(body, &mut scope.clone(), world));
            }
            e
        }
        Stmt::Return { value, .. } => value.as_ref().map_or(Effect::Pure, |v| expr_effect(v, scope, world)),
        // Run once: what comes first leaves it (the typecasts' `loop return
        // i endloop`).
        Stmt::Loop { body, .. } if matches!(body.first(), Some(Stmt::Return { .. })) => stmt_effect(&body[0], scope, world),
        // A loop may not end; the rest isn't worked out.
        _ => Effect::Write,
    }
}

fn call_effect(name: &str, args: &[Expr], scope: &Scope, world: &dyn World) -> Effect {
    let mut e = world.effect(name).unwrap_or(Effect::Write);
    for a in args {
        e = e.max(expr_effect(a, scope, world));
    }
    e
}

/// An array's index read: a literal in its bounds (another may be out of
/// them).
fn index_effect(i: &Expr, scope: &Scope, world: &dyn World) -> Effect {
    // A negative index reads outside the array (the game crashes, 1.26a);
    // one past its size reads 0 and a write there is dropped (the game's
    // VM, checked with wc3-run): an index never negative only reads.
    match i.kind {
        ExprKind::IntLiteral(n) if n >= 0 => Effect::Pure,
        _ if never_negative(i, &scope.nonneg) => expr_effect(i, scope, world),
        _ => expr_effect(i, scope, world).max(Effect::Stop),
    }
}

/// What reading `e` does: a call's effect, a global's read, or `stop`
/// when it may stop the thread (a variable perhaps unset, a division by
/// what may be zero).
pub fn expr_effect(e: &Expr, scope: &Scope, world: &dyn World) -> Effect {
    match &e.kind {
        ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_) | ExprKind::StringLiteral(_) | ExprKind::BoolLiteral(_) | ExprKind::Null | ExprKind::FuncRef(_) => Effect::Pure,
        ExprKind::Var(n) => {
            if scope.own.contains(n) {
                if scope.set.contains(n) { Effect::Pure } else { Effect::Stop }
            } else {
                match world.global_set(n) {
                    Some(true) => Effect::Read,
                    _ => Effect::Stop,
                }
            }
        }
        ExprKind::ArrayAccess(n, i) => {
            let e = index_effect(i, scope, world);
            if scope.own.contains(n) { e } else { e.max(Effect::Read) }
        }
        ExprKind::Call(n, args) => call_effect(n, args, scope, world),
        ExprKind::Unary(_, x) => expr_effect(x, scope, world),
        ExprKind::Binary(a, op, b) => {
            let mut e = expr_effect(a, scope, world).max(expr_effect(b, scope, world));
            if matches!(op, BinOp::Div | BinOp::Mod) && !nonzero(b) {
                e = e.max(Effect::Stop);
            }
            e
        }
        _ => Effect::Write,
    }
}

/// A literal that isn't zero.
pub(crate) fn nonzero(e: &Expr) -> bool {
    match e.kind {
        ExprKind::IntLiteral(n) => n != 0,
        ExprKind::RealLiteral(r) => r != 0.0,
        _ => false,
    }
}

#[cfg(test)]
#[path = "effect.test.rs"]
mod tests;
