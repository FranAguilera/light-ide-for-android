//! Android SDK integration: devices, emulators, and the build-install-launch
//! pipeline. Everything here runs on background threads and reports back
//! through [`Msg`].

use eframe::egui;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub enum Msg {
    Log(String),
    RunFinished(bool),
    Devices(Vec<Device>, Vec<String>),
    IndexProgress(usize, usize),
    IndexFinished(Result<String, String>),
    /// Every file in the project, relative to its root.
    Files(Vec<String>),
    /// Find in files: the query, the hits, and whether the list was cut short.
    TextResults(String, Vec<crate::edit::TextHit>, bool),
    /// The committed version of a file, read from git off the UI thread.
    Base(std::path::PathBuf, Option<String>),
    /// Find in Files as you type: which search this answers, its hits, and
    /// whether there are more.
    LiveResults(u64, Vec<crate::edit::TextHit>, bool),
    /// A file as it is on a branch, to compare the open one with: the file,
    /// the branch, and the text if the branch has the file.
    Compared(std::path::PathBuf, String, Option<String>),
    /// The files that differ from this branch, or why git could not say.
    Changes(String, Result<Vec<(char, String)>, String>),
    /// Lines from `adb logcat` on the device with this serial number.
    Logcat(String, Vec<String>),
    /// `adb logcat` on that device ended, as when it is unplugged.
    LogcatEnded(String),
    /// The processes running on that device: id and name.
    Processes(String, Vec<(u32, String)>),
    /// Something outside the editor changed files in the project.
    FsChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub model: String,
    /// Set for running emulators.
    pub avd: Option<String>,
}

impl Device {
    pub fn label(&self) -> String {
        let name = self.avd.as_deref().unwrap_or(&self.model).replace('_', " ");
        if self.state == "device" {
            name
        } else {
            format!("{name} ({})", self.state)
        }
    }
}

#[derive(Clone)]
pub struct Sdk {
    pub root: PathBuf,
}

