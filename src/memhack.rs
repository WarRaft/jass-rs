//! Memory hacking seen in the code (`memhack`): a function turning `code`
//! into an integer or back (`C2I`, `I2C`: no native of the game's does, so
//! one is a typecast), and a local named as a global of another type (or
//! as JassHelper's `l__` name of one), which 1.24+'s game takes for one
//! variable: the typecast memory hacks are made of (MemHackAPI's
//! `APITypecast`). A string that is a network address
//! (`network-address`, off by default): a map reaches the network only by
//! memory hacking.

use std::collections::HashMap;

use parser_rs::{Diagnostic, rule};

use crate::ast::{Expr, ExprKind, FunctionSig, GlobalDecl, Program, Stmt, StructMember, TopLevel};

pub fn lint(program: &Program) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut globals: HashMap<&str, (&str, bool)> = HashMap::new();
    each_item(&program.items, &mut |item| {
        let gs: &[GlobalDecl] = match item {
            TopLevel::Globals(gs) => gs,
            TopLevel::Global(g) => std::slice::from_ref(g),
            _ => &[],
        };
        for g in gs {
            globals.insert(&g.name, (&g.type_name, g.is_array));
            g.initializer.iter().for_each(|e| expr_strings(e, &mut out));
        }
    });
    each_item(&program.items, &mut |item| match item {
        TopLevel::Native(sig) => typecast(sig, &mut out),
        TopLevel::Function(f) => {
            typecast(&f.sig, &mut out);
            locals(&f.body, &globals, &mut out);
        }
        TopLevel::Struct(s) => {
            for m in crate::ast::all_members(&s.members) {
                if let StructMember::Method(md) = m
                    && let Some(body) = &md.body
                {
                    locals(body, &globals, &mut out);
                }
            }
        }
        _ => {}
    });
    crate::walk::roots(program, &mut |e, _| expr_strings(e, &mut out));
    out
}

fn each_item<'a>(items: &'a [TopLevel], f: &mut impl FnMut(&'a TopLevel)) {
    for item in items {
        match item {
            TopLevel::Library(l) => each_item(&l.items, f),
            TopLevel::StaticIf { .. } => item.static_if_items().for_each(|i| each_item(std::slice::from_ref(i), f)),
            _ => f(item),
        }
    }
}

fn typecast(sig: &FunctionSig, out: &mut Vec<Diagnostic>) {
    let params: Vec<&str> = sig.params.iter().map(|p| p.type_name.as_str()).collect();
    let returns = sig.returns.as_deref().unwrap_or("nothing");
    let what = match (params.as_slice(), returns) {
        (["code"], "integer") => "turns code into an integer (a function's address)",
        (["integer"], "code") => "turns an integer into code (an address run as a function)",
        _ => return,
    };
    out.push(Diagnostic::warning(rule::MEMHACK, format!("'{}' {what}: no native of the game's does, so it's a typecast, memory hacking", sig.name), sig.line));
}

fn locals(body: &[Stmt], globals: &HashMap<&str, (&str, bool)>, out: &mut Vec<Diagnostic>) {
    for s in body {
        match s {
            Stmt::Local { name, type_name, is_array, line, .. } => {
                for g in [name.clone(), format!("l__{name}")] {
                    let Some((ty, array)) = globals.get(g.as_str()) else { continue };
                    if *ty != type_name || array != is_array {
                        let shown = |t: &str, a: bool| if a { format!("{t} array") } else { t.to_string() };
                        out.push(Diagnostic::warning(rule::MEMHACK, format!("local '{name}' ({}) has the name of the global '{g}' ({}): the game takes them for one variable, a typecast, memory hacking", shown(type_name, *is_array), shown(ty, *array)), *line));
                        break;
                    }
                }
            }
            Stmt::If { branches, else_branch, .. } | Stmt::StaticIf { branches, else_branch, .. } => {
                branches.iter().for_each(|(_, b)| locals(b, globals, out));
                else_branch.iter().for_each(|b| locals(b, globals, out));
            }
            Stmt::Loop { body, .. } => locals(body, globals, out),
            _ => {}
        }
    }
}

fn expr_strings(e: &Expr, out: &mut Vec<Diagnostic>) {
    if let ExprKind::StringLiteral(s) = &e.kind
        && is_address(s)
    {
        out.push(Diagnostic::warning(rule::NETWORK_ADDRESS, format!("{s:?} is a network address: a map reaches the network only by memory hacking"), e.span.start_line).at(e.span));
    }
    for c in e.children() {
        expr_strings(c, out);
    }
}

/// `http://`, `https://`, `ftp://`, `ws://`, `www.`, an IPv4 address.
fn is_address(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if ["http://", "https://", "ftp://", "ws://", "wss://", "www."].iter().any(|p| low.contains(p)) {
        return true;
    }
    low.split(|c: char| !(c.is_ascii_digit() || c == '.')).any(|w| {
        let parts: Vec<&str> = w.split('.').collect();
        parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u16>().is_ok_and(|n| n <= 255))
    })
}

#[cfg(test)]
#[path = "memhack.test.rs"]
mod tests;
