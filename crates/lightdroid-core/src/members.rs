//! The types of a Kotlin or Java file with their members, as written: what a
//! class has to implement, and may override, is worked out from these. Like
//! the index, this is syntax only: types are the text they are written as.

use crate::extract::{Lang, Parsers};
use std::ops::Range;
use tree_sitter::Node;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Import {
    /// Without the `.*` of one that takes everything.
    pub path: String,
    /// What it is called in this file; empty for `.*`.
    pub name: String,
    pub is_static: bool,
}

#[derive(Debug, Clone)]
pub struct FileTypes {
    pub lang: Lang,
    pub package: String,
    pub imports: Vec<Import>,
    pub types: Vec<TypeDecl>,
    /// The parser found fault with the file somewhere.
    pub faulty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Class,
    Interface,
    Enum,
    Object,
    Annotation,
    Record,
    /// `object : Foo { … }`
    Literal,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    /// Empty for a literal.
    pub name: String,
    /// The types around it, as `Outer.Inner`.
    pub container: String,
    pub kind: TypeKind,
    /// `abstract` or `sealed`: it need not implement everything.
    pub is_abstract: bool,
    pub is_data: bool,
    /// `expect` or `external`: its members are elsewhere.
    pub is_elsewhere: bool,
    /// Inside a function, where only that function sees it.
    pub is_local: bool,
    /// Without the `@` or what is in brackets.
    pub annotations: Vec<String>,
    pub range: Range<usize>,
    /// Its name, or the word `object` of a literal.
    pub name_range: Range<usize>,
    /// With its braces.
    pub body: Option<Range<usize>>,
    /// The names of its type parameters.
    pub generics: Vec<String>,
    pub supers: Vec<Super>,
    pub members: Vec<Member>,
    /// An enum one of whose entries has a body: that can implement things.
    pub entries_have_bodies: bool,
    /// The parser found fault with it, so members may be missing here.
    pub faulty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Super {
    /// As written, without type arguments: `Foo`, `Outer.Foo`, `a.b.Foo`.
    pub path: String,
    pub args: Vec<String>,
    /// `Foo by bar`
    pub delegated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Fun,
    Val,
    Var,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub vararg: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub kind: MemberKind,
    /// Has to be implemented by a class that is not abstract.
    pub is_abstract: bool,
    /// May be overridden.
    pub is_open: bool,
    pub is_private: bool,
    pub is_static: bool,
    pub is_protected: bool,
    pub is_suspend: bool,
    pub annotations: Vec<String>,
    /// `List<T>` of `fun List<T>.first()`.
    pub receiver: Option<String>,
    /// `<T : Any>`, or empty.
    pub generics: String,
    /// `where T : Any`, or empty.
    pub constraints: String,
    pub params: Vec<Param>,
    /// What it returns or holds, when that is written.
    pub ty: Option<String>,
    /// A Kotlin function that is one expression, as `fun a() = b`.
    pub is_expression: bool,
    /// `throws IOException`, or empty.
    pub throws: String,
}

/// The types of `src`, outer ones before those inside them.
pub fn types_of(parsers: &mut Parsers, lang: Lang, src: &str) -> Option<FileTypes> {
    let tree = parsers.parse(lang, src.as_bytes())?;
    let root = tree.root_node();
    let mut out =
        FileTypes { lang, package: String::new(), imports: Vec::new(), types: Vec::new(), faulty: root.has_error() };
    // What is open around the node being visited: where it ends, and the name
    // of a type, or none for anything whose declarations are local.
    let mut around: Vec<(usize, Option<String>)> = Vec::new();
    let mut cursor = root.walk();
    'walk: loop {
        let node = cursor.node();
        while around.last().is_some_and(|(end, _)| node.start_byte() >= *end) {
            around.pop();
        }
        let read = Reader { src, lang };
        let mut descend = true;
        match node.kind() {
            "package_header" | "package_declaration" => {
                out.package = read.path_in(node);
                descend = false;
            }
            "import" | "import_declaration" => {
                out.imports.extend(read.import(node));
                descend = false;
            }
            "class_declaration"
            | "object_declaration"
            | "companion_object"
            | "object_literal"
            | "interface_declaration"
            | "enum_declaration"
            | "record_declaration"
            | "annotation_type_declaration" => {
                let mut found = read.type_decl(node);
                found.container = around.iter().filter_map(|(_, name)| name.as_deref()).collect::<Vec<_>>().join(".");
                // Its body may be what the parser could not make out.
                found.faulty |= out.faulty && found.body.is_none();
                found.is_local = around.iter().any(|(_, name)| name.is_none());
                let name = Some(found.name.clone()).filter(|n| !n.is_empty());
                around.push((node.end_byte(), name));
                out.types.push(found);
            }
            "function_declaration"
            | "property_declaration"
            | "anonymous_initializer"
            | "secondary_constructor"
            | "enum_entry"
            | "method_declaration"
            | "constructor_declaration"
            | "field_declaration"
            | "enum_constant"
            | "lambda_literal"
            | "block" => around.push((node.end_byte(), None)),
            "line_comment" | "block_comment" | "string_literal" => descend = node.kind() == "string_literal",
            _ => {}
        }
        if descend && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    Some(out)
}

fn children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    children(node).into_iter().find(|n| n.kind() == kind)
}

