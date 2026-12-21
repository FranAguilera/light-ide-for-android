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
    /// A property, a field or a function that is not called: `x.foo`, `foo`,
    /// `x::foo`, `"$foo"`. Names local to a function are left out.
    Read = 4,
    /// The name of an argument: `Foo(bar = 1)`, `copy(bar = 1)`.
    Argument = 5,
}

impl RefKind {
    pub fn label(self) -> &'static str {
        match self {
            RefKind::Type => "type",
            RefKind::Call => "call",
            RefKind::Name => "name",
            RefKind::Import => "import",
            RefKind::Read => "read",
            RefKind::Argument => "argument",
        }
    }
    pub fn from_i64(v: i64) -> RefKind {
        match v {
            0 => RefKind::Type,
            1 => RefKind::Call,
            3 => RefKind::Import,
            4 => RefKind::Read,
            5 => RefKind::Argument,
            _ => RefKind::Name,
        }
    }
    pub fn parse(s: &str) -> Option<RefKind> {
        match s {
            "type" => Some(RefKind::Type),
            "call" => Some(RefKind::Call),
            "name" => Some(RefKind::Name),
            "import" => Some(RefKind::Import),
            "read" => Some(RefKind::Read),
            "argument" => Some(RefKind::Argument),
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
    /// initialisers, lambdas, blocks.
    Local,
    /// The same, for a function: a class's constructor parameters are not
    /// known inside it.
    Function,
}

struct Open<'a> {
    node: usize,
    scope: Scope,
    /// Names declared here that mean nothing outside: parameters, variables,
    /// and a class's constructor parameters that are not properties.
    names: Vec<&'a str>,
    /// Those of a `val` being read, known only after its initialiser.
    after: Vec<&'a str>,
}

