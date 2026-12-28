use super::*;

#[test]
fn reads_logcat_lines() {
    let line = "12-10 01:23:45.678  1234  5678 E AndroidRuntime: FATAL EXCEPTION: main";
    assert_eq!(log_level(line), Some('E'));
    assert_eq!(log_stamp(line), Some("12-10 01:23:45.678"));
    assert_eq!(log_level("--------- beginning of main"), None);
    assert_eq!(log_stamp("--------- beginning of main"), None);
    assert_eq!(log_level("12-10 01:23:45.678  1234  5678 Error here"), None);
}

#[test]
fn takes_logcat_lines_apart() {
    let line = "12-10 01:23:45.678  1234  5678 E AndroidRuntime: FATAL EXCEPTION: main";
    let parts = log_parts(line).unwrap();
    assert_eq!((parts.pid, parts.level, parts.tag), (1234, 'E', "AndroidRuntime"));
    assert_eq!((parts.stamp, parts.message), ("12-10 01:23:45.678", "FATAL EXCEPTION: main"));
    assert!(is_crash(parts.level, parts.tag));
    let padded = log_parts("12-10 01:23:45.678   900   901 D Tuner   : pitch 440").unwrap();
    assert_eq!((padded.tag, padded.message), ("Tuner", "pitch 440"));
    assert!(!is_crash(padded.level, padded.tag));
    assert!(is_crash('F', "libc") && is_crash('F', "DEBUG") && !is_crash('W', "AndroidRuntime"));
    assert_eq!(log_parts("--------- beginning of main"), None);
    assert_eq!(started_process("Start proc 4321:dev.app.debug/u0a123 for top-activity"), Some((4321, "dev.app.debug")));
    assert_eq!(started_process("Killing 4321:dev.app"), None);
}

#[test]
fn reads_process_lists_and_app_ids() {
    let new = "  PID NAME\n    1 init\n 4321 dev.app.debug\n";
    assert_eq!(parse_processes(new), vec![(1, "init".to_string()), (4321, "dev.app.debug".to_string())]);
    let old = "USER PID PPID VSIZE RSS WCHAN PC NAME\nu0_a1 4321 1 10 10 0 0 S dev.app\n";
    assert_eq!(parse_processes(old), vec![(4321, "dev.app".to_string())]);
    assert_eq!(gradle_value("  applicationId = \"dev.app\"\n", "applicationId").as_deref(), Some("dev.app"));
    assert_eq!(gradle_value("  applicationId 'dev.app'\n", "applicationId").as_deref(), Some("dev.app"));
    assert_eq!(gradle_value("  applicationIdSuffix = \".debug\"\n", "applicationId"), None);
    assert_eq!(gradle_value("  namespace = \"$base.app\"\n", "namespace"), None);
}

#[test]
fn parses_adb_devices() {
    let out = "* daemon started successfully\nList of devices attached\n\
emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\n\
R58M12ABCDE            unauthorized usb:1-1 transport_id:2\n\n";
    let d = parse_devices(out);
    assert_eq!(d.len(), 2);
    assert_eq!(
        (d[0].serial.as_str(), d[0].state.as_str(), d[0].model.as_str()),
        ("emulator-5554", "device", "sdk_gphone64_arm64")
    );
    assert_eq!((d[1].state.as_str(), d[1].model.as_str()), ("unauthorized", "R58M12ABCDE"));
    assert_eq!(d[1].label(), "R58M12ABCDE (unauthorized)");
}

#[test]
fn module_from_task() {
    assert_eq!(module_dir_of_task(":app:installDebug").as_deref(), Some("app"));
    assert_eq!(module_dir_of_task("--offline :feature:pay:installInternalDebug").as_deref(), Some("feature/pay"));
    assert_eq!(module_dir_of_task("installDebug").as_deref(), Some(""));
    assert_eq!(module_dir_of_task(""), None);
}

