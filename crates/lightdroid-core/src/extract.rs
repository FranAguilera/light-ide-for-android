//! Syntax-level extraction of declarations, supertypes and references from
//! Kotlin and Java sources using tree-sitter. No type resolution: everything
//! is matched by simple name.

use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Kotlin,
    Java,
}

impl Lang {
    pub fn from_path(path: &std::path::Path) -> Option<Lang> {
        match path.extension()?.to_str()? {
            "kt" => Some(Lang::Kotlin),
            "java" => Some(Lang::Java),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum RefKind {
    /// Used as a type: `val x: Foo`, `List<Foo>`, `: Foo()`.
    Type = 0,
    /// Called: `foo()`, `x.foo()`, `Foo()`.
    Call = 1,
    /// Capitalised name in an expression: `Foo.bar`, `Foo::class`.
    Name = 2,
    /// Imported.
    Import = 3,
}

impl RefKind {
    pub fn label(self) -> &'static str {
        match self {
            RefKind::Type => "type",
            RefKind::Call => "call",
            RefKind::Name => "name",
            RefKind::Import => "import",
        }
    }
    pub fn from_i64(v: i64) -> RefKind {
        match v {
            0 => RefKind::Type,
            1 => RefKind::Call,
            3 => RefKind::Import,
            _ => RefKind::Name,
        }
    }
    pub fn parse(s: &str) -> Option<RefKind> {
        match s {
            "type" => Some(RefKind::Type),
            "call" => Some(RefKind::Call),
            "name" => Some(RefKind::Name),
            "import" => Some(RefKind::Import),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: &'static str,
    pub line: u32,
    pub col: u32,
    /// Enclosing types, e.g. `Outer.Inner`. Empty for top-level.
    pub container: String,
    /// The source line the name is on, trimmed.
    pub signature: String,
    pub supers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Ref {
    pub name: String,
    pub kind: RefKind,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Default, Clone)]
pub struct FileIndex {
    pub package: String,
    pub symbols: Vec<Symbol>,
    pub refs: Vec<Ref>,
}

pub const ANONYMOUS: &str = "<anonymous>";

/// One parser per language; keep one of these per thread.
pub struct Parsers {
    kotlin: Parser,
    java: Parser,
}

impl Parsers {
    pub fn new() -> Parsers {
        let mut kotlin = Parser::new();
        kotlin.set_language(&tree_sitter_kotlin_ng::LANGUAGE.into()).expect("kotlin grammar");
        let mut java = Parser::new();
        java.set_language(&tree_sitter_java::LANGUAGE.into()).expect("java grammar");
        Parsers { kotlin, java }
    }

    pub fn parse(&mut self, lang: Lang, src: &[u8]) -> Option<tree_sitter::Tree> {
        match lang {
            Lang::Kotlin => self.kotlin.parse(src, None),
            Lang::Java => self.java.parse(src, None),
        }
    }

    pub fn extract(&mut self, lang: Lang, src: &[u8]) -> FileIndex {
        let Some(tree) = self.parse(lang, src) else {
            return FileIndex::default();
        };
        let mut ctx = Ctx { src, out: FileIndex::default(), scopes: Vec::new(), fn_depth: 0, above: Vec::new() };
        // Iterative walk: expression chains can nest thousands deep.
        let mut cursor = tree.root_node().walk();
        'walk: loop {
            let node = cursor.node();
            let descend = match lang {
                Lang::Kotlin => enter_kotlin(&mut ctx, node),
                Lang::Java => enter_java(&mut ctx, node),
            };
            if descend && cursor.goto_first_child() {
                ctx.above.push(node);
                continue;
            }
            loop {
                ctx.leave(cursor.node());
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    break 'walk;
                }
                ctx.above.pop();
            }
        }
        ctx.out
    }
}

impl Default for Parsers {
    fn default() -> Self {
        Parsers::new()
    }
}

enum Scope {
    Type(String),
    /// Anything whose inner declarations are local: function bodies,
    /// initialisers, lambdas.
    Local,
}

struct Ctx<'a> {
    src: &'a [u8],
    out: FileIndex,
    scopes: Vec<(usize, Scope)>,
    fn_depth: u32,
    /// The nodes above the one being visited, nearest last. Asking
    /// tree-sitter for a parent searches down from the root every time.
    above: Vec<Node<'a>>,
}

impl<'a> Ctx<'a> {
    fn text(&self, node: Node) -> &'a str {
        std::str::from_utf8(&self.src[node.start_byte()..node.end_byte()]).unwrap_or("")
    }

    fn push(&mut self, node: Node, scope: Scope) {
        if matches!(scope, Scope::Local) {
            self.fn_depth += 1;
        }
        self.scopes.push((node.id(), scope));
    }

    fn leave(&mut self, node: Node) {
        if self.scopes.last().map(|s| s.0) == Some(node.id()) {
            if let Some((_, Scope::Local)) = self.scopes.pop() {
                self.fn_depth -= 1;
            }
        }
    }

    fn container(&self) -> String {
        let mut out = String::new();
        for (_, s) in &self.scopes {
            if let Scope::Type(name) = s {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(name);
            }
        }
        out
    }

    fn line_of(&self, node: Node) -> String {
        let at = node.start_byte().min(self.src.len());
        let start = self.src[..at].iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1);
        let end = self.src[at..].iter().position(|&b| b == b'\n').map_or(self.src.len(), |p| at + p);
        let line = String::from_utf8_lossy(&self.src[start..end]);
        let line = line.trim();
        let mut cut = line.len().min(200);
        while !line.is_char_boundary(cut) {
            cut -= 1;
        }
        line[..cut].to_string()
    }

    fn symbol(&mut self, name_node: Node, kind: &'static str, supers: Vec<String>) {
        // Without backticks, as references are. A half-typed declaration has
        // a name node with nothing in it.
        let name = self.text(name_node).trim_matches('`');
        if name.is_empty() {
            return;
        }
        let p = name_node.start_position();
        self.out.symbols.push(Symbol {
            name: name.to_string(),
            kind,
            line: p.row as u32 + 1,
            col: p.column as u32 + 1,
            container: self.container(),
            signature: self.line_of(name_node),
            supers,
        });
    }

    fn anonymous(&mut self, node: Node, supers: Vec<String>) {
        let p = node.start_position();
        self.out.symbols.push(Symbol {
            name: ANONYMOUS.to_string(),
            kind: "object",
            line: p.row as u32 + 1,
            col: p.column as u32 + 1,
            container: self.container(),
            signature: self.line_of(node),
            supers,
        });
    }

    fn reference(&mut self, node: Node, kind: RefKind) {
        let name = self.text(node);
        if name.is_empty() {
            return;
        }
        self.reference_named(node, name.trim_matches('`').to_string(), kind);
    }

    fn reference_named(&mut self, node: Node, name: String, kind: RefKind) {
        // A half-typed import has no name yet.
        if name.is_empty() {
            return;
        }
        let p = node.start_position();
        self.out.refs.push(Ref { name, kind, line: p.row as u32 + 1, col: p.column as u32 + 1 });
    }
}

fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut c = node.walk();
    let found = node.children(&mut c).find(|n| n.kind() == kind);
    found
}

fn has_token(node: Node, kinds: &[&str]) -> bool {
    let mut c = node.walk();
    let found = node.children(&mut c).any(|n| kinds.contains(&n.kind()));
    found
}

fn first_named(node: Node) -> Option<Node> {
    let mut c = node.walk();
    let found = node.named_children(&mut c).find(|n| !n.is_extra());
    found
}

fn last_named(node: Node) -> Option<Node> {
    let mut c = node.walk();
    let found = node.named_children(&mut c).filter(|n| !n.is_extra()).last();
    found
}

fn starts_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase())
}

// ---------------------------------------------------------------- Kotlin