fn first_name(node: Node) -> Option<Node> {
    children(node).into_iter().find(|n| matches!(n.kind(), "identifier" | "type_identifier"))
}

const KOTLIN_TYPES: [&str; 5] =
    ["user_type", "nullable_type", "function_type", "parenthesized_type", "non_nullable_type"];

struct Reader<'a> {
    src: &'a str,
    lang: Lang,
}

impl<'a> Reader<'a> {
    fn raw(&self, node: Node) -> &'a str {
        self.src.get(node.byte_range()).unwrap_or("")
    }

    /// The text on one line, with single spaces.
    fn text(&self, node: Node) -> String {
        self.raw(node).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn name(&self, node: Node) -> String {
        self.raw(node).to_string()
    }

    fn path_in(&self, node: Node) -> String {
        let path = children(node)
            .into_iter()
            .find(|n| matches!(n.kind(), "qualified_identifier" | "scoped_identifier" | "identifier"));
        path.map_or(String::new(), |n| self.raw(n).split_whitespace().collect())
    }

    fn import(&self, node: Node) -> Option<Import> {
        let path = self.path_in(node);
        let all = children(node);
        let star = all.iter().any(|n| matches!(n.kind(), "*" | "asterisk"));
        let alias = all.iter().skip_while(|n| n.kind() != "as").nth(1).map(|n| self.name(*n));
        let last = path.rsplit('.').next().unwrap_or("").to_string();
        let name = if star { String::new() } else { alias.unwrap_or(last) };
        (!path.is_empty()).then(|| Import { path, name, is_static: all.iter().any(|n| n.kind() == "static") })
    }

    /// The modifiers of a declaration and the names of its annotations.
    fn modifiers(&self, node: Node) -> (Vec<&'a str>, Vec<String>) {
        let (mut words, mut annotations) = (Vec::new(), Vec::new());
        for modifier in child(node, "modifiers").map(children).unwrap_or_default() {
            let text = self.raw(modifier);
            if modifier.kind().contains("annotation") {
                let name = text.trim_start_matches('@').split(['(', '<', ' ', '\n']).next().unwrap_or("");
                let name = name.rsplit(['.', ':']).next().unwrap_or(name);
                annotations.push(name.to_string());
            } else {
                words.push(text);
            }
        }
        (words, annotations)
    }

    /// The names in `<T : Any, out R>`.
    fn generic_names(&self, node: Node) -> Vec<String> {
        let all = child(node, "type_parameters").map(children).unwrap_or_default();
        all.into_iter().filter(|n| n.kind() == "type_parameter").filter_map(first_name).map(|n| self.name(n)).collect()
    }

    fn type_decl(&self, node: Node) -> TypeDecl {
        let (words, annotations) = self.modifiers(node);
        let has = |word: &str| words.contains(&word);
        let all = children(node);
        let token = |kind: &str| all.iter().any(|n| n.kind() == kind);
        let kind = match node.kind() {
            "object_declaration" | "companion_object" => TypeKind::Object,
            "object_literal" => TypeKind::Literal,
            "interface_declaration" => TypeKind::Interface,
            "enum_declaration" => TypeKind::Enum,
            "record_declaration" => TypeKind::Record,
            "annotation_type_declaration" => TypeKind::Annotation,
            _ if token("interface") => TypeKind::Interface,
            _ if has("enum") => TypeKind::Enum,
            _ if has("annotation") => TypeKind::Annotation,
            _ => TypeKind::Class,
        };
        let named = node.child_by_field_name("name");
        let object = all.iter().find(|n| n.kind() == "object").copied();
        let at = named.or(object).unwrap_or(node);
        let name = match (named, node.kind()) {
            (Some(n), _) => self.name(n).trim_matches('`').to_string(),
            (None, "companion_object") => "Companion".to_string(),
            _ => String::new(),
        };
        let body = all.iter().copied().find(|n| {
            matches!(
                n.kind(),
                "class_body" | "enum_class_body" | "interface_body" | "enum_body" | "annotation_type_body"
            )
        });
        let mut out = TypeDecl {
            name,
            container: String::new(),
            kind,
            is_abstract: has("abstract") || has("sealed"),
            is_data: has("data"),
            is_elsewhere: has("expect") || has("external"),
            is_local: false,
            annotations,
            range: node.byte_range(),
            name_range: at.byte_range(),
            body: body.map(|b| b.byte_range()),
            generics: self.generic_names(node),
            supers: if self.lang == Lang::Kotlin { self.kotlin_supers(node) } else { self.java_supers(node) },
            members: Vec::new(),
            entries_have_bodies: false,
            faulty: node.has_error(),
        };
        self.constructor_members(node, &mut out);
        let mut inside = body.map(children).unwrap_or_default();
        // Java's enums keep what follows the entries in a node of their own.
        if let Some(more) = inside.iter().copied().find(|n| n.kind() == "enum_body_declarations") {
            inside.extend(children(more));
        }
        for n in inside {
            match n.kind() {
                "enum_entry" | "enum_constant" => out.entries_have_bodies |= child(n, "class_body").is_some(),
                "function_declaration" => out.members.extend(self.kotlin_fun(n, kind)),
                "property_declaration" => out.members.extend(self.kotlin_property(n, kind)),
                "method_declaration" => out.members.extend(self.java_method(n, kind)),
                _ => {}
            }
        }
        out
    }

    /// `val`s of a Kotlin constructor, and what a Java record has for each of
    /// its parts.
    fn constructor_members(&self, node: Node, out: &mut TypeDecl) {
        if node.kind() == "record_declaration" {
            for param in self.java_params(node) {
                out.members.push(Member { ty: Some(param.ty), ..plain(param.name, MemberKind::Fun) });
            }
        }
        let params = child(node, "primary_constructor").and_then(|c| child(c, "class_parameters"));
        for param in params.map(children).unwrap_or_default().into_iter().filter(|n| n.kind() == "class_parameter") {
            let kind = match (child(param, "val"), child(param, "var")) {
                (Some(_), _) => MemberKind::Val,
                (_, Some(_)) => MemberKind::Var,
                _ => continue,
            };
            let Some(name) = child(param, "identifier") else { continue };
            let (words, annotations) = self.modifiers(param);
            let has = |word: &str| words.contains(&word);
            out.members.push(Member {
                is_open: (has("open") || has("override")) && !has("final"),
                is_private: has("private"),
                is_protected: has("protected"),
                annotations,
                ty: self.kotlin_type(param),
                ..plain(self.name(name), kind)
            });
        }
    }

    fn kotlin_type(&self, node: Node) -> Option<String> {
        children(node).into_iter().find(|n| KOTLIN_TYPES.contains(&n.kind())).map(|n| self.text(n))
    }

    fn kotlin_supers(&self, node: Node) -> Vec<Super> {
        let specs = child(node, "delegation_specifiers").map(children).unwrap_or_default();
        let mut out = Vec::new();
        for spec in specs.into_iter().filter(|n| n.kind() == "delegation_specifier") {
            let Some(mut inner) = children(spec).into_iter().find(|n| !n.kind().contains("annotation")) else {
                continue;
            };
            let delegated = inner.kind() == "explicit_delegation";
            if matches!(inner.kind(), "explicit_delegation" | "constructor_invocation") {
                let Some(ty) = child(inner, "user_type") else { continue };
                inner = ty;
            }
            if inner.kind() != "user_type" {
                // A function type: `: () -> Unit`.
                out.push(Super { path: self.text(inner), args: Vec::new(), delegated });
                continue;
            }
            out.push(Super { delegated, ..self.named_type(inner) });
        }
        out
    }

    /// `a.b.Foo<X, Y>` in its parts.
    fn named_type(&self, node: Node) -> Super {
        let all = children(node);
        let names = |n: &&Node| matches!(n.kind(), "identifier" | "type_identifier");
        let path = all.iter().filter(names).map(|n| self.name(*n)).collect::<Vec<_>>().join(".");
        let args = all.iter().rfind(|n| n.kind() == "type_arguments").copied().map(children).unwrap_or_default();
        let args = args.into_iter().filter(|n| n.is_named() && !n.is_extra()).map(|n| self.text(n)).collect();
        Super { path, args, delegated: false }
    }

    fn java_supers(&self, node: Node) -> Vec<Super> {
        let mut types = Vec::new();
        for part in children(node) {
            match part.kind() {
                "superclass" => types.extend(children(part)),
                "super_interfaces" | "extends_interfaces" => {
                    types.extend(child(part, "type_list").map(children).unwrap_or_default());
                }
                _ => {}
            }
        }
        let known = |n: &Node| matches!(n.kind(), "type_identifier" | "scoped_type_identifier" | "generic_type");
        types.into_iter().filter(known).map(|n| self.java_super(n)).collect()
    }

    fn java_super(&self, node: Node) -> Super {
        if node.kind() != "generic_type" {
            let path = self.raw(node).split_whitespace().collect();
            return Super { path, args: Vec::new(), delegated: false };
        }
        let of = children(node).into_iter().find(|n| n.kind() != "type_arguments");
        let path = of.map_or(String::new(), |n| self.raw(n).split_whitespace().collect());
        Super { path, ..self.named_type(node) }
    }

    fn kotlin_fun(&self, node: Node, of: TypeKind) -> Option<Member> {
        let name = node.child_by_field_name("name")?;
        let (words, annotations) = self.modifiers(node);
        let has = |word: &str| words.contains(&word);
        let all = children(node);
        let (before, after): (Vec<Node>, Vec<Node>) = all.iter().partition(|n| n.start_byte() < name.start_byte());
        let is_type = |n: &&Node| KOTLIN_TYPES.contains(&n.kind());
        let fun_body = after.iter().find(|n| n.kind() == "function_body").copied();
        let has_body = fun_body.is_some();
        let mut params = Vec::new();
        let mut vararg = false;
        for n in after.iter().find(|n| n.kind() == "function_value_parameters").copied().map(children)? {
            match n.kind() {
                "parameter_modifiers" => vararg = self.raw(n).split_whitespace().any(|w| w == "vararg"),
                "parameter" => {
                    let name = child(n, "identifier").map(|n| self.name(n)).unwrap_or_default();
                    params.push(Param { name, ty: self.kotlin_type(n).unwrap_or_default(), vararg });
                    vararg = false;
                }
                _ => {}
            }
        }
        let member = Member {
            is_suspend: has("suspend"),
            is_expression: fun_body.is_some_and(|b| self.raw(b).starts_with('=')),
            receiver: before.iter().rfind(is_type).map(|n| self.text(*n)),
            generics: child(node, "type_parameters").map(|n| self.text(n)).unwrap_or_default(),
            constraints: child(node, "type_constraints").map(|n| self.text(n)).unwrap_or_default(),
            params,
            ty: after.iter().find(is_type).map(|n| self.text(*n)),
            annotations,
            ..plain(self.name(name), MemberKind::Fun)
        };
        Some(kotlin_rules(member, &words, of, has_body))
    }

    fn kotlin_property(&self, node: Node, of: TypeKind) -> Option<Member> {
        let declared = child(node, "variable_declaration")?;
        let name = child(declared, "identifier")?;
        let (words, annotations) = self.modifiers(node);
        let all = children(node);
        let kind = if all.iter().any(|n| n.kind() == "var") { MemberKind::Var } else { MemberKind::Val };
        let receiver = all.iter().take_while(|n| n.id() != declared.id()).filter(|n| KOTLIN_TYPES.contains(&n.kind()));
        let has_body = all.iter().any(|n| matches!(n.kind(), "getter" | "setter" | "property_delegate" | "="));
        let member = Member {
            receiver: receiver.last().map(|n| self.text(*n)),
            generics: child(node, "type_parameters").map(|n| self.text(n)).unwrap_or_default(),
            ty: self.kotlin_type(declared),
            annotations,
            ..plain(self.name(name), kind)
        };
        Some(kotlin_rules(member, &words, of, has_body))
    }

    fn java_params(&self, node: Node) -> Vec<Param> {
        let all = child(node, "formal_parameters").map(children).unwrap_or_default();
        let mut out = Vec::new();
        for n in all {
            let (_, annotations) = self.modifiers(n);
            let said = |name: &str| annotations.iter().any(|a| a == name);
            let nullable = match () {
                _ if said("Nullable") => "@Nullable ",
                _ if said("NonNull") || said("NotNull") => "@NonNull ",
                _ => "",
            };
            if n.kind() == "formal_parameter" {
                let ty = n.child_by_field_name("type").map(|t| self.text(t)).unwrap_or_default();
                let dims = n.child_by_field_name("dimensions").map(|d| self.text(d)).unwrap_or_default();
                let name = n.child_by_field_name("name").map(|n| self.name(n)).unwrap_or_default();
                out.push(Param { name, ty: format!("{nullable}{ty}{dims}"), vararg: false });
            } else if n.kind() == "spread_parameter" {
                let parts = children(n);
                let name = parts.iter().find(|p| p.kind() == "variable_declarator").map(|p| self.text(*p));
                let ty = parts.iter().find(|p| p.is_named() && p.kind() != "modifiers").map(|p| self.text(*p));
                out.push(Param { name: name.unwrap_or_default(), ty: ty.unwrap_or_default(), vararg: true });
            }
        }
        out
    }

    fn java_method(&self, node: Node, of: TypeKind) -> Option<Member> {
        let name = node.child_by_field_name("name")?;
        let (words, annotations) = self.modifiers(node);
        let has = |word: &str| words.contains(&word);
        let has_body = node.child_by_field_name("body").is_some();
        let in_interface = matches!(of, TypeKind::Interface | TypeKind::Annotation);
        let ty = node.child_by_field_name("type").map(|t| self.text(t))?;
        let dims = node.child_by_field_name("dimensions").map(|d| self.text(d)).unwrap_or_default();
        let is_abstract = if in_interface { !has_body } else { has("abstract") };
        Some(Member {
            is_abstract,
            is_open: !has("final") && !has("static") && !has("private"),
            is_private: has("private"),
            is_static: has("static"),
            is_protected: has("protected"),
            generics: child(node, "type_parameters").map(|n| self.text(n)).unwrap_or_default(),
            params: self.java_params(node),
            ty: Some(format!("{ty}{dims}")),
            throws: child(node, "throws").map(|n| self.text(n)).unwrap_or_default(),
            annotations,
            ..plain(self.name(name), MemberKind::Fun)
        })
    }
}

fn plain(name: String, kind: MemberKind) -> Member {
    Member {
        name: name.trim_matches('`').to_string(),
        kind,
        is_abstract: false,
        is_open: false,
        is_private: false,
        is_static: false,
        is_protected: false,
        is_suspend: false,
        annotations: Vec::new(),
        receiver: None,
        generics: String::new(),
        constraints: String::new(),
        params: Vec::new(),
        ty: None,
        is_expression: false,
        throws: String::new(),
    }
}

/// What the modifiers of a Kotlin member mean where it is.
fn kotlin_rules(member: Member, words: &[&str], of: TypeKind, has_body: bool) -> Member {
    let has = |word: &str| words.contains(&word);
    let in_interface = of == TypeKind::Interface;
    let is_private = has("private");
    let is_abstract = if in_interface { !has_body && !is_private } else { has("abstract") };
    let open = is_abstract || in_interface || has("open") || has("override");
    Member {
        is_abstract,
        is_open: open && !has("final") && !is_private,
        is_private,
        is_protected: has("protected"),
        ..member
    }
}

#[cfg(test)]
#[path = "./members_test.rs"]
mod members_test;
