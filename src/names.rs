//! Names: what a program declares ([`Declarations`]), and every name it
//! uses resolved against that and what the rest of its project declares
//! ([`check`]). The rest is given by the caller (the game's `common.j` and
//! `Blizzard.j`, the project's other files): this crate never reads files.
//!
//! - A name is a parameter or local of its function, else a global, a
//!   function, a native or a type of the program or of the environment.
//!   Locals go anywhere in a function (this toolchain's JASS), so a local
//!   is seen in all of its function.
//! - `unknown-name`: a function, variable or type declared nowhere.
//! - `argument-count`: a call with more or fewer arguments than its
//!   function takes, or `function Foo` (a code value) of one that takes
//!   some.
//! - `type-mismatch`: a value of the wrong type: an argument, a value set
//!   or returned, a condition, an operator's side. A type goes where it or
//!   a type it extends is wanted (`unit` where `widget`, `handle`), an
//!   `integer` where a `real`, `null` where a handle, a `string` or `code`.
//!   `==` compares numbers with numbers, handles with handles, anything
//!   with its own type or `null`; `+` also joins strings.
//! - `array-access`: an array without its index, an index of what isn't
//!   one. `constant-assignment`: a constant set.
//!
//! A value whose type can't be known (an unknown name, another
//! language's) isn't checked further, so one mistake is reported once.
//!
//! A name the environment knows without a signature ([`Declarations::name`]:
//! a public Zinc function, say) is known, and its calls aren't counted.
//!
//! vJASS: what a library or scope declares is known by its name (a
//! `public` one also as `Scope_name`); a struct, interface, module,
//! function interface or `keyword` is a name known without its type (a
//! struct's values are integers to vJASS: they go anywhere). A member
//! (`a.b`, `a.b()`, `this`) has the names it uses checked, and no type:
//! what `a` is takes vJASS's own resolution (the build's). `thistype` is
//! a type, and `LIBRARY_<name>` a boolean constant (whether the library
//! is there).

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use parser_rs::rule;

pub use parser_rs::Diagnostic;

/// The types every program has.
pub const PRIMITIVES: [&str; 6] = ["integer", "real", "boolean", "string", "handle", "code"];

/// A function's or a native's signature: its parameters' types and what it
/// returns (`None`: nothing).
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub params: Vec<String>,
    pub returns: Option<String>,
    pub native: bool,
    /// `constant function`, `constant native`.
    pub constant: bool,
}

/// A global variable.
#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    pub type_name: String,
    pub is_array: bool,
    pub constant: bool,
    /// vJASS: a sized array's elements, when the size is told as the map
    /// is built (`int_of`).
    pub size: Option<i64>,
    /// A constant integer's value, when it's told as the map is built.
    pub value: Option<i64>,
}

/// How many elements `integer array a[N]` has, `N` told as the map is
/// built (`int_of`: a number, constants and arithmetic of them; a 2D
/// array's isn't told here).
fn size_of(g: &GlobalDecl, constant: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
    match (&g.size, &g.height) {
        (Some(e), None) => int_of(e, constant),
        _ => None,
    }
}

