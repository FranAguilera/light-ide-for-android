use super::super::same_name;
use super::*;

fn at(src: &str, needle: &str) -> usize {
    src.find(needle).unwrap_or_else(|| panic!("{needle}"))
}

const KOTLIN: &str = r#"class Vm<T> @Inject(1) constructor(
    private val saved: Saved,
    sync: Sync, @Named("a") news: (a: Int, b: Int) -> Unit = { },
) : Base(sync), Other {
    val state = sync.state // one
    val sync2 = Foo(sync = sync, 2).map { sync } // two
    init { sync.start() }
    fun f() = sync.stop() // three
    val g by lazy { news }
    class Inner { val h = sync /* four */ }
    companion object { val c = 5 }
    fun last() { here() }
}
data class NoBody(val id: Int)
fun Vm.ext() = extIn
fun plain(a: Int) { plainIn }
val <T> a.List<T>.first get() = firstIn
val x by lazy { alone }
interface Shape { fun area(): Int; val side: Int }
object Single { val here2 = 1 }
"#;

#[test]
fn the_classes_around_a_place() {
    let code = Code::new(KOTLIN, Syntax::Kotlin);
    let types = |needle: &str| code.types(at(KOTLIN, needle));
    assert_eq!(types("sync.state"), ["Vm"]);
    assert_eq!(types("sync /* four"), ["Inner", "Vm"]);
    assert_eq!(types("c = 5"), ["Vm"], "a companion is its class");
    assert_eq!(types("here()"), ["Vm"]);
    assert_eq!(types("id: Int"), ["NoBody"]);
    assert_eq!(types("extIn"), ["Vm"]);
    assert_eq!(types("plainIn"), Vec::<String>::new());
    assert_eq!(types("firstIn"), ["List"]);
    assert_eq!(types("alone"), Vec::<String>::new());
    assert_eq!(types("side"), ["Shape"]);
    assert_eq!(types("here2"), ["Single"]);
    let java = "class A { int a; enum B { X; int c; } void f() { new R() { int d; }; g(A.class); int e; } }";
    let code = Code::new(java, Syntax::Java);
    assert_eq!(code.types(at(java, "c; }")), ["B", "A"]);
    assert_eq!(code.types(at(java, "d; }")), ["A"]);
    assert_eq!(code.types(at(java, "e; }")), ["A"]);
}

#[test]
fn a_constructor_parameter_is_followed_through_its_class() {
    let go = |needle: &str| same_name(KOTLIN, Syntax::Kotlin, at(KOTLIN, needle));
    let declared = at(KOTLIN, "sync: Sync");
    let (places, local) = go("sync.state");
    assert_eq!(local.map(|l| l.at), Some(declared));
    // The declaration, the supertype's argument, `state`, the argument's
    // value, the lambda and `init`; not the argument's name.
    assert_eq!(places.len(), 6, "{places:?}");
    assert!(!places.contains(&(at(KOTLIN, "sync = sync")..at(KOTLIN, "sync = sync") + 4)));
    assert_eq!(go("sync: Sync").0, places);
    // Neither a function nor a nested class sees it.
    assert_eq!(go("sync.stop").1, None);
    assert_eq!(go("sync /* four").1, None);
    assert_eq!(go("news }").1.map(|l| l.at), Some(at(KOTLIN, "news: (")));
    // `val` makes it a property.
    assert_eq!(go("saved: Saved").1, None);
}

#[test]
fn what_an_argument_is_given_to() {
    let src =
        "class A constructor(p: Int)\nfun <T> g(q: Int) {}\nval x = b.A<Int>(p = f(1, 2), r = { s }).copy(t = [u])";
    let code = Code::new(src, Syntax::Kotlin);
    let callee = |needle: &str| code.callee(src, at(src, needle)).map(|c| c.0);
    assert_eq!(callee("p: Int"), Some("A"));
    assert_eq!(callee("q: Int"), Some("g"));
    assert_eq!(callee("p = f"), Some("A"));
    assert_eq!(callee("1, 2"), Some("f"));
    assert_eq!(callee("r = {"), Some("A"));
    assert_eq!(callee("t = ["), Some("copy"));
    assert_eq!(callee("s }"), None);
    assert_eq!(callee("val x"), None);
}

#[test]
fn names_in_a_string_count() {
    let src = "fun f(a: Int) = \"a $a ${a + b.a} \\$a ${\"$a\"} $ab\" + a\nval z = \"$a\"";
    let (places, local) = same_name(src, Syntax::Kotlin, at(src, "a: Int"));
    assert!(local.is_some());
    assert_eq!(places.len(), 5, "{places:?}");
    assert!(places.iter().all(|p| &src[p.clone()] == "a"));
    assert_eq!(same_name(src, Syntax::Kotlin, at(src, "$a ") + 1).0, places, "asked from the string");
    assert_eq!(same_name(src, Syntax::Kotlin, src.len() - 2).1, None);
}

#[test]
fn unfinished_code_is_no_trouble() {
    let chars: Vec<usize> = (0..=KOTLIN.len()).filter(|&i| KOTLIN.is_char_boundary(i)).collect();
    for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Plain] {
        for &i in chars.iter().step_by(7) {
            for src in [&KOTLIN[..i], &KOTLIN[i..]] {
                let code = Code::new(src, syntax);
                for at in [0, src.len() / 2, src.len()].into_iter().filter(|&p| src.is_char_boundary(p)) {
                    let _ = (code.types(at), code.callee(src, at), code.constructor_parameter(src, at, "sync"));
                    let _ = same_name(src, syntax, at);
                }
            }
        }
    }
}
