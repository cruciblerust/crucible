//! Path coverage (D-060): each function's routes read from the source with
//! `syn`, counted as Xdebug counts PHP's, and measured by running the tests on
//! an instrumented copy of the workspace.
//!
//! A path is a route through one function from its entry to its end, choosing
//! one arm at each decision and taking a loop at most once around. A decision
//! is an `if`, a `match`, a `let … else`, the left operand of `&&` and `||`,
//! and a `?`; a loop is entered or skipped. The copy records, per call, the
//! arm each decision took the first time it was reached; a call whose record
//! is one of the function's paths covers that path.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use proc_macro2::LineColumn;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

/// The loop id of code inside no loop.
const TOP: u32 = u32::MAX;

/// The local each instrumented function records its path in.
const RECORDER: &str = "__crucible_path";

/// One step of a function's control flow, as the source writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    /// One arm runs; the arm is the path's choice.
    Decision {
        id: u32,
        arms: Vec<Vec<Node>>,
    },
    /// The body runs at most once around, or not at all when `skippable`.
    Loop {
        id: u32,
        label: Option<String>,
        skippable: bool,
        body: Vec<Node>,
    },
    /// A labeled block: a `break` to its label leaves it.
    Labeled {
        label: String,
        body: Vec<Node>,
    },
    Exit(Exit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Exit {
    /// `return`, `?`'s error, a panic: the function ends.
    Return,
    /// `break` or `continue`: the loop (or labeled block) it names is left,
    /// since a path goes around a loop at most once.
    Jump(Option<String>),
}

/// A function with a body Crucible instrumented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// `file:line`, the key the recorder writes.
    pub key: String,
    pub file: String,
    pub name: String,
    pub start: u64,
    pub end: u64,
    body: Vec<Node>,
}

impl Function {
    /// How many paths the function has, the Ball–Larus count over its
    /// structure; saturates rather than overflows.
    pub fn paths(&self) -> u128 {
        let flow = flow(&self.body);
        flow.fall.saturating_add(flow.ret)
    }

    /// Whether a recorded call is one of the function's paths: every recorded
    /// decision lies on the route its arms choose, and the route ends.
    pub fn covers(&self, trace: &BTreeMap<u32, u32>) -> bool {
        let mut used = BTreeSet::new();
        matches!(
            walk(&self.body, trace, &mut used),
            Walked::Fall | Walked::Return
        ) && used.len() == trace.len()
    }
}

/// A source file's functions and its instrumented text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instrumented {
    pub functions: Vec<Function>,
    pub text: String,
}

/// The file's functions and the text that records their paths; `None` when
/// the file does not parse.
pub fn instrument(source: &str, file: &str) -> Option<Instrumented> {
    let parsed = syn::parse_file(source).ok()?;
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(at, _)| at + 1));
    let mut instrumenter = Instrumenter {
        source,
        ascii: source.is_ascii(),
        starts,
        file,
        edits: Vec::new(),
        functions: Vec::new(),
        path: Vec::new(),
        next: 0,
        within: TOP,
    };
    instrumenter.visit_file(&parsed);

    let mut edits = instrumenter.edits;
    edits.sort_by_key(|edit| (edit.at, edit.order));
    let mut text = String::with_capacity(source.len() * 2);
    let mut copied = 0;
    for edit in edits {
        text.push_str(&source[copied..edit.at]);
        text.push_str(&edit.text);
        copied = edit.at;
    }
    text.push_str(&source[copied..]);

    Some(Instrumented {
        functions: instrumenter.functions,
        text,
    })
}

/// Text inserted at a byte offset; edits at one offset keep the order they
/// were made in, so an outer wrapper opens before and closes after an inner one.
struct Edit {
    at: usize,
    order: usize,
    text: String,
}

struct Instrumenter<'s> {
    source: &'s str,
    /// Whether byte and character columns agree, avoiding a per-edit scan.
    ascii: bool,
    /// The byte offset each line starts at.
    starts: Vec<usize>,
    file: &'s str,
    edits: Vec<Edit>,
    functions: Vec<Function>,
    /// The enclosing modules, types and functions, for a function's name.
    path: Vec<String>,
    /// The next decision id in the function being walked.
    next: u32,
    /// The innermost loop around the code being walked.
    within: u32,
}