#[test]
fn device_lists_in_every_shape() {
    assert_eq!(parse_devices(""), []);
    assert_eq!(parse_devices("List of devices attached\n\n"), []);
    assert_eq!(parse_devices("emulator-5554\tdevice\n"), [], "nothing counts before the heading");
    assert_eq!(parse_devices("adb: no devices/emulators found\n"), []);
    // Plain `adb devices` separates with a tab; Windows ends lines its own way.
    let d = parse_devices("List of devices attached\r\nemulator-5554\tdevice\r\n0A1B2C\toffline\r\n\r\n");
    assert_eq!(d.len(), 2);
    assert_eq!(
        (d[0].serial.as_str(), d[0].state.as_str(), d[0].model.as_str()),
        ("emulator-5554", "device", "emulator-5554")
    );
    assert_eq!((d[1].serial.as_str(), d[1].state.as_str()), ("0A1B2C", "offline"));
    // A device over the network, one with no permissions, and a line of noise.
    let out = "List of devices attached\n\
                   192.168.1.20:5555      device product:oriole model:Pixel_6 device:oriole transport_id:3\n\
                   ????????????           no permissions usb:1-2\n\
                   adb-server\n";
    let d = parse_devices(out);
    assert_eq!(d.len(), 2, "a line with one word is not a device");
    assert_eq!(
        (d[0].serial.as_str(), d[0].model.as_str(), d[0].label().as_str()),
        ("192.168.1.20:5555", "Pixel_6", "Pixel 6")
    );
    assert_eq!((d[1].serial.as_str(), d[1].state.as_str()), ("????????????", "no"));
    let emulator = Device {
        serial: "emulator-5554".into(),
        state: "device".into(),
        model: "sdk".into(),
        avd: Some("Pixel_8_API_35".into()),
    };
    assert_eq!(emulator.label(), "Pixel 8 API 35", "an emulator goes by the name it was made with");
    assert_eq!(Device { state: "offline".into(), ..emulator }.label(), "Pixel 8 API 35 (offline)");
}

#[test]
fn every_level_and_shape_of_log_line() {
    for level in "VDIWEFA".chars() {
        let line = format!("01-02 03:04:05.006 12345 12399 {level} Tag: text");
        assert_eq!(log_level(&line), Some(level));
        let parts = log_parts(&line).unwrap();
        assert_eq!((parts.pid, parts.level, parts.tag, parts.message), (12345, level, "Tag", "text"));
    }
    for level in ["S", "X", "e", "EE", "E:", "é", "1"] {
        let line = format!("01-02 03:04:05.006 12345 12399 {level} Tag: text");
        assert_eq!((log_level(&line), log_parts(&line)), (None, None), "{level}");
    }
    let parts = |rest: &str| {
        let line = format!("01-02 03:04:05.006     1     2 I {rest}");
        log_parts(&line).map(|p| (p.tag.to_string(), p.message.to_string()))
    };
    let both = |tag: &str, message: &str| Some((tag.to_string(), message.to_string()));
    assert_eq!(parts("My Tag: text"), both("My Tag", "text"), "a tag with a space in it");
    assert_eq!(parts("a:b: text"), both("a:b", "text"), "a colon with no space after it is part of the tag");
    assert_eq!(parts("Tag: at: 12: 30"), both("Tag", "at: 12: 30"), "the first colon and space end the tag");
    assert_eq!(parts("Tag:     at a.B.c(B.kt:1)"), both("Tag", "    at a.B.c(B.kt:1)"), "indentation is kept");
    assert_eq!(parts("Tag:"), both("Tag", ""));
    assert_eq!(parts("Tag: "), both("Tag", ""));
    assert_eq!(parts("Tag"), both("Tag", ""));
    assert_eq!(parts(": text"), both("", "text"), "a line with no tag");
    assert_eq!(parts("日本 é: \u{1F600} ok"), both("日本 é", "\u{1F600} ok"));
    assert_eq!(parts(""), both("", ""));
    // Lines that are not log lines: dividers, what a stack trace wraps onto, cut-off ones.
    for line in [
        "",
        "--------- beginning of crash",
        "\tat dev.app.Main.onCreate(Main.kt:12)",
        "01-02 03:04:05.006",
        "01-02 03:04:05.006 12345",
        "01-02 03:04:05.006 12345 12399",
        "01-02 03:04:05.006 pid 12399 E Tag: text",
        "01-02 03:04:05.006 -5 12399 E Tag: text",
        "01-02 03:04:05.006 99999999999 12399 E Tag: text",
        "2025-01-02 03:04:05.006 12345 12399 E Tag: text",
        "01/02 03:04:05.006 12345 12399 E Tag: text",
        "01-02 03:04:05,006 12345 12399 E Tag: text",
        "01-02 03:04:05.0é 12345 12399 E Tag: text",
        "日本語日本語日本語 12345 12399 E Tag: text",
    ] {
        assert_eq!(log_parts(line), None, "{line:?}");
    }
    assert_eq!(log_stamp("01-02 03:04:05.006"), Some("01-02 03:04:05.006"), "the stamp alone is a stamp");
    assert_eq!(log_stamp("01-02 03:04:05.00"), None);
    assert_eq!(log_stamp("0١-02 03:04:05.006 x"), None, "digits of other scripts are not digits here");
}

