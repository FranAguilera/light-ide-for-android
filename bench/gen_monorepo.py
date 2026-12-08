"""Generates a synthetic Android monorepo for benchmarks: many Gradle library
modules of Kotlin, Java and XML that depend on and reference each other.

    python3 bench/gen_monorepo.py <output dir> <modules>

Each module has 200 files (about 3.4 MB), so 450 modules is 90,000 files and
1.5 GB. The output is the same for the same arguments. Add a Gradle wrapper
(copy `gradlew` and `gradle/` from any project) to open it in Android Studio.
"""
import os, random, sys
from multiprocessing import Pool

ROOT = sys.argv[1]
MODULES = int(sys.argv[2])
FILES = 200
PKG = "com.bigco"
NOUNS = "Account Payment Card Transfer Ledger Profile Session Invoice Wallet Rate Quote Order Trade Limit Fee Merchant Device Token Alert Report Budget Vault Pocket Loan Reward Ticket Chat Feed Asset Stock".split()
KINDS = "Repository UseCase ViewModel Mapper Interactor Service Validator Formatter Provider Delegate Controller Presenter Store Cache Client".split()
VERBS = "update invoke execute map bind load save refresh validate format observe submit cancel resolve fetch".split()

def mod_path(m): return f"modules/group{m // 25:03d}/mod{m:04d}"
def mod_pkg(m): return f"{PKG}.g{m // 25:03d}.m{m:04d}"
def cls(m, i): 
    r = random.Random(m * 1000 + i)
    return f"{r.choice(NOUNS)}{r.choice(NOUNS)}{r.choice(KINDS)}{m:04d}x{i}"
def deps_of(m):
    # Only on earlier modules, so the module graph has no cycles.
    return random.Random(m * 7 + 1).sample(range(m), min(6, m))
def iface(m, i): return f"{NOUNS[(m + i) % len(NOUNS)]}{KINDS[i % len(KINDS)]}Api{m:04d}x{i}"

def kotlin(m, i, r, test=False):
    name = cls(m, i) + ("Test" if test else "")
    near = deps_of(m) + [m]
    deps = [(r.choice(near), r.randrange(8, FILES - 30)) for _ in range(8)]
    deps = [d for d in deps if d[1] % 20 != 7] or [(m, 8)]
    while len(deps) < 4: deps.append(deps[0])
    out = [f"package {mod_pkg(m)}", ""]
    for dm, di in deps:
        out.append(f"import {mod_pkg(dm)}.{cls(dm, di)}")
    im, ii = r.choice(near), r.randrange(5)
    out.append(f"import {mod_pkg(im)}.{iface(im, ii)}")
    out += ["import javax.inject.Inject"]
    if test:
        out += ["import org.junit.Assert.assertEquals", "import org.junit.Test"]
    out.append("")
    if test:
        out.append(f"class {name} {{")
        out.append(f"    private val subject = {cls(m, i)}()")
        for t in range(25):
            out += ["", "    @Test", f"    fun `{r.choice(VERBS)} handles case {t} for {r.choice(NOUNS).lower()}`() {{",
                    f"        val result = subject.{r.choice(VERBS)}{r.choice(NOUNS)}(input = {t}, flag = {str(t % 2 == 0).lower()})",
                    f"        assertEquals({t * 3}, result.size)", "    }"]
        out.append("}")
        return name, "\n".join(out) + "\n"
    ctor = ", ".join(f"private val dep{k}: {cls(dm, di)}" for k, (dm, di) in enumerate(deps[:4]))
    out.append(f"// Coordinates {r.choice(NOUNS).lower()} state for the {r.choice(NOUNS).lower()} flow.")
    out.append(f"class {name} @Inject constructor({ctor}) : {iface(im, ii)} {{")
    out.append("")
    for p in range(6):
        out.append(f"    private var {r.choice(NOUNS).lower()}State{p}: Int = {r.randrange(1000)}")
    out += ["", "    override fun update(level: Double, seconds: Double, hold: Boolean): Boolean {",
            "        return level * seconds > 1.0 && !hold", "    }"]
    for f in range(38):
        fn = f"{r.choice(VERBS)}{r.choice(NOUNS)}"
        dm, di = r.choice(deps)
        out += ["", f"    // Applies the {r.choice(NOUNS).lower()} rules before the {r.choice(NOUNS).lower()} step runs.",
                f"    fun {fn}(input: Int, flag: Boolean = false): List<String> {{",
                f"        val helper = {cls(dm, di)}::class.java.simpleName",
                f"        val total = (0 until input).sumOf {{ it * {r.randrange(2, 9)} + {r.choice(NOUNS).lower()}State{r.randrange(6)} }}",
                f"        dep{r.randrange(4)}.update(total.toDouble(), seconds = {r.randrange(1, 60)}.0, hold = flag)",
                f"        if (flag && total > {r.randrange(100, 9000)}) return listOf(helper, \"{r.choice(NOUNS)}-$total\")",
                f"        return List(input) {{ index -> \"$helper:{r.choice(VERBS)}:$index\" }}", "    }"]
    out.append("}")
    return name, "\n".join(out) + "\n"

