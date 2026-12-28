use super::*;

fn read(lang: Lang, src: &str) -> FileTypes {
    let found = types_of(&mut Parsers::new(), lang, src).unwrap();
    assert!(!found.faulty, "{src}");
    found
}

fn shown(m: &Member) -> String {
    let params: Vec<String> =
        m.params.iter().map(|p| format!("{}{}: {}", if p.vararg { "vararg " } else { "" }, p.name, p.ty)).collect();
    let mut out = String::new();
    for (on, word) in [
        (m.is_private, "private "),
        (m.is_protected, "protected "),
        (m.is_static, "static "),
        (m.is_abstract, "abstract "),
        (m.is_open && !m.is_abstract, "open "),
        (m.is_suspend, "suspend "),
    ] {
        out += if on { word } else { "" };
    }
    out += &format!("{:?} ", m.kind).to_lowercase();
    if !m.generics.is_empty() {
        out += &format!("{} ", m.generics);
    }
    out += &m.receiver.as_ref().map(|r| format!("{r}.")).unwrap_or_default();
    out += &m.name;
    if m.kind == MemberKind::Fun {
        out += &format!("({})", params.join(", "));
    }
    out += &m.ty.as_ref().map(|t| format!(": {t}")).unwrap_or_default();
    if !m.constraints.is_empty() {
        out += &format!(" {}", m.constraints);
    }
    out
}

#[test]
fn a_kotlin_class_and_its_members() {
    let src = r#"package a.b
import c.D as E
import x.*
abstract class A<T : Any, out R>(override val p: Int, q: String = "x", private var s: T) : J by d, B<List<T>, R>(q), x.C.I<T> {
    @Composable protected abstract suspend fun <X : T> List<T>.f(vararg a: X, crossinline b: (Int) -> Unit = {}): Map<String, T>? where X : Any
    override val z: Int?
        get() = 3
    abstract var w: String
    val k by lazy { 3 }
    fun e(a: Int) = a + 1
    final override fun g() {}
    val String.ext: Int get() = 1
}
"#;
    let file = read(Lang::Kotlin, src);
    assert_eq!(file.package, "a.b");
    let imports: Vec<_> = file.imports.iter().map(|i| (i.path.as_str(), i.name.as_str())).collect();
    assert_eq!(imports, [("c.D", "E"), ("x", "")]);
    let a = &file.types[0];
    assert_eq!((a.name.as_str(), a.kind, a.is_abstract, &src[a.name_range.clone()]), ("A", TypeKind::Class, true, "A"));
    assert_eq!(a.generics, ["T", "R"]);
    let supers: Vec<_> = a.supers.iter().map(|s| (s.path.as_str(), s.args.join("|"), s.delegated)).collect();
    assert_eq!(supers, [("J", String::new(), true), ("B", "List<T>|R".into(), false), ("x.C.I", "T".into(), false)]);
    assert_eq!(
        a.members.iter().map(shown).collect::<Vec<_>>(),
        [
            "open val p: Int",
            "private var s: T",
            "protected abstract suspend fun <X : T> List<T>.f(vararg a: X, b: (Int) -> Unit): Map<String, T>? where X : Any",
            "open val z: Int?",
            "abstract var w: String",
            "val k",
            "fun e(a: Int)",
            "fun g()",
            "val String.ext: Int",
        ]
    );
    assert_eq!(a.members[2].annotations, ["Composable"]);
    assert_eq!(src.as_bytes()[a.body.clone().unwrap().start], b'{');
}

#[test]
fn a_kotlin_interface_asks_for_what_has_no_body() {
    let src = "sealed interface G {\n    val n: Int\n    val m: Int get() = 1\n    fun d() {}\n    fun e() = 1\n    fun f()\n    private fun p() {}\n}\n";
    let file = read(Lang::Kotlin, src);
    assert_eq!((file.types[0].kind, file.types[0].is_abstract), (TypeKind::Interface, true));
    let abstracts: Vec<_> = file.types[0].members.iter().filter(|m| m.is_abstract).map(|m| m.name.as_str()).collect();
    assert_eq!(abstracts, ["n", "f"]);
}