impl Sdk {
    /// `local.properties`, then the usual environment variables, then the
    /// default Android Studio location.
    pub fn find(project: &Path) -> Option<Sdk> {
        let from_props = std::fs::read_to_string(project.join("local.properties"))
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.trim().strip_prefix("sdk.dir=").map(|v| PathBuf::from(v.trim()))));
        let from_env = ["ANDROID_HOME", "ANDROID_SDK_ROOT"].iter().find_map(|k| std::env::var_os(k).map(PathBuf::from));
        let default = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Android/sdk"));
        [from_props, from_env, default]
            .into_iter()
            .flatten()
            .find(|p| p.join("platform-tools").exists())
            .map(|root| Sdk { root })
    }

    pub fn adb(&self) -> PathBuf {
        self.root.join("platform-tools/adb")
    }

    fn emulator(&self) -> PathBuf {
        self.root.join("emulator/emulator")
    }

    fn aapt2(&self) -> Option<PathBuf> {
        let mut versions: Vec<PathBuf> = std::fs::read_dir(self.root.join("build-tools"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("aapt2").exists())
            .collect();
        versions.sort();
        versions.pop().map(|p| p.join("aapt2"))
    }

    pub fn devices(&self) -> Vec<Device> {
        let Ok(out) = Command::new(self.adb()).args(["devices", "-l"]).output() else {
            return Vec::new();
        };
        parse_devices(&String::from_utf8_lossy(&out.stdout))
            .into_iter()
            .map(|mut d| {
                if d.serial.starts_with("emulator-") && d.state == "device" {
                    d.avd = Command::new(self.adb())
                        .args(["-s", &d.serial, "emu", "avd", "name"])
                        .output()
                        .ok()
                        .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(|l| l.trim().to_string()))
                        .filter(|n| !n.is_empty() && n != "OK");
                }
                d
            })
            .collect()
    }

    pub fn avds(&self) -> Vec<String> {
        let Ok(out) = Command::new(self.emulator()).arg("-list-avds").output() else {
            return Vec::new();
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.contains(' ') && !l.contains('|'))
            .map(str::to_string)
            .collect()
    }

    /// Starts an emulator and leaves it running independently of this app.
    pub fn start_avd(&self, name: &str) -> std::io::Result<()> {
        Command::new(self.emulator())
            .args(["-avd", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }
}

/// A running `adb logcat`. Dropping it stops the process.
pub struct Logcat {
    pub serial: String,
    child: Child,
}

impl Drop for Logcat {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Sdk {
    /// Streams the device's log. `since` is the time stamp of the last line
    /// already shown, to carry on from there; without it the stream starts
    /// with the most recent lines.
    pub fn logcat(
        &self,
        serial: &str,
        since: Option<&str>,
        tx: Sender<Msg>,
        ctx: egui::Context,
    ) -> std::io::Result<Logcat> {
        let mut child = Command::new(self.adb())
            .args(["-s", serial, "logcat", "-v", "threadtime", "-T", since.unwrap_or("300")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(out) = child.stdout.take() else { return Err(std::io::Error::other("adb logcat has no output")) };
        let serial = serial.to_string();
        let logcat = Logcat { serial: serial.clone(), child };
        std::thread::spawn(move || {
            let mut reader = BufReader::with_capacity(64 * 1024, out);
            let (mut batch, mut raw) = (Vec::new(), Vec::new());
            loop {
                raw.clear();
                // Log lines are not always valid UTF-8.
                let more = reader.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0);
                if more {
                    batch.push(String::from_utf8_lossy(&raw).trim_end_matches(['\n', '\r']).to_string());
                }
                // Hand lines over in batches: once nothing more is waiting.
                if !batch.is_empty() && (!more || reader.buffer().is_empty() || batch.len() >= 2000) {
                    if tx.send(Msg::Logcat(serial.clone(), std::mem::take(&mut batch))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                if !more {
                    let _ = tx.send(Msg::LogcatEnded(serial));
                    ctx.request_repaint();
                    return;
                }
            }
        });
        Ok(logcat)
    }
}

impl Sdk {
    /// Asks the device which processes are running, off the UI thread: the
    /// log names a process only by its id.
    pub fn processes(&self, serial: &str, tx: Sender<Msg>, ctx: egui::Context) {
        let (adb, serial) = (self.adb(), serial.to_string());
        std::thread::spawn(move || {
            let ps = |args: &[&str]| {
                let out = Command::new(&adb)
                    .args(["-s", &serial, "shell", "ps"])
                    .args(args)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output();
                out.map(|o| parse_processes(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
            };
            let mut found = ps(&["-A", "-o", "PID,NAME"]);
            if found.is_empty() {
                // Before Android 8, plain `ps` lists everything.
                found = ps(&[]);
            }
            let _ = tx.send(Msg::Processes(serial, found));
            ctx.request_repaint();
        });
    }
}

/// The output of `ps` on a device: the id is the first column, or the second
/// after a user name, and the name is the last.
pub fn parse_processes(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|line| {
            let mut cols = line.split_whitespace();
            let first = cols.next()?;
            let pid = first.parse().ok().or_else(|| cols.next()?.parse().ok())?;
            Some((pid, cols.last()?.to_string()))
        })
        .collect()
}

/// A `logcat -v threadtime` line taken apart.
#[derive(Debug, PartialEq, Eq)]
pub struct LogParts<'a> {
    pub stamp: &'a str,
    pub pid: u32,
    pub level: char,
    pub tag: &'a str,
    pub message: &'a str,
}

pub fn log_parts(line: &str) -> Option<LogParts<'_>> {
    fn word(s: &str) -> Option<(&str, &str)> {
        let s = s.trim_start();
        let end = s.find(char::is_whitespace).unwrap_or(s.len());
        (end > 0).then(|| s.split_at(end))
    }
    let stamp = log_stamp(line)?;
    let (pid, rest) = word(&line[stamp.len()..])?;
    let (_tid, rest) = word(rest)?;
    let (level, rest) = word(rest)?;
    let level = log_level(line).filter(|c| level.starts_with(*c))?;
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let (tag, message) = rest.split_once(": ").unwrap_or((rest.trim_end_matches(':'), ""));
    Some(LogParts { stamp, pid: pid.parse().ok()?, level, tag: tag.trim(), message })
}

/// The process the system says it started, from its own log line
/// (`Start proc 1234:com.app/u0a1 for …`).
pub fn started_process(message: &str) -> Option<(u32, &str)> {
    let (pid, rest) = message.strip_prefix("Start proc ")?.split_once(':')?;
    let name = rest.split(['/', ' ']).next().filter(|n| !n.is_empty())?;
    Some((pid.parse().ok()?, name))
}

/// Whether a line belongs to a crash report: an uncaught exception, or a
/// native crash and its dump.
pub fn is_crash(level: char, tag: &str) -> bool {
    matches!((tag, level), ("AndroidRuntime", 'E') | ("DEBUG" | "libc", 'F' | 'A'))
}

/// The application id of the module the install task builds, read from its
/// build file: what its processes are called on the device.
pub fn app_id(project: &Path, gradle_args: &str) -> Option<String> {
    let module = project.join(module_dir_of_task(gradle_args).unwrap_or_default());
    let text =
        ["build.gradle.kts", "build.gradle"].iter().find_map(|f| std::fs::read_to_string(module.join(f)).ok())?;
    gradle_value(&text, "applicationId").or_else(|| gradle_value(&text, "namespace"))
}

/// `key = "value"`, `key "value"` or `key("value")` in a build file.
pub fn gradle_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?;
        let rest = rest.strip_prefix([' ', '=', '('])?.trim_start_matches([' ', '=', '(']);
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value = rest[1..].split(quote).next()?;
        (!value.is_empty() && !value.contains('$')).then(|| value.to_string())
    })
}

/// The level of a `logcat -v threadtime` line: one of `VDIWEFA`.
pub fn log_level(line: &str) -> Option<char> {
    let level = line.split_whitespace().nth(4)?;
    let mut chars = level.chars();
    chars.next().filter(|c| chars.next().is_none() && "VDIWEFA".contains(*c))
}

/// The time stamp a `threadtime` line starts with, as `logcat -T` takes it.
pub fn log_stamp(line: &str) -> Option<&str> {
    let stamp = line.get(..18)?;
    let shape = stamp.bytes().enumerate().all(|(i, b)| match i {
        2 => b == b'-',
        5 => b == b' ',
        8 | 11 => b == b':',
        14 => b == b'.',
        _ => b.is_ascii_digit(),
    });
    shape.then_some(stamp)
}

pub fn parse_devices(text: &str) -> Vec<Device> {
    text.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?.to_string();
            let state = parts.next()?.to_string();
            let model = parts.find_map(|p| p.strip_prefix("model:")).map_or_else(|| serial.clone(), str::to_string);
            Some(Device { serial, state, model, avd: None })
        })
        .collect()
}

