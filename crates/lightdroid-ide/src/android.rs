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
}

#[cfg(test)]
mod install_field {
    use super::*;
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
        for command in ["install", "gradle build", "adb install app.apk", "/usr/bin/gradlew build", "é", "日本 build"]
        {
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
        assert_eq!(
            said(":app:x", "'xAndroidTest', 'yAndroidTest'").unwrap().1,
            [":app:xAndroidTest", ":app:yAndroidTest"]
        );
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
}