/// An integer expression's value told as the map is built: numbers,
/// constants (`constant`: a name's value), `-`, `+ - * /` of them (none
/// overflowing, no division by 0).
pub fn int_of(e: &Expr, constant: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
    fn go(e: &Expr, constant: &dyn Fn(&str) -> Option<i64>, depth: usize) -> Option<i64> {
        if depth > 32 {
            return None;
        }
        match &e.kind {
            ExprKind::IntLiteral(n) => Some(*n),
            ExprKind::Unary(UnaryOp::Neg, x) => go(x, constant, depth + 1)?.checked_neg(),
            ExprKind::Var(n) => constant(n),
            ExprKind::Binary(a, op, b) => {
                let (a, b) = (go(a, constant, depth + 1)?, go(b, constant, depth + 1)?);
                match op {
                    BinOp::Add => a.checked_add(b),
                    BinOp::Sub => a.checked_sub(b),
                    BinOp::Mul => a.checked_mul(b),
                    BinOp::Div => a.checked_div(b),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    go(e, constant, 0)
}

/// A counting loop's variable: its value on the last round that goes past
/// its `exitwhen`, and where in its body that and its step are.
struct LastRound {
    name: String,
    value: i64,
    exit: usize,
    step: usize,
}

impl LastRound {
    /// Has the variable its last value at the body's statement `k`?
    fn at(&self, k: usize) -> bool {
        if self.exit < self.step { k > self.exit && k < self.step } else { k < self.step || k > self.exit }
    }
}

/// `loop exitwhen i > 31 ... set i = i + 1 endloop` (the `exitwhen` before
/// or after; `>=`, `==` too): one way out, one step of one. Else nothing's
/// said of it.
fn last_round(body: &[Stmt], constant: &dyn Fn(&str) -> Option<i64>) -> Option<LastRound> {
    fn count(stmts: &[Stmt], name: &str, exits: &mut usize, sets: &mut usize, nested: bool) {
        for s in stmts {
            match s {
                Stmt::ExitWhen { .. } if !nested => *exits += 1,
                Stmt::Return { .. } => *exits += 1,
                Stmt::Set { name: n, .. } if n == name => *sets += 1,
                Stmt::Loop { body, .. } => count(body, name, exits, sets, true),
                Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                    branches.iter().for_each(|(_, b)| count(b, name, exits, sets, nested));
                    else_branch.iter().for_each(|b| count(b, name, exits, sets, nested));
                }
                Stmt::Debug { stmt, .. } => count(std::slice::from_ref(stmt), name, exits, sets, nested),
                _ => {}
            }
        }
    }
    let (exit, cond) = body.iter().enumerate().find_map(|(k, s)| match s {
        Stmt::ExitWhen { cond, .. } => Some((k, cond)),
        _ => None,
    })?;
    let ExprKind::Binary(a, op, b) = &cond.kind else { return None };
    let ExprKind::Var(name) = &a.kind else { return None };
    let end = int_of(b, constant)?;
    let value = match op {
        BinOp::Gt => end,
        BinOp::GtEq | BinOp::Eq => end.checked_sub(1)?,
        _ => return None,
    };
    let (mut exits, mut sets) = (0, 0);
    count(body, name, &mut exits, &mut sets, false);
    if (exits, sets) != (1, 1) {
        return None;
    }
    let one = |e: &Expr| matches!(e.kind, ExprKind::IntLiteral(1));
    let itself = |e: &Expr| matches!(&e.kind, ExprKind::Var(n) if n == name);
    let step = body.iter().position(|s| match s {
        Stmt::Set { name: n, index: None, op: None, value, .. } if n == name => matches!(&value.kind, ExprKind::Binary(a, BinOp::Add, b) if itself(a) && one(b) || one(a) && itself(b)),
        Stmt::Set { name: n, index: None, op: Some(BinOp::Add), value, .. } => n == name && one(value),
        _ => false,
    })?;
    Some(LastRound { name: name.clone(), value, exit, step })
}

/// What a program (or several) declares at the top level.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declarations {
    /// Each function's first declaration.
    pub functions: HashMap<String, Signature>,
    /// jass-vm: every function of a name, its overloads (one of a
    /// name: itself), in the order declared, none twice with the same
    /// parameters.
    pub overloads: HashMap<String, Vec<Signature>>,
    pub globals: HashMap<String, Global>,
    /// Each type and the one it extends.
    pub types: HashMap<String, String>,
    /// Names known without anything more (another language's).
    pub others: HashSet<String>,
    /// vJASS: each struct `extends array`, what it has (`array-struct`).
    pub array_structs: HashMap<String, Members>,
    /// vJASS: each module, what it gives a struct that implements it.
    pub modules: HashMap<String, Members>,
    /// vJASS: every struct's and interface's members, which its methods
    /// name without `this.` (and its children's).
    pub structs: HashMap<String, Members>,
    /// vJASS: the libraries (`LIBRARY_<name>` is true).
    pub libraries: HashSet<String>,
    /// vJASS: each dynamic array type (`type T extends E array [8]`), its
    /// elements' type.
    pub dynamic: HashMap<String, String>,
}

/// A vJASS struct's or module's methods (static or not), the modules it
/// implements, and what an array struct can't take of it: its instance
/// members with a default value or an array, its `onDestroy`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Members {
    pub methods: HashSet<String>,
    pub implements: Vec<String>,
    /// Instance members: name, has a default value, is an array.
    pub fields: Vec<(String, bool, bool)>,
    /// The private ones of `fields`: no child sees them.
    pub private: HashSet<String>,
    /// Static members' names.
    pub statics: Vec<String>,
    pub on_destroy: bool,
    /// The struct (or interface) it extends.
    pub parent: Option<String>,
}

impl Members {
    fn of(members: &[StructMember]) -> Members {
        let mut m = Members::default();
        for x in all_members(members) {
            match x {
                StructMember::Method(me) => {
                    m.methods.insert(me.sig.name.clone());
                    m.on_destroy |= !me.sig.modifiers.is_static && me.sig.name == "onDestroy";
                }
                StructMember::Implement { name, .. } => m.implements.push(name.clone()),
                StructMember::Field(g) if !g.modifiers.is_static => {
                    if g.modifiers.access == Access::Private {
                        m.private.insert(g.name.clone());
                    }
                    m.fields.push((g.name.clone(), g.initializer.is_some(), g.is_array));
                }
                StructMember::Field(g) => m.statics.push(g.name.clone()),
                StructMember::StaticIf { .. } => {}
            }
        }
        m
    }
}

impl Declarations {
    /// What `program` declares: its functions, natives, globals (in
    /// `globals` and at the top level) and types. Zinc blocks aren't JASS:
    /// their names come with their own language.
    pub fn of(program: &Program) -> Declarations {
        let mut d = Declarations::default();
        d.add_items(&program.items, &[]);
        d
    }

    /// The declarations of `items`, in vJASS's library or scope whose path
    /// is `scope` (a scope in a scope: `[Outer, Inner]`).
    fn add_items(&mut self, items: &[TopLevel], scope: &[String]) {
        // A `public` one is everyone's as `Scope_name` too; a nested
        // scope's as `Outer_Inner_name`, and `Inner_name` in `Outer`.
        let public = |name: &str, m: &Modifiers| -> Vec<String> {
            match m.access {
                // JassHelper: a public `InitTrig` is `InitTrig_Scope`.
                Access::Public if !scope.is_empty() && name == "InitTrig" => (0..scope.len()).map(|k| format!("InitTrig_{}", scope[k..].join("_"))).collect(),
                Access::Public if !scope.is_empty() => (0..scope.len()).map(|k| format!("{}_{name}", scope[k..].join("_"))).collect(),
                _ => Vec::new(),
            }
        };
        for item in items {
            match item {
                TopLevel::Function(f) => {
                    // A private or public function of a library or scope is
                    // its own (a public one's name `Scope_name` outside it):
                    // no overload of one of the same name elsewhere.
                    if !scope.is_empty() && matches!(f.sig.modifiers.access, Access::Private | Access::Public) {
                        let s = Signature { params: f.sig.params.iter().map(|p| p.type_name.clone()).collect(), returns: f.sig.returns.clone(), native: false, constant: f.sig.is_constant };
                        self.functions.entry(f.sig.name.clone()).or_insert_with(|| s.clone());
                        for n in public(&f.sig.name, &f.sig.modifiers) {
                            self.add_sig(&FunctionSig { name: n, ..f.sig.clone() }, false);
                        }
                        continue;
                    }
                    self.add_sig(&f.sig, false);
                    for n in public(&f.sig.name, &f.sig.modifiers) {
                        self.add_sig(&FunctionSig { name: n, ..f.sig.clone() }, false);
                    }
                }
                TopLevel::Native(sig) => self.add_sig(sig, true),
                TopLevel::Globals(decls) => {
                    for g in decls {
                        self.add_global(g);
                        for n in public(&g.name, &g.modifiers) {
                            self.add_global(&GlobalDecl { name: n, ..g.clone() });
                        }
                    }
                }
                TopLevel::Global(g) => self.add_global(g),
                TopLevel::TypeDef { name, extends, size: None, .. } => {
                    self.types.insert(name.clone(), extends.clone());
                }
                TopLevel::Library(l) => {
                    if !l.scope {
                        self.libraries.insert(l.name.clone());
                    }
                    let mut path = scope.to_vec();
                    path.push(l.name.clone());
                    self.add_items(&l.items, &path);
                }
                TopLevel::StaticIf { .. } => self.add_items(&item.static_if_items().cloned().collect::<Vec<_>>(), scope),
                TopLevel::Struct(st) => {
                    if st.extends.as_deref() == Some("array") {
                        self.array_structs.entry(st.name.clone()).or_insert_with(|| Members::of(&st.members));
                    }
                    let parent = st.extends.clone().filter(|p| p != "array");
                    self.structs.entry(st.name.clone()).or_insert_with(|| Members { parent, ..Members::of(&st.members) });
                    self.others.insert(st.name.clone());
                }
                TopLevel::Module(m) => {
                    self.modules.entry(m.name.clone()).or_insert_with(|| Members::of(&m.members));
                    self.others.insert(m.name.clone());
                }
                TopLevel::TypeDef { name, extends, size: Some(_), .. } => {
                    self.dynamic.insert(name.clone(), extends.clone());
                    self.others.insert(name.clone());
                }
                TopLevel::Interface(TypeDecl { name, members, .. }) => {
                    self.structs.entry(name.clone()).or_insert_with(|| Members::of(members));
                    self.others.insert(name.clone());
                }
                TopLevel::FunctionInterface(FunctionSig { name, .. })
                | TopLevel::Keyword { name, .. } => {
                    self.others.insert(name.clone());
                }
                TopLevel::Stmt(_) | TopLevel::Zinc(_) | TopLevel::Hook { .. } => {}
            }
        }
    }

    /// The function `name` everyone sees: a library's private one aside.
    fn functions_of_all(&self, name: &str) -> Option<&Signature> {
        self.overloads.get(name).and_then(|o| o.first())
    }

    fn add_sig(&mut self, sig: &FunctionSig, native: bool) {
        let s = Signature { params: sig.params.iter().map(|p| p.type_name.clone()).collect(), returns: sig.returns.clone(), native, constant: sig.is_constant };
        // An overload: one of the same name, other parameters.
        let all = self.overloads.entry(sig.name.clone()).or_default();
        if !all.iter().any(|o| o.params == s.params) {
            all.push(s.clone());
        }
        // The first one: another of the same name is a duplicate (lint),
        // or a `main` the build merges, which takes nothing as well.
        self.functions.entry(sig.name.clone()).or_insert(s);
    }

    fn add_global(&mut self, g: &GlobalDecl) {
        // Of the constants declared before it.
        let globals = &self.globals;
        let constant = |n: &str| globals.get(n).and_then(|g| g.value);
        let value = (g.is_constant && !g.is_array && g.type_name == "integer").then(|| g.initializer.as_ref().and_then(|e| int_of(e, &constant))).flatten();
        let v = Global { type_name: g.type_name.clone(), is_array: g.is_array, constant: g.is_constant, size: size_of(g, &constant), value };
        self.globals.entry(g.name.clone()).or_insert(v);
    }

    /// The names `now` declares otherwise than these did (a function or a
    /// global made, gone, of another type, a name known), so that a program
    /// naming none of them is checked as it was ([`check`]); `None` when
    /// more than names changed (types, structs, modules, libraries).
    pub fn changed(&self, now: &Declarations) -> Option<HashSet<String>> {
        fn differing<V: PartialEq>(was: &HashMap<String, V>, now: &HashMap<String, V>, out: &mut HashSet<String>) {
            out.extend(was.iter().filter(|(k, v)| now.get(*k) != Some(v)).map(|(k, _)| k.clone()));
            out.extend(now.keys().filter(|k| !was.contains_key(*k)).cloned());
        }
        if self.types != now.types || self.array_structs != now.array_structs || self.modules != now.modules || self.structs != now.structs || self.libraries != now.libraries || self.dynamic != now.dynamic {
            return None;
        }
        let mut out: HashSet<String> = self.others.symmetric_difference(&now.others).cloned().collect();
        differing(&self.functions, &now.functions, &mut out);
        differing(&self.overloads, &now.overloads, &mut out);
        differing(&self.globals, &now.globals, &mut out);
        Some(out)
    }

    /// A name known without its declaration.
    pub fn name(&mut self, name: impl Into<String>) {
        self.others.insert(name.into());
    }

    /// Adds `other`'s, keeping what's here already.
    pub fn extend(&mut self, other: &Declarations) {
        for (k, v) in &other.functions {
            self.functions.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &other.overloads {
            let all = self.overloads.entry(k.clone()).or_default();
            for s in v {
                if !all.iter().any(|o| o.params == s.params) {
                    all.push(s.clone());
                }
            }
        }
        for (k, v) in &other.globals {
            self.globals.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &other.types {
            self.types.entry(k.clone()).or_insert_with(|| v.clone());
        }
        self.others.extend(other.others.iter().cloned());
        self.libraries.extend(other.libraries.iter().cloned());
        for (k, v) in &other.structs {
            self.structs.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &other.array_structs {
            self.array_structs.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &other.modules {
            self.modules.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for (k, v) in &other.dynamic {
            self.dynamic.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
}

/// The comment written for the declaration at `line` (from 1) of `src`:
/// the `//` lines right above it (no blank line between), and one after
/// it on its line; without `//`, trimmed, a line each. A line of the
/// comment that's only a rule (`//=====`, `//-----`) isn't one, and a
/// rule above ends the comment (it's a section's).
pub fn comment_of(src: &str, line: usize) -> String {
    comment_in(&parser_rs::lines::lines(src).collect::<Vec<_>>(), line)
}

/// [`comment_of`] in a text's lines split once: for many lines of one
/// text.
pub fn comment_in(lines: &[&str], line: usize) -> String {
    let text = |l: &str| l.trim().strip_prefix("//").map(|c| c.trim().to_string());
    let rule = |c: &str| !c.is_empty() && c.chars().all(|ch| matches!(ch, '=' | '-' | '*' | '/' | '#' | '~' | '_'));
    let mut above = Vec::new();
    for l in lines[..line.saturating_sub(1).min(lines.len())].iter().rev() {
        match text(l) {
            Some(c) if rule(&c) => break,
            Some(c) => above.push(c),
            None => break,
        }
    }
    above.reverse();
    // A trailing comment, outside a string.
    if let Some(own) = lines.get(line.wrapping_sub(1)).filter(|l| !l.trim_start().starts_with("//")) {
        let mut in_string = false;
        let chars: Vec<char> = own.chars().collect();
        let mut i = 0;
        while i + 1 < chars.len() {
            match chars[i] {
                '"' => in_string = !in_string,
                '\\' if in_string => i += 1,
                '/' if !in_string && chars[i + 1] == '/' => {
                    let c: String = chars[i + 2..].iter().collect();
                    if !c.trim().is_empty() && !rule(c.trim()) {
                        above.push(c.trim().to_string());
                    }
                    break;
                }
                _ => {}
            }
            i += 1;
        }
    }
    // Empty `//` lines at its ends say nothing.
    while above.first().is_some_and(|c| c.is_empty()) {
        above.remove(0);
    }
    while above.last().is_some_and(|c| c.is_empty()) {
        above.pop();
    }
    above.join("\n")
}

/// Where names are looked up: the program's, then the environment's.
struct Scope<'a> {
    own: &'a Declarations,
    env: &'a [&'a Declarations],
    /// vJASS: what the libraries and scopes around declare, innermost
    /// last: their private names are theirs, over another library's of
    /// the same name.
    libraries: Vec<Declarations>,
}

/// The type (a struct, an interface, a module) that declares the member
/// `name` as one of type `ty` has it: `ty` itself, a module it implements,
/// up the structs it extends; `None` when none does.
pub fn member_owner(d: &Declarations, ty: &str, name: &str) -> Option<String> {
    let declares = |m: &Members| m.methods.contains(name) || m.fields.iter().any(|(f, _, _)| f == name) || m.statics.iter().any(|f| f == name);
    let mut at = Some(ty.to_string());
    let mut seen = 0;
    while let Some(t) = at {
        seen += 1;
        if seen > 64 {
            break;
        }
        let m = d.structs.get(&t).or_else(|| d.array_structs.get(&t)).or_else(|| d.modules.get(&t))?;
        if declares(m) {
            return Some(t);
        }
        if let Some(module) = m.implements.iter().find(|x| d.modules.get(*x).is_some_and(declares)) {
            return Some(module.clone());
        }
        at = m.parent.clone();
    }
    None
}

/// Are two owners of a member ([`member_owner`]) the same member: the
/// same type, or one extends the other (an interface's method and a
/// struct's that implements it, a stub and its override)?
pub fn related_owners(d: &Declarations, a: &str, b: &str) -> bool {
    let up = |from: &str, to: &str| {
        let mut at = Some(from.to_string());
        for _ in 0..64 {
            let Some(t) = at else { return false };
            if t == to {
                return true;
            }
            at = d.structs.get(&t).and_then(|m| m.parent.clone());
        }
        false
    };
    up(a, b) || up(b, a)
}

impl Scope<'_> {
    fn all(&self) -> impl Iterator<Item = &Declarations> {
        self.libraries.iter().rev().chain(std::iter::once(self.own)).chain(self.env.iter().copied())
    }

    /// Every member a struct's (interface's, module's) methods name
    /// without `this.`: its own, its modules' and its parents', by name.
    fn members_of(&self, own: &Members) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut todo = vec![own.clone()];
        let mut seen = HashSet::new();
        while let Some(m) = todo.pop() {
            out.extend(m.methods.iter().cloned());
            out.extend(m.fields.iter().map(|f| f.0.clone()));
            out.extend(m.statics.iter().cloned());
            let next = m.implements.iter().filter_map(|i| self.all().find_map(|d| d.modules.get(i)).map(|x| (i, x)));
            let parent = m.parent.iter().filter_map(|p| self.all().find_map(|d| d.structs.get(p)).map(|x| (p, x)));
            for (name, x) in next.chain(parent).collect::<Vec<_>>() {
                if seen.insert(name.clone()) {
                    todo.push(x.clone());
                }
            }
        }
        out
    }

    fn function(&self, name: &str) -> Option<Option<&Signature>> {
        // Another library's or scope's private function isn't seen here: one
        // that is everyone's (it's among the overloads) goes before it.
        let around = self.libraries.iter().rev().find_map(|d| d.functions.get(name));
        let everyones = || std::iter::once(self.own).chain(self.env.iter().copied()).find_map(|d| d.functions_of_all(name));
        if let Some(f) = around.or_else(everyones) {
            return Some(Some(f));
        }
        self.all().find_map(|d| d.functions.get(name).map(Some).or_else(|| d.others.contains(name).then_some(None)))
    }

    /// A global: `Some(Some(_))` declared in JASS, `Some(None)` known
    /// without its type (another language's), `None` unknown.
    fn global(&self, name: &str) -> Option<Option<&Global>> {
        self.all().find_map(|d| d.globals.get(name).map(Some).or_else(|| d.others.contains(name).then_some(None)))
    }

    /// An index of a value of type `ty` that's no array: a dynamic array
    /// type's element (`Some(Some(_))`), or (a vJASS type known without
    /// its own: a struct's `operator []`) one with no type here
    /// (`Some(None)`); `None` for a type nothing indexes.
    fn element_of(&self, ty: &str) -> Option<Option<String>> {
        if let Some(e) = self.all().find_map(|d| d.dynamic.get(ty)) {
            return Some(Some(e.clone()));
        }
        (ty == "thistype" || self.all().any(|d| d.others.contains(ty))).then_some(None)
    }

    /// Is `name` a struct `extends array`?
    fn array_struct(&self, name: &str) -> bool {
        self.all().any(|d| d.array_structs.contains_key(name))
    }

    /// Has the array struct `name` the method `m`, its own or a module's
    /// it implements (through theirs too)?
    fn array_struct_has(&self, name: &str, m: &str) -> bool {
        fn has(scope: &Scope, members: &Members, m: &str, depth: usize) -> bool {
            members.methods.contains(m)
                || (depth < 8 && members.implements.iter().any(|i| scope.all().find_map(|d| d.modules.get(i)).is_some_and(|x| has(scope, x, m, depth + 1))))
        }
        self.all().find_map(|d| d.array_structs.get(name)).is_some_and(|x| has(self, x, m, 0))
    }

    fn type_known(&self, name: &str) -> bool {
        PRIMITIVES.contains(&name) || self.integer_like(name) || self.all().any(|d| d.types.contains_key(name))
    }

    /// vJASS: a `static if`'s condition, when it's made of `LIBRARY_<name>`
    /// (with `not`, `and`, `or`): is the library there? `None` for
    /// anything else (every branch is checked then).
    fn libraries_say(&self, e: &Expr) -> Option<bool> {
        match &e.kind {
            ExprKind::Var(n) => n.strip_prefix("LIBRARY_").map(|l| self.all().any(|d| d.libraries.contains(l))),
            ExprKind::Unary(UnaryOp::Not, x) => self.libraries_say(x).map(|b| !b),
            ExprKind::Binary(a, op @ (BinOp::And | BinOp::Or), b) => {
                let (a, b) = (self.libraries_say(a)?, self.libraries_say(b)?);
                Some(if *op == BinOp::And { a && b } else { a || b })
            }
            _ => None,
        }
    }

    /// The branches of a `static if` the build may keep: one whose
    /// libraries are there, and none after it; none whose libraries
    /// aren't; the `else` unless one is surely kept.
    fn kept<'b, T>(&self, branches: &'b [(Expr, T)], else_branch: Option<&'b T>) -> Vec<&'b T> {
        let mut out = Vec::new();
        for (cond, body) in branches {
            match self.libraries_say(cond) {
                Some(false) => {}
                Some(true) => {
                    out.push(body);
                    return out;
                }
                None => out.push(body),
            }
        }
        out.extend(else_branch);
        out
    }

    /// vJASS: a type whose values are integers to JassHelper (a struct, an
    /// interface, `thistype`, a function interface, a dynamic array,
    /// `key`): it adds and compares as an integer.
    fn integer_like(&self, name: &str) -> bool {
        name == "thistype" || name == "key" || self.all().any(|d| d.others.contains(name))
    }

    /// The type `name` extends, if it's one of the declared types.
    fn parent(&self, name: &str) -> Option<&str> {
        self.all().find_map(|d| d.types.get(name)).map(String::as_str)
    }

    /// Is `name` `handle` or a type extending it?
    fn is_handle(&self, name: &str) -> bool {
        self.extends(name, "handle")
    }

    /// Is `ty` `to`, or does it extend it (through its parents)?
    /// Every function named `name` the scope sees: its overloads, the
    /// nearest's first, none twice with the same parameters.
    fn overloads(&self, name: &str) -> Vec<Signature> {
        let mut out: Vec<Signature> = Vec::new();
        for d in self.all() {
            for s in d.overloads.get(name).into_iter().flatten() {
                if !out.iter().any(|o| o.params == s.params) {
                    out.push(s.clone());
                }
            }
        }
        out
    }

    /// What it costs for a value of type `from` to go where `to` is
    /// wanted, as AngelScript counts an overload's: 0 the same type, a
    /// step each up the types it extends, 1 an integer into a real, 1
    /// `null` into a handle, a string or code, 2 into a number; `None`
    /// when it can't go (a value whose type isn't known: 0).
    fn cost(&self, from: Option<&Ty>, to: &str) -> Option<u32> {
        let Some(from) = from else { return Some(0) };
        let unchecked = |t: &str| t == "thistype" || self.all().any(|d| d.others.contains(t));
        if unchecked(to) || matches!(from, Ty::Is(f) if unchecked(f)) {
            return Some(1);
        }
        match from {
            Ty::Nothing => None,
            Ty::Null if to == "boolean" => None,
            Ty::Null if matches!(to, "integer" | "real") => Some(2),
            Ty::Null => Some(1),
            Ty::Is(f) if f == to => Some(0),
            Ty::Is(f) if f == "integer" && to == "real" => Some(1),
            Ty::Is(f) => {
                let mut t = f.as_str();
                for steps in 0..64 {
                    if t == to {
                        return Some(steps);
                    }
                    t = self.parent(t)?;
                }
                None
            }
        }
    }

    fn extends(&self, ty: &str, to: &str) -> bool {
        let mut t = ty;
        // A loop of `extends` mustn't hang the check.
        for _ in 0..64 {
            if t == to {
                return true;
            }
            match self.parent(t) {
                Some(p) => t = p,
                None => return false,
            }
        }
        false
    }

    /// Can a value of type `from` go where `to` is wanted? `null` goes into
    /// anything but a boolean (a handle, a string, code; an integer or a
    /// real, as 0: the game's, pjass's); an integer into a real; a type
    /// into one it extends.
    fn assignable(&self, from: &Ty, to: &str) -> bool {
        // vJASS's types (a struct's values are integers): anything.
        let unchecked = |t: &str| t == "thistype" || self.all().any(|d| d.others.contains(t));
        if unchecked(to) || matches!(from, Ty::Is(f) if unchecked(f)) {
            return true;
        }
        match from {
            Ty::Null => to != "boolean",
            Ty::Nothing => false,
            Ty::Is(f) => f == to || (f == "integer" && to == "real") || self.extends(f, to),
        }
    }
}

/// The type of a value: a type's name, `null`, or nothing (a call of a
/// function that returns nothing).
#[derive(Debug, Clone, PartialEq)]
enum Ty {
    Is(String),
    Null,
    Nothing,
}

impl Ty {
    fn of(name: &str) -> Ty {
        Ty::Is(name.to_string())
    }

    fn name(&self) -> &str {
        match self {
            Ty::Is(n) => n,
            Ty::Null => "null",
            Ty::Nothing => "nothing",
        }
    }

    fn is(&self, name: &str) -> bool {
        matches!(self, Ty::Is(n) if n == name)
    }

    fn numeric(&self) -> bool {
        self.is("integer") || self.is("real")
    }
}

/// Every name `program` uses that isn't declared in it or in `env`, every
/// call with the wrong number of arguments, and every value of the wrong
/// type (`type-mismatch`, `array-access`, `constant-assignment`); sorted by
/// line.
pub fn check(program: &Program, env: &[&Declarations]) -> Vec<Diagnostic> {
    check_as(program, env, false)
}

/// [`check`] of strict JASS, the game's: a function's name is no value
/// there (vJASS's pointer).
pub fn check_strict(program: &Program, env: &[&Declarations]) -> Vec<Diagnostic> {
    check_as(program, env, true)
}

fn check_as(program: &Program, env: &[&Declarations], strict: bool) -> Vec<Diagnostic> {
    let own = Declarations::of(program);
    let scope = Scope { own: &own, env, libraries: Vec::new() };
    let mut c = Checker::new(scope, strict);
    c.items(&program.items);
    c.out.sort_by_key(|d| d.line);
    c.out
}

/// The name a build gives an overload of `name` taking `params`: each its
/// own, `name__` and its parameters' types (`Log__string`, `F__nothing`).
pub fn overload_name(name: &str, params: &[String]) -> String {
    if params.is_empty() { format!("{name}__nothing") } else { format!("{name}__{}", params.join("_")) }
}

/// `program` with its overloads named apart for the game, which has none
/// (jass-vm's, as AngelScript's): each function of a name more than
/// one has (with `env`) named [`overload_name`], each call of one named as
/// the overload it calls ([`resolve_calls`]). A program without them is
/// left as it is.
pub fn rename_overloads(program: &mut Program, env: &[&Declarations]) {
    let mut all = Declarations::of(program);
    for d in env {
        all.extend(d);
    }
    // `main` and `config` are the game's to call: never overloads.
    let overloaded: HashSet<String> = all.overloads.iter().filter(|(k, v)| v.len() > 1 && !matches!(k.as_str(), "main" | "config")).map(|(k, _)| k.clone()).collect();
    if overloaded.is_empty() {
        return;
    }
    // A native keeps its name (the game's): a call of it isn't renamed.
    let natives: Vec<(String, Vec<String>)> = all.overloads.iter().flat_map(|(k, v)| v.iter().filter(|s| s.native).map(move |s| (k.clone(), s.params.clone()))).collect();
    let calls: Vec<(Span, String, Vec<String>)> = resolve_calls(program, env).into_iter().filter(|(_, n, p)| !natives.iter().any(|(nn, np)| nn == n && np == p)).collect();
    rename_items(&mut program.items, &overloaded, &calls);
}

type Calls = [(Span, String, Vec<String>)];

fn rename_items(items: &mut [TopLevel], overloaded: &HashSet<String>, calls: &Calls) {
    for item in items {
        match item {
            TopLevel::Function(f) => {
                if overloaded.contains(&f.sig.name) {
                    let params: Vec<String> = f.sig.params.iter().map(|p| p.type_name.clone()).collect();
                    f.sig.name = overload_name(&f.sig.name, &params);
                }
                rename_stmts(&mut f.body, overloaded, calls);
            }
            // A library's or scope's private function is its own, no
            // overload: it, and what's named so in it, keep the name.
            TopLevel::Library(l) => {
                let own: HashSet<String> = l.items.iter().filter_map(|i| match i {
                    TopLevel::Function(f) if matches!(f.sig.modifiers.access, Access::Private | Access::Public) => Some(f.sig.name.clone()),
                    _ => None,
                }).collect();
                if own.iter().any(|n| overloaded.contains(n)) {
                    let inner: HashSet<String> = overloaded.difference(&own).cloned().collect();
                    rename_items(&mut l.items, &inner, calls);
                } else {
                    rename_items(&mut l.items, overloaded, calls);
                }
            }
            TopLevel::StaticIf { branches, else_branch, .. } => {
                for (_, b) in branches {
                    rename_items(b, overloaded, calls);
                }
                if let Some(b) = else_branch {
                    rename_items(b, overloaded, calls);
                }
            }
            TopLevel::Struct(st) => rename_members(&mut st.members, overloaded, calls),
            TopLevel::Module(t) | TopLevel::Interface(t) => rename_members(&mut t.members, overloaded, calls),
            TopLevel::Stmt(s) => rename_stmts(std::slice::from_mut(s), overloaded, calls),
            _ => {}
        }
    }
}

fn rename_members(members: &mut [crate::ast::StructMember], overloaded: &HashSet<String>, calls: &Calls) {
    for m in members {
        if let crate::ast::StructMember::Method(m) = m
            && let Some(body) = m.body.as_mut()
        {
            rename_stmts(body, overloaded, calls);
        }
    }
}

/// The overload a call at `span` (a statement's: `line`) of `name` calls.
fn called(name: &str, at: Span, calls: &Calls) -> Option<String> {
    calls.iter().find(|(s, n, _)| n == name && *s == at).map(|(_, n, p)| overload_name(n, p))
}

fn rename_stmts(body: &mut [Stmt], overloaded: &HashSet<String>, calls: &Calls) {
    for s in body {
        match s {
            Stmt::Call { name, args, line, .. } => {
                if overloaded.contains(name)
                    && let Some(new) = called(name, Span::whole_line(*line), calls)
                {
                    *name = new;
                }
                rename_exprs(args, overloaded, calls);
            }
            Stmt::Local { initializer, .. } => rename_opt(initializer, overloaded, calls),
            Stmt::Set { index, value, .. } => {
                rename_opt(index, overloaded, calls);
                rename_expr(value, overloaded, calls);
            }
            Stmt::SetMember { target, index, value, .. } => {
                rename_expr(target, overloaded, calls);
                rename_opt(index, overloaded, calls);
                rename_expr(value, overloaded, calls);
            }
            Stmt::CallMethod { call, .. } => rename_expr(call, overloaded, calls),
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                for (c, b) in branches {
                    rename_expr(c, overloaded, calls);
                    rename_stmts(b, overloaded, calls);
                }
                if let Some(b) = else_branch {
                    rename_stmts(b, overloaded, calls);
                }
            }
            Stmt::Loop { body, .. } => rename_stmts(body, overloaded, calls),
            Stmt::ExitWhen { cond, .. } => rename_expr(cond, overloaded, calls),
            Stmt::Return { value, .. } => rename_opt(value, overloaded, calls),
            Stmt::Debug { stmt, .. } => rename_stmts(std::slice::from_mut(stmt.as_mut()), overloaded, calls),
        }
    }
}

fn rename_opt(e: &mut Option<Expr>, overloaded: &HashSet<String>, calls: &Calls) {
    if let Some(e) = e {
        rename_expr(e, overloaded, calls);
    }
}

fn rename_exprs(es: &mut [Expr], overloaded: &HashSet<String>, calls: &Calls) {
    for e in es {
        rename_expr(e, overloaded, calls);
    }
}

fn rename_expr(e: &mut Expr, overloaded: &HashSet<String>, calls: &Calls) {
    let span = e.span;
    match &mut e.kind {
        ExprKind::Call(name, args) => {
            if overloaded.contains(name.as_str())
                && let Some(new) = called(name, name_span(span, name), calls)
            {
                *name = new;
            }
            rename_exprs(args, overloaded, calls);
        }
        ExprKind::ArrayAccess(_, i) | ExprKind::Unary(_, i) | ExprKind::Member(i, _) => rename_expr(i, overloaded, calls),
        ExprKind::Binary(a, _, b) | ExprKind::Index(a, b) => {
            rename_expr(a, overloaded, calls);
            rename_expr(b, overloaded, calls);
        }
        ExprKind::MethodCall(o, _, args) => {
            rename_expr(o, overloaded, calls);
            rename_exprs(args, overloaded, calls);
        }
        _ => {}
    }
}

/// Each call of an overloaded function in `program` (jass-vm): its
/// span, the function's name, and the parameters of the overload it calls,
/// as [`check`] chooses it (what a build names it by).
pub fn resolve_calls(program: &Program, env: &[&Declarations]) -> Vec<(Span, String, Vec<String>)> {
    let own = Declarations::of(program);
    let scope = Scope { own: &own, env, libraries: Vec::new() };
    let mut c = Checker::new(scope, false);
    c.items(&program.items);
    c.resolved
}

/// A call of a function declared nowhere: what its arguments are, and
/// what's wanted of it where it's called (`code_natives` writes its
/// declaration of them).
#[derive(Debug, Clone, PartialEq)]
pub struct UnknownCall {
    pub name: String,
    /// Each argument's type, when it's told.
    pub args: Vec<Option<String>>,
    /// The type wanted of its value (a `set`'s variable, an argument's
    /// parameter, a condition's boolean ...); `None` when nothing says.
    pub returns: Option<String>,
    /// Called as a statement (`call F()`): returns nothing, as far as it says.
    pub statement: bool,
    pub line: usize,
    start: (usize, usize),
}

/// Every call in `program` of a function neither it nor `env` declares.
pub fn unknown_calls(program: &Program, env: &[&Declarations]) -> Vec<UnknownCall> {
    let own = Declarations::of(program);
    let scope = Scope { own: &own, env, libraries: Vec::new() };
    let mut c = Checker::new(scope, false);
    c.items(&program.items);
    c.unknown_calls
}

/// A variable as a function sees it: its type, is it an array, is it a
/// constant.
struct Var {
    ty: String,
    array: bool,
    constant: bool,
}

struct Checker<'a> {
    scope: Scope<'a>,
    out: Vec<Diagnostic>,
    /// The parameters and locals of the function being checked: type and
    /// whether an array.
    locals: HashMap<String, (String, bool)>,
    /// What the function being checked returns (`None`: nothing).
    returns: Option<Option<String>>,
    /// vJASS: the struct whose method is being checked (`this`,
    /// `thistype`).
    current: Option<String>,
    /// The function being checked is a `constant function`.
    constant_fn: bool,
    /// The types a parameter or a local of the function hides (named as
    /// them): not to be named after it.
    hidden_types: HashSet<String>,
    /// vJASS: the fields of the struct (module, interface) whose method is
    /// checked, which it names without `this.`: their type and whether an
    /// array; and every member's name it may (its modules', its
    /// parent's: no type here).
    fields: HashMap<String, (String, bool)>,
    members: HashSet<String>,
    /// Its sized arrays' elements ([`size_of`]).
    sizes: HashMap<String, i64>,
    /// The counting loops' variables around, on their last rounds.
    last: HashMap<String, i64>,
    /// vJASS: checking a struct's, module's or interface's members.
    in_type: bool,
    /// Strict JASS ([`check_strict`]).
    strict: bool,
    /// Each call of an overloaded function: its span, the name, and the
    /// parameters of the overload it calls.
    resolved: Vec<(Span, String, Vec<String>)>,
    /// The calls of functions declared nowhere ([`unknown_calls`]).
    unknown_calls: Vec<UnknownCall>,
}

/// The span of `name` at the start of `span` (a call's, an array
/// access's): the name alone is marked.
fn name_span(span: Span, name: &str) -> Span {
    Span::new(span.start_line, span.start_col, span.start_line, span.start_col + name.chars().count())
}

impl<'a> Checker<'a> {
    fn new(scope: Scope<'a>, strict: bool) -> Self {
        Checker { scope, out: Vec::new(), locals: HashMap::new(), returns: None, current: None, constant_fn: false, hidden_types: HashSet::new(), fields: HashMap::new(), members: HashSet::new(), sizes: HashMap::new(), last: HashMap::new(), in_type: false, strict, resolved: Vec::new(), unknown_calls: Vec::new() }
    }

    fn items(&mut self, items: &[TopLevel]) {
        for item in items {
            match item {
                TopLevel::Function(f) => self.function(f),
                TopLevel::Native(sig) | TopLevel::FunctionInterface(sig) => self.signature(sig),
                TopLevel::Globals(decls) => decls.iter().for_each(|g| self.global(g)),
                TopLevel::Global(g) => self.global(g),
                TopLevel::TypeDef { extends, line, .. } => self.type_name(extends, *line),
                TopLevel::Library(l) => {
                    let mut d = Declarations::default();
                    d.add_items(&l.items, &[]);
                    self.scope.libraries.push(d);
                    self.items(&l.items);
                    self.scope.libraries.pop();
                }
                TopLevel::StaticIf { branches, else_branch, .. } => {
                    for (cond, _) in branches {
                        self.condition(cond, "static if");
                    }
                    let kept: Vec<TopLevel> = self.scope.kept(branches, else_branch.as_ref()).into_iter().flatten().cloned().collect();
                    self.items(&kept);
                }
                TopLevel::Struct(StructDecl { members, .. }) | TopLevel::Module(TypeDecl { members, .. }) | TopLevel::Interface(TypeDecl { members, .. }) => {
                    self.current = match item {
                        TopLevel::Struct(st) => Some(st.name.clone()),
                        _ => None,
                    };
                    if let TopLevel::Struct(st) = item
                        && st.extends.as_deref() == Some("array")
                    {
                        self.array_struct_modules(st);
                    }
                    for m in members {
                        if let StructMember::StaticIf { branches, .. } = m {
                            branches.iter().for_each(|(c, _)| self.condition(c, "static if"));
                        }
                    }
                    let own = Members::of(members);
                    let own = match item {
                        TopLevel::Struct(st) => Members { parent: st.extends.clone().filter(|p| p != "array"), ..own },
                        _ => own,
                    };
                    self.members = self.scope.members_of(&own);
                    // A module's: those of the structs implementing it too,
                    // any file's (JassHelper puts the module into each).
                    if let TopLevel::Module(m) = item {
                        let users: Vec<Members> = self.scope.all().flat_map(|d| d.structs.values()).filter(|s| s.implements.contains(&m.name)).cloned().collect();
                        for s in users {
                            let theirs = self.scope.members_of(&Members { implements: Vec::new(), ..s });
                            self.members.extend(theirs);
                        }
                    }
                    // What every struct has (JassHelper's).
                    self.members.extend(["allocate", "deallocate", "create", "destroy", "getType", "typeid"].map(String::from));
                    self.in_type = true;
                    if let TopLevel::Struct(st) = item {
                        self.hidden_fields(st);
                    }
                    self.sizes = all_members(members)
                        .into_iter()
                        .filter_map(|m| match m {
                            StructMember::Field(g) => Some((g.name.clone(), size_of(g, &|n| self.constant(n))?)),
                            _ => None,
                        })
                        .collect();
                    self.fields = all_members(members)
                        .into_iter()
                        .filter_map(|m| match m {
                            StructMember::Field(g) => Some((g.name.clone(), (g.type_name.clone(), g.is_array))),
                            _ => None,
                        })
                        .collect();
                    for m in all_members(members) {
                        match m {
                            StructMember::Field(g) => self.field(g),
                            StructMember::Method(MethodDecl { sig, body: Some(body), .. }) => {
                                self.function(&FunctionDecl { sig: sig.clone(), body: body.clone() });
                            }
                            StructMember::Method(MethodDecl { sig, .. }) => self.signature(sig),
                            StructMember::Implement { .. } | StructMember::StaticIf { .. } => {}
                        }
                    }
                    self.current = None;
                    self.fields.clear();
                    self.sizes.clear();
                    self.members.clear();
                    self.in_type = false;
                }
                TopLevel::Stmt(_) | TopLevel::Zinc(_) | TopLevel::Keyword { .. } | TopLevel::Hook { .. } => {}
            }
        }
    }

    fn push(&mut self, d: Diagnostic, span: Option<Span>) {
        self.out.push(match span {
            Some(s) => d.at(s),
            None => d,
        });
    }

    fn unknown(&mut self, what: &str, name: &str, line: usize, span: Option<Span>) {
        self.push(Diagnostic::error(rule::UNKNOWN_NAME, format!("{what} '{name}' is declared nowhere"), line), span);
    }

    /// `ty` (a value's) where `want` is wanted, `what` saying where.
    fn expect(&mut self, ty: Option<Ty>, want: &str, what: impl FnOnce() -> String, line: usize, span: Option<Span>) {
        let Some(ty) = ty else {
            // A call of a function declared nowhere: what's wanted of it.
            if let Some(s) = span
                && let Some(u) = self.unknown_calls.iter_mut().rev().find(|u| u.start == (s.start_line, s.start_col) && u.returns.is_none())
            {
                u.returns = Some(want.to_string());
            }
            return;
        };
        // A type that isn't known was reported as unknown already.
        if !self.scope.type_known(want) || self.scope.assignable(&ty, want) {
            return;
        }
        let message = match ty {
            Ty::Nothing => format!("{} is a call of a function that returns nothing, where {want} is wanted", what()),
            t => format!("{} is {}, where {want} is wanted", what(), article(t.name())),
        };
        self.push(Diagnostic::error(rule::TYPE_MISMATCH, message, line), span);
    }

    /// vJASS: a function's name alone (`F(F)`) where a number is wanted: its
    /// number goes there, with no complaint of JassHelper's
    /// (`function-as-number`).
    fn function_as_number(&mut self, e: &Expr, want: &str, what: impl FnOnce() -> String) {
        let ExprKind::Var(n) = &e.kind else { return };
        let variable = self.locals.contains_key(n) || self.fields.contains_key(n) || self.members.contains(n) || self.scope.global(n).is_some();
        if self.strict || !matches!(want, "integer" | "real") || variable || self.scope.function(n).is_none() {
            return;
        }
        let message = format!("{} is the function '{n}' itself, not a call of it: the number JassHelper gives it goes there. A slip, or, when that is meant, write it with its function interface (Interface.{n})", what());
        self.push(Diagnostic::warning(rule::FUNCTION_AS_NUMBER, message, e.span.start_line), Some(e.span));
    }

    fn mismatch(&mut self, message: String, line: usize, span: Option<Span>) {
        self.push(Diagnostic::error(rule::TYPE_MISMATCH, message, line), span);
    }

    fn type_name(&mut self, name: &str, line: usize) {
        if !self.scope.type_known(name) {
            self.unknown("the type", name, line, None);
        }
    }

    fn signature(&mut self, sig: &FunctionSig) {
        for p in &sig.params {
            self.type_name(&p.type_name, sig.line);
        }
        if let Some(r) = &sig.returns {
            self.type_name(r, sig.line);
        }
    }

    fn global(&mut self, g: &GlobalDecl) {
        self.type_name(&g.type_name, g.line);
        if PRIMITIVES.contains(&g.name.as_str()) || self.scope.all().any(|d| d.types.contains_key(&g.name)) {
            let d = Diagnostic::error(rule::HIDDEN_TYPE, format!("the global '{}' is named as a type, which the game doesn't allow: globals and types share their names", g.name), g.line);
            self.push(d, None);
        }
        self.initial(g);
    }

    /// A struct's field: its name may be a type's (`real timer`), as a
    /// build writes it its own (`s__Data_timer`).
    fn field(&mut self, g: &GlobalDecl) {
        self.type_name(&g.type_name, g.line);
        self.initial(g);
    }

    /// The value a global or a field is given.
    fn initial(&mut self, g: &GlobalDecl) {
        if let Some(e) = &g.initializer {
            let ty = self.expr(e);
            self.expect(ty, &g.type_name, || format!("the value of '{}'", g.name), g.line, Some(e.span));
            self.function_as_number(e, &g.type_name, || format!("the value of '{}'", g.name));
        }
    }

    fn function(&mut self, f: &FunctionDecl) {
        self.signature(&f.sig);
        for p in &f.sig.params {
            self.shadowing(&p.name, "parameter", f.sig.line);
        }
        self.locals = f.sig.params.iter().map(|p| (p.name.clone(), (p.type_name.clone(), false))).collect();
        collect_locals(&f.body, &mut self.locals);
        self.returns = Some(f.sig.returns.clone());
        self.constant_fn = f.sig.is_constant;
        self.stmts(&f.body);
        self.locals.clear();
        self.returns = None;
        self.constant_fn = false;
        self.hidden_types.clear();
    }

    /// A parameter's or a local's name: a type's or a function's is the
    /// game's error (`shadowed-name`); a global variable's, legal, hidden
    /// there (`shadowed-global`).
    fn shadowing(&mut self, name: &str, what: &str, line: usize) {
        let ty = PRIMITIVES.contains(&name) || self.scope.all().any(|d| d.types.contains_key(name));
        if ty {
            // The type can't be named in the function from here.
            self.hidden_types.insert(name.to_string());
        }
        if PRIMITIVES.contains(&name) {
            // A primitive's name is the game's, as pjass has it.
            let d = Diagnostic::error(rule::HIDDEN_TYPE, format!("the {what} '{name}' is named as the type {name}, which the game doesn't allow"), line);
            self.push(d, None);
        } else if ty || self.scope.all().any(|d| d.functions.contains_key(name)) {
            let of = if ty { "a type" } else { "a function" };
            let d = Diagnostic::warning(rule::SHADOWED_NAME, format!("the {what} '{name}' is named as {of}: legal, the context tells them apart, but confusing"), line);
            self.push(d, None);
        } else if self.scope.all().any(|d| d.globals.contains_key(name)) {
            let d = Diagnostic::warning(rule::SHADOWED_GLOBAL, format!("the {what} '{name}' hides the global variable '{name}' here"), line);
            self.push(d, None);
        }
    }

    /// The variable `name`: a parameter or local, else a global. `None`
    /// when it's unknown (reported) or of another language.
    fn var(&mut self, name: &str, line: usize, span: Option<Span>) -> Option<Var> {
        if let Some((ty, array)) = self.locals.get(name) {
            return Some(Var { ty: ty.clone(), array: *array, constant: false });
        }
        // vJASS: a field of the struct, `this.` left out (in its methods:
        // a field's initializer sees them too).
        if let Some((ty, array)) = self.fields.get(name) {
            return Some(Var { ty: ty.clone(), array: *array, constant: false });
        }
        if self.members.contains(name) {
            return None;
        }
        // vJASS: whether a library is there, false when it isn't.
        if name.strip_prefix("LIBRARY_").is_some_and(|l| !l.is_empty()) || name == "DEBUG_MODE" {
            return Some(Var { ty: "boolean".into(), array: false, constant: true });
        }
        // vJASS: the scope's prefix (`Lib_`, `Lib__` for private names).
        if matches!(name, "SCOPE_PREFIX" | "SCOPE_PRIVATE") {
            return Some(Var { ty: "string".into(), array: false, constant: true });
        }
        // vJASS: `this` in a method (`set this = ...` too).
        if name == "this" && self.in_type {
            return Some(Var { ty: "thistype".into(), array: false, constant: false });
        }
        match self.scope.global(name) {
            Some(Some(g)) => Some(Var { ty: g.type_name.clone(), array: g.is_array, constant: g.constant }),
            Some(None) => None,
            // vJASS: a function's name as a value is its pointer, for a
            // function interface (`repeater3(2.0, double)`): no variable,
            // and no type here.
            None if !self.strict && self.scope.function(name).is_some() => None,
            None => {
                self.unknown("the variable", name, line, span);
                None
            }
        }
    }

    /// `hidden-field`: an instance field of `st` named as one of a struct it
    /// extends (or of a module that one implements): two fields, the
    /// parent's code reading its own.
    fn hidden_fields(&mut self, st: &StructDecl) {
        let mut at = st.extends.clone();
        let mut theirs: HashMap<String, String> = HashMap::new();
        for _ in 0..64 {
            let Some(name) = at else { break };
            let Some(m) = self.scope.all().find_map(|d| d.structs.get(&name)).cloned() else { break };
            let modules: Vec<Members> = m.implements.iter().filter_map(|i| self.scope.all().find_map(|d| d.modules.get(i)).cloned()).collect();
            for x in std::iter::once(&m).chain(&modules) {
                for (f, ..) in x.fields.iter().filter(|f| !x.private.contains(&f.0)) {
                    theirs.entry(f.clone()).or_insert_with(|| name.clone());
                }
            }
            at = m.parent;
        }
        for m in all_members(&st.members) {
            let StructMember::Field(g) = m else { continue };
            if let Some(parent) = theirs.get(&g.name).filter(|_| !g.modifiers.is_static) {
                let d = Diagnostic::warning(rule::HIDDEN_FIELD, format!("'{0}' is a second field: '{parent}', which '{1}' extends, has its own '{0}', and its code still reads that one (another value for it is set in 'create', not declared)", g.name, st.name), g.line);
                self.push(d, None);
            }
        }
    }

    /// `array-bounds`: `name[index]`, a field's when `field` (`this.name`),
    /// its index a number outside the size declared.
    /// A constant integer global's value seen here (no local hiding it).
    fn constant(&self, n: &str) -> Option<i64> {
        if self.locals.contains_key(n) || self.members.contains(n) {
            return None;
        }
        self.scope.global(n).flatten().filter(|g| g.constant).and_then(|g| g.value)
    }

    fn bounds(&mut self, name: &str, index: &Expr, field: bool) {
        // The loop's variables on their last rounds, those it's of.
        let of = std::cell::RefCell::new(Vec::new());
        let Some(i) = int_of(index, &|n| match self.last.get(n) {
            Some(v) => {
                let mut of = of.borrow_mut();
                if !of.iter().any(|(m, _)| m == n) {
                    of.push((n.to_string(), *v));
                }
                Some(*v)
            }
            None => self.constant(n),
        }) else {
            return;
        };
        let of = of.into_inner();
        let when = if of.is_empty() { String::new() } else { format!(" (the loop's last round: {})", of.iter().map(|(n, v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ")) };
        let size = if !field && self.locals.contains_key(name) {
            None
        } else if field || self.fields.contains_key(name) {
            self.sizes.get(name).copied()
        } else if self.members.contains(name) {
            None
        } else {
            self.scope.global(name).flatten().and_then(|g| g.size)
        };
        if let Some(n) = size.filter(|n| i < 0 || i >= *n) {
            let d = Diagnostic::warning(rule::ARRAY_BOUNDS, format!("'{name}' has {n} elements, 0 to {}: there's no {i}{when}", n - 1), index.span.start_line);
            self.push(d, Some(index.span));
        }
    }

    /// An array's index, an integer.
    fn index(&mut self, index: &Expr) {
        let ty = self.expr(index);
        self.expect(ty, "integer", || "an array's index".to_string(), index.span.start_line, Some(index.span));
    }

    fn call(&mut self, name: &str, args: &[Expr], line: usize, span: Option<Span>) -> Option<Ty> {
        let types: Vec<Option<Ty>> = args.iter().map(|a| self.expr(a)).collect();
        // vJASS: `thistype(x)`, a cast; `integer(x)`, a struct's or a
        // dynamic array's number.
        if name == "thistype" {
            return None;
        }
        if name == "integer" && args.len() == 1 {
            return Some(Ty::of("integer"));
        }
        // A method of the struct's, `this.` left out: no type here.
        if self.members.contains(name) && !self.locals.contains_key(name) {
            return None;
        }
        let sig = match self.scope.function(name) {
            None => {
                self.unknown("the function", name, line, span);
                let args = types.iter().map(|t| t.as_ref().filter(|t| !matches!(t, Ty::Nothing)).map(|t| t.name().to_string())).collect();
                let start = span.map_or((0, 0), |s| (s.start_line, s.start_col));
                self.unknown_calls.push(UnknownCall { name: name.to_string(), args, returns: None, statement: span.is_none(), line, start });
                return None;
            }
            Some(None) => return None,
            Some(Some(sig)) => sig.clone(),
        };
        // Overloads: the one the arguments fit at the least cost.
        let overloads = self.scope.overloads(name);
        let sig = if overloads.len() > 1 {
            let costs: Vec<(u32, &Signature)> = overloads
                .iter()
                .filter(|o| o.params.len() == args.len())
                .filter_map(|o| {
                    let all: Option<Vec<u32>> = types.iter().zip(&o.params).map(|(t, p)| self.scope.cost(t.as_ref(), p)).collect();
                    Some((all?.iter().sum(), o))
                })
                .collect();
            let shown = |o: &Signature| format!("{name}({})", o.params.join(", "));
            match costs.iter().map(|(c, _)| *c).min() {
                None => {
                    let given: Vec<String> = types.iter().map(|t| t.as_ref().map_or("?".to_string(), |t| t.name().to_string())).collect();
                    let have: Vec<String> = overloads.iter().map(shown).collect();
                    self.push(Diagnostic::error(rule::ARGUMENT_COUNT, format!("no '{name}' takes ({}): there are {}", given.join(", "), have.join(", ")), line), span);
                    return Some(overloads[0].returns.as_deref().map_or(Ty::Nothing, Ty::of));
                }
                Some(best) => {
                    let fit: Vec<&Signature> = costs.iter().filter(|(c, _)| *c == best).map(|(_, o)| *o).collect();
                    if fit.len() > 1 {
                        let both: Vec<String> = fit.iter().map(|o| shown(o)).collect();
                        self.push(Diagnostic::error(rule::AMBIGUOUS_CALL, format!("'{name}' could be {}: they fit as well (convert an argument to say which)", both.join(" or ")), line), span);
                    }
                    let chosen = fit[0].clone();
                    // A statement's call (`call F()`): its line's.
                    let at = span.unwrap_or(Span::whole_line(line));
                    self.resolved.push((at, name.to_string(), chosen.params.clone()));
                    chosen
                }
            }
        } else {
            sig
        };
        if self.constant_fn && !sig.constant {
            self.push(Diagnostic::error(rule::CONSTANT_FUNCTION, format!("a constant function calls '{name}', which isn't constant"), line), span);
        }
        // `Filter`, `Condition`: a function returning boolean.
        if matches!(name, "Filter" | "Condition")
            && let [a] = args
            && let ExprKind::FuncRef(f) = &a.kind
            && let Some(Some(fs)) = self.scope.function(f)
            && fs.returns.as_deref() != Some("boolean")
        {
            let d = Diagnostic::warning(rule::FILTER_RETURNS_BOOLEAN, format!("'{f}' given to '{name}' doesn't return boolean"), a.span.start_line);
            self.push(d, Some(a.span));
        }
        if sig.params.len() != args.len() {
            let takes = match sig.params.len() {
                0 => "nothing".to_string(),
                1 => "1 argument".to_string(),
                n => format!("{n} arguments"),
            };
            self.push(Diagnostic::error(rule::ARGUMENT_COUNT, format!("'{name}' takes {takes}, not {}", args.len()), line), span);
        } else {
            // A code value given a game's function for a boolexpr is
            // `Condition(function F)` (JassHelper's, the build's).
            let game = sig.native || !self.scope.own.functions.contains_key(name);
            for (i, ((a, ty), want)) in args.iter().zip(types).zip(&sig.params).enumerate() {
                if game && want == "boolexpr" && ty.as_ref().is_some_and(|t| t.is("code")) {
                    continue;
                }
                self.expect(ty, want, || format!("argument {} of '{name}'", i + 1), a.span.start_line, Some(a.span));
                self.function_as_number(a, want, || format!("argument {} of '{name}'", i + 1));
            }
        }
        Some(sig.returns.as_deref().map_or(Ty::Nothing, Ty::of))
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    /// A condition (`if`, `elseif`, `exitwhen`): a boolean.
    fn condition(&mut self, cond: &Expr, what: &str) {
        let ty = self.expr(cond);
        self.expect(ty, "boolean", || format!("the condition of '{what}'"), cond.span.start_line, Some(cond.span));
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Local { type_name, name, initializer, line, .. } => {
                self.type_name(type_name, *line);
                if self.hidden_types.contains(type_name) {
                    let d = Diagnostic::error(rule::HIDDEN_TYPE, format!("the type '{type_name}' is named after a parameter or a local of its name hid it: the game can't read it here"), *line);
                    self.push(d, None);
                }
                self.shadowing(name, "local", *line);
                if let Some(e) = initializer {
                    let ty = self.expr(e);
                    self.expect(ty, type_name, || format!("the value of '{name}'"), *line, Some(e.span));
                    self.function_as_number(e, type_name, || format!("the value of '{name}'"));
                }
            }
            Stmt::Set { name, index, op, value, line, .. } => {
                let var = self.var(name, *line, None);
                if let Some(i) = index {
                    self.bounds(name, i, false);
                }
                if self.constant_fn && var.is_some() && !self.locals.contains_key(name) {
                    let d = Diagnostic::error(rule::CONSTANT_FUNCTION, format!("a constant function sets the global '{name}'"), *line);
                    self.push(d, None);
                }
                if let Some(i) = index {
                    self.index(i);
                }
                let ty = self.expr(value);
                let Some(var) = var else { return };
                // `+=`, `-=`: what's set is the target's sum with the value
                // (difference), its element's for an array.
                let ty = match op {
                    Some(op) if var.array == index.is_some() => self.binary(*op, Some(Ty::of(&var.ty)), ty, value),
                    _ => ty,
                };
                if var.constant {
                    let d = Diagnostic::error(rule::CONSTANT_ASSIGNMENT, format!("'{name}' is a constant: it can't be set"), *line);
                    self.push(d, None);
                }
                match (var.array, index.is_some()) {
                    (true, false) => self.array(format!("'{name}' is an array: it's set by an index ({name}[i] = ...)"), *line, None),
                    // vJASS: an element of a dynamic array, or a struct's `[]=`.
                    (false, true) => match self.scope.element_of(&var.ty) {
                        Some(Some(e)) => self.expect(ty, &e, || format!("the value set to an element of '{name}'"), *line, Some(value.span)),
                        Some(None) => {}
                        None => self.array(format!("'{name}' isn't an array: it has no index"), *line, None),
                    },
                    _ => {
                        self.expect(ty, &var.ty, || format!("the value set to '{name}'"), *line, Some(value.span));
                        self.function_as_number(value, &var.ty, || format!("the value set to '{name}'"));
                    }
                }
            }
            Stmt::Call { name, args, line, .. } => {
                self.call(name, args, *line, None);
            }
            Stmt::If { branches, else_branch, .. } => {
                // What's under a condition may not run on the last round.
                let last = std::mem::take(&mut self.last);
                for (i, (cond, body)) in branches.iter().enumerate() {
                    self.condition(cond, if i == 0 { "if" } else { "elseif" });
                    self.stmts(body);
                }
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
                self.last = last;
            }
            Stmt::Loop { body, .. } => {
                let last = last_round(body, &|n| self.constant(n));
                for (k, s) in body.iter().enumerate() {
                    let here = last.as_ref().filter(|l| l.at(k));
                    let before = here.map(|l| self.last.insert(l.name.clone(), l.value));
                    self.stmt(s);
                    if let (Some(l), Some(before)) = (here, before) {
                        match before {
                            Some(v) => self.last.insert(l.name.clone(), v),
                            None => self.last.remove(&l.name),
                        };
                    }
                }
            }
            Stmt::ExitWhen { cond, .. } => self.condition(cond, "exitwhen"),
            Stmt::Return { value, line } => {
                let ty = value.as_ref().map(|v| self.expr(v));
                match (self.returns.clone().flatten(), value) {
                    (Some(want), Some(v)) => {
                        let ty = ty.flatten();
                        // What converts elsewhere and not in a `return`: an
                        // integer to a real, null to a number, boolean or code.
                        let no = match &ty {
                            Some(Ty::Is(t)) if t == "integer" && want == "real" => Some("an integer"),
                            Some(Ty::Null) if matches!(want.as_str(), "integer" | "real" | "code") => Some("null"),
                            _ => None,
                        };
                        if let Some(what) = no {
                            let d = Diagnostic::error(rule::RETURN_CONVERSION, format!("{what} returned where {want} is wanted: the game converts it in a 'set', not in a 'return'"), *line);
                            self.push(d, Some(v.span));
                        } else {
                            self.expect(ty, &want, || "the value returned".to_string(), *line, Some(v.span));
                            self.function_as_number(v, &want, || "the value returned".to_string());
                        }
                    }
                    (None, Some(v)) => {
                        self.mismatch("the function returns nothing: 'return' takes no value here".to_string(), *line, Some(v.span))
                    }
                    // A missing value: `missing-return`'s, or nothing to return.
                    (_, None) => {}
                }
            }
            Stmt::Debug { stmt, .. } => self.stmt(stmt),
            Stmt::SetMember { target, index, value, .. } => {
                self.expr(target);
                if let Some(i) = index {
                    if let ExprKind::Member(o, f) = &target.kind
                        && matches!(o.kind, ExprKind::This)
                    {
                        self.bounds(f, i, true);
                    }
                    self.index(i);
                }
                self.expr(value);
            }
            Stmt::CallMethod { call, .. } => {
                self.expr(call);
            }
            Stmt::StaticIf { branches, else_branch, .. } => {
                for (cond, _) in branches {
                    self.condition(cond, "static if");
                }
                // A branch of a library that isn't there is left out, as
                // the build leaves it out.
                for body in self.scope.kept(branches, else_branch.as_ref()) {
                    self.stmts(body);
                }
            }
        }
    }

    fn array(&mut self, message: String, line: usize, span: Option<Span>) {
        self.push(Diagnostic::error(rule::ARRAY_ACCESS, message, line), span);
    }

    /// The type of `e`, its parts checked; `None` when it can't be known
    /// (an unknown name, reported, or another language's).
    fn expr(&mut self, e: &Expr) -> Option<Ty> {
        let line = e.span.start_line;
        match &e.kind {
            ExprKind::IntLiteral(_) => Some(Ty::of("integer")),
            ExprKind::RealLiteral(_) => Some(Ty::of("real")),
            ExprKind::StringLiteral(_) => Some(Ty::of("string")),
            ExprKind::BoolLiteral(_) => Some(Ty::of("boolean")),
            ExprKind::Null => Some(Ty::Null),
            ExprKind::Var(name) => {
                let var = self.var(name, line, Some(e.span))?;
                if var.array {
                    self.array(format!("'{name}' is an array: a value of it needs an index ({name}[i])"), line, Some(e.span));
                    return None;
                }
                Some(Ty::Is(var.ty))
            }
            ExprKind::ArrayAccess(name, index) => {
                let var = self.var(name, line, Some(name_span(e.span, name)));
                self.index(index);
                self.bounds(name, index, false);
                let var = var?;
                if !var.array {
                    // vJASS: an element of a dynamic array, or a struct's `[]`.
                    return match self.scope.element_of(&var.ty) {
                        Some(e) => e.map(Ty::Is),
                        None => {
                            self.array(format!("'{name}' isn't an array: it has no index"), line, Some(name_span(e.span, name)));
                            None
                        }
                    };
                }
                Some(Ty::Is(var.ty))
            }
            ExprKind::Call(name, args) => self.call(name, args, line, Some(name_span(e.span, name))),
            // vJASS: `function Data.onTimer`, a method.
            ExprKind::FuncRef(name) if name.contains('.') => Some(Ty::of("code")),
            ExprKind::FuncRef(name) => {
                match self.scope.function(name) {
                    None => self.unknown("the function", name, line, Some(e.span)),
                    Some(Some(sig)) if sig.native => {
                        let d = Diagnostic::error(rule::NATIVE_AS_CODE, format!("'function {name}' is a native: the game can't run it as code"), line);
                        self.push(d, Some(e.span));
                    }
                    Some(Some(sig)) if !sig.params.is_empty() => {
                        let d = Diagnostic::error(
                            rule::ARGUMENT_COUNT,
                            format!("'function {name}' is a code value, and '{name}' takes arguments: a code value's function takes nothing"),
                            line,
                        );
                        self.push(d, Some(e.span));
                    }
                    Some(_) => {}
                }
                Some(Ty::of("code"))
            }
            ExprKind::Unary(op, x) => {
                let ty = self.expr(x)?;
                match op {
                    UnaryOp::Not => {
                        self.expect(Some(ty), "boolean", || "the value of 'not'".to_string(), line, Some(x.span));
                        Some(Ty::of("boolean"))
                    }
                    UnaryOp::Neg | UnaryOp::Plus => {
                        if !ty.numeric() {
                            self.mismatch(format!("a sign takes a number, not {}", article(ty.name())), line, Some(x.span));
                            return None;
                        }
                        Some(ty)
                    }
                }
            }
            ExprKind::Binary(a, op, b) => {
                let (ta, tb) = (self.expr(a), self.expr(b));
                self.binary(*op, ta, tb, e)
            }
            // vJASS: a sized array's `.size`, a 2D one's `.width` and
            // `.height`: integers, the array named without its index.
            ExprKind::Member(o, f)
                if matches!(f.as_str(), "size" | "width" | "height")
                    && matches!(&o.kind, ExprKind::Var(n) if self.locals.get(n).map(|l| l.1).or_else(|| self.scope.global(n).flatten().map(|g| g.is_array)) == Some(true)) =>
            {
                Some(Ty::of("integer"))
            }
            // vJASS: its parts checked, its type unknown here.
            ExprKind::Member(..) | ExprKind::MethodCall(..) | ExprKind::Index(..) => {
                if let ExprKind::MethodCall(o, m, _) = &e.kind {
                    self.array_struct_call(o, m, e);
                }
                if let ExprKind::Index(a, i) = &e.kind
                    && let ExprKind::Member(o, f) = &a.kind
                    && matches!(o.kind, ExprKind::This)
                {
                    self.bounds(f, i, true);
                }
                for c in e.children() {
                    self.expr(c);
                }
                None
            }
            ExprKind::This | ExprKind::ThisType | ExprKind::Super => None,
        }
    }

    /// `array-struct`: `S.allocate()`, `S.create()` without one of its own,
    /// `x.destroy()`, `x.deallocate()` of a struct `extends array` (told by
    /// its name, `thistype`, `this` in its methods, or a variable of its
    /// type), unless a method of its own (or a module's) is so named.
    fn array_struct_call(&mut self, o: &Expr, m: &str, e: &Expr) {
        let (s, statics) = match &o.kind {
            ExprKind::ThisType => (self.current.clone(), true),
            ExprKind::This => (self.current.clone(), false),
            ExprKind::Var(n) if self.locals.contains_key(n) => (Some(self.locals[n].0.clone()), false),
            ExprKind::Var(n) if self.scope.array_struct(n) && !self.scope.all().any(|d| d.globals.contains_key(n)) => (Some(n.clone()), true),
            ExprKind::Var(n) => (self.scope.global(n).flatten().filter(|g| !g.is_array).map(|g| g.type_name.clone()), false),
            _ => (None, false),
        };
        let s = s.and_then(|s| if s == "thistype" { self.current.clone() } else { Some(s) });
        let Some(s) = s.filter(|s| self.scope.array_struct(s)) else { return };
        let refused = if statics { matches!(m, "allocate" | "create") } else { matches!(m, "destroy" | "deallocate") };
        if !refused || self.scope.array_struct_has(&s, m) {
            return;
        }
        let d = Diagnostic::error(rule::ARRAY_STRUCT, crate::array_struct::call(&s, m), e.span.start_line);
        self.push(d, Some(e.span));
    }

    /// `array-struct`: what the modules an array struct implements (and
    /// theirs) would give it that it can't have, at each `implement`.
    fn array_struct_modules(&mut self, st: &StructDecl) {
        use crate::array_struct as says;
        for m in all_members(&st.members) {
            let StructMember::Implement { name, line, .. } = m else { continue };
            // The module, the modules it implements ... each once.
            let mut queue = vec![name.clone()];
            let mut seen = HashSet::new();
            while let Some(module) = queue.pop() {
                if !seen.insert(module.clone()) || seen.len() > 16 {
                    continue;
                }
                let Some(x) = self.scope.all().find_map(|d| d.modules.get(&module)).cloned() else { continue };
                for (field, init, array) in &x.fields {
                    if *init {
                        self.push(Diagnostic::error(rule::ARRAY_STRUCT, says::default_value(&st.name, field, Some(&module)), *line), None);
                    }
                    if *array {
                        self.push(Diagnostic::error(rule::ARRAY_STRUCT, says::array_member(&st.name, field, Some(&module)), *line), None);
                    }
                }
                if x.on_destroy {
                    self.push(Diagnostic::error(rule::ARRAY_STRUCT, says::on_destroy(&st.name, Some(&module)), *line), None);
                }
                queue.extend(x.implements.iter().cloned());
            }
        }
    }

    fn binary(&mut self, op: BinOp, ta: Option<Ty>, tb: Option<Ty>, e: &Expr) -> Option<Ty> {
        // vJASS: a struct's value (`thistype`, an interface's ...) is an
        // integer, which it adds and compares as.
        let integer = |t: Option<Ty>| t.map(|t| match t {
            Ty::Is(n) if self.scope.integer_like(&n) => Ty::of("integer"),
            t => t,
        });
        let (ta, tb) = (integer(ta), integer(tb));
        let line = e.span.start_line;
        let span = Some(e.span);
        match op {
            BinOp::And | BinOp::Or => {
                let word = if op == BinOp::And { "and" } else { "or" };
                let ExprKind::Binary(a, _, b) = &e.kind else { unreachable!("a binary expression") };
                self.expect(ta, "boolean", || format!("a side of '{word}'"), line, Some(a.span));
                self.expect(tb, "boolean", || format!("a side of '{word}'"), line, Some(b.span));
                Some(Ty::of("boolean"))
            }
            BinOp::Eq | BinOp::NotEq => {
                let (Some(x), Some(y)) = (ta, tb) else { return Some(Ty::of("boolean")) };
                if !self.comparable(&x, &y) {
                    self.mismatch(format!("{} and {} can't be compared", article(x.name()), article(y.name())), line, span);
                }
                Some(Ty::of("boolean"))
            }
            BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq => {
                let (Some(x), Some(y)) = (ta, tb) else { return Some(Ty::of("boolean")) };
                if !x.numeric() || !y.numeric() {
                    self.mismatch(format!("{} and {} can't be compared by size: numbers can", article(x.name()), article(y.name())), line, span);
                }
                Some(Ty::of("boolean"))
            }
            // `%`: integers only.
            BinOp::Mod => {
                let (x, y) = (ta?, tb?);
                let bad = if !x.is("integer") { Some(&x) } else if !y.is("integer") { Some(&y) } else { None };
                if let Some(bad) = bad {
                    self.mismatch(format!("'%' takes integers, not {}", article(bad.name())), line, span);
                }
                Some(Ty::of("integer"))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                let (x, y) = (ta?, tb?);
                if op == BinOp::Add && (x.is("string") || y.is("string")) {
                    // A string and a string (or null).
                    let ok = |t: &Ty| t.is("string") || *t == Ty::Null;
                    if !ok(&x) || !ok(&y) {
                        self.mismatch(format!("'+' joins a string to a string, not {}", article(if ok(&x) { y.name() } else { x.name() })), line, span);
                        // Reported once: what it makes isn't known.
                        return None;
                    }
                    return Some(Ty::of("string"));
                }
                if !x.numeric() || !y.numeric() {
                    let sign = match op {
                        BinOp::Add => "+",
                        BinOp::Sub => "-",
                        BinOp::Mul => "*",
                        _ => "/",
                    };
                    let bad = if x.numeric() { &y } else { &x };
                    self.mismatch(format!("'{sign}' takes numbers, not {}", article(bad.name())), line, span);
                    return None;
                }
                Some(if x.is("real") || y.is("real") { Ty::of("real") } else { Ty::of("integer") })
            }
        }
    }

    /// Can `==` compare these? Numbers with numbers, handles with handles
    /// (any two: they're all handles), `null` with anything (the game
    /// takes `x != null` of a boolean too, as map optimizers write it to
    /// make a boolean 0 or 1), and anything with its own type.
    fn comparable(&self, x: &Ty, y: &Ty) -> bool {
        match (x, y) {
            (Ty::Nothing, _) | (_, Ty::Nothing) => false,
            (Ty::Null, _) | (_, Ty::Null) => true,
            (Ty::Is(a), Ty::Is(b)) => {
                a == b || (x.numeric() && y.numeric()) || (self.scope.is_handle(a) && self.scope.is_handle(b))
            }
        }
    }
}

/// `a unit`, `an integer`, `null`, `nothing`. (No type of the game's
/// starting with `u` is said with `an`: unit, ubersplat, unitpool.)
fn article(name: &str) -> String {
    match name {
        "null" | "nothing" => name.to_string(),
        n if n.starts_with(['a', 'e', 'i', 'o']) => format!("an {n}"),
        n => format!("a {n}"),
    }
}

/// The locals declared anywhere in `body`: type and whether an array.
fn collect_locals(body: &[Stmt], out: &mut HashMap<String, (String, bool)>) {
    for s in body {
        match s {
            Stmt::Local { name, type_name, is_array, .. } => {
                out.insert(name.clone(), (type_name.clone(), *is_array));
            }
            Stmt::If { branches, else_branch, .. } => {
                for (_, b) in branches {
                    collect_locals(b, out);
                }
                if let Some(b) = else_branch {
                    collect_locals(b, out);
                }
            }
            Stmt::Loop { body, .. } => collect_locals(body, out),
            // vJASS: every branch's (the build keeps one).
            Stmt::StaticIf { branches, else_branch, .. } => {
                for (_, b) in branches {
                    collect_locals(b, out);
                }
                if let Some(b) = else_branch {
                    collect_locals(b, out);
                }
            }
            Stmt::Debug { stmt, .. } => collect_locals(std::slice::from_ref(stmt), out),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "names.test.rs"]
mod tests;