/// Polls adb in the background and reports when the device list changes.
pub fn watch_devices(sdk: Sdk, tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut last: Option<(Vec<Device>, Vec<String>)> = None;
        let mut tick = 0u32;
        let mut avds = Vec::new();
        loop {
            if tick.is_multiple_of(10) {
                avds = sdk.avds();
            }
            tick += 1;
            let now = (sdk.devices(), avds.clone());
            if last.as_ref() != Some(&now) {
                if tx.send(Msg::Devices(now.0.clone(), now.1.clone())).is_err() {
                    return;
                }
                ctx.request_repaint();
                last = Some(now);
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

/// Handle used to stop a running build.
#[derive(Clone, Default)]
pub struct RunHandle(Arc<Mutex<Option<Child>>>);

impl RunHandle {
    pub fn stop(&self) {
        if let Some(child) = self.0.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}

pub struct RunRequest {
    pub project: PathBuf,
    pub sdk: Option<Sdk>,
    pub serial: Option<String>,
    /// Gradle arguments, e.g. `:app:installDebug`.
    pub gradle_args: String,
}

/// The JDK to run Gradle with. Like Android Studio, prefer its bundled JDK:
/// whatever `java` is first on the PATH is often too new for the project's
/// Gradle version. `LIGHTDROID_JAVA_HOME` overrides; `JAVA_HOME` is the last resort.
pub fn gradle_java_home() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("LIGHTDROID_JAVA_HOME").map(PathBuf::from) {
        return Some(home);
    }
    let mut apps = vec![PathBuf::from("/Applications/Android Studio.app")];
    if let Some(home) = std::env::var_os("HOME") {
        apps.push(PathBuf::from(home).join("Applications/Android Studio.app"));
    }
    apps.into_iter()
        .map(|app| app.join("Contents/jbr/Contents/Home"))
        .find(|jbr| jbr.join("bin/java").exists())
        .or_else(|| std::env::var_os("JAVA_HOME").map(PathBuf::from))
}

fn stream(mut cmd: Command, handle: &RunHandle, log: &(dyn Fn(String) + Sync)) -> bool {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log(format!("could not start {:?}: {e}", cmd.get_program()));
            return false;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *handle.0.lock().unwrap() = Some(child);
    std::thread::scope(|s| {
        if let Some(err) = stderr {
            s.spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    log(line);
                }
            });
        }
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                log(line);
            }
        }
    });
    let child = handle.0.lock().unwrap().take();
    child.and_then(|mut c| c.wait().ok()).is_some_and(|s| s.success())
}