#[test]
fn types_know_what_is_around_them() {
    let src = "class A {\n    class B {\n        object C\n    }\n    companion object : K\n    fun f() {\n        class L\n        val o = object : I<Int>, Z(1) {\n            override fun a() {}\n        }\n    }\n}\nenum class E : I {\n    X {\n        override fun a() {}\n    },\n    Y\n}\n";
    let file = read(Lang::Kotlin, src);
    let shown: Vec<_> = file
        .types
        .iter()
        .map(|t| (t.container.as_str(), t.name.as_str(), t.is_local, t.supers.len(), t.members.len()))
        .collect();
    assert_eq!(
        shown,
        [
            ("", "A", false, 0, 1),
            ("A", "B", false, 0, 0),
            ("A.B", "C", false, 0, 0),
            ("A", "Companion", false, 1, 0),
            ("A", "L", true, 0, 0),
            ("A", "", true, 2, 1),
            ("", "E", false, 1, 0),
        ]
    );
    let literal = &file.types[5];
    assert_eq!((literal.kind, &src[literal.name_range.clone()]), (TypeKind::Literal, "object"));
    assert!(file.types[6].entries_have_bodies);
}

#[test]
fn a_java_class_and_its_members() {
    let src = "package a;\nimport b.C;\nimport static d.E.*;\npublic abstract class A<T extends B> extends S<T> implements I<List<T>>, x.J {\n  \
        @Override protected abstract <X> Map<String, ? extends T> f(final @Nullable int[] a, String... b) throws E;\n  \
        int g() { return 1; }\n  private void h() {}\n  \
        interface N { void a(); default int b() { return 1; } static void c() {} int[] d(); }\n}\n\
        record R(int a) implements I {}\nenum F implements I { X { public void a() {} }; public void a() {} }\n";
    let file = read(Lang::Java, src);
    assert_eq!(file.imports[1], Import { path: "d.E".into(), name: String::new(), is_static: true });
    let a = &file.types[0];
    let supers: Vec<_> = a.supers.iter().map(|s| (s.path.as_str(), s.args.join("|"))).collect();
    assert_eq!(supers, [("S", "T".into()), ("I", "List<T>".into()), ("x.J", String::new())]);
    assert_eq!(
        a.members.iter().map(shown).collect::<Vec<_>>(),
        [
            "protected abstract fun <X> f(a: @Nullable int[], vararg b: String): Map<String, ? extends T>",
            "open fun g(): int",
            "private fun h(): void"
        ]
    );
    let n: Vec<_> = file.types[1].members.iter().map(shown).collect();
    assert_eq!(n, ["abstract fun a(): void", "open fun b(): int", "static fun c(): void", "abstract fun d(): int[]"]);
    assert_eq!(file.types[1].container, "A");
    assert_eq!(file.types[2].members.iter().map(shown).collect::<Vec<_>>(), ["fun a(): int"]);
    assert!(file.types[3].entries_have_bodies);
    assert_eq!(file.types[3].members.len(), 1);
}

#[test]
fn a_fun_interface_is_an_interface() {
    let found = types_of(
        &mut Parsers::new(),
        Lang::Kotlin,
        "package a\nfun interface F {\n    fun one(a: Int)\n}\nclass B : F {\n    override fun one(a: Int) {}\n}\n",
    )
    .unwrap();
    assert_eq!(
        found.types.iter().map(|t| (t.name.as_str(), t.kind, t.members.len())).collect::<Vec<_>>(),
        [("F", TypeKind::Interface, 1), ("B", TypeKind::Class, 1)]
    );
}

#[test]
fn half_typed_files_are_read_without_falling_over() {
    let src =
        "package a\nclass A : B<C>, D by e {\n    fun f(a: Int, vararg b: X): Y? { }\n    val g: Int get() = 1\n}\n";
    for end in 0..=src.len() {
        let _ = types_of(&mut Parsers::new(), Lang::Kotlin, &src[..end]);
        let _ = types_of(&mut Parsers::new(), Lang::Java, &src[..end]);
    }
    assert!(types_of(&mut Parsers::new(), Lang::Kotlin, "class A {").unwrap().faulty);
}