#[test]
fn processes_started_and_crashes() {
    assert_eq!(started_process("Start proc 12:dev.app:sync/u0a1 for service x"), Some((12, "dev.app:sync")));
    assert_eq!(started_process("Start proc 12:dev.app"), Some((12, "dev.app")));
    assert_eq!(started_process("Start proc 12:dev.app for broadcast"), Some((12, "dev.app")));
    assert_eq!(started_process("Start proc dev.app for activity dev.app/.Main: pid=12 uid=1"), None);
    assert_eq!(started_process("Start proc 12:"), None);
    assert_eq!(started_process("Start proc 12: dev.app"), None);
    assert_eq!(started_process("Start proc 12:/u0a1"), None);
    assert_eq!(started_process("Start proc -1:dev.app/u0a1"), None);
    assert_eq!(started_process("Start proc 99999999999:dev.app/u0a1"), None);
    assert_eq!(started_process(" Start proc 12:dev.app/u0a1"), None);
    assert_eq!(started_process("Start proc "), None);
    assert_eq!(started_process(""), None);
    for level in "VDIWEFA ".chars() {
        assert_eq!(is_crash(level, "AndroidRuntime"), level == 'E', "{level}");
        assert_eq!(is_crash(level, "DEBUG"), matches!(level, 'F' | 'A'), "{level}");
        assert_eq!(is_crash(level, "libc"), matches!(level, 'F' | 'A'), "{level}");
        assert!(!is_crash(level, "") && !is_crash(level, "androidruntime") && !is_crash(level, "Debug"));
    }
}

#[test]
fn process_tables_with_noise() {
    assert_eq!(parse_processes(""), []);
    assert_eq!(parse_processes("PID NAME\n"), []);
    assert_eq!(parse_processes("error: device offline\n"), []);
    assert_eq!(parse_processes("123\n"), [], "an id with no name");
    assert_eq!(parse_processes("u0_a1 123\n"), []);
    assert_eq!(parse_processes("-1 x\n99999999999 y\n1.5 z\n"), []);
    let text = "  PID NAME\r\n    1 init\r\n\r\n  812 [kworker/0:1]\r\n 4321 dev.app:sync\r\ngarbage\r\n";
    assert_eq!(
        parse_processes(text),
        [(1, "init".into()), (812, "[kworker/0:1]".into()), (4321, "dev.app:sync".into())]
    );
    // The older table: user first, name last, whatever is between.
    let old = "USER     PID   PPID  VSIZE  RSS     WCHAN    PC         NAME\n\
                   root      1     0     8904   788   ffffffff 00000000 S /init\n\
                   u0_a123   4321  218   1.2G   90M   ffffffff 00000000 S dev.app\n";
    assert_eq!(parse_processes(old), [(1, "/init".into()), (4321, "dev.app".into())]);
}

#[test]
fn build_file_values() {
    let value = |text: &str| gradle_value(text, "applicationId");
    assert_eq!(value("applicationId(\"dev.app\")").as_deref(), Some("dev.app"));
    assert_eq!(value("applicationId=\"dev.app\"").as_deref(), Some("dev.app"));
    assert_eq!(value("\t\tapplicationId   =   'dev.app' // ours\r\n").as_deref(), Some("dev.app"));
    assert_eq!(value("applicationId = \"dev.日本\"").as_deref(), Some("dev.日本"));
    assert_eq!(value("applicationId = \"dev.app"), Some("dev.app".to_string()), "a quote left open");
    assert_eq!(value("applicationId = appId"), None, "a name, not a value");
    assert_eq!(value("applicationId = \"\""), None);
    assert_eq!(value("applicationId = \"${base}.app\""), None, "one that is worked out is not read");
    assert_eq!(value("applicationId"), None);
    assert_eq!(value("applicationId \u{1F600}"), None);
    assert_eq!(value("// applicationId = \"old\"\napplicationId = \"new\"").as_deref(), Some("new"));
    assert_eq!(value("testApplicationId = \"dev.test\""), None, "a longer key is another key");
    assert_eq!(value("applicationId = \"a\"\napplicationId = \"b\"").as_deref(), Some("a"), "the first one");
    assert_eq!(value(""), None);
}