fn newest_apk(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "apk") {
                if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                    if best.as_ref().is_none_or(|b| t > b.0) {
                        best = Some((t, p));
                    }
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// `:app:installDebug` -> `app`; `installDebug` -> `` (root project).
pub fn module_dir_of_task(gradle_args: &str) -> Option<String> {
    let task = gradle_args.split_whitespace().find(|a| !a.starts_with('-'))?;
    let module = task.rsplit_once(':').map_or("", |(m, _)| m);
    Some(module.trim_start_matches(':').replace(':', "/"))
}

/// Runs Gradle, then starts the installed app on the device.
pub fn run(req: RunRequest, handle: RunHandle, tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let log = |line: String| {
            let _ = tx.send(Msg::Log(line));
            ctx.request_repaint();
        };
        let ok = run_inner(&req, &handle, &log);
        let _ = tx.send(Msg::RunFinished(ok));
        ctx.request_repaint();
    });
}

/// Runs one command line in the project and streams its output, for tests.
/// `results` is asked for the lines that sum up the run once it is over.
/// Reads the Install field. It holds either Gradle tasks for the project's
/// wrapper (`:app:installDebug`, the default) or a whole command for another
/// build tool (`bazel mobile-install //app:app`). Returns the Gradle
/// arguments when it is the former.
pub fn gradle_args_of(line: &str) -> Option<String> {
    let line = line.trim();
    let first = line.split_whitespace().next()?;
    if first == "./gradlew" || first == "gradlew" {
        return Some(line[first.len()..].trim().to_string());
    }
    // A task path, an option, or a task name such as installDebug.
    let task = first.starts_with(':')
        || first.starts_with('-')
        || (first.chars().all(|c| c.is_ascii_alphanumeric())
            && (first.chars().any(|c| c.is_ascii_uppercase())
                || ["build", "clean", "assemble", "check", "test", "bundle", "lint"].contains(&first)));
    task.then(|| line.to_string())
}

/// `done` is the pair of words for the last line: (it worked, it did not).
pub fn run_command(
    req: RunRequest,
    done: (&'static str, &'static str),
    results: impl FnOnce() -> Vec<String> + Send + 'static,
    handle: RunHandle,
    tx: Sender<Msg>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let log = |line: String| {
            let _ = tx.send(Msg::Log(line));
            ctx.request_repaint();
        };
        let mut words = req.gradle_args.split_whitespace();
        let ok = match words.next() {
            None => {
                log("no test command set".to_string());
                false
            }
            Some(program) => {
                log(format!("> {}", req.gradle_args));
                // `./gradlew` means the one in the project.
                let mut cmd = match program.strip_prefix("./") {
                    Some(local) => Command::new(req.project.join(local)),
                    None => Command::new(program),
                };
                cmd.args(words).current_dir(&req.project);
                if let Some(serial) = &req.serial {
                    cmd.env("ANDROID_SERIAL", serial);
                }
                if let Some(sdk) = &req.sdk {
                    cmd.env("ANDROID_HOME", &sdk.root);
                }
                if program.ends_with("gradlew") {
                    if let Some(java) = gradle_java_home() {
                        cmd.env("JAVA_HOME", java);
                    }
                }
                let started = std::time::Instant::now();
                let ok = stream(cmd, &handle, &log);
                for line in results() {
                    log(line);
                }
                let verdict = if ok { done.0 } else { done.1 };
                log(format!("{verdict} in {:.0}s", started.elapsed().as_secs_f64()));
                ok
            }
        };
        let _ = tx.send(Msg::RunFinished(ok));
        ctx.request_repaint();
    });
}