impl Instrumenter<'_> {
    /// The byte offset of a span position; proc-macro2 counts columns in chars.
    fn offset(&self, at: LineColumn) -> usize {
        let Some(&start) = self.starts.get(at.line.wrapping_sub(1)) else {
            return self.source.len();
        };
        if self.ascii {
            return start
                .checked_add(at.column)
                .filter(|offset| *offset <= self.source.len())
                .unwrap_or(self.source.len());
        }
        self.source[start..]
            .char_indices()
            .nth(at.column)
            .map_or(self.source.len(), |(offset, _)| start + offset)
    }

    fn insert(&mut self, at: LineColumn, text: String) {
        let at = self.offset(at);
        let order = self.edits.len();
        self.edits.push(Edit { at, order, text });
    }

    fn id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    /// The statement that records an arm.
    fn arm(&self, id: u32, arm: usize) -> String {
        format!(" {RECORDER}.arm({id}, {arm}, {});", self.within)
    }

    /// Record the arm first in a block.
    fn arm_in(&mut self, block: &syn::Block, id: u32, arm: usize) {
        self.insert(block.brace_token.span.open().end(), self.arm(id, arm));
    }

    /// Record the arm before an expression that is not a block, wrapping it in one.
    fn arm_around(&mut self, expr: &syn::Expr, id: u32, arm: usize, out: &mut Vec<Node>) {
        self.insert(expr.span().start(), format!("{{{} ", self.arm(id, arm)));
        self.expr(expr, out);
        self.insert(expr.span().end(), " }".to_string());
    }

    /// A function with a body: its recorder, its paths, then its nested items.
    fn function(&mut self, attrs: &[syn::Attribute], sig: &syn::Signature, block: &syn::Block) {
        if skipped(attrs) {
            return;
        }
        // A `const fn` runs at compile time too, where nothing can record.
        if sig.constness.is_none() {
            let start = sig.fn_token.span.start().line as u64;
            let key = format!("{}:{start}", self.file);
            // After the block's inner attributes, which must come first.
            let after = attrs
                .iter()
                .filter(|attr| matches!(attr.style, syn::AttrStyle::Inner(_)))
                .map(|attr| attr.span().end())
                .max_by_key(|at| (at.line, at.column))
                .unwrap_or_else(|| block.brace_token.span.open().end());
            self.insert(
                after,
                format!(" let {RECORDER} = crate::__crucible_paths::Path::new({key:?});"),
            );

            self.next = 0;
            self.within = TOP;
            let body = self.block(block);

            let mut name = self.path.clone();
            name.push(sig.ident.to_string());
            self.functions.push(Function {
                key,
                file: self.file.to_string(),
                name: name.join("::"),
                start,
                end: block.brace_token.span.close().start().line as u64,
                body,
            });
        }

        self.path.push(sig.ident.to_string());
        visit::visit_block(self, block);
        self.path.pop();
    }

    fn within_path(&mut self, segment: String, walk: impl FnOnce(&mut Self)) {
        self.path.push(segment);
        walk(self);
        self.path.pop();
    }

    fn block(&mut self, block: &syn::Block) -> Vec<Node> {
        let mut out = Vec::new();
        for stmt in &block.stmts {
            self.stmt(stmt, &mut out);
        }
        out
    }

    fn stmt(&mut self, stmt: &syn::Stmt, out: &mut Vec<Node>) {
        match stmt {
            syn::Stmt::Local(local) => {
                let Some(init) = &local.init else { return };
                self.expr(&init.expr, out);
                if let Some((_, diverge)) = &init.diverge {
                    // `let … else`: matched continues after the statement.
                    let id = self.id();
                    self.insert(local.semi_token.span().end(), self.arm(id, 0));
                    let otherwise = match &**diverge {
                        syn::Expr::Block(block) => {
                            self.arm_in(&block.block, id, 1);
                            self.block(&block.block)
                        }
                        other => {
                            let mut otherwise = Vec::new();
                            self.arm_around(other, id, 1, &mut otherwise);
                            otherwise
                        }
                    };
                    out.push(Node::Decision {
                        id,
                        arms: vec![Vec::new(), otherwise],
                    });
                }
            }
            // A nested item is a function of its own (`visit_block`).
            syn::Stmt::Item(_) => {}
            syn::Stmt::Expr(expr, _) => self.expr(expr, out),
            syn::Stmt::Macro(stmt) => {
                if exits(&stmt.mac) {
                    out.push(Node::Exit(Exit::Return));
                }
            }
        }
    }

    /// An expression's decisions, loops and exits, in the order they run.
    fn expr(&mut self, expr: &syn::Expr, out: &mut Vec<Node>) {
        use syn::Expr;

        match expr {
            Expr::If(node) => self.if_expr(node, out),
            Expr::Match(node) => self.match_expr(node, out),
            // A loop's condition is not a decision of its own: entering or
            // skipping the body is the choice (D-060).
            Expr::While(node) => self.loop_expr(node.label.as_ref(), &node.body, true, out),
            Expr::ForLoop(node) => {
                self.expr(&node.expr, out);
                self.loop_expr(node.label.as_ref(), &node.body, true, out);
            }
            Expr::Loop(node) => self.loop_expr(node.label.as_ref(), &node.body, false, out),
            Expr::Block(node) => {
                let body = self.block(&node.block);
                match &node.label {
                    Some(label) => out.push(Node::Labeled {
                        label: label.name.ident.to_string(),
                        body,
                    }),
                    None => out.extend(body),
                }
            }
            Expr::Unsafe(node) => {
                let body = self.block(&node.block);
                out.extend(body);
            }
            Expr::Return(node) => {
                if let Some(value) = &node.expr {
                    self.expr(value, out);
                }
                out.push(Node::Exit(Exit::Return));
            }
            Expr::Break(node) => {
                if let Some(value) = &node.expr {
                    self.expr(value, out);
                }
                out.push(Node::Exit(Exit::Jump(label(node.label.as_ref()))));
            }
            Expr::Continue(node) => out.push(Node::Exit(Exit::Jump(label(node.label.as_ref())))),
            Expr::Try(node) => self.try_expr(node, out),
            Expr::Binary(node) if matches!(node.op, syn::BinOp::And(_) | syn::BinOp::Or(_)) => {
                self.lazy(node, out);
            }
            Expr::Binary(node) => {
                self.expr(&node.left, out);
                self.expr(&node.right, out);
            }
            Expr::Let(node) => self.expr(&node.expr, out),
            Expr::Macro(node) => {
                if exits(&node.mac) {
                    out.push(Node::Exit(Exit::Return));
                }
            }
            // A place is assigned after its value is computed.
            Expr::Assign(node) => {
                self.expr(&node.right, out);
                self.expr(&node.left, out);
            }
            Expr::Array(node) => node.elems.iter().for_each(|elem| self.expr(elem, out)),
            Expr::Tuple(node) => node.elems.iter().for_each(|elem| self.expr(elem, out)),
            Expr::Call(node) => {
                self.expr(&node.func, out);
                node.args.iter().for_each(|arg| self.expr(arg, out));
            }
            Expr::MethodCall(node) => {
                self.expr(&node.receiver, out);
                node.args.iter().for_each(|arg| self.expr(arg, out));
            }
            Expr::Index(node) => {
                self.expr(&node.expr, out);
                self.expr(&node.index, out);
            }
            Expr::Range(node) => {
                for part in [&node.start, &node.end].into_iter().flatten() {
                    self.expr(part, out);
                }
            }
            Expr::Struct(node) => {
                node.fields
                    .iter()
                    .for_each(|field| self.expr(&field.expr, out));
                if let Some(rest) = &node.rest {
                    self.expr(rest, out);
                }
            }
            Expr::Unary(node) => self.expr(&node.expr, out),
            Expr::Cast(node) => self.expr(&node.expr, out),
            Expr::Reference(node) => self.expr(&node.expr, out),
            Expr::Field(node) => self.expr(&node.base, out),
            Expr::Paren(node) => self.expr(&node.expr, out),
            Expr::Group(node) => self.expr(&node.expr, out),
            Expr::Await(node) => self.expr(&node.base, out),
            Expr::Repeat(node) => self.expr(&node.expr, out),
            // Closures, async, const and try blocks run as code of their own;
            // literals and paths decide nothing.
            _ => {}
        }
    }

    fn if_expr(&mut self, node: &syn::ExprIf, out: &mut Vec<Node>) {
        self.condition(&node.cond, out);
        let id = self.id();
        self.arm_in(&node.then_branch, id, 0);
        let then = self.block(&node.then_branch);

        let otherwise = match &node.else_branch {
            None => {
                // No `else`: one is written to record the condition's false arm.
                self.insert(
                    node.then_branch.brace_token.span.close().end(),
                    format!(" else {{{} }}", self.arm(id, 1)),
                );
                Vec::new()
            }
            Some((_, branch)) => match &**branch {
                syn::Expr::Block(block) if block.label.is_none() => {
                    self.arm_in(&block.block, id, 1);
                    self.block(&block.block)
                }
                // `else if`: the next `if` is the false arm's first decision.
                other => {
                    let mut otherwise = Vec::new();
                    self.arm_around(other, id, 1, &mut otherwise);
                    otherwise
                }
            },
        };

        out.push(Node::Decision {
            id,
            arms: vec![then, otherwise],
        });
    }

    /// An `if` condition. A let chain's operands after the first run only when
    /// the ones before them matched, and a `let` cannot be wrapped to record
    /// its outcome, so only the first operand is walked (D-060).
    fn condition(&mut self, cond: &syn::Expr, out: &mut Vec<Node>) {
        if has_let(cond) {
            self.expr(leftmost(cond), out);
        } else {
            self.expr(cond, out);
        }
    }

    fn match_expr(&mut self, node: &syn::ExprMatch, out: &mut Vec<Node>) {
        self.expr(&node.expr, out);
        let id = self.id();
        let mut arms = Vec::new();

        for (index, arm) in node.arms.iter().enumerate() {
            let body = match &*arm.body {
                syn::Expr::Block(block) if block.label.is_none() => {
                    self.arm_in(&block.block, id, index);
                    self.block(&block.block)
                }
                other => {
                    let mut body = Vec::new();
                    self.arm_around(other, id, index, &mut body);
                    body
                }
            };
            arms.push(body);
        }

        out.push(Node::Decision { id, arms });
    }

    fn loop_expr(
        &mut self,
        label: Option<&syn::Label>,
        body: &syn::Block,
        skippable: bool,
        out: &mut Vec<Node>,
    ) {
        let id = self.id();
        let parent = self.within;
        self.insert(
            body.brace_token.span.open().end(),
            format!(" {RECORDER}.iter({id}, {parent});"),
        );
        self.within = id;
        let walked = self.block(body);
        self.within = parent;

        out.push(Node::Loop {
            id,
            label: label.map(|label| label.name.ident.to_string()),
            skippable,
            body: walked,
        });
    }

    /// `expr?`: arm 0 continues, arm 1 returns the error. The operand is
    /// marked pending first, so a `?` that returns leaves it pending.
    fn try_expr(&mut self, node: &syn::ExprTry, out: &mut Vec<Node>) {
        let id = self.wrapped(
            &node.expr,
            |id, within| {
                format!("{RECORDER}.ok({id}, {within}, ({RECORDER}.pending({id}, {within}), ")
            },
            node.question_token.span().end(),
            ").1)",
            out,
        );
        out.push(Node::Decision {
            id,
            arms: vec![Vec::new(), vec![Node::Exit(Exit::Return)]],
        });
    }

    /// `a && b` and `a || b`: `a`'s outcome is the decision, arm 0 true.
    fn lazy(&mut self, node: &syn::ExprBinary, out: &mut Vec<Node>) {
        let id = self.wrapped(
            &node.left,
            |id, within| format!("{RECORDER}.cond({id}, {within}, "),
            node.left.span().end(),
            ")",
            out,
        );
        let mut right = Vec::new();
        self.expr(&node.right, &mut right);
        let arms = if matches!(node.op, syn::BinOp::And(_)) {
            vec![right, Vec::new()]
        } else {
            vec![Vec::new(), right]
        };
        out.push(Node::Decision { id, arms });
    }

    /// Wrap `expr` in a recorder call for a new decision: `open`, given the
    /// decision's id and the loop it is in, before the operand, and `close` at
    /// `end`. Returns the id.
    fn wrapped(
        &mut self,
        expr: &syn::Expr,
        open: impl FnOnce(u32, u32) -> String,
        end: LineColumn,
        close: &str,
        out: &mut Vec<Node>,
    ) -> u32 {
        let id = self.id();
        self.insert(expr.span().start(), open(id, self.within));
        self.expr(expr, out);
        self.insert(end, close.to_string());
        id
    }
}