fn enter_kotlin(c: &mut Ctx, node: Node) -> bool {
    match node.kind() {
        "package_header" => {
            if let Some(q) = child_of_kind(node, "qualified_identifier") {
                c.out.package = c.text(q).to_string();
            }
            false
        }
        "import" => {
            if let Some(q) = child_of_kind(node, "qualified_identifier") {
                let wildcard = c.text(node).trim_end().ends_with('*');
                if !wildcard {
                    if let Some(last) = c.text(q).rsplit('.').next() {
                        let name = last.trim().trim_matches('`').to_string();
                        c.reference_named(q, name, RefKind::Import);
                    }
                }
            }
            false
        }
        "class_declaration" | "object_declaration" | "companion_object" => {
            let kind = kotlin_type_kind(c, node);
            let name_node = node.child_by_field_name("name");
            let name = name_node.map_or("Companion", |n| c.text(n).trim_matches('`')).to_string();
            if c.fn_depth == 0 {
                let supers = kotlin_supers(c, node);
                match name_node {
                    Some(n) => c.symbol(n, kind, supers),
                    None => {
                        // Unnamed companion object.
                        let p = node.start_position();
                        c.out.symbols.push(Symbol {
                            name: name.clone(),
                            kind,
                            line: p.row as u32 + 1,
                            col: p.column as u32 + 1,
                            container: c.container(),
                            signature: c.line_of(node),
                            supers,
                        });
                    }
                }
            }
            c.push(node, Scope::Type(name));
            true
        }
        "object_literal" => {
            let supers = kotlin_supers(c, node);
            if !supers.is_empty() {
                c.anonymous(node, supers);
            }
            true
        }
        "function_declaration" => {
            if c.fn_depth == 0 {
                if let Some(n) = node.child_by_field_name("name") {
                    c.symbol(n, "fun", Vec::new());
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "property_declaration" => {
            if c.fn_depth == 0 {
                let mut cur = node.walk();
                for child in node.children(&mut cur) {
                    match child.kind() {
                        "variable_declaration" => kotlin_property(c, child),
                        "multi_variable_declaration" => {
                            let mut cur2 = child.walk();
                            for v in child.children(&mut cur2) {
                                if v.kind() == "variable_declaration" {
                                    kotlin_property(c, v);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "secondary_constructor" | "anonymous_initializer" | "lambda_literal" | "anonymous_function" => {
            c.push(node, Scope::Local);
            true
        }
        "class_parameter" => {
            if c.fn_depth == 0 && has_token(node, &["val", "var"]) {
                if let Some(n) = child_of_kind(node, "identifier") {
                    c.symbol(n, "property", Vec::new());
                }
            }
            true
        }
        "enum_entry" => {
            if c.fn_depth == 0 {
                if let Some(n) = child_of_kind(node, "identifier") {
                    c.symbol(n, "enum entry", Vec::new());
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "type_alias" => {
            if c.fn_depth == 0 {
                if let Some(n) = node.child_by_field_name("type") {
                    c.symbol(n, "typealias", Vec::new());
                }
            }
            true
        }
        "identifier" => {
            kotlin_identifier(c, node);
            false
        }
        "line_comment" | "block_comment" | "string_content" => false,
        _ => true,
    }
}

fn kotlin_property(c: &mut Ctx, var_decl: Node) {
    if let Some(n) = child_of_kind(var_decl, "identifier") {
        c.symbol(n, "property", Vec::new());
    }
}

fn kotlin_type_kind(c: &Ctx, node: Node) -> &'static str {
    match node.kind() {
        "object_declaration" => return "object",
        "companion_object" => return "companion object",
        _ => {}
    }
    let mut cur = node.walk();
    let mut kind = "class";
    for child in node.children(&mut cur) {
        match child.kind() {
            "interface" => return "interface",
            "modifiers" => {
                let mut cur2 = child.walk();
                for m in child.children(&mut cur2) {
                    if m.kind() == "class_modifier" {
                        match c.text(m) {
                            "enum" => kind = "enum",
                            "annotation" => kind = "annotation",
                            _ => {}
                        }
                    }
                }
            }
            "identifier" | "class_body" | "enum_class_body" => break,
            _ => {}
        }
    }
    kind
}

fn kotlin_supers(c: &Ctx, node: Node) -> Vec<String> {
    let mut out = Vec::new();
    let Some(specs) = child_of_kind(node, "delegation_specifiers") else {
        return out;
    };
    let mut cur = specs.walk();
    for spec in specs.children(&mut cur) {
        if spec.kind() != "delegation_specifier" {
            continue;
        }
        if let Some(ut) = find_user_type(spec) {
            if let Some(name) = kotlin_user_type_name(c, ut) {
                out.push(name);
            }
        }
    }
    out
}

/// First `user_type` under `node`, not looking inside arguments.
fn find_user_type(node: Node) -> Option<Node> {
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if n.kind() == "user_type" {
            return Some(n);
        }
        let mut cur = n.walk();
        let children: Vec<Node> = n
            .children(&mut cur)
            .filter(|ch| {
                !matches!(ch.kind(), "value_arguments" | "type_arguments" | "annotation" | "primary_expression")
            })
            .collect();
        stack.extend(children.into_iter().rev());
    }
    None
}

fn kotlin_user_type_name(c: &Ctx, user_type: Node) -> Option<String> {
    let mut cur = user_type.walk();
    let last = user_type.children(&mut cur).filter(|n| n.kind() == "identifier").last()?;
    Some(c.text(last).trim_matches('`').to_string())
}

fn kotlin_identifier(c: &mut Ctx, node: Node) {
    let Some(&parent) = c.above.last() else { return };
    let text = c.text(node);
    match parent.kind() {
        "class_declaration"
        | "object_declaration"
        | "companion_object"
        | "function_declaration"
        | "type_alias"
        | "variable_declaration"
        | "parameter"
        | "class_parameter"
        | "enum_entry"
        | "type_parameter"
        | "qualified_identifier"
        | "lambda_parameters"
        | "label"
        | "import"
        | "package_header" => {
            // `type_alias` keeps its aliased type in a `type` child, not a bare
            // identifier, so every identifier here is a declared name.
        }
        "user_type" => {
            let is_last = {
                let mut cur = parent.walk();
                let last = parent.children(&mut cur).filter(|n| n.kind() == "identifier").last();
                last == Some(node)
            };
            if is_last || starts_upper(text) {
                c.reference(node, RefKind::Type);
            }
        }
        "call_expression" => {
            if first_named(parent) == Some(node) {
                c.reference(node, RefKind::Call);
            } else if starts_upper(text) {
                c.reference(node, RefKind::Name);
            }
        }
        "navigation_expression" => {
            let is_member = last_named(parent) == Some(node) && first_named(parent) != Some(node);
            let called = is_member
                && c.above
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|g| g.kind() == "call_expression" && first_named(*g) == Some(parent));
            if called {
                c.reference(node, RefKind::Call);
            } else if starts_upper(text) {
                c.reference(node, RefKind::Name);
            }
        }
        _ => {
            if starts_upper(text) {
                c.reference(node, RefKind::Name);
            }
        }
    }
}

// ------------------------------------------------------------------ Java

fn enter_java(c: &mut Ctx, node: Node) -> bool {
    match node.kind() {
        "package_declaration" => {
            let n = child_of_kind(node, "scoped_identifier").or_else(|| child_of_kind(node, "identifier"));
            if let Some(n) = n {
                c.out.package = c.text(n).to_string();
            }
            false
        }
        "import_declaration" => {
            if child_of_kind(node, "asterisk").is_none() {
                let n = child_of_kind(node, "scoped_identifier").or_else(|| child_of_kind(node, "identifier"));
                if let Some(n) = n {
                    if let Some(last) = c.text(n).rsplit('.').next() {
                        c.reference_named(n, last.trim().to_string(), RefKind::Import);
                    }
                }
            }
            false
        }
        "class_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "record_declaration"
        | "annotation_type_declaration" => {
            let kind = match node.kind() {
                "interface_declaration" => "interface",
                "enum_declaration" => "enum",
                "record_declaration" => "record",
                "annotation_type_declaration" => "annotation",
                _ => "class",
            };
            let name_node = node.child_by_field_name("name");
            if let Some(n) = name_node {
                if c.fn_depth == 0 {
                    let supers = java_supers(c, node);
                    c.symbol(n, kind, supers);
                }
            }
            let name = name_node.map_or("", |n| c.text(n)).to_string();
            c.push(node, Scope::Type(name));
            true
        }
        "object_creation_expression" => {
            if child_of_kind(node, "class_body").is_some() {
                if let Some(t) = node.child_by_field_name("type") {
                    if let Some(name) = java_type_name(c, t) {
                        c.anonymous(node, vec![name]);
                    }
                }
            }
            true
        }
        "method_declaration" => {
            if c.fn_depth == 0 {
                if let Some(n) = node.child_by_field_name("name") {
                    c.symbol(n, "fun", Vec::new());
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "constructor_declaration" | "compact_constructor_declaration" | "static_initializer" | "lambda_expression" => {
            c.push(node, Scope::Local);
            true
        }
        "field_declaration" | "constant_declaration" => {
            if c.fn_depth == 0 {
                let mut cur = node.walk();
                for d in node.children(&mut cur) {
                    if d.kind() == "variable_declarator" {
                        if let Some(n) = d.child_by_field_name("name") {
                            c.symbol(n, "property", Vec::new());
                        }
                    }
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "enum_constant" => {
            if c.fn_depth == 0 {
                if let Some(n) = node.child_by_field_name("name") {
                    c.symbol(n, "enum entry", Vec::new());
                }
            }
            c.push(node, Scope::Local);
            true
        }
        "type_identifier" => {
            c.reference(node, RefKind::Type);
            false
        }
        "identifier" => {
            java_identifier(c, node);
            false
        }
        "line_comment" | "block_comment" | "string_literal" => false,
        _ => true,
    }
}

fn java_supers(c: &Ctx, node: Node) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = node.walk();
    for child in node.children(&mut cur) {
        match child.kind() {
            "superclass" => {
                let mut cur2 = child.walk();
                for t in child.named_children(&mut cur2) {
                    out.extend(java_type_name(c, t));
                }
            }
            "super_interfaces" | "extends_interfaces" => {
                if let Some(list) = child_of_kind(child, "type_list") {
                    let mut cur2 = list.walk();
                    for t in list.named_children(&mut cur2) {
                        out.extend(java_type_name(c, t));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn java_type_name(c: &Ctx, t: Node) -> Option<String> {
    match t.kind() {
        "type_identifier" => Some(c.text(t).to_string()),
        "generic_type" | "annotated_type" => {
            let mut cur = t.walk();
            let inner = t
                .named_children(&mut cur)
                .find(|n| matches!(n.kind(), "type_identifier" | "scoped_type_identifier" | "generic_type"))?;
            java_type_name(c, inner)
        }
        "scoped_type_identifier" => {
            let mut cur = t.walk();
            let last = t.named_children(&mut cur).filter(|n| n.kind() == "type_identifier").last()?;
            Some(c.text(last).to_string())
        }
        _ => None,
    }
}

fn java_identifier(c: &mut Ctx, node: Node) {
    let Some(&parent) = c.above.last() else { return };
    if parent.child_by_field_name("name") == Some(node) {
        match parent.kind() {
            "method_invocation" => c.reference(node, RefKind::Call),
            // `@Foo` and `@Foo(...)` use the annotation type.
            "marker_annotation" | "annotation" => c.reference(node, RefKind::Type),
            // Otherwise a declared name.
            _ => {}
        }
        return;
    }
    if matches!(parent.kind(), "scoped_identifier" | "package_declaration" | "import_declaration") {
        return;
    }
    if starts_upper(c.text(node)) {
        c.reference(node, RefKind::Name);
    }
}

/// S-expression dump of a file's syntax tree, for debugging the extractor.
pub fn dump_tree(lang: Lang, src: &[u8]) -> String {
    let mut parsers = Parsers::new();
    let Some(tree) = parsers.parse(lang, src) else {
        return String::new();
    };
    let mut out = String::new();
    let mut cursor = tree.root_node().walk();
    let mut depth = 0usize;
    'walk: loop {
        let n = cursor.node();
        if n.is_named() || n.child_count() == 0 {
            let p = n.start_position();
            let field = cursor.field_name().map(|f| format!("{f}: ")).unwrap_or_default();
            let leaf = if n.child_count() == 0 {
                format!("  {:?}", String::from_utf8_lossy(&src[n.start_byte()..n.end_byte()]))
            } else {
                String::new()
            };
            out.push_str(&format!(
                "{}{}{} [{}:{}]{}\n",
                "  ".repeat(depth),
                field,
                n.kind(),
                p.row + 1,
                p.column + 1,
                leaf
            ));
        }
        if cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
            depth -= 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(idx: &FileIndex, kind: &str) -> Vec<String> {
        idx.symbols
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| if s.container.is_empty() { s.name.clone() } else { format!("{}.{}", s.container, s.name) })
            .collect()
    }

    fn refs(idx: &FileIndex, kind: RefKind) -> Vec<String> {
        idx.refs.iter().filter(|r| r.kind == kind).map(|r| r.name.clone()).collect()
    }

    const KOTLIN: &str = r#"
package com.example.pay

import com.example.core.Logger
import com.example.core.net.*
import javax.inject.Inject as Inj

interface PaymentRepository : BaseRepository<Payment>, Closeable {
    fun pay(amount: Money): Result<Receipt>
}

sealed class State { object Idle : State(); data class Done(val id: String) : State() }

enum class Mode { FAST, SLOW }

typealias Handler = (Payment) -> Unit

class RealPaymentRepository @Inject constructor(
    private val api: PaymentApi,
    logger: Logger,
) : PaymentRepository, core.Base(api) {
    val cache = mutableMapOf<String, Payment>()

    override fun pay(amount: Money): Result<Receipt> {
        val local = api.charge(amount)
        fun helper() {}
        Logger.log("x")
        return Result.success(Receipt(local.id))
    }

    companion object {
        const val TAG = "Repo"
        fun create(): PaymentRepository = object : PaymentRepository {
            override fun pay(amount: Money) = TODO()
        }
    }
}

fun String.toMoney(): Money = Money(this)
"#;

    #[test]
    fn kotlin_declarations() {
        let idx = Parsers::new().extract(Lang::Kotlin, KOTLIN.as_bytes());
        assert_eq!(idx.package, "com.example.pay");
        assert_eq!(names(&idx, "interface"), ["PaymentRepository"]);
        assert_eq!(names(&idx, "class"), ["State", "State.Done", "RealPaymentRepository"]);
        assert_eq!(names(&idx, "enum"), ["Mode"]);
        assert_eq!(names(&idx, "enum entry"), ["Mode.FAST", "Mode.SLOW"]);
        assert_eq!(names(&idx, "typealias"), ["Handler"]);
        assert_eq!(
            names(&idx, "object"),
            ["State.Idle", format!("RealPaymentRepository.Companion.{ANONYMOUS}").as_str()]
        );
        assert_eq!(names(&idx, "companion object"), ["RealPaymentRepository.Companion"]);
        assert_eq!(
            names(&idx, "fun"),
            ["PaymentRepository.pay", "RealPaymentRepository.pay", "RealPaymentRepository.Companion.create", "toMoney"]
        );
        assert_eq!(
            names(&idx, "property"),
            [
                "State.Done.id",
                "RealPaymentRepository.api",
                "RealPaymentRepository.cache",
                "RealPaymentRepository.Companion.TAG"
            ]
        );
    }

    #[test]
    fn kotlin_supertypes() {
        let idx = Parsers::new().extract(Lang::Kotlin, KOTLIN.as_bytes());
        let supers = |name: &str| idx.symbols.iter().find(|s| s.name == name).map(|s| s.supers.clone()).unwrap();
        assert_eq!(supers("PaymentRepository"), ["BaseRepository", "Closeable"]);
        assert_eq!(supers("RealPaymentRepository"), ["PaymentRepository", "Base"]);
        assert_eq!(supers("Idle"), ["State"]);
        assert_eq!(supers("Done"), ["State"]);
        assert_eq!(supers(ANONYMOUS), ["PaymentRepository"]);
    }

    #[test]
    fn kotlin_references() {
        let idx = Parsers::new().extract(Lang::Kotlin, KOTLIN.as_bytes());
        assert_eq!(refs(&idx, RefKind::Import), ["Logger", "Inject"]);
        let types = refs(&idx, RefKind::Type);
        for t in ["Money", "Receipt", "PaymentApi", "Payment", "PaymentRepository", "Inject"] {
            assert!(types.iter().any(|x| x == t), "missing type ref {t}: {types:?}");
        }
        let calls = refs(&idx, RefKind::Call);
        for t in ["charge", "log", "success", "Receipt", "Money", "TODO"] {
            assert!(calls.iter().any(|x| x == t), "missing call {t}: {calls:?}");
        }
        let names = refs(&idx, RefKind::Name);
        for t in ["Logger", "Result"] {
            assert!(names.iter().any(|x| x == t), "missing name ref {t}: {names:?}");
        }
        // Declared names are not references.
        assert!(!types.iter().any(|x| x == "RealPaymentRepository"));
    }

    const JAVA: &str = r#"
package com.example.legacy;

import com.example.pay.PaymentRepository;
import java.util.*;

public class LegacyRepo extends BaseRepo<Payment> implements PaymentRepository, java.io.Closeable {
    private static final String TAG = "x";
    private final Map<String, Payment> cache = new HashMap<>();

    public LegacyRepo(Api api) { super(api); }

    @Override
    public Receipt pay(Money amount) {
        Runnable r = new Runnable() { public void run() {} };
        Logger.log(TAG);
        return api.charge(amount);
    }

    interface Callback extends Listener { void done(); }
    enum Kind { A, B }
}
"#;

    #[test]
    fn java_extraction() {
        let idx = Parsers::new().extract(Lang::Java, JAVA.as_bytes());
        assert_eq!(idx.package, "com.example.legacy");
        assert_eq!(names(&idx, "class"), ["LegacyRepo"]);
        assert_eq!(names(&idx, "interface"), ["LegacyRepo.Callback"]);
        assert_eq!(names(&idx, "enum"), ["LegacyRepo.Kind"]);
        assert_eq!(names(&idx, "enum entry"), ["LegacyRepo.Kind.A", "LegacyRepo.Kind.B"]);
        assert_eq!(names(&idx, "fun"), ["LegacyRepo.pay", "LegacyRepo.Callback.done"]);
        assert_eq!(names(&idx, "property"), ["LegacyRepo.TAG", "LegacyRepo.cache"]);
        let supers = |name: &str| idx.symbols.iter().find(|s| s.name == name).map(|s| s.supers.clone()).unwrap();
        assert_eq!(supers("LegacyRepo"), ["BaseRepo", "PaymentRepository", "Closeable"]);
        assert_eq!(supers("Callback"), ["Listener"]);
        assert_eq!(supers(ANONYMOUS), ["Runnable"]);
        assert_eq!(refs(&idx, RefKind::Import), ["PaymentRepository"]);
        let calls = refs(&idx, RefKind::Call);
        assert!(calls.contains(&"log".to_string()) && calls.contains(&"charge".to_string()));
        let types = refs(&idx, RefKind::Type);
        for t in ["Payment", "Money", "Receipt", "HashMap", "Api"] {
            assert!(types.iter().any(|x| x == t), "missing type ref {t}: {types:?}");
        }
        assert!(refs(&idx, RefKind::Name).contains(&"Logger".to_string()));
    }

    fn kt(src: &str) -> FileIndex {
        Parsers::new().extract(Lang::Kotlin, src.as_bytes())
    }

    fn java(src: &str) -> FileIndex {
        Parsers::new().extract(Lang::Java, src.as_bytes())
    }

    fn sym<'a>(idx: &'a FileIndex, name: &str) -> &'a Symbol {
        idx.symbols.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no symbol {name}: {:?}", idx.symbols))
    }

    /// `(line, col)` of the declaration of `name`.
    fn at(idx: &FileIndex, name: &str) -> (u32, u32) {
        let s = sym(idx, name);
        (s.line, s.col)
    }

    /// `(line, col)` of every reference to `name` of one kind.
    fn spots(idx: &FileIndex, kind: RefKind, name: &str) -> Vec<(u32, u32)> {
        idx.refs.iter().filter(|r| r.kind == kind && r.name == name).map(|r| (r.line, r.col)).collect()
    }

    fn has_ref(idx: &FileIndex, name: &str) -> bool {
        idx.refs.iter().any(|r| r.name == name)
    }

    fn all_names(idx: &FileIndex) -> Vec<String> {
        idx.symbols.iter().map(|s| s.name.clone()).collect()
    }

    const KOTLIN_KINDS: &str = r#"package a.b

class Plain
data class Data(val x: Int, var y: String, z: Long)
sealed class Sealed
sealed interface Shape
abstract class Abs
open class Open
annotation class Marker(val why: String)
enum class Color(val rgb: Int) : Shape {
    RED(1),
    GREEN(2) {
        override fun hex() = "g"
    };

    open fun hex() = ""
}
object Single
fun interface Runner {
    fun run()
}
@JvmInline value class Id(val raw: String)
class Outer {
    inner class Inner {
        class Deep
    }
    class Nested
    companion object Named {
        val K = 1
    }
}
interface WithCompanion {
    companion object {
        const val Z = 0
    }
}
"#;

    #[test]
    fn kotlin_every_kind_of_type() {
        let idx = kt(KOTLIN_KINDS);
        assert_eq!(idx.package, "a.b");
        assert_eq!(
            names(&idx, "class"),
            [
                "Plain",
                "Data",
                "Sealed",
                "Abs",
                "Open",
                "Id",
                "Outer",
                "Outer.Inner",
                "Outer.Inner.Deep",
                "Outer.Nested"
            ]
        );
        assert_eq!(names(&idx, "interface"), ["Shape", "Runner", "WithCompanion"]);
        assert_eq!(names(&idx, "annotation"), ["Marker"]);
        assert_eq!(names(&idx, "enum"), ["Color"]);
        assert_eq!(names(&idx, "enum entry"), ["Color.RED", "Color.GREEN"]);
        assert_eq!(names(&idx, "object"), ["Single"]);
        assert_eq!(names(&idx, "companion object"), ["Outer.Named", "WithCompanion.Companion"]);
        // The `hex` inside the GREEN entry is local to it.
        assert_eq!(names(&idx, "fun"), ["Color.hex", "Runner.run"]);
        assert_eq!(
            names(&idx, "property"),
            ["Data.x", "Data.y", "Marker.why", "Color.rgb", "Id.raw", "Outer.Named.K", "WithCompanion.Companion.Z"]
        );
        // Nothing else: every symbol is one of the kinds above.
        assert_eq!(idx.symbols.len(), 29);
    }

    #[test]
    fn kotlin_unnamed_companion_is_placed_at_its_keyword() {
        let idx = kt(KOTLIN_KINDS);
        let companion = sym(&idx, "Companion");
        assert_eq!((companion.line, companion.col), (33, 5));
        assert_eq!(companion.signature, "companion object {");
        assert_eq!(at(&idx, "Named"), (28, 22));
    }

    #[test]
    fn kotlin_positions_are_one_based_lines_and_byte_columns() {
        let src = "package p\n\nclass Top(val a: Int, var b: String) {\n\tfun go(x: Other): Res = x.call(a)\n    \
                   val prop = Other()\n    companion object {\n        const val K = 1\n    }\n}\n";
        let idx = kt(src);
        assert_eq!(at(&idx, "Top"), (3, 7));
        assert_eq!(at(&idx, "a"), (3, 15));
        assert_eq!(at(&idx, "b"), (3, 27));
        // A tab is one column.
        assert_eq!(at(&idx, "go"), (4, 6));
        assert_eq!(at(&idx, "prop"), (5, 9));
        assert_eq!(at(&idx, "Companion"), (6, 5));
        assert_eq!(at(&idx, "K"), (7, 19));
        assert_eq!(spots(&idx, RefKind::Type, "Int"), [(3, 18)]);
        assert_eq!(spots(&idx, RefKind::Type, "String"), [(3, 30)]);
        assert_eq!(spots(&idx, RefKind::Type, "Other"), [(4, 12)]);
        assert_eq!(spots(&idx, RefKind::Type, "Res"), [(4, 20)]);
        assert_eq!(spots(&idx, RefKind::Call, "call"), [(4, 28)]);
        assert_eq!(spots(&idx, RefKind::Call, "Other"), [(5, 16)]);
        assert_eq!(sym(&idx, "go").signature, "fun go(x: Other): Res = x.call(a)");
        assert_eq!(sym(&idx, "a").signature, "class Top(val a: Int, var b: String) {");
        assert_eq!(sym(&idx, "K").container, "Top.Companion");
    }

    #[test]
    fn kotlin_functions_and_extension_functions() {
        let src = r#"fun plain() {}
suspend infix fun Int.plus2(o: Int) = this + o
fun <T> T.ext(): T = this
fun <T : Comparable<T>> List<T>.best(): T? = null
fun Map<String, Int>.ext4() {}
fun String?.ext5() {}
fun a.b.C.ext6() {}
private inline fun <reified T> of(): T = TODO()
class P {
    operator fun plus(o: P): P = this
    internal tailrec fun loop(n: Int): Int = if (n == 0) 0 else loop(n - 1)
}
fun outer() {
    fun local() {}
    val f = fun(x: Int) = x
    run { fun inLambda() {} }
}
"#;
        let idx = kt(src);
        assert_eq!(
            names(&idx, "fun"),
            ["plain", "plus2", "ext", "best", "ext4", "ext5", "ext6", "of", "P.plus", "P.loop", "outer"]
        );
        // The name is where the declaration points, not the receiver.
        assert_eq!(at(&idx, "plus2"), (2, 23));
        assert_eq!(at(&idx, "best"), (4, 33));
        assert_eq!(at(&idx, "ext6"), (7, 11));
        // Receivers are type references.
        assert_eq!(spots(&idx, RefKind::Type, "List"), [(4, 25)]);
        assert_eq!(spots(&idx, RefKind::Type, "Map"), [(5, 5)]);
        assert_eq!(spots(&idx, RefKind::Type, "C"), [(7, 9)]);
        // Package parts of a qualified type are not.
        assert!(!has_ref(&idx, "a") && !has_ref(&idx, "b"));
        assert_eq!(spots(&idx, RefKind::Call, "loop"), [(11, 65)]);
        assert_eq!(spots(&idx, RefKind::Call, "run"), [(16, 5)]);
    }

    #[test]
    fn kotlin_backticked_names_are_stored_without_backticks() {
        let src = "class `Odd Name` {\n    fun `does a thing`() {}\n    val `in` = 1\n}\nfun use() = `Odd Name`().`does a thing`()\n";
        let idx = kt(src);
        assert_eq!(names(&idx, "class"), ["Odd Name"]);
        assert_eq!(names(&idx, "fun"), ["Odd Name.does a thing", "use"]);
        assert_eq!(names(&idx, "property"), ["Odd Name.in"]);
        // The position is that of the opening backtick.
        assert_eq!(at(&idx, "Odd Name"), (1, 7));
        assert_eq!(at(&idx, "does a thing"), (2, 9));
        // Declaration and usage agree on the name.
        assert_eq!(spots(&idx, RefKind::Call, "Odd Name"), [(5, 13)]);
        assert_eq!(spots(&idx, RefKind::Call, "does a thing"), [(5, 26)]);
    }

    #[test]
    fn kotlin_properties() {
        let src = r#"val top = 1
const val CONST = "class Fake"
lateinit var late: Plain
val (d1, d2) = pair
val String.len: Int get() = length
val lazyOne by lazy { Plain() }
class A {
    val x: Int get() = 1
    var y = 2
        private set
    private val hidden: String? = null
    fun f() {
        val local = 1
        var other = 2
        for (i in 0..3) {}
        val (p, q) = pair
    }
}
"#;
        let idx = kt(src);
        assert_eq!(
            names(&idx, "property"),
            ["top", "CONST", "late", "d1", "d2", "len", "lazyOne", "A.x", "A.y", "A.hidden"]
        );
        assert_eq!(at(&idx, "CONST"), (2, 11));
        assert_eq!(at(&idx, "late"), (3, 14));
        assert_eq!((at(&idx, "d1"), at(&idx, "d2")), ((4, 6), (4, 10)));
        assert_eq!(at(&idx, "len"), (5, 12));
        // Text inside a string is not code.
        assert!(!all_names(&idx).contains(&"Fake".to_string()));
        assert!(!has_ref(&idx, "Fake"));
        assert_eq!(spots(&idx, RefKind::Type, "Plain"), [(3, 20)]);
        assert_eq!(spots(&idx, RefKind::Call, "Plain"), [(6, 23)]);
        assert_eq!(spots(&idx, RefKind::Call, "lazy"), [(6, 16)]);
    }

    #[test]
    fn kotlin_constructors_and_constructor_properties() {
        let src = r#"class P(val a: Int, var b: Int, c: Int, private val d: Dep, override val e: Int = 0) {
    constructor(a: Int) : this(a, 0, 0, Dep(), 0) {
        val local = 1
    }
    init {
        val alsoLocal = 2
        fun localFun() {}
        Setup.run()
    }
}
class Injected @Inject constructor(private val api: Api, plain: Other)
class Private private constructor()
"#;
        let idx = kt(src);
        assert_eq!(names(&idx, "class"), ["P", "Injected", "Private"]);
        // Only `val` and `var` parameters are properties.
        assert_eq!(names(&idx, "property"), ["P.a", "P.b", "P.d", "P.e", "Injected.api"]);
        // Constructors and what is inside them or `init` declare nothing.
        assert_eq!(names(&idx, "fun"), Vec::<String>::new());
        assert_eq!(idx.symbols.len(), 8);
        assert_eq!(at(&idx, "d"), (1, 53));
        assert_eq!(at(&idx, "api"), (11, 48));
        // Their bodies are still read for usages.
        assert_eq!(spots(&idx, RefKind::Call, "Dep"), [(2, 41)]);
        assert_eq!(spots(&idx, RefKind::Name, "Setup"), [(8, 9)]);
        assert_eq!(spots(&idx, RefKind::Call, "run"), [(8, 15)]);
        assert_eq!(spots(&idx, RefKind::Type, "Inject"), [(11, 17)]);
        assert_eq!(spots(&idx, RefKind::Type, "Other"), [(11, 65)]);
    }

    #[test]
    fn kotlin_typealias_and_generics() {
        let src = r#"typealias Cb<T> = (T) -> Unit
typealias Names = List<String>
class Box<T : Any>(val v: T) : Base<Map<String, List<Foo>>>(), Comparable<Box<T>>, a.b.Qual
class G<in T, out R> where T : Comparable<T>
fun <K, V : Value> pairs(m: Map<K, V>): List<Pair<K, V>> = m.toList()
"#;
        let idx = kt(src);
        assert_eq!(names(&idx, "typealias"), ["Cb", "Names"]);
        assert_eq!(at(&idx, "Cb"), (1, 11));
        assert_eq!(at(&idx, "Names"), (2, 11));
        assert_eq!(spots(&idx, RefKind::Type, "Unit"), [(1, 26)]);
        assert_eq!(spots(&idx, RefKind::Type, "String"), [(2, 24), (3, 41)]);
        // Only the outermost type of each supertype, without its package.
        assert_eq!(sym(&idx, "Box").supers, ["Base", "Comparable", "Qual"]);
        assert_eq!(sym(&idx, "G").supers, Vec::<String>::new());
        // Type arguments at any depth are usages.
        assert_eq!(spots(&idx, RefKind::Type, "Foo"), [(3, 54)]);
        assert_eq!(spots(&idx, RefKind::Type, "Box"), [(3, 75)]);
        assert_eq!(spots(&idx, RefKind::Type, "Any"), [(3, 15)]);
        assert_eq!(spots(&idx, RefKind::Type, "Value"), [(5, 13)]);
        assert_eq!(spots(&idx, RefKind::Type, "Pair"), [(5, 46)]);
        // A type parameter's own name is not a declaration.
        assert_eq!(names(&idx, "class"), ["Box", "G"]);
        assert_eq!(names(&idx, "fun"), ["pairs"]);
    }

    #[test]
    fn kotlin_annotations_are_type_references() {
        let src = r#"@file:JvmName("Kinds")
package a

@JvmInline value class Id(val raw: String)
class Ann @Inject constructor(@field:Json(name = "x") val f: Int) {
    @Suppress("x") @Deprecated("old", ReplaceWith("g2()"))
    fun g(@Named("q") p: Int) {}
}
abstract class Abs : @Marker Other<Int>
"#;
        let idx = kt(src);
        assert_eq!(spots(&idx, RefKind::Type, "JvmName"), [(1, 7)]);
        assert_eq!(spots(&idx, RefKind::Type, "JvmInline"), [(4, 2)]);
        assert_eq!(spots(&idx, RefKind::Type, "Inject"), [(5, 12)]);
        assert_eq!(spots(&idx, RefKind::Type, "Json"), [(5, 38)]);
        assert_eq!(spots(&idx, RefKind::Type, "Suppress"), [(6, 6)]);
        assert_eq!(spots(&idx, RefKind::Type, "Deprecated"), [(6, 21)]);
        assert_eq!(spots(&idx, RefKind::Type, "Named"), [(7, 12)]);
        assert_eq!(spots(&idx, RefKind::Type, "Marker"), [(9, 23)]);
        assert_eq!(sym(&idx, "Abs").supers, ["Other"]);
        assert_eq!(idx.package, "a");
        assert_eq!(names(&idx, "property"), ["Id.raw", "Ann.f"]);
        assert_eq!(names(&idx, "fun"), ["Ann.g"]);
    }

    #[test]
    fn kotlin_imports() {
        let src = r#"package a

import x.y.Z
import x.y.Other as W
import x.y.*
import x.`in`.`Odd`
import lower.case.function
import Single

val w: W = W()
"#;
        let idx = kt(src);
        assert_eq!(refs(&idx, RefKind::Import), ["Z", "Other", "Odd", "function", "Single"]);
        // An import is placed at the start of its path.
        let places: Vec<_> = idx.refs.iter().filter(|r| r.kind == RefKind::Import).map(|r| (r.line, r.col)).collect();
        assert_eq!(places, [(3, 8), (4, 8), (6, 8), (7, 8), (8, 8)]);
        // Nothing of a star import or of the package is a usage.
        assert!(!has_ref(&idx, "x") && !has_ref(&idx, "y") && !has_ref(&idx, "a"));
        // No resolution: uses of an alias are usages of the alias, not of
        // what it stands for.
        assert_eq!(spots(&idx, RefKind::Type, "W"), [(10, 8)]);
        assert_eq!(spots(&idx, RefKind::Call, "W"), [(10, 12)]);
        assert_eq!(idx.refs.iter().filter(|r| r.name == "Other").count(), 1);
    }

    #[test]
    fn kotlin_supertypes_in_every_position() {
        let src = r#"interface Many : A, b.c.B, C<D>
abstract class Abs : I, Base(), Other<Int>
class Delegating(b: B) : B by b, C by D2()
object Single : Runnable by Other
enum class Color : Shape {
    RED
}
class Host {
    companion object Named : Factory<Host>
    inner class In : Host.Up()
}
class Lonely
val a = object : Listener, Base(1) {}
val b = object {}
fun f() {
    val c = object : Local {}
    class InFun : Hidden
}
"#;
        let idx = kt(src);
        assert_eq!(sym(&idx, "Many").supers, ["A", "B", "C"]);
        assert_eq!(sym(&idx, "Abs").supers, ["I", "Base", "Other"]);
        assert_eq!(sym(&idx, "Delegating").supers, ["B", "C"]);
        assert_eq!(sym(&idx, "Single").supers, ["Runnable"]);
        assert_eq!(sym(&idx, "Color").supers, ["Shape"]);
        assert_eq!(sym(&idx, "Named").supers, ["Factory"]);
        assert_eq!(sym(&idx, "In").supers, ["Up"]);
        assert_eq!(sym(&idx, "Lonely").supers, Vec::<String>::new());
        // An object expression with supertypes is an implementation, wherever
        // it is; one without is nothing.
        let anonymous: Vec<_> = idx.symbols.iter().filter(|s| s.name == ANONYMOUS).collect();
        assert_eq!(anonymous.len(), 2);
        assert_eq!(anonymous[0].supers, ["Listener", "Base"]);
        assert_eq!((anonymous[0].line, anonymous[0].col, anonymous[0].kind), (13, 9, "object"));
        assert_eq!(anonymous[1].supers, ["Local"]);
        assert_eq!((anonymous[1].line, anonymous[1].col), (16, 13));
        // A class declared inside a function is not indexed, though what it
        // extends is still a usage.
        assert!(!all_names(&idx).contains(&"InFun".to_string()));
        assert_eq!(spots(&idx, RefKind::Type, "Hidden"), [(17, 19)]);
        // Supertypes are usages too.
        assert_eq!(spots(&idx, RefKind::Type, "Factory"), [(9, 30)]);
        assert_eq!(spots(&idx, RefKind::Type, "Up"), [(10, 27)]);
        assert_eq!(spots(&idx, RefKind::Type, "Host"), [(9, 38), (10, 22)]);
        // The delegate after `by` is an expression.
        assert_eq!(spots(&idx, RefKind::Name, "Other"), [(4, 29)]);
        assert_eq!(spots(&idx, RefKind::Call, "D2"), [(3, 39)]);
    }

    #[test]
    fn kotlin_reference_kinds() {
        let src = r#"fun g(x: Any) {
    Plain::class
    Color.RED
    val s = "text $name ${Call.it()} class Inside"
    // class InComment : Shape
    /* fun inBlock() */
    listOf(1).map { it -> Wrapped(it) }.first().also(::println)
    x as Target
    if (x is Checked) Unit
    Outer.Inner.make(lower.Upper.CONST)
    plain = other
}
"#;
        let idx = kt(src);
        assert_eq!(spots(&idx, RefKind::Name, "Plain"), [(2, 5)]);
        assert_eq!(spots(&idx, RefKind::Name, "Color"), [(3, 5)]);
        assert_eq!(spots(&idx, RefKind::Name, "RED"), [(3, 11)]);
        // Code inside a string template is read; the text around it is not.
        assert_eq!(spots(&idx, RefKind::Name, "Call"), [(4, 27)]);
        assert_eq!(spots(&idx, RefKind::Call, "it"), [(4, 32)]);
        for word in ["text", "name", "Inside", "InComment", "Shape", "inBlock"] {
            assert!(!has_ref(&idx, word), "{word} is not code");
        }
        let calls: Vec<_> = idx.refs.iter().filter(|r| r.kind == RefKind::Call).map(|r| r.name.as_str()).collect();
        assert_eq!(calls, ["it", "listOf", "map", "Wrapped", "first", "also", "make"]);
        assert_eq!(spots(&idx, RefKind::Call, "Wrapped"), [(7, 27)]);
        assert_eq!(spots(&idx, RefKind::Type, "Target"), [(8, 10)]);
        assert_eq!(spots(&idx, RefKind::Type, "Checked"), [(9, 14)]);
        assert_eq!(spots(&idx, RefKind::Type, "Any"), [(1, 10)]);
        assert_eq!(spots(&idx, RefKind::Name, "Outer"), [(10, 5)]);
        assert_eq!(spots(&idx, RefKind::Name, "Inner"), [(10, 11)]);
        assert_eq!(spots(&idx, RefKind::Name, "Upper"), [(10, 28)]);
        assert_eq!(spots(&idx, RefKind::Name, "CONST"), [(10, 34)]);
        // Lower-case names that are not called are not indexed.
        for word in ["x", "plain", "other", "lower", "println"] {
            assert!(!has_ref(&idx, word), "{word} is not indexed");
        }
        assert_eq!(names(&idx, "fun"), ["g"]);
        assert_eq!(idx.symbols.len(), 1);
    }

    #[test]
    fn empty_and_blank_sources() {
        for lang in [Lang::Kotlin, Lang::Java] {
            for src in ["", " ", "\n", "\n\n\t  \n", "\r\n", "// only a comment", "/* block */\n", "/* unclosed"] {
                let idx = Parsers::new().extract(lang, src.as_bytes());
                assert_eq!(idx.package, "", "{lang:?} {src:?}");
                assert!(idx.symbols.is_empty(), "{lang:?} {src:?}: {:?}", idx.symbols);
                assert!(idx.refs.is_empty(), "{lang:?} {src:?}: {:?}", idx.refs);
            }
        }
    }

    #[test]
    fn package_only_sources() {
        assert_eq!(kt("package com.example").package, "com.example");
        assert_eq!(kt("package single\n").package, "single");
        assert_eq!(java("package com.example;").package, "com.example");
        assert_eq!(java("package single;\n").package, "single");
        // Half-typed.
        assert_eq!(kt("package").package, "");
        assert_eq!(java("package").package, "");
    }

    #[test]
    fn one_parser_is_reused_across_files_and_languages() {
        let mut parsers = Parsers::new();
        for round in 0..3 {
            let k = parsers.extract(Lang::Kotlin, KOTLIN.as_bytes());
            let j = parsers.extract(Lang::Java, JAVA.as_bytes());
            assert_eq!(k.symbols.len(), 19, "round {round}");
            assert_eq!(j.symbols.len(), 10, "round {round}");
            assert_eq!(k.package, "com.example.pay");
            assert_eq!(j.package, "com.example.legacy");
            // A broken file in between leaves nothing behind.
            parsers.extract(Lang::Kotlin, b"class {{{ fun (");
            parsers.extract(Lang::Java, b"class {{{ void (");
        }
    }

    #[test]
    fn language_is_chosen_by_extension() {
        use std::path::Path;
        assert_eq!(Lang::from_path(Path::new("a/b/C.kt")), Some(Lang::Kotlin));
        assert_eq!(Lang::from_path(Path::new("C.java")), Some(Lang::Java));
        assert_eq!(Lang::from_path(Path::new("my dir/Ñandú.kt")), Some(Lang::Kotlin));
        for other in ["build.gradle.kts", "C.kts", "C.KT", "C.Java", "C.kt.bak", "kt", ".kt", "C", "a.kt/b", ""] {
            assert_eq!(Lang::from_path(Path::new(other)), None, "{other}");
        }
    }

    #[test]
    fn ref_kinds_round_trip_through_numbers_and_labels() {
        for kind in [RefKind::Type, RefKind::Call, RefKind::Name, RefKind::Import] {
            assert_eq!(RefKind::from_i64(kind as i64), kind);
            assert_eq!(RefKind::parse(kind.label()), Some(kind));
        }
        assert_eq!(RefKind::from_i64(99), RefKind::Name);
        assert_eq!(RefKind::from_i64(-1), RefKind::Name);
        assert_eq!(RefKind::parse("Type"), None);
        assert_eq!(RefKind::parse(""), None);
    }

    #[test]
    fn kotlin_half_typed_files_keep_what_came_before() {
        // The class body is never closed.
        let idx = kt("package a\n\nclass Good {\n    fun done() {}\n    fun half(\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Good"), (3, 7));
        assert_eq!(at(&idx, "done"), (4, 9));

        // A supertype list with nothing in it yet.
        let idx = kt("package a\n\nclass Good {\n    fun done() {}\n}\n\nclass Half : \n");
        assert_eq!(names(&idx, "class"), ["Good", "Half"]);
        assert_eq!(names(&idx, "fun"), ["Good.done"]);
        assert_eq!(sym(&idx, "Half").supers, Vec::<String>::new());

        // A type being typed in the middle of a class.
        let idx = kt("class Good {\n    val done = 1\n    val half: Li\n}\nclass After\n");
        assert_eq!(names(&idx, "class"), ["Good", "After"]);
        assert_eq!(names(&idx, "property"), ["Good.done", "Good.half"]);
        assert_eq!(spots(&idx, RefKind::Type, "Li"), [(3, 15)]);
    }

    #[test]
    fn half_typed_declarations_have_no_empty_names() {
        let kotlin = [
            "class ",
            "interface ",
            "object ",
            "fun ",
            "val ",
            "typealias ",
            "class \nfun \nval \nobject \ninterface \n",
            "class A {\n    fun \n}\n",
            "class A {\n    val \n}\n",
            "fun (",
            "class : Base",
            "enum class E { , }",
            "import ",
            "import a.",
            "package a.\nclass B",
            "class A(val ",
            "class A(val : Int)",
            "class ``",
            "@",
            "@file:",
        ];
        for src in kotlin {
            let idx = kt(src);
            assert!(idx.symbols.iter().all(|s| !s.name.is_empty()), "{src:?}: {:?}", idx.symbols);
            assert!(idx.refs.iter().all(|r| !r.name.is_empty()), "{src:?}: {:?}", idx.refs);
            assert_inside(src.as_bytes(), &idx, src);
        }
        let java_sources = [
            "class ",
            "interface ",
            "enum ",
            "record ",
            "@interface ",
            "class \ninterface \nenum \nvoid \n",
            "class A { void ",
            "class A { int ",
            "class A { void (); }",
            "class A extends ",
            "class A implements { }",
            "import ",
            "import a.;",
            "package ;",
            "enum E { , ; }",
            "class A { Object o = new () {}; }",
            "@",
        ];
        for src in java_sources {
            let idx = java(src);
            assert!(idx.symbols.iter().all(|s| !s.name.is_empty()), "{src:?}: {:?}", idx.symbols);
            assert!(idx.refs.iter().all(|r| !r.name.is_empty()), "{src:?}: {:?}", idx.refs);
            assert_inside(src.as_bytes(), &idx, src);
        }
    }

    #[test]
    fn java_half_typed_files_keep_what_came_before() {
        let idx = java("package a;\nclass Good { int x; }\nclass Half extends \n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Good"), (2, 7));
        assert_eq!(at(&idx, "x"), (2, 18));

        // A broken statement inside a method does not lose the members after it.
        let idx = java("package a;\nclass Good { int x; void m() { foo(; } int y; }\nclass Next {}\n");
        assert_eq!(names(&idx, "class"), ["Good", "Next"]);
        assert_eq!(names(&idx, "property"), ["Good.x", "Good.y"]);
        assert_eq!(names(&idx, "fun"), ["Good.m"]);

        // Cut off in the middle of a parameter list: the finished method is still found.
        let idx = java("package a;\n\npublic class Good {\n    void done() {}\n    void half(\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "done"), (4, 10));
    }

    #[test]
    fn kotlin_non_ascii_identifiers_strings_and_comments() {
        let src = "package señal.größe\n\nclass Señor(val größe: Int) : Größe {\n    val straße = \"日本語 class Fake\"\n    \
                   fun grüßen(é: Ñandú) = Ünïcode.π(é) /* ñ 日本 */ + Ωmega()\n}\n";
        let idx = kt(src);
        assert_eq!(idx.package, "señal.größe");
        assert_eq!(names(&idx, "class"), ["Señor"]);
        assert_eq!(names(&idx, "property"), ["Señor.größe", "Señor.straße"]);
        assert_eq!(names(&idx, "fun"), ["Señor.grüßen"]);
        assert_eq!(sym(&idx, "Señor").supers, ["Größe"]);
        assert_eq!(sym(&idx, "straße").signature, "val straße = \"日本語 class Fake\"");
        // Columns count bytes, so each `ñ` or `ö` before a name moves it by two.
        assert_eq!(at(&idx, "Señor"), (3, 7));
        assert_eq!(at(&idx, "größe"), (3, 18));
        assert_eq!(spots(&idx, RefKind::Type, "Int"), [(3, 27)]);
        assert_eq!(spots(&idx, RefKind::Type, "Größe"), [(3, 34)]);
        assert_eq!(spots(&idx, RefKind::Type, "Ñandú"), [(5, 22)]);
        assert_eq!(spots(&idx, RefKind::Name, "Ünïcode"), [(5, 33)]);
        assert_eq!(spots(&idx, RefKind::Call, "π"), [(5, 43)]);
        // Upper case is not only A to Z. The comment before it holds 11 bytes.
        assert_eq!(spots(&idx, RefKind::Call, "Ωmega"), [(5, 68)]);
        assert!(!has_ref(&idx, "Fake") && !has_ref(&idx, "日本語"));
        assert_inside(src.as_bytes(), &idx, "non-ascii kotlin");
    }

    #[test]
    fn kotlin_strings_with_emoji_and_code_after_them() {
        let src = "val s = \"日本語\"; class C\n/* 日本語 */ class D // é\nval t = \"😀\" + E.f(\"é\") + F()\n";
        let idx = kt(src);
        assert_eq!(names(&idx, "class"), ["C", "D"]);
        assert_eq!(names(&idx, "property"), ["s", "t"]);
        assert_eq!(at(&idx, "C"), (1, 28));
        assert_eq!(at(&idx, "D"), (2, 23));
        assert_eq!(spots(&idx, RefKind::Name, "E"), [(3, 18)]);
        assert_eq!(spots(&idx, RefKind::Call, "F"), [(3, 30)]);
        assert_inside(src.as_bytes(), &idx, "emoji kotlin");
    }

    #[test]
    fn java_non_ascii_identifiers_strings_and_comments() {
        let src = "package a;\nclass Señor extends Größe {\n    String 名前 = \"日本語 class Fake\";\n    \
                   void grüßen(Ñandú é) { Ünïcode.π(é); /* ñ */ new Ωmega(); }\n}\n";
        let idx = java(src);
        assert_eq!(names(&idx, "class"), ["Señor"]);
        assert_eq!(names(&idx, "property"), ["Señor.名前"]);
        assert_eq!(names(&idx, "fun"), ["Señor.grüßen"]);
        assert_eq!(sym(&idx, "Señor").supers, ["Größe"]);
        assert_eq!(at(&idx, "名前"), (3, 12));
        assert_eq!(at(&idx, "grüßen"), (4, 10));
        assert_eq!(spots(&idx, RefKind::Type, "Größe"), [(2, 22)]);
        assert_eq!(spots(&idx, RefKind::Type, "Ñandú"), [(4, 19)]);
        assert_eq!(spots(&idx, RefKind::Name, "Ünïcode"), [(4, 33)]);
        assert_eq!(spots(&idx, RefKind::Call, "π"), [(4, 43)]);
        assert_eq!(spots(&idx, RefKind::Type, "Ωmega"), [(4, 64)]);
        assert!(!has_ref(&idx, "Fake"));
        assert_inside(src.as_bytes(), &idx, "non-ascii java");
    }

    #[test]
    fn kotlin_identifier_the_grammar_cannot_read_does_not_panic() {
        // The Kotlin grammar does not take CJK letters in identifiers. What
        // comes before such a name is still found.
        let src = "class A {\n    val 名前 = 1\n}\nclass B\n";
        let idx = kt(src);
        assert_eq!(at(&idx, "A"), (1, 7));
        assert!(idx.symbols.iter().all(|s| !s.name.is_empty()));
        assert_inside(src.as_bytes(), &idx, "cjk kotlin");
    }

    #[test]
    fn sources_that_are_not_utf8_do_not_panic() {
        // Latin-1 bytes in a comment, a string and a name.
        let src = b"// caf\xe9\nclass Good\nval s = \"\xff\xfe\"\nclass Caf\xe9\nclass After\n";
        let idx = Parsers::new().extract(Lang::Kotlin, src);
        assert_eq!(at(&idx, "Good"), (2, 7));
        assert_eq!(at(&idx, "s"), (3, 5));
        assert_inside(src, &idx, "latin-1 kotlin");

        let src = b"// caf\xe9\nclass Good { String s = \"\xff\xfe\"; int after; }\n";
        let idx = Parsers::new().extract(Lang::Java, src);
        assert_eq!(names(&idx, "class"), ["Good"]);
        assert_eq!(names(&idx, "property"), ["Good.s", "Good.after"]);
        assert_inside(src, &idx, "latin-1 java");

        // Nothing but bytes that are never valid, and UTF-16 with a mark.
        for lang in [Lang::Kotlin, Lang::Java] {
            let idx = Parsers::new().extract(lang, &[0xff; 64]);
            assert_inside(&[0xff; 64], &idx, "0xff");
            let utf16: Vec<u8> = "\u{feff}class A".encode_utf16().flat_map(u16::to_le_bytes).collect();
            let idx = Parsers::new().extract(lang, &utf16);
            assert_inside(&utf16, &idx, "utf-16");
        }
    }

    #[test]
    fn byte_order_mark_is_skipped() {
        let idx = kt("\u{feff}package a\n\nclass Bom\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Bom"), (3, 7));
        let idx = java("\u{feff}package a;\n\nclass Bom {}\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Bom"), (3, 7));
    }

    #[test]
    fn crlf_line_endings_give_the_same_result_as_lf() {
        for (lang, lf) in
            [(Lang::Kotlin, KOTLIN), (Lang::Java, JAVA), (Lang::Kotlin, KOTLIN_KINDS), (Lang::Java, JAVA_KINDS)]
        {
            let crlf = lf.replace('\n', "\r\n");
            let a = Parsers::new().extract(lang, lf.as_bytes());
            let b = Parsers::new().extract(lang, crlf.as_bytes());
            assert_eq!(a.package, b.package);
            assert!(!b.package.contains('\r'));
            let symbols = |i: &FileIndex| -> Vec<_> {
                i.symbols
                    .iter()
                    .map(|s| {
                        (
                            s.name.clone(),
                            s.kind,
                            s.line,
                            s.col,
                            s.container.clone(),
                            s.signature.clone(),
                            s.supers.clone(),
                        )
                    })
                    .collect()
            };
            assert_eq!(symbols(&a), symbols(&b));
            let refs =
                |i: &FileIndex| -> Vec<_> { i.refs.iter().map(|r| (r.name.clone(), r.kind, r.line, r.col)).collect() };
            assert_eq!(refs(&a), refs(&b));
            assert!(b.symbols.iter().all(|s| !s.signature.contains('\r') && !s.name.contains('\r')));
            assert_inside(crlf.as_bytes(), &b, "crlf");
        }
    }

    #[test]
    fn crlf_positions() {
        let idx = kt("package a\r\n\r\nimport b.C\r\n\r\nclass Crlf : C {\r\n    fun go(x: C) {\r\n        x.run()\r\n    }\r\n}\r\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Crlf"), (5, 7));
        assert_eq!(at(&idx, "go"), (6, 9));
        assert_eq!(sym(&idx, "Crlf").signature, "class Crlf : C {");
        assert_eq!(spots(&idx, RefKind::Import, "C"), [(3, 8)]);
        assert_eq!(spots(&idx, RefKind::Type, "C"), [(5, 14), (6, 15)]);
        assert_eq!(spots(&idx, RefKind::Call, "run"), [(7, 11)]);

        let idx =
            java("package a;\r\n\r\npublic class Crlf extends C {\r\n    int f;\r\n    void go() { run(); }\r\n}\r\n");
        assert_eq!(idx.package, "a");
        assert_eq!(at(&idx, "Crlf"), (3, 14));
        assert_eq!(at(&idx, "f"), (4, 9));
        assert_eq!(at(&idx, "go"), (5, 10));
        assert_eq!(spots(&idx, RefKind::Call, "run"), [(5, 17)]);
    }

    #[test]
    fn very_long_lines_keep_exact_columns_and_short_signatures() {
        // A declaration far along a line.
        let filler = "x".repeat(70_000);
        let src = format!("/* {filler} */ class Far(val p: Int)\nclass Next\n");
        let idx = kt(&src);
        let col = (filler.len() + 7 + "class ".len() + 1) as u32;
        assert_eq!(at(&idx, "Far"), (1, col));
        assert_eq!(at(&idx, "p"), (1, col + 8));
        assert_eq!(at(&idx, "Next"), (2, 7));
        assert_eq!(sym(&idx, "Far").signature.len(), 200);
        assert!(sym(&idx, "Far").signature.starts_with("/* xxxx"));

        // The cut never lands inside a character.
        let filler = "é".repeat(300);
        let src = format!("/* {filler} */ class Wide\n");
        let idx = kt(&src);
        let signature = &sym(&idx, "Wide").signature;
        assert_eq!(signature.len(), 199);
        assert!(signature.ends_with('é'));

        // One long string, and a long line of Java.
        let src = format!("val s = \"{}\"\nclass After\n", "word ".repeat(40_000));
        let idx = kt(&src);
        assert_eq!(all_names(&idx), ["s", "After"]);
        assert_eq!(sym(&idx, "s").signature.len(), 200);
        let fields: String = (0..5_000).map(|i| format!("int f{i}; ")).collect();
        let src = format!("class Long {{ {fields}}}\n");
        let idx = java(&src);
        assert_eq!(idx.symbols.len(), 5_001);
        assert_inside(src.as_bytes(), &idx, "long java line");
        assert_eq!(at(&idx, "f4999"), (1, (src.len() - "f4999; }\n".len() + 1) as u32));
    }

    #[test]
    fn deeply_nested_expressions_do_not_overflow_the_stack() {
        // A call chain, nested parentheses and nested lambdas, each far
        // deeper than any recursion over the tree could take.
        let chain = format!("val x = a{}\nclass After\n", ".b()".repeat(5_000));
        let idx = kt(&chain);
        assert_eq!(all_names(&idx), ["x", "After"]);
        assert_eq!(spots(&idx, RefKind::Call, "b").len(), 5_000);

        let parens = format!("val x = {}1{}\nclass After\n", "(".repeat(2_000), ")".repeat(2_000));
        let idx = kt(&parens);
        assert_eq!(all_names(&idx), ["x", "After"]);

        let lambdas = format!("fun f() {{ {}Deep(){} }}\n", "run { ".repeat(500), " }".repeat(500));
        let idx = kt(&lambdas);
        assert_eq!(all_names(&idx), ["f"]);
        assert_eq!(spots(&idx, RefKind::Call, "Deep").len(), 1);

        let chain = format!("class A {{ Object x = a{}; int after; }}\n", ".b()".repeat(5_000));
        let idx = java(&chain);
        assert_eq!(all_names(&idx), ["A", "x", "after"]);
        assert_eq!(spots(&idx, RefKind::Call, "b").len(), 5_000);

        let nested: String = (0..300).map(|i| format!("class C{i} {{ ")).collect();
        let src = format!("{nested}{}", "}".repeat(300));
        let idx = java(&src);
        assert_eq!(idx.symbols.len(), 300);
        assert_eq!(sym(&idx, "C299").container.split('.').count(), 299);
    }

    const JAVA_KINDS: &str = r#"package a.b;

import static a.b.Util.helper;
import a.b.c.*;
import a.b.Thing;

@Marker("x")
public final class B<T extends Comparable<T>> extends a.b.Base<T> implements Shape, java.io.Closeable {
    int a, b = 2;
    static final String NAME = "class Fake";

    static {
        int local = 1;
    }

    B() {
        this(1);
    }

    @Override
    public <U> U m(List<? extends U> in) throws IOException {
        class Local {}
        int count = 0;
        return Util.helper(Thing::new, B.class, new Thing());
    }

    record Point(int x, int y) implements Shape {
        Point {
        }
        static int z;
    }

    @interface Ann {
        String value() default "";
        int K = 1;
    }

    enum E implements Shape {
        A,
        B(1) {
            void f() {}
        };

        E() {}
        E(int i) {}
        void f() {}
    }

    interface I extends Shape, Other<String> {
        int C = 1;
        default void d() {}
    }

    static class Nested {
        class Inner {}
    }

    Runnable r = () -> {
        int q = 1;
    };
    Object o = new Shape() {
        int inner;
    };
}
"#;

    #[test]
    fn java_every_kind_of_declaration() {
        let idx = java(JAVA_KINDS);
        assert_eq!(idx.package, "a.b");
        assert_eq!(names(&idx, "class"), ["B", "B.Nested", "B.Nested.Inner"]);
        assert_eq!(names(&idx, "record"), ["B.Point"]);
        assert_eq!(names(&idx, "annotation"), ["B.Ann"]);
        assert_eq!(names(&idx, "enum"), ["B.E"]);
        assert_eq!(names(&idx, "enum entry"), ["B.E.A", "B.E.B"]);
        assert_eq!(names(&idx, "interface"), ["B.I"]);
        // Constructors are not declarations of their own, and neither are the
        // method inside an enum constant's body or an annotation's elements.
        assert_eq!(names(&idx, "fun"), ["B.m", "B.E.f", "B.I.d"]);
        // Record components are parameters, not fields.
        assert_eq!(names(&idx, "property"), ["B.a", "B.b", "B.NAME", "B.Point.z", "B.Ann.K", "B.I.C", "B.r", "B.o"]);
        assert_eq!(names(&idx, "object"), [format!("B.{ANONYMOUS}")]);
        assert_eq!(idx.symbols.len(), 21);
        // Nothing declared inside a method, an initialiser, a lambda or an
        // anonymous class.
        for local in ["Local", "local", "count", "q", "inner"] {
            assert!(!all_names(&idx).contains(&local.to_string()), "{local}");
        }
    }

    #[test]
    fn java_supertypes() {
        let idx = java(JAVA_KINDS);
        assert_eq!(sym(&idx, "B").supers, ["Base", "Shape", "Closeable"]);
        assert_eq!(sym(&idx, "Point").supers, ["Shape"]);
        assert_eq!(sym(&idx, "E").supers, ["Shape"]);
        assert_eq!(sym(&idx, "I").supers, ["Shape", "Other"]);
        assert_eq!(sym(&idx, "Nested").supers, Vec::<String>::new());
        let anonymous = sym(&idx, ANONYMOUS);
        assert_eq!(anonymous.supers, ["Shape"]);
        assert_eq!((anonymous.line, anonymous.col), (61, 16));

        let idx = java(
            "class A extends Outer.Inner<String> implements @NonNull Marked, Generic<List<X>> {\n    \
             void m() { Object o = new a.b.Qualified<X>() {}; Runnable r = new Runnable() { public void run() {} }; }\n}\n",
        );
        assert_eq!(sym(&idx, "A").supers, ["Inner", "Marked", "Generic"]);
        let anonymous: Vec<_> = idx.symbols.iter().filter(|s| s.name == ANONYMOUS).map(|s| s.supers.clone()).collect();
        assert_eq!(anonymous, [["Qualified"], ["Runnable"]]);
        // `new` without a body is only a usage.
        let idx = java("class A { Object o = new Plain(); }");
        assert!(!all_names(&idx).contains(&ANONYMOUS.to_string()));
        assert_eq!(spots(&idx, RefKind::Type, "Plain"), [(1, 26)]);
    }

    #[test]
    fn java_references() {
        let idx = java(JAVA_KINDS);
        assert_eq!(refs(&idx, RefKind::Import), ["helper", "Thing"]);
        // An import is placed at the start of its path.
        assert_eq!(spots(&idx, RefKind::Import, "helper"), [(3, 15)]);
        assert_eq!(spots(&idx, RefKind::Import, "Thing"), [(5, 8)]);
        // Annotations are usages of the annotation type.
        assert_eq!(spots(&idx, RefKind::Type, "Marker"), [(7, 2)]);
        assert_eq!(spots(&idx, RefKind::Type, "Override"), [(20, 6)]);
        assert_eq!(spots(&idx, RefKind::Name, "Util"), [(24, 16)]);
        assert_eq!(spots(&idx, RefKind::Call, "helper"), [(24, 21)]);
        // `Thing::new` names the type, `new Thing()` uses it as one.
        assert_eq!(spots(&idx, RefKind::Name, "Thing"), [(24, 28)]);
        assert_eq!(spots(&idx, RefKind::Type, "Thing"), [(24, 53)]);
        assert_eq!(spots(&idx, RefKind::Type, "B"), [(24, 40)]);
        assert_eq!(spots(&idx, RefKind::Type, "IOException"), [(21, 49)]);
        assert_eq!(spots(&idx, RefKind::Type, "List"), [(21, 20)]);
        assert_eq!(spots(&idx, RefKind::Type, "Comparable"), [(8, 32)]);
        assert_eq!(spots(&idx, RefKind::Type, "Base"), [(8, 59)]);
        assert_eq!(spots(&idx, RefKind::Type, "Closeable"), [(8, 93)]);
        assert_eq!(spots(&idx, RefKind::Type, "Shape").len(), 5);
        // Text in strings is not code, and declared names are not usages.
        for word in ["Fake", "NAME", "Point", "Nested", "local", "count"] {
            assert!(!has_ref(&idx, word), "{word}");
        }
        // Without resolution, every part of a qualified type is reported as a
        // type, package parts included.
        assert_eq!(spots(&idx, RefKind::Type, "java"), [(8, 85)]);
    }

    #[test]
    fn java_positions_are_one_based_lines_and_byte_columns() {
        let src = "package p;\n\npublic class Top extends Base implements Api {\n    private final Dep dep = new Dep();\n\n    \
                   public Res go(Other x) {\n        return Helper.call(x);\n    }\n}\n";
        let idx = java(src);
        assert_eq!(at(&idx, "Top"), (3, 14));
        assert_eq!(at(&idx, "dep"), (4, 23));
        assert_eq!(at(&idx, "go"), (6, 16));
        assert_eq!(sym(&idx, "go").signature, "public Res go(Other x) {");
        assert_eq!(sym(&idx, "go").container, "Top");
        assert_eq!(spots(&idx, RefKind::Type, "Base"), [(3, 26)]);
        assert_eq!(spots(&idx, RefKind::Type, "Api"), [(3, 42)]);
        assert_eq!(spots(&idx, RefKind::Type, "Dep"), [(4, 19), (4, 33)]);
        assert_eq!(spots(&idx, RefKind::Type, "Res"), [(6, 12)]);
        assert_eq!(spots(&idx, RefKind::Type, "Other"), [(6, 19)]);
        assert_eq!(spots(&idx, RefKind::Name, "Helper"), [(7, 16)]);
        assert_eq!(spots(&idx, RefKind::Call, "call"), [(7, 23)]);
    }

    #[test]
    fn java_methods_fields_and_calls() {
        let src = r#"class A {
    static int COUNT, total;
    private final List<String> names = new ArrayList<>();
    String[] array;

    static <T> T first(List<T> all) { return all.get(0); }
    abstract void none();
    void use() {
        first(names).trim();
        this.none();
        A.first(null);
        System.out.println(COUNT);
        Runnable r = this::use;
        String s = (String) array[0];
        if (s instanceof CharSequence) {}
    }
}
"#;
        let idx = java(src);
        assert_eq!(names(&idx, "property"), ["A.COUNT", "A.total", "A.names", "A.array"]);
        assert_eq!(names(&idx, "fun"), ["A.first", "A.none", "A.use"]);
        assert_eq!((at(&idx, "COUNT"), at(&idx, "total")), ((2, 16), (2, 23)));
        assert_eq!(at(&idx, "first"), (6, 18));
        let calls: Vec<_> = idx.refs.iter().filter(|r| r.kind == RefKind::Call).map(|r| r.name.as_str()).collect();
        assert_eq!(calls, ["get", "first", "trim", "none", "first", "println"]);
        assert_eq!(spots(&idx, RefKind::Name, "A"), [(11, 9)]);
        assert_eq!(spots(&idx, RefKind::Name, "System"), [(12, 9)]);
        assert_eq!(spots(&idx, RefKind::Name, "COUNT"), [(12, 28)]);
        assert_eq!(spots(&idx, RefKind::Type, "ArrayList"), [(3, 44)]);
        assert_eq!(spots(&idx, RefKind::Type, "CharSequence"), [(15, 26)]);
        assert_eq!(spots(&idx, RefKind::Type, "String").len(), 4);
    }

    #[test]
    fn java_annotation_uses() {
        let src = r#"@Entity(name = "t")
@SuppressWarnings({"a", "b"})
class A {
    @Inject @Named("x") Dep dep;
    @Override public String toString() { return ""; }
    void m(@NonNull String s, @Size(max = 3) int[] xs) {}
}
"#;
        let idx = java(src);
        assert_eq!(spots(&idx, RefKind::Type, "Entity"), [(1, 2)]);
        assert_eq!(spots(&idx, RefKind::Type, "SuppressWarnings"), [(2, 2)]);
        assert_eq!(spots(&idx, RefKind::Type, "Inject"), [(4, 6)]);
        assert_eq!(spots(&idx, RefKind::Type, "Named"), [(4, 14)]);
        assert_eq!(spots(&idx, RefKind::Type, "Override"), [(5, 6)]);
        assert_eq!(spots(&idx, RefKind::Type, "NonNull"), [(6, 13)]);
        assert_eq!(spots(&idx, RefKind::Type, "Size"), [(6, 32)]);
        // The names of an annotation's arguments are not usages.
        assert!(!has_ref(&idx, "name") && !has_ref(&idx, "max"));
        assert_eq!(all_names(&idx), ["A", "dep", "toString", "m"]);
    }

    #[test]
    fn dump_tree_lists_nodes_with_positions() {
        let out = dump_tree(Lang::Kotlin, b"class A\n");
        assert!(out.starts_with("source_file [1:1]\n"), "{out}");
        assert!(out.contains("    name: identifier [1:7]  \"A\"\n"), "{out}");
        let out = dump_tree(Lang::Java, b"class A {}\n");
        assert!(out.contains("name: identifier [1:7]  \"A\""), "{out}");
        // Nothing to show is not an error, and neither are bad bytes.
        assert_eq!(dump_tree(Lang::Kotlin, b"").lines().count(), 1);
        assert!(dump_tree(Lang::Java, &[0xff, 0xfe, b'\n', 0x80]).contains("program"));
    }

    /// Asserts that every position `idx` reports lies inside `src`, and, for
    /// text that is valid UTF-8, that the name reported is what is written
    /// there.
    fn assert_inside(src: &[u8], idx: &FileIndex, what: &str) {
        let lines: Vec<&[u8]> = src.split(|&b| b == b'\n').collect();
        let text_at = |line: u32, col: u32, name: &str| -> &[u8] {
            assert!(line >= 1 && col >= 1, "{what}: {name:?} at {line}:{col}");
            let l = lines.get(line as usize - 1).unwrap_or_else(|| {
                panic!("{what}: {name:?} is on line {line} of {}", lines.len());
            });
            assert!(col as usize - 1 <= l.len(), "{what}: {name:?} is at column {col} of a line of {} bytes", l.len());
            &l[col as usize - 1..]
        };
        let valid = std::str::from_utf8(src).is_ok();
        for s in &idx.symbols {
            let rest = text_at(s.line, s.col, &s.name);
            assert!(s.signature.len() <= 200 && !s.signature.contains('\n'), "{what}: signature of {:?}", s.name);
            assert_eq!(s.signature.trim(), s.signature, "{what}: signature of {:?}", s.name);
            if !valid {
                continue;
            }
            assert!(!s.name.is_empty(), "{what}: a symbol without a name at {}:{}", s.line, s.col);
            // An unnamed companion and an anonymous object have no name in the source.
            let unnamed = s.name == ANONYMOUS || (s.kind == "companion object" && s.name == "Companion");
            if !unnamed {
                let rest = rest.strip_prefix(b"`").unwrap_or(rest);
                assert!(
                    rest.starts_with(s.name.as_bytes()),
                    "{what}: {} {:?} is not at {}:{}",
                    s.kind,
                    s.name,
                    s.line,
                    s.col
                );
            }
        }
        for r in &idx.refs {
            let rest = text_at(r.line, r.col, &r.name);
            if !valid {
                continue;
            }
            assert!(!r.name.is_empty(), "{what}: a reference without a name at {}:{}", r.line, r.col);
            if r.kind == RefKind::Import {
                // Placed at the start of the imported path, which ends with
                // the name and, in a damaged file, can run over several lines.
                let from = rest.as_ptr() as usize - src.as_ptr() as usize;
                let rest = String::from_utf8_lossy(&src[from..]);
                assert!(rest.contains(&r.name), "{what}: import {:?} is not at {}:{}", r.name, r.line, r.col);
            } else {
                let rest = rest.strip_prefix(b"`").unwrap_or(rest);
                assert!(rest.starts_with(r.name.as_bytes()), "{what}: {:?} is not at {}:{}", r.name, r.line, r.col);
            }
        }
    }

    #[test]
    fn positions_of_the_samples_match_the_source() {
        assert_inside(KOTLIN.as_bytes(), &kt(KOTLIN), "KOTLIN");
        assert_inside(KOTLIN_KINDS.as_bytes(), &kt(KOTLIN_KINDS), "KOTLIN_KINDS");
        assert_inside(JAVA.as_bytes(), &java(JAVA), "JAVA");
        assert_inside(JAVA_KINDS.as_bytes(), &java(JAVA_KINDS), "JAVA_KINDS");
    }

    use crate::fuzz::Rng;

    #[rustfmt::skip]
    const KOTLIN_PIECES: &[&str] = &[
        "class ", "interface ", "object ", "companion object ", "enum class ", "sealed ", "data ", "inner ", "fun ",
        "val ", "var ", "typealias ", "import ", "package ", "constructor", "init ", "override ", "private ", "by ",
        "where ", "return ", "if ", "else ", "when ", "is ", "as ", "in ", "this", "super", "null", "A", "Foo", "bar",
        "x", "T", "`odd name`", "é", "Ω", "名", "\u{1F600}", "1", "0x1F", "1.5f", "\"", "\"str\"", "\"$x ${", "'c'",
        "\"\"\"", "(", ")", "{", "}", "[", "]", "<", ">", ":", "::", ".", "?.", "?", "!!", ",", ";", "=", "==", "->",
        "+", "-", "*", "/", "@", "@file:", "#", "$", "\\", "//", "/*", "*/", " ", "  ", "\n", "\r\n", "\t", "\0",
        "\u{feff}",
    ];

    #[rustfmt::skip]
    const JAVA_PIECES: &[&str] = &[
        "class ", "interface ", "enum ", "record ", "@interface ", "extends ", "implements ", "import ", "static ",
        "package ", "public ", "private ", "final ", "abstract ", "void ", "int ", "new ", "return ", "throws ",
        "this", "super", "null", "default ", "instanceof ", "A", "Foo", "bar", "x", "T", "é", "Ω", "名", "\u{1F600}",
        "1", "0x1F", "1.5f", "\"", "\"str\"", "'c'", "\"\"\"", "(", ")", "{", "}", "[", "]", "<", ">", "?", ":", "::",
        ".", "...", ",", ";", "=", "==", "->", "+", "-", "*", "/", "@", "#", "\\", "//", "/*", "*/", " ", "  ", "\n",
        "\r\n", "\t", "\0", "\u{feff}",
    ];

    #[test]
    fn fuzz_kotlin_token_soup_never_panics_and_positions_stay_inside() {
        let mut parsers = Parsers::new();
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..300 {
                let src = rng.text(KOTLIN_PIECES, 80);
                let idx = parsers.extract(Lang::Kotlin, src.as_bytes());
                assert_inside(src.as_bytes(), &idx, &format!("seed {seed} round {round}: {src:?}"));
            }
        }
    }

    #[test]
    fn fuzz_java_token_soup_never_panics_and_positions_stay_inside() {
        let mut parsers = Parsers::new();
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..300 {
                let src = rng.text(JAVA_PIECES, 80);
                let idx = parsers.extract(Lang::Java, src.as_bytes());
                assert_inside(src.as_bytes(), &idx, &format!("seed {seed} round {round}: {src:?}"));
            }
        }
    }

    #[test]
    fn fuzz_damaged_kotlin_never_panics_and_positions_stay_inside() {
        let mut parsers = Parsers::new();
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..150 {
                let sample = *rng.pick(&[KOTLIN, KOTLIN_KINDS]);
                let mut src = rng.damage(sample);
                // Sometimes damaged again, and sometimes with Windows line ends.
                if rng.one_in(3) {
                    src = rng.damage(&src);
                }
                if rng.one_in(4) {
                    src = src.replace('\n', "\r\n");
                }
                let idx = parsers.extract(Lang::Kotlin, src.as_bytes());
                assert_inside(src.as_bytes(), &idx, &format!("seed {seed} round {round}: {src:?}"));
            }
        }
    }

    #[test]
    fn fuzz_damaged_java_never_panics_and_positions_stay_inside() {
        let mut parsers = Parsers::new();
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..150 {
                let sample = *rng.pick(&[JAVA, JAVA_KINDS]);
                let mut src = rng.damage(sample);
                if rng.one_in(3) {
                    src = rng.damage(&src);
                }
                if rng.one_in(4) {
                    src = src.replace('\n', "\r\n");
                }
                let idx = parsers.extract(Lang::Java, src.as_bytes());
                assert_inside(src.as_bytes(), &idx, &format!("seed {seed} round {round}: {src:?}"));
            }
        }
    }

    #[test]
    fn fuzz_random_bytes_never_panic_and_positions_stay_inside() {
        let mut parsers = Parsers::new();
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..300 {
                // Arbitrary bytes, or a sample with a few bytes overwritten:
                // mostly not valid UTF-8.
                let src = if rng.one_in(2) {
                    rng.bytes(200)
                } else {
                    let mut bytes = rng.pick(&[KOTLIN, JAVA]).as_bytes().to_vec();
                    for _ in 0..1 + rng.below(5) {
                        let at = rng.below(bytes.len());
                        bytes[at] = rng.next() as u8;
                    }
                    bytes
                };
                for lang in [Lang::Kotlin, Lang::Java] {
                    let idx = parsers.extract(lang, &src);
                    assert_inside(&src, &idx, &format!("seed {seed} round {round} {lang:?}: {src:?}"));
                }
            }
        }
    }

    #[test]
    fn fuzz_extraction_is_the_same_every_time() {
        let mut parsers = Parsers::new();
        let mut rng = Rng::new(7);
        for round in 0..100 {
            let sample = *rng.pick(&[KOTLIN, KOTLIN_KINDS]);
            let src = rng.damage(sample);
            let show = |i: &FileIndex| format!("{:?} {:?} {:?}", i.package, i.symbols, i.refs);
            let first = show(&parsers.extract(Lang::Kotlin, src.as_bytes()));
            // A fresh parser and one that has seen other files agree.
            let again = show(&parsers.extract(Lang::Kotlin, src.as_bytes()));
            let fresh = show(&Parsers::new().extract(Lang::Kotlin, src.as_bytes()));
            assert_eq!(first, again, "seed 7 round {round}: {src:?}");
            assert_eq!(first, fresh, "seed 7 round {round}: {src:?}");
        }
    }

    #[test]
    #[ignore]
    fn explore_tmp() {
        for f in std::env::var("LD_EXPLORE").unwrap().split(',') {
            let src = std::fs::read(f).unwrap();
            let idx = Parsers::new().extract(Lang::from_path(std::path::Path::new(f)).unwrap(), &src);
            println!("package {:?}", idx.package);
            for s in &idx.symbols {
                println!(
                    "S {}:{} {} [{}] {:?} supers={:?} sig={:?}",
                    s.line, s.col, s.kind, s.container, s.name, s.supers, s.signature
                );
            }
            for r in &idx.refs {
                println!("R {}:{} {} {:?}", r.line, r.col, r.kind.label(), r.name);
            }
        }
    }
}