#[test]
fn app_id_of_the_installed_module() {
    let root = std::env::temp_dir().join(format!("lightdroid-android-appid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::create_dir_all(root.join("feature/pay")).unwrap();
    std::fs::write(
        root.join("app/build.gradle.kts"),
        "android {\n  namespace = \"dev.ns\"\n  applicationId = \"dev.app\"\n}",
    )
    .unwrap();
    std::fs::write(root.join("feature/pay/build.gradle"), "android {\n  namespace 'dev.pay'\n}").unwrap();
    std::fs::write(root.join("build.gradle"), "// top\n").unwrap();
    assert_eq!(app_id(&root, ":app:installDebug").as_deref(), Some("dev.app"), "the id, not the namespace");
    assert_eq!(app_id(&root, "--offline :feature:pay:installDebug").as_deref(), Some("dev.pay"));
    assert_eq!(app_id(&root, "installDebug"), None, "the top build file names no app");
    assert_eq!(app_id(&root, ":missing:installDebug"), None);
    assert_eq!(app_id(&root, ""), None);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn modules_of_tasks() {
    assert_eq!(module_dir_of_task("  :app:installDebug  :lib:test").as_deref(), Some("app"), "the first task");
    assert_eq!(module_dir_of_task("app:installDebug").as_deref(), Some("app"));
    assert_eq!(module_dir_of_task(":installDebug").as_deref(), Some(""));
    assert_eq!(module_dir_of_task(":a:b:c:d").as_deref(), Some("a/b/c"));
    assert_eq!(module_dir_of_task("--offline -x"), None, "options only");
    assert_eq!(module_dir_of_task("-q"), None);
}
use crate::fuzz::Rng;

#[test]
fn gradle_or_command() {
    assert_eq!(gradle_args_of(":app:installDebug").as_deref(), Some(":app:installDebug"));
    assert_eq!(gradle_args_of("installDebug --offline").as_deref(), Some("installDebug --offline"));
    assert_eq!(gradle_args_of("./gradlew :app:installProdDebug").as_deref(), Some(":app:installProdDebug"));
    assert_eq!(gradle_args_of("-p app installDebug").as_deref(), Some("-p app installDebug"));
    assert_eq!(gradle_args_of("bazel mobile-install //app:app"), None);
    assert_eq!(gradle_args_of("./tools/install.sh debug"), None);
    assert_eq!(gradle_args_of("make install"), None);
    assert_eq!(gradle_args_of("  "), None);
}

#[test]
fn flavours_make_install_ambiguous() {
    let line = "  Cannot locate tasks that match ':app:installDebug' as task 'installDebug' is ambiguous in \
                    project ':app'. Candidates are: 'installDemoDebug', 'installDemoDebugAndroidTest', \
                    'installProdDebug', 'installProdDebugAndroidTest'.";
    let (asked, tasks) = ambiguous_task(line).unwrap();
    assert_eq!(asked, ":app:installDebug");
    assert_eq!(tasks, [":app:installDemoDebug", ":app:installProdDebug"]);
    assert_eq!(ambiguous_task("BUILD FAILED in 3s"), None);
}

#[test]
fn more_gradle_or_command() {
    assert_eq!(gradle_args_of("gradlew clean").as_deref(), Some("clean"));
    assert_eq!(gradle_args_of("./gradlew").as_deref(), Some(""));
    assert_eq!(
        gradle_args_of("  ./gradlew   :app:installDebug  --info ").as_deref(),
        Some(":app:installDebug  --info")
    );
    for task in ["build", "clean", "assemble", "check", "test", "bundle", "lint", "assembleRelease", "--stop"] {
        assert_eq!(gradle_args_of(task).as_deref(), Some(task));
    }
    for command in ["install", "gradle build", "adb install app.apk", "/usr/bin/gradlew build", "é", "日本 build"] {
        assert_eq!(gradle_args_of(command), None, "{command}");
    }
    assert_eq!(gradle_args_of(""), None);
}

#[test]
fn ambiguous_tasks_in_odd_shapes() {
    let said = |asked: &str, names: &str| {
        ambiguous_task(&format!(
            "Cannot locate tasks that match '{asked}' as task 'x' is ambiguous. Candidates are: {names}."
        ))
    };
    // No module in what was asked for: none in what is offered.
    assert_eq!(
        said("installDebug", "'installADebug', 'installBDebug'"),
        Some(("installDebug".into(), vec!["installADebug".into(), "installBDebug".into()]))
    );
    assert_eq!(said(":a:b:installDebug", "'installADebug'").unwrap().1, [":a:b:installADebug"]);
    // Only test variants to choose from: better than nothing.
    assert_eq!(said(":app:x", "'xAndroidTest', 'yAndroidTest'").unwrap().1, [":app:xAndroidTest", ":app:yAndroidTest"]);
    assert_eq!(said(":app:x", ""), None);
    assert_eq!(said(":app:x", "none in quotes"), None);
    assert_eq!(said(":app:x", "'cut off"), Some((":app:x".into(), vec![":app:cut off.".into()])));
    assert_eq!(ambiguous_task("Cannot locate tasks that match ':app:x"), None);
    assert_eq!(ambiguous_task("Candidates are: 'a', 'b'."), None);
    assert_eq!(ambiguous_task(""), None);
}

#[test]
fn fuzz_device_output_on_token_soup() {
    const PIECES: &[&str] = &[
        "12-10 01:23:45.678",
        "01-02 03:04:05.006",
        " ",
        "  ",
        "\t",
        "\n",
        "\r\n",
        "1234",
        "5678",
        "0",
        "-1",
        "99999999999",
        "V",
        "D",
        "I",
        "W",
        "E",
        "F",
        "A",
        "S",
        "Tag",
        "AndroidRuntime",
        "DEBUG",
        "libc",
        ":",
        ": ",
        "-",
        ".",
        "/",
        "Start proc ",
        "4321:dev.app/u0a1",
        " for ",
        "List of devices attached",
        "emulator-5554",
        "device",
        "offline",
        "model:",
        "Pixel_8",
        "PID",
        "NAME",
        "USER",
        "u0_a1",
        "applicationId",
        "namespace",
        "=",
        "(",
        ")",
        "\"",
        "'",
        "$",
        "dev.app",
        "Cannot locate tasks that match '",
        "Candidates are: ",
        ", ",
        ":app:installDebug",
        "installDebug",
        "./gradlew",
        "gradlew",
        "--offline",
        "é",
        "日本",
        "\u{1F600}",
        "\0",
    ];
    const SEED: u64 = 0xADB;
    let mut rng = Rng::new(SEED);
    for round in 0..3000 {
        let note = format!("seed {SEED:#x} round {round}");
        let mut text = rng.text(PIECES, 30);
        match rng.below(5) {
            0 => text = rng.damage(&text),
            1 => text = String::from_utf8_lossy(&rng.bytes(50)).to_string(),
            _ => {}
        }
        for line in text.lines() {
            let level = log_level(line);
            assert!(level.is_none_or(|c| "VDIWEFA".contains(c)), "{note}: {line:?}");
            let stamp = log_stamp(line);
            assert!(stamp.is_none_or(|s| s.len() == 18 && line.starts_with(s)), "{note}: {line:?}");
            if let Some(p) = log_parts(line) {
                assert_eq!((Some(p.stamp), Some(p.level)), (stamp, level), "{note}: {line:?}");
                assert!(line.contains(p.tag) && line.ends_with(p.message), "{note}: {line:?}");
                assert_eq!(p.tag, p.tag.trim(), "{note}: {line:?}");
                let _ = is_crash(p.level, p.tag);
                if let Some((_, name)) = started_process(p.message) {
                    assert!(!name.is_empty() && p.message.contains(name), "{note}: {line:?}");
                }
            }
            let _ = started_process(line);
            if let Some((asked, tasks)) = ambiguous_task(line) {
                assert!(!tasks.is_empty() && line.contains(&asked), "{note}: {line:?}");
            }
            if let Some(args) = gradle_args_of(line) {
                assert!(line.contains(&args), "{note}: {line:?}");
            }
            if let Some(dir) = module_dir_of_task(line) {
                assert!(!dir.contains(':'), "{note}: {dir:?} from {line:?}");
            }
        }
        for device in parse_devices(&text) {
            assert!(!device.serial.is_empty() && !device.state.is_empty(), "{note}: {text:?}");
            assert!(!device.label().is_empty(), "{note}");
        }
        for (_, name) in parse_processes(&text) {
            assert!(!name.is_empty() && !name.contains(char::is_whitespace), "{note}: {name:?} from {text:?}");
        }
        for key in ["applicationId", "namespace", ""] {
            if let Some(value) = gradle_value(&text, key) {
                assert!(!value.is_empty() && !value.contains('$') && text.contains(&value), "{note}: {text:?}");
            }
        }
    }
}

#[test]
fn a_resource_is_named_by_r_its_kind_and_its_name() {
    let text = "x.setSmallIcon(R.drawable.tuner_icon)\nval s = getString(R.string.app_name) + BR.string.no + R.id";
    let at = |word: &str, plus: usize| text[..text.find(word).unwrap()].chars().count() + plus;
    let found = |kind: &str, name: &str| Some((kind.to_string(), name.to_string()));
    for plus in [0, 5, "tuner_icon".len()] {
        assert_eq!(resource_at(text, at("tuner_icon", plus)), found("drawable", "tuner_icon"), "{plus}");
    }
    assert_eq!(resource_at(text, at("app_name", 3)), found("string", "app_name"));
    // The kind and the R themselves, another class ending in R, and plain names.
    for (word, plus) in
        [("drawable", 2), ("R.drawable", 0), ("no +", 1), ("setSmallIcon", 3), ("getString", 0), ("id", 2)]
    {
        assert_eq!(resource_at(text, at(word, plus)), None, "{word}");
    }
    assert_eq!(resource_at("", 0), None);
    assert_eq!(resource_at("R.drawable.é", 99), found("drawable", "é"));
    assert_eq!(resource_at("R..a", 4), None);
    assert_eq!(resource_at(".a", 2), None);
}

#[test]
fn a_resource_is_found_in_the_module_of_the_code() {
    let root = std::env::temp_dir().join(format!("lightdroid-res-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let put = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    };
    let code = put("app/src/main/java/a/Main.kt", "");
    let icon = put("app/src/main/res/drawable/icon.xml", "<vector/>");
    put("app/src/debug/res/drawable/icon.xml", "<vector/>");
    let dense = put("app/src/main/res/mipmap-hdpi/launcher.png", "");
    let only_debug = put("app/src/debug/res/layout/panel.xml", "<View/>");
    let values = put(
        "app/src/main/res/values/things.xml",
        "<resources>\n    <string name=\"app_name\">App</string>\n    <color name=\"app_name\">#fff</color>\n  \
         <style name=\"Theme.App\" parent=\"x\"/>\n    <item name=\"lift\" type=\"dimen\">2dp</item>\n    \
         <string-array name=\"days\"/>\n</resources>\n",
    );
    put("other/src/main/res/drawable/elsewhere.xml", "<vector/>");
    let find = |kind: &str, name: &str| find_resource(&code, kind, name);
    assert_eq!(find("drawable", "icon"), Some((icon, None)), "the main one first");
    assert_eq!(find("mipmap", "launcher"), Some((dense, None)));
    assert_eq!(find("layout", "panel"), Some((only_debug, None)));
    assert_eq!(find("string", "app_name"), Some((values.clone(), Some(2))));
    assert_eq!(find("color", "app_name"), Some((values.clone(), Some(3))));
    assert_eq!(find("style", "Theme_App"), Some((values.clone(), Some(4))));
    assert_eq!(find("dimen", "lift"), Some((values.clone(), Some(5))));
    assert_eq!(find("array", "days"), Some((values, Some(6))));
    for (kind, name) in [("drawable", "elsewhere"), ("drawable", "ico"), ("string", "app"), ("id", "icon"), ("", "")] {
        assert_eq!(find(kind, name), None, "{kind} {name}");
    }
    assert_eq!(find_resource(Path::new("/nowhere/Main.kt"), "drawable", "icon"), None);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn resources_named_in_code_and_in_xml() {
    let text = "import a.b.R as CoreR\nimport a.Foo as BarR\n";
    let of =
        |line: &str| code_resource(text, line, line.rfind('.').map_or(0, |p| p + 1)).map(|(k, n)| format!("{k}/{n}"));
    assert_eq!(of("f(R.string.title)").as_deref(), Some("string/title"));
    assert_eq!(of("a.b.R.id.é_1").as_deref(), Some("id/é_1"));
    assert_eq!(of("CoreR.color.red").as_deref(), Some("color/red"));
    for line in [
        "BarR.color.red",
        "r.string.title",
        "R().string.title",
        "string.title",
        ".title",
        "title",
        "",
        "R.string.",
        "R. string.x",
    ] {
        assert_eq!(of(line), None, "{line}");
    }
    let names = |line: &'static str, values| {
        xml_names(line, 1, values).into_iter().map(|n| (n.kind, n.name, n.col, n.declares)).collect::<Vec<_>>()
    };
    let one = |kind: &str, name, col, declares| vec![(kind.to_string(), name, col, declares)];
    assert_eq!(names("é a=\"@string/title\"", false), one("string", "title", 14, false));
    assert_eq!(names("a=\"@+id/title\"", false), one("id", "title", 9, true));
    assert_eq!(names("a=\"?attr/Theme.App\"", false), one("attr", "Theme.App", 10, false));
    assert_eq!(names("a=\"@com.x:string/title\"", false), one("string", "title", 18, false));
    assert_eq!(names("a=\"@android:string/ok\" b=\"@null\" c=\"a@b/\" d=\"@{x/y}\"", false), []);
    assert_eq!(names("<string-array name=\"days\">", true), one("array", "days", 21, true));
    assert_eq!(names("<item type=\"id\" name=\"x\"/>", true), one("id", "x", 23, true));
    assert_eq!(names("<item name=\"colorPrimary\">#fff</item>", true), []);
    assert_eq!(names("<string name=\"title\">", false), [], "only in a values file");
    assert_eq!(
        (module_dir("a/b/src/main/A.kt"), module_dir("a/res/values/x.xml"), module_dir("A.kt")),
        ("a/b", "a", "")
    );
    assert!(is_file_of("a/res/drawable-hdpi/icon.9.png", "drawable", "icon"));
    assert!(!is_file_of("a/res/drawable/icon.xml", "string", "icon") && !is_file_of("icon.xml", "drawable", "icon"));
}

#[test]
fn devices_are_checked_often_only_while_wanted() {
    let secs = std::time::Duration::from_secs;
    // Never checked yet: at once.
    assert!(devices_due(std::time::Duration::MAX, false, false));
    // Watched: every few seconds.
    assert!(!devices_due(secs(2), true, false));
    assert!(devices_due(DEVICES_WATCHED, true, false));
    // Not watched: rarely, unless asked.
    assert!(!devices_due(secs(10), false, false));
    assert!(devices_due(secs(10), false, true));
    assert!(devices_due(DEVICES_IDLE, false, false));
    assert!(DEVICES_IDLE >= DEVICES_WATCHED * 10);
}

#[test]
fn the_apk_of_the_variant_is_started_not_the_newest() {
    let dir = std::env::temp_dir().join(format!("lightdroid-apk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, hours) in [("demo/debug/a.apk", 3), ("demo/release/b.apk", 1), ("proDev/debug/c.apk", 2)] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        let file = std::fs::File::create(dir.join(path)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
    }
    let started = |args: &str| installed_apk(&dir, args).map(|p| p.file_name().unwrap().to_str().unwrap().to_string());
    assert_eq!(started(":app:installDemoDebug").as_deref(), Some("a.apk"));
    assert_eq!(started(":app:installDemoRelease --offline").as_deref(), Some("b.apk"));
    assert_eq!(started("clean installProDevDebug").as_deref(), Some("c.apk"));
    assert_eq!(started(":app:installOther").as_deref(), Some("b.apk"), "the newest, when none is spelled so");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tests_run_the_variant_install_uses() {
    let candidates =
        vec![":core:data:testDemoDebugUnitTest".to_string(), ":core:data:testProdDebugUnitTest".to_string()];
    let pick = |install: &str| same_variant(install, &candidates);
    assert_eq!(pick(":app:installDemoDebug").as_deref(), Some(":core:data:testDemoDebugUnitTest"));
    assert_eq!(pick("installProdDebug --offline").as_deref(), Some(":core:data:testProdDebugUnitTest"));
    // Both candidates are debug builds, so plain installDebug doesn't decide.
    assert_eq!(pick(":app:installDebug"), None);
    assert_eq!(pick("bazel run //app:install"), None);
    assert_eq!(pick(""), None);
}