impl<'ast> Visit<'ast> for Instrumenter<'_> {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.function(&node.attrs, &node.sig, &node.block);
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if skipped(&node.attrs) {
            return;
        }
        self.within_path(node.ident.to_string(), |walker| {
            visit::visit_item_mod(walker, node)
        });
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if skipped(&node.attrs) {
            return;
        }
        self.within_path(crate::clover::type_name(&node.self_ty), |walker| {
            for item in &node.items {
                match item {
                    syn::ImplItem::Fn(function) => {
                        walker.function(&function.attrs, &function.sig, &function.block);
                    }
                    other => visit::visit_impl_item(walker, other),
                }
            }
        });
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        self.within_path(node.ident.to_string(), |walker| {
            for item in &node.items {
                if let syn::TraitItem::Fn(function) = item
                    && let Some(block) = &function.default
                {
                    walker.function(&function.attrs, &function.sig, block);
                }
            }
        });
    }
}

/// Test code is not measured: `#[test]` and its kin, and `#[cfg(test)]`.
fn skipped(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let last = attr
            .path()
            .segments
            .last()
            .map(|segment| segment.ident.to_string());
        let cfg_test = attr.path().is_ident("cfg")
            && attr
                .meta
                .require_list()
                .is_ok_and(|list| list.tokens.to_string() == "test");
        cfg_test || matches!(last.as_deref(), Some("test" | "bench"))
    })
}