struct Ctx<'a> {
    src: &'a [u8],
    out: FileIndex,
    scopes: Vec<Open<'a>>,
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
        if !matches!(scope, Scope::Type(_)) {
            self.fn_depth += 1;
        }
        self.scopes.push(Open { node: node.id(), scope, names: Vec::new(), after: Vec::new() });
    }

    /// A name that is local to the innermost scope.
    fn local(&mut self, node: Node) {
        let name = self.text(node).trim_matches('`');
        if let Some(open) = self.scopes.last_mut() {
            open.names.push(name);
        }
    }

    /// Whether `name` stands for something local where the walk is now.
    fn is_local(&self, name: &str) -> bool {
        // Whether a class's constructor parameters are still in reach.
        let mut in_function = false;
        for open in self.scopes.iter().rev() {
            let is_type = matches!(open.scope, Scope::Type(_));
            if open.names.contains(&name) && !(is_type && in_function) {
                return true;
            }
            in_function |= !matches!(open.scope, Scope::Local);
        }
        false
    }

    fn leave(&mut self, node: Node) {
        if self.scopes.last().is_some_and(|open| open.node == node.id()) {
            let Some(open) = self.scopes.pop() else { return };
            if !matches!(open.scope, Scope::Type(_)) {
                self.fn_depth -= 1;
            }
            if let Some(around) = self.scopes.last_mut() {
                around.names.extend(open.after);
            }
        }
    }

    fn container(&self) -> String {
        let mut out = String::new();
        for open in &self.scopes {
            if let Scope::Type(name) = &open.scope {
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

    /// A name in an expression that is not called. One that is not a member of
    /// something may be local, and then it is no use of anything indexed.
    fn read(&mut self, node: Node, member: bool) {
        let name = self.text(node).trim_matches('`');
        if starts_upper(name) {
            self.reference(node, RefKind::Name);
        } else if member || (name != "it" && !self.is_local(name)) {
            self.reference(node, RefKind::Read);
        }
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
            c.push(node, Scope::Function);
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
        "anonymous_initializer" | "lambda_literal" | "block" | "for_statement" | "when_expression" | "catch_block" => {
            c.push(node, Scope::Local);
            true
        }
        "secondary_constructor" | "anonymous_function" | "getter" | "setter" => {
            c.push(node, Scope::Function);
            true
        }
        "class_parameter" => {
            if let Some(n) = child_of_kind(node, "identifier") {
                if !has_token(node, &["val", "var"]) {
                    c.local(n);
                } else if c.fn_depth == 0 {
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
        "string_content" => {
            kotlin_template(c, node);
            false
        }
        "line_comment" | "block_comment" => false,
        _ => true,
    }
}

/// The names in `"$name"`, which the grammar takes for text.
fn kotlin_template(c: &mut Ctx, node: Node) {
    let src = c.src;
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    for i in (node.start_byte()..node.end_byte()).filter(|&i| src[i] == b'$') {
        let slashes = src[..i].iter().rev().take_while(|b| **b == b'\\').count();
        let end = (i + 1..src.len()).find(|&j| !is_word(src[j])).unwrap_or(src.len());
        if slashes % 2 == 1 || end == i + 1 || src[i + 1].is_ascii_digit() {
            continue;
        }
        let Ok(name) = std::str::from_utf8(&src[i + 1..end]) else { continue };
        if name == "it" || name == "this" || c.is_local(name) {
            continue;
        }
        let line = src[node.start_byte()..i].iter().filter(|b| **b == b'\n').count() + node.start_position().row;
        let from = src[..i].iter().rposition(|b| *b == b'\n').map_or(0, |p| p + 1);
        let name = name.to_string();
        c.out.refs.push(Ref { name, kind: RefKind::Read, line: line as u32 + 1, col: (i + 1 - from) as u32 + 1 });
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
        // `(title: String) -> Unit` names nothing.
        "parameter" => {
            if c.above.iter().rev().nth(1).is_some_and(|n| n.kind() == "function_value_parameters") {
                c.local(node);
            }
        }
        "parameter_with_optional_type" | "catch_block" | "setter" => c.local(node),
        "variable_declaration" => {
            let around = c.above.iter().rev().skip(1).find(|n| n.kind() != "multi_variable_declaration");
            if around.is_none_or(|n| n.kind() != "property_declaration") {
                c.local(node);
            } else if c.fn_depth > 1 {
                // `val name = name`: the second is still the one outside.
                let name = c.text(node).trim_matches('`');
                if let Some(open) = c.scopes.last_mut() {
                    open.after.push(name);
                }
            }
        }
        "value_argument" if first_named(parent) == Some(node) && has_token(parent, &["="]) => {
            c.reference(node, RefKind::Argument);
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
            } else {
                c.read(node, is_member);
            }
        }
        "callable_reference" => c.read(node, true),
        // Text the parser could not place.
        "ERROR" | "source_file" if !starts_upper(text) => {}
        _ => c.read(node, false),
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
        "constructor_declaration"
        | "compact_constructor_declaration"
        | "static_initializer"
        | "lambda_expression"
        | "block"
        | "for_statement"
        | "enhanced_for_statement"
        | "try_with_resources_statement"
        | "catch_clause" => {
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
            // Otherwise a declared name: a field, or one local to a method.
            "variable_declarator" => {
                if c.above.iter().rev().nth(1).is_none_or(|n| n.kind() != "field_declaration") {
                    c.local(node);
                }
            }
            "formal_parameter" | "enhanced_for_statement" | "catch_formal_parameter" | "resource" => c.local(node),
            _ => {}
        }
        return;
    }
    match parent.kind() {
        "scoped_identifier"
        | "package_declaration"
        | "import_declaration"
        | "labeled_statement"
        | "break_statement"
        | "continue_statement"
        | "element_value_pair" => {}
        "ERROR" | "program" if !starts_upper(c.text(node)) => {}
        "inferred_parameters" => c.local(node),
        "lambda_expression" if parent.child_by_field_name("parameters") == Some(node) => c.local(node),
        "field_access" => c.read(node, parent.child_by_field_name("field") == Some(node)),
        "method_reference" => c.read(node, last_named(parent) == Some(node)),
        _ => c.read(node, false),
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
#[path = "./extract_test.rs"]
mod extract_test;