def build(m):
    r = random.Random(m)
    base = os.path.join(ROOT, mod_path(m))
    src = os.path.join(base, "src/main/java", *mod_pkg(m).split("."))
    tst = os.path.join(base, "src/test/java", *mod_pkg(m).split("."))
    res = os.path.join(base, "src/main/res/layout")
    for d in (src, tst, res): os.makedirs(d, exist_ok=True)
    deps = "".join(f'    implementation(project(":modules:group{d // 25:03d}:mod{d:04d}"))\n' for d in deps_of(m))
    open(os.path.join(base, "build.gradle.kts"), "w").write(
        f'plugins {{\n    id("com.android.library")\n}}\n\nandroid {{\n    namespace = "{mod_pkg(m)}"\n    compileSdk = 37\n'
        f'    defaultConfig {{\n        minSdk = 26\n    }}\n}}\n\ndependencies {{\n{deps}'
        f'    implementation("javax.inject:javax.inject:1")\n    testImplementation("junit:junit:4.13.2")\n}}\n')
    size = 0
    for i in range(FILES):
        if i < 5:
            name, text = iface(m, i), f"package {mod_pkg(m)}\n\ninterface {iface(m, i)} {{\n    fun update(level: Double, seconds: Double, hold: Boolean): Boolean\n}}\n"
            path = os.path.join(src, name + ".kt")
        elif i >= FILES - 12:
            text = '<?xml version="1.0" encoding="utf-8"?>\n<LinearLayout xmlns:android="http://schemas.android.com/apk/res/android"\n    android:layout_width="match_parent"\n    android:layout_height="wrap_content">\n' + "".join(
                f'    <TextView\n        android:id="@+id/label_{m}_{i}_{k}"\n        android:layout_width="wrap_content"\n        android:layout_height="wrap_content" />\n' for k in range(30)) + "</LinearLayout>\n"
            path = os.path.join(res, f"item_{m:04d}_{i}.xml")
        elif i >= FILES - 30:
            name, text = kotlin(m, i - 150, r, test=True)
            path = os.path.join(tst, name + ".kt")
        elif i % 20 == 7:
            name = cls(m, i)
            text = f"package {mod_pkg(m)};\n\npublic class {name} {{\n" + "".join(
                f"    public int {r.choice(VERBS)}{r.choice(NOUNS)}{k}(int input) {{\n        return input * {r.randrange(2, 99)};\n    }}\n\n" for k in range(60)) + "    public boolean update(double level, double seconds, boolean hold) {\n        return hold;\n    }\n}\n"
            path = os.path.join(src, name + ".java")
        else:
            name, text = kotlin(m, i, r)
            path = os.path.join(src, name + ".kt")
        open(path, "w").write(text)
        size += len(text)
    return size

if __name__ == "__main__":
    os.makedirs(ROOT, exist_ok=True)
    open(os.path.join(ROOT, "settings.gradle.kts"), "w").write(
        'pluginManagement {\n    repositories {\n        google()\n        mavenCentral()\n        gradlePluginPortal()\n    }\n}\n'
        'dependencyResolutionManagement {\n    repositories {\n        google()\n        mavenCentral()\n    }\n}\n'
        'rootProject.name = "bigco"\n' + "".join(f'include(":modules:group{m // 25:03d}:mod{m:04d}")\n' for m in range(MODULES)))
    open(os.path.join(ROOT, "build.gradle.kts"), "w").write(
        '// Synthetic benchmark repository, generated by bench/gen_monorepo.py\n'
        'plugins {\n    id("com.android.library") version "9.1.1" apply false\n}\n')
    open(os.path.join(ROOT, "gradle.properties"), "w").write(
        "org.gradle.jvmargs=-Xmx4g -Dfile.encoding=UTF-8\nandroid.useAndroidX=true\n")
    with Pool(8) as pool:
        total = sum(pool.imap_unordered(build, range(MODULES), chunksize=8))
    print(f"{MODULES} modules, {MODULES * FILES + MODULES} files, {total / 1e9:.2f} GB of text")