/// The macros that end a function: they panic or return.
fn exits(mac: &syn::Macro) -> bool {
    mac.path.segments.last().is_some_and(|segment| {
        matches!(
            segment.ident.to_string().as_str(),
            "panic" | "unreachable" | "todo" | "unimplemented" | "bail"
        )
    })
}

fn label(lifetime: Option<&syn::Lifetime>) -> Option<String> {
    lifetime.map(|lifetime| lifetime.ident.to_string())
}

fn has_let(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Let(_) => true,
        syn::Expr::Binary(node) if matches!(node.op, syn::BinOp::And(_)) => {
            has_let(&node.left) || has_let(&node.right)
        }
        _ => false,
    }
}

fn leftmost(expr: &syn::Expr) -> &syn::Expr {
    match expr {
        syn::Expr::Binary(node) if matches!(node.op, syn::BinOp::And(_)) => leftmost(&node.left),
        other => other,
    }
}

/// How the paths into a node leave it: falling through to the next node,
/// returning, or jumping to a label (`None`, the innermost loop).
#[derive(Debug, Default)]
struct Flow {
    fall: u128,
    ret: u128,
    jumps: BTreeMap<Option<String>, u128>,
}

impl Flow {
    fn add(mut self, other: Flow) -> Flow {
        self.fall = self.fall.saturating_add(other.fall);
        self.ret = self.ret.saturating_add(other.ret);
        for (label, count) in other.jumps {
            let entry = self.jumps.entry(label).or_default();
            *entry = entry.saturating_add(count);
        }
        self
    }

    /// The paths a jump to this label carries out of the jumps, landing after it.
    fn land(&mut self, label: Option<&String>) -> u128 {
        let mut landed = self.jumps.remove(&None).unwrap_or(0);
        if let Some(label) = label {
            landed = landed.saturating_add(self.jumps.remove(&Some(label.clone())).unwrap_or(0));
        }
        landed
    }
}