fn run_inner(req: &RunRequest, handle: &RunHandle, log: &(dyn Fn(String) + Sync)) -> bool {
    let gradlew = req.project.join("gradlew");
    if !gradlew.exists() {
        log(format!("no gradlew in {}", req.project.display()));
        return false;
    }
    let args: Vec<&str> = req.gradle_args.split_whitespace().collect();
    if args.is_empty() {
        log("no Gradle task set".to_string());
        return false;
    }
    log(format!("> ./gradlew {}", args.join(" ")));
    let mut cmd = Command::new(&gradlew);
    cmd.args(&args).current_dir(&req.project);
    if let Some(serial) = &req.serial {
        cmd.env("ANDROID_SERIAL", serial);
    }
    if let Some(sdk) = &req.sdk {
        cmd.env("ANDROID_HOME", &sdk.root);
    }
    match gradle_java_home() {
        Some(java) => {
            log(format!("> using JDK {}", java.display()));
            cmd.env("JAVA_HOME", java);
        }
        None => log("> no JDK configured; Gradle will use whatever `java` it finds".to_string()),
    }
    let started = std::time::Instant::now();
    if !stream(cmd, handle, log) {
        log(format!("Build failed after {:.0}s", started.elapsed().as_secs_f64()));
        return false;
    }
    log(format!("Build finished in {:.0}s", started.elapsed().as_secs_f64()));

    if !args.iter().any(|a| a.rsplit(':').next().is_some_and(|t| t.starts_with("install"))) {
        return true;
    }
    // Find out which app was just installed and start it.
    let Some(sdk) = &req.sdk else {
        log("Android SDK not found; app installed but not started".to_string());
        return true;
    };
    let module = module_dir_of_task(&req.gradle_args).unwrap_or_default();
    let apk_dir = req.project.join(&module).join("build/outputs/apk");
    let package = newest_apk(&apk_dir).and_then(|apk| {
        let out = Command::new(sdk.aapt2()?).args(["dump", "packagename"]).arg(&apk).output().ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!name.is_empty()).then_some(name)
    });
    let Some(package) = package else {
        log(format!("Installed, but could not read the app id from {}", apk_dir.display()));
        return true;
    };
    log(format!("> starting {package}"));
    let mut adb = Command::new(sdk.adb());
    if let Some(serial) = &req.serial {
        adb.args(["-s", serial]);
    }
    adb.args(["shell", "monkey", "-p", &package, "-c", "android.intent.category.LAUNCHER", "1"]);
    match adb.output() {
        Ok(o) if o.status.success() => {
            log(format!("Started {package}"));
            true
        }
        Ok(o) => {
            log(String::from_utf8_lossy(&o.stderr).trim().to_string());
            false
        }
        Err(e) => {
            log(format!("adb failed: {e}"));
            false
        }
    }
}

/// Reads Gradle's complaint that a task name matches several tasks, which is
/// what `:app:installDebug` gets in a project with product flavours. Returns
/// the task as it was asked for and the full names it could have meant, with
/// the `…AndroidTest` variants left out when there is anything else.
pub fn ambiguous_task(line: &str) -> Option<(String, Vec<String>)> {
    let asked = line.split_once("Cannot locate tasks that match '")?.1.split_once('\'')?.0;
    let listed = line.split_once("Candidates are: ")?.1;
    let names: Vec<&str> = listed.split('\'').skip(1).step_by(2).collect();
    let apps: Vec<&str> = names.iter().copied().filter(|n| !n.ends_with("AndroidTest")).collect();
    let names = if apps.is_empty() { names } else { apps };
    let prefix = asked.rfind(':').map_or("", |at| &asked[..=at]);
    (!names.is_empty()).then(|| (asked.to_string(), names.iter().map(|n| format!("{prefix}{n}")).collect()))
}

#[cfg(test)]
mod tests {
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
        assert_eq!(
            started_process("Start proc 4321:dev.app.debug/u0a123 for top-activity"),
            Some((4321, "dev.app.debug"))
        );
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
}

#[cfg(test)]
mod install_field {
    use super::gradle_args_of;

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
        let (asked, tasks) = super::ambiguous_task(line).unwrap();
        assert_eq!(asked, ":app:installDebug");
        assert_eq!(tasks, [":app:installDemoDebug", ":app:installProdDebug"]);
        assert_eq!(super::ambiguous_task("BUILD FAILED in 3s"), None);
    }
}