/// Ball and Larus's count, over the syntax: a sequence multiplies, a decision
/// adds its arms, and a node that returns or jumps ends the paths through it.
fn flow(sequence: &[Node]) -> Flow {
    let mut total = Flow {
        fall: 1,
        ..Flow::default()
    };

    for node in sequence {
        let step = match node {
            Node::Decision { arms, .. } => arms
                .iter()
                .map(|arm| flow(arm))
                .fold(Flow::default(), Flow::add),
            Node::Loop {
                label,
                skippable,
                body,
                ..
            } => {
                let mut body = flow(body);
                let landed = body.land(label.as_ref());
                Flow {
                    fall: body
                        .fall
                        .saturating_add(landed)
                        .saturating_add(u128::from(*skippable)),
                    ret: body.ret,
                    jumps: body.jumps,
                }
            }
            Node::Labeled { label, body } => {
                let mut body = flow(body);
                let landed = body.jumps.remove(&Some(label.clone())).unwrap_or(0);
                Flow {
                    fall: body.fall.saturating_add(landed),
                    ret: body.ret,
                    jumps: body.jumps,
                }
            }
            Node::Exit(Exit::Return) => Flow {
                ret: 1,
                ..Flow::default()
            },
            Node::Exit(Exit::Jump(label)) => Flow {
                jumps: BTreeMap::from([(label.clone(), 1)]),
                ..Flow::default()
            },
        };

        total.ret = total
            .ret
            .saturating_add(total.fall.saturating_mul(step.ret));
        for (label, count) in step.jumps {
            let entry = total.jumps.entry(label).or_default();
            *entry = entry.saturating_add(total.fall.saturating_mul(count));
        }
        total.fall = total.fall.saturating_mul(step.fall);
    }

    total
}

#[derive(Debug, PartialEq, Eq)]
enum Walked {
    Fall,
    Return,
    Jump(Option<String>),
    /// The record leaves the structure: a decision it lacks, or an arm the
    /// structure does not have.
    Unknown,
}

/// The route a recorded call took through a sequence.
fn walk(sequence: &[Node], trace: &BTreeMap<u32, u32>, used: &mut BTreeSet<u32>) -> Walked {
    for node in sequence {
        let walked = match node {
            Node::Decision { id, arms } => {
                match trace.get(id).and_then(|arm| arms.get(*arm as usize)) {
                    Some(arm) => {
                        used.insert(*id);
                        walk(arm, trace, used)
                    }
                    None => Walked::Unknown,
                }
            }
            Node::Loop {
                id,
                label,
                skippable,
                body,
            } => match trace.get(id) {
                Some(0) => {
                    used.insert(*id);
                    match walk(body, trace, used) {
                        Walked::Fall | Walked::Jump(None) => Walked::Fall,
                        Walked::Jump(Some(target)) if Some(&target) == label.as_ref() => {
                            Walked::Fall
                        }
                        other => other,
                    }
                }
                None if *skippable => Walked::Fall,
                _ => Walked::Unknown,
            },
            Node::Labeled { label, body } => match walk(body, trace, used) {
                Walked::Jump(Some(target)) if &target == label => Walked::Fall,
                other => other,
            },
            Node::Exit(Exit::Return) => Walked::Return,
            Node::Exit(Exit::Jump(label)) => Walked::Jump(label.clone()),
        };

        if walked != Walked::Fall {
            return walked;
        }
    }

    Walked::Fall
}

/// A recorded call, `3=0,5=1`: each decision's id and the arm it took.
pub fn parse_trace(text: &str) -> Option<BTreeMap<u32, u32>> {
    text.split(',')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (id, arm) = pair.split_once('=')?;
            Some((id.parse().ok()?, arm.parse().ok()?))
        })
        .collect()
}

/// The recorder, appended to each crate root of the instrumented copy. It
/// keeps, per call, the first arm each decision took outside a loop's later
/// iterations, and writes each distinct call once to `$CRUCIBLE_PATHS`.
pub const RECORDER_MODULE: &str = r#"

#[doc(hidden)]
#[allow(warnings, clippy::all)]
pub mod __crucible_paths {
    //! Crucible's path recorder (D-060).
    use std::collections::{BTreeMap, HashSet};
    use std::io::Write as _;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

    #[derive(Default)]
    struct State {
        arms: BTreeMap<u32, u32>,
        /// The loops the call is inside, innermost last, with their iteration.
        loops: Vec<(u32, u32)>,
        pending: Vec<u32>,
    }

    impl State {
        /// Leave the loops `within` is not inside; whether a later iteration
        /// of one still around it is running.
        fn muted(&mut self, within: u32) -> bool {
            while let Some(&(id, _)) = self.loops.last() {
                if id == within {
                    break;
                }
                self.loops.pop();
            }
            self.loops.iter().any(|&(_, iteration)| iteration > 1)
        }
    }

    pub struct Path {
        key: &'static str,
        state: Mutex<State>,
    }

    impl Path {
        pub fn new(key: &'static str) -> Self {
            Path { key, state: Mutex::new(State::default()) }
        }

        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub fn arm(&self, id: u32, arm: u32, within: u32) {
            let mut state = self.state();
            if !state.muted(within) {
                state.arms.entry(id).or_insert(arm);
            }
        }

        pub fn cond(&self, id: u32, within: u32, value: bool) -> bool {
            self.arm(id, u32::from(!value), within);
            value
        }

        pub fn iter(&self, id: u32, parent: u32) {
            let mut state = self.state();
            while let Some(&(top, _)) = state.loops.last() {
                if top == id || top == parent {
                    break;
                }
                state.loops.pop();
            }
            match state.loops.last_mut() {
                Some((top, iteration)) if *top == id => *iteration += 1,
                _ => state.loops.push((id, 1)),
            }
            if !state.loops.iter().any(|&(_, iteration)| iteration > 1) {
                state.arms.entry(id).or_insert(0);
            }
        }

        pub fn pending(&self, id: u32, within: u32) {
            let mut state = self.state();
            if !state.muted(within) {
                state.pending.push(id);
            }
        }

        pub fn ok<T>(&self, id: u32, within: u32, value: T) -> T {
            let mut state = self.state();
            if let Some(at) = state.pending.iter().rposition(|&pending| pending == id) {
                state.pending.remove(at);
            }
            if !state.muted(within) {
                state.arms.entry(id).or_insert(0);
            }
            value
        }
    }

    impl Drop for Path {
        fn drop(&mut self) {
            let state = std::mem::take(self.state.get_mut().unwrap_or_else(PoisonError::into_inner));
            let mut arms = state.arms;
            for id in state.pending {
                arms.entry(id).or_insert(1);
            }
            let trace: Vec<String> = arms.iter().map(|(id, arm)| format!("{}={}", id, arm)).collect();
            let line = format!("{}\t{}\n", self.key, trace.join(","));

            let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
            if !seen.get_or_insert_with(HashSet::new).insert(line.clone()) {
                return;
            }
            if let Some(file) = std::env::var_os("CRUCIBLE_PATHS") {
                if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
                    let _ = file.write_all(line.as_bytes());
                }
            }
        }
    }
}
"#;

/// The run's path totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub paths: u128,
    pub covered: u128,
}

impl Totals {
    /// In the step detail's shape, each count saturating at `u64::MAX`.
    pub fn lines(self) -> crate::coverage::Lines {
        let count = u64::try_from(self.paths).unwrap_or(u64::MAX);
        let covered = u64::try_from(self.covered).unwrap_or(u64::MAX);
        crate::coverage::Lines {
            count,
            covered,
            percent: if count == 0 {
                0.0
            } else {
                100.0 * covered as f64 / count as f64
            },
        }
    }
}

/// What `cargo test` ran on the instrumented copy recorded: per function key,
/// each distinct call.
pub fn recorded(text: &str) -> HashMap<&str, BTreeSet<BTreeMap<u32, u32>>> {
    let mut calls: HashMap<&str, BTreeSet<BTreeMap<u32, u32>>> = HashMap::new();
    for line in text.lines() {
        if let Some((key, trace)) = line.split_once('\t')
            && let Some(trace) = parse_trace(trace)
        {
            calls.entry(key).or_default().insert(trace);
        }
    }
    calls
}

/// The totals over the functions llvm-cov measured: each one's paths, and
/// the distinct recorded calls that are one of them.
pub fn totals(
    functions: &[Function],
    recorded: &HashMap<&str, BTreeSet<BTreeMap<u32, u32>>>,
    measured: impl Fn(&Function) -> bool,
) -> Totals {
    let mut totals = Totals {
        paths: 0,
        covered: 0,
    };
    for function in functions.iter().filter(|function| measured(function)) {
        totals.paths = totals.paths.saturating_add(function.paths());
        let covered = recorded.get(function.key.as_str()).map_or(0, |calls| {
            calls.iter().filter(|trace| function.covers(trace)).count()
        });
        totals.covered = totals.covered.saturating_add(covered as u128);
    }
    totals
}

/// A package the copy instruments: its directory and its crate roots.
struct Package {
    directory: PathBuf,
    roots: Vec<PathBuf>,
}

/// Instrument a copy of the workspace, run its tests, and count the paths
/// their calls covered, over the functions llvm-cov's LCOV measured (D-060).
pub fn measure(root: &Path, lcov: &str) -> Result<Totals> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .current_dir(root)
        .no_deps()
        .exec()
        .context("could not read cargo metadata")?;
    let workspace = metadata
        .workspace_root
        .clone()
        .into_std_path_buf()
        .canonicalize()?;
    let target = metadata.target_directory.clone().into_std_path_buf();
    let work = target.join("crucible-paths");
    let tree = work.join("tree");
    let recorded_file = work.join("paths.txt");

    if tree.exists() {
        std::fs::remove_dir_all(&tree)
            .with_context(|| format!("could not clear {}", tree.display()))?;
    }
    let _ = std::fs::remove_file(&recorded_file);
    copy_tree(
        &workspace,
        &tree,
        &[target.canonicalize().unwrap_or(target)],
    )?;

    let packages = packages(&metadata, &workspace);
    let mut functions = Vec::new();
    for file in rust_files(&workspace)? {
        let Some(package) = packages
            .iter()
            .filter(|(directory, _)| file.starts_with(directory))
            .max_by_key(|(directory, _)| directory.components().count())
            .and_then(|(_, package)| package.as_ref())
        else {
            continue;
        };
        let relative = file.strip_prefix(&package.directory).unwrap_or(&file);
        let first = relative
            .components()
            .next()
            .map(|part| part.as_os_str().to_string_lossy().into_owned());
        if matches!(
            first.as_deref(),
            Some("tests" | "benches" | "examples" | "target" | "build.rs")
        ) {
            continue;
        }

        let key = slash_path(file.strip_prefix(&workspace).unwrap_or(&file));
        let source = std::fs::read_to_string(&file)?;
        if let Some(instrumented) = instrument(&source, &key) {
            std::fs::write(tree.join(&key), instrumented.text)?;
            functions.extend(instrumented.functions);
        }
    }

    for package in packages.iter().filter_map(|(_, package)| package.as_ref()) {
        for root_file in &package.roots {
            let copy = tree.join(root_file.strip_prefix(&workspace).unwrap_or(root_file));
            let mut text = std::fs::read_to_string(&copy)?;
            text.push_str(RECORDER_MODULE);
            std::fs::write(&copy, text)?;
        }
    }

    let mut flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    if !flags.is_empty() {
        flags.push(' ');
    }
    // The recorder's edits must not turn a project's `deny` lints into errors.
    flags.push_str("--cap-lints=allow");
    let env = [
        ("RUSTFLAGS".to_string(), flags),
        (
            "CARGO_TARGET_DIR".to_string(),
            work.join("target").display().to_string(),
        ),
        (
            "CRUCIBLE_PATHS".to_string(),
            recorded_file.display().to_string(),
        ),
    ];
    let run = crate::command::run_with_env(
        &tree,
        "cargo",
        &["test", "--workspace", "--tests"].map(str::to_string),
        &env,
    )?;
    if !run.success() {
        bail!(
            "the instrumented copy's tests did not pass\n{}",
            run.output()
        );
    }

    let text = std::fs::read_to_string(&recorded_file).unwrap_or_default();
    let calls = recorded(&text);
    let lines = measured_lines(lcov, &workspace);
    Ok(totals(&functions, &calls, |function| {
        lines
            .get(&function.file)
            .is_some_and(|lines| lines.range(function.start..=function.end).next().is_some())
    }))
}

/// The lines llvm-cov measured, by workspace-relative file: a function with
/// none was not compiled for this target and is not counted, as Clover does
/// not count it (D-039).
fn measured_lines(lcov: &str, workspace: &Path) -> HashMap<String, BTreeSet<u64>> {
    crate::clover::from_lcov(lcov, workspace, &[])
        .into_iter()
        .map(|file| {
            let path = Path::new(&file.path);
            let key = slash_path(path.strip_prefix(workspace).unwrap_or(path));
            (key, file.lines.into_keys().collect())
        })
        .collect()
}

fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Each workspace package's directory, with what the copy instruments of it:
/// `None` for a proc-macro package, which runs inside the compiler, and for a
/// `#![no_std]` one, which has no recorder to write with.
fn packages(
    metadata: &cargo_metadata::Metadata,
    workspace: &Path,
) -> Vec<(PathBuf, Option<Package>)> {
    use cargo_metadata::TargetKind;

    metadata
        .workspace_packages()
        .into_iter()
        .filter_map(|package| {
            let directory = package.manifest_path.parent()?.as_std_path();
            let directory = directory.canonicalize().ok()?;
            let proc_macro = package
                .targets
                .iter()
                .any(|target| target.kind.contains(&TargetKind::ProcMacro));
            let roots: Vec<PathBuf> = package
                .targets
                .iter()
                .filter(|target| {
                    target.kind.iter().any(|kind| {
                        matches!(
                            kind,
                            TargetKind::Lib
                                | TargetKind::RLib
                                | TargetKind::DyLib
                                | TargetKind::CDyLib
                                | TargetKind::StaticLib
                                | TargetKind::Bin
                        )
                    })
                })
                .filter_map(|target| target.src_path.as_std_path().canonicalize().ok())
                .filter(|path| path.starts_with(workspace))
                .collect();
            let no_std = roots.iter().any(|root| {
                std::fs::read_to_string(root).is_ok_and(|text| text.contains("#![no_std]"))
            });
            let package = (!proc_macro && !no_std && !roots.is_empty()).then(|| Package {
                directory: directory.clone(),
                roots,
            });
            Some((directory, package))
        })
        .collect()
}

/// Every `.rs` file under the workspace, outside `target` and hidden directories.
fn rust_files(workspace: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![workspace.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    pending.push(path);
                }
            } else if kind.is_file() && name.ends_with(".rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Copy the workspace, leaving out the build output and hidden directories
/// other than `.cargo`, whose configuration the build reads. A symbolic link
/// to a file is copied as the file; one to a directory is left out.
fn copy_tree(from: &Path, to: &Path, skip: &[PathBuf]) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let hidden = name.to_string_lossy().starts_with('.') && name != ".cargo";
            // `from` starts at the canonical workspace root, so a descendant's
            // path is canonical too; comparing it directly avoids a syscall per folder.
            let output = name == "target" || skip.contains(&path);
            if !hidden && !output {
                copy_tree(&path, &to.join(&name), skip)?;
            }
        } else if kind.is_file() || (kind.is_symlink() && path.is_file()) {
            std::fs::copy(&path, to.join(&name))
                .with_context(|| format!("could not copy {}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(source: &str) -> Function {
        instrument(source, "src/lib.rs")
            .expect("parses")
            .functions
            .remove(0)
    }

    fn trace(pairs: &[(u32, u32)]) -> BTreeMap<u32, u32> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn hand_counted_functions_have_their_paths() {
        // Each count is written down by hand from the source, as Xdebug
        // would find it: product along a sequence, sum across arms.
        for (source, paths) in [
            ("fn f() {}", 1),
            ("fn f(a: bool) { if a {} }", 2),
            ("fn f(a: bool, b: bool) { if a {} if b {} }", 4),
            ("fn f(a: bool, b: bool) { if a { if b {} } }", 3),
            ("fn f(a: bool, b: bool) { if a {} else if b {} else {} }", 3),
            (
                "fn f(n: u8) -> u8 { match n { 0 => 1, 1 => 2, _ => 3 } }",
                3,
            ),
            // Entered once around or skipped.
            ("fn f(v: &[u8]) { for _ in v {} }", 2),
            ("fn f(v: &[u8], a: bool) { for _ in v { if a {} } }", 3),
            // `loop` cannot be skipped; a break leaves it.
            ("fn f(a: bool) { loop { if a { break; } } }", 2),
            // An early return ends its path: return, or fall to the if.
            ("fn f(a: bool, b: bool) { if a { return; } if b {} }", 3),
            // `?` continues or returns.
            (
                "fn f(r: Result<u8, ()>) -> Result<u8, ()> { let v = r?; Ok(v) }",
                2,
            ),
            // `a && b` in an `if`: a's two outcomes times the if's two arms.
            ("fn f(a: bool, b: bool) { if a && b {} }", 4),
            // `let … else`: matched, or the else that returns.
            (
                "fn f(o: Option<u8>) { let Some(_) = o else { return }; }",
                2,
            ),
            // A labeled break out of an inner loop lands after the outer one.
            (
                "fn f(v: &[u8], a: bool) { 'outer: for _ in v { for _ in v { if a { break 'outer; } } } }",
                4,
            ),
            ("fn f() { panic!(\"no\") }", 1),
        ] {
            assert_eq!(paths, function(source).paths(), "{source}");
        }
    }

    #[test]
    fn a_recorded_call_covers_the_path_its_arms_choose() {
        let found = function("fn f(a: bool, b: bool) { if a { return; } if b {} }");
        // if a (id 0) arm 0 returns; arm 1 reaches if b (id 1).
        assert!(found.covers(&trace(&[(0, 0)])));
        assert!(found.covers(&trace(&[(0, 1), (1, 0)])));
        assert!(found.covers(&trace(&[(0, 1), (1, 1)])));
        // A decision the route never reaches, or one it needs and lacks.
        assert!(!found.covers(&trace(&[(0, 0), (1, 0)])));
        assert!(!found.covers(&trace(&[(0, 1)])));
        assert!(!found.covers(&trace(&[(0, 2)])));
    }

    #[test]
    fn a_skipped_loop_records_nothing_and_an_entered_one_its_body() {
        let found = function("fn f(v: &[u8], a: bool) { for _ in v { if a {} } }");
        assert!(found.covers(&trace(&[])));
        assert!(found.covers(&trace(&[(0, 0), (1, 1)])));
        assert!(!found.covers(&trace(&[(0, 0)])));
    }

    #[test]
    fn the_edits_record_every_decision_and_keep_the_code() {
        let source = "pub fn f(a: bool, r: Result<u8, ()>) -> Result<u8, ()> {\n    let v = r?;\n    if a && v > 1 {\n        return Ok(1);\n    }\n    for _ in 0..v {}\n    Ok(match v { 0 => 0, _ => { 2 } })\n}\n";
        let text = instrument(source, "src/lib.rs").expect("parses").text;

        let expected = "pub fn f(a: bool, r: Result<u8, ()>) -> Result<u8, ()> { let __crucible_path = crate::__crucible_paths::Path::new(\"src/lib.rs:1\");\n    let v = __crucible_path.ok(0, 4294967295, (__crucible_path.pending(0, 4294967295), r?).1);\n    if __crucible_path.cond(1, 4294967295, a) && v > 1 { __crucible_path.arm(2, 0, 4294967295);\n        return Ok(1);\n    } else { __crucible_path.arm(2, 1, 4294967295); }\n    for _ in 0..v { __crucible_path.iter(3, 4294967295);}\n    Ok(match v { 0 => { __crucible_path.arm(4, 0, 4294967295); 0 }, _ => { __crucible_path.arm(4, 1, 4294967295); 2 } })\n}\n";
        assert_eq!(expected, text);
    }

    #[test]
    fn test_code_and_const_fns_are_not_measured() {
        let source = "pub const fn c() -> u8 { if true { 1 } else { 2 } }\n#[test]\nfn t() {}\n#[cfg(test)]\nmod tests { fn helper() {} }\nfn outer() { fn inner(a: bool) { if a {} } }\n";
        let found = instrument(source, "src/lib.rs").expect("parses");
        let names: Vec<&str> = found
            .functions
            .iter()
            .map(|function| function.name.as_str())
            .collect();
        assert_eq!(vec!["outer", "outer::inner"], names);
        assert_eq!(2, found.functions[1].paths());
        assert!(!found.text.contains("Path::new(\"src/lib.rs:1\")"));
    }

    #[test]
    fn totals_count_only_measured_functions_and_their_known_calls() {
        let found = instrument(
            "fn a(x: bool) { if x {} }\nfn b(x: bool) { if x {} }\n",
            "src/lib.rs",
        )
        .expect("parses");
        let text = "src/lib.rs:1\t0=0\nsrc/lib.rs:1\t0=9\nsrc/lib.rs:2\t0=1\n";
        let calls = recorded(text);

        let all = totals(&found.functions, &calls, |_| true);
        assert_eq!(
            Totals {
                paths: 4,
                covered: 2
            },
            all
        );
        let only_a = totals(&found.functions, &calls, |function| function.start == 1);
        assert_eq!(
            Totals {
                paths: 2,
                covered: 1
            },
            only_a
        );
    }
}
