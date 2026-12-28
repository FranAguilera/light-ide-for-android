//! Android SDK integration: devices, emulators, and the build-install-launch
//! pipeline. Everything here runs on background threads and reports back
//! through [`Msg`].

use eframe::egui;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub enum Msg {
    Log(String),
    RunFinished(bool),
    Devices(Vec<Device>, Vec<String>),
    /// These three with the project they are about.
    IndexProgress(PathBuf, usize, usize),
    IndexFinished(PathBuf, Result<String, String>),
    /// Every file in the project, relative to its root.
    Files(PathBuf, Vec<String>),
    /// Recent projects, read again for their menu.
    Projects(Vec<crate::projects::Project>),
    /// Find in files: the query, the hits, and whether the list was cut short.
    TextResults(String, Vec<crate::edit::TextHit>, bool),
    /// The committed version of a file, read from git off the UI thread.
    Base(std::path::PathBuf, Option<String>),
    /// The library versions and minSdk a project's build files name.
    Versions(std::path::PathBuf, Vec<(&'static str, String)>),
    /// What Install can run in a project, by its build files.
    Install(std::path::PathBuf, Vec<crate::install::Choice>),
    /// The classes of a file that miss something they have to implement: the
    /// file, and the hash of the text this is about.
    Missing(std::path::PathBuf, u64, Vec<crate::problems::Mark>),
    /// Who last changed each line of a file, for the text with this hash.
    Blame(std::path::PathBuf, u64, Result<crate::git::Blame, String>),
    /// Find in Files as you type: which search this answers, its hits, and
    /// whether there are more.
    LiveResults(u64, Vec<crate::edit::TextHit>, bool),
    /// A file as it is on a branch, to compare the open one with: the file,
    /// the branch, and the text if the branch has the file.
    Compared(std::path::PathBuf, String, Option<String>),
    /// The commits to offer for comparing this file or folder with: the
    /// short id, how long ago, and the first line of the message of each.
    Commits(std::path::PathBuf, Vec<(String, String, String)>),
    /// The files that differ from this branch, or why git could not say.
    Changes(String, Result<Vec<(char, String)>, String>),
    /// Lines from `adb logcat` on the device with this serial number.
    Logcat(String, Vec<String>),
    /// `adb logcat` on that device ended, as when it is unplugged.
    LogcatEnded(String),
    /// The processes running on that device: id and name.
    Processes(String, Vec<(u32, String)>),
    /// What still uses the file about to be deleted: which search this answers.
    DeleteUses(u64, Vec<crate::safe_delete::Use>),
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

/// How often the device list is checked while something shows it or needs it.
pub const DEVICES_WATCHED: Duration = Duration::from_secs(3);
/// How often otherwise: each check starts `adb`, and there is no need to.
pub const DEVICES_IDLE: Duration = Duration::from_secs(30);

/// Says how keenly the device list is wanted; [`watch_devices`] reads it.
#[derive(Clone, Default)]
pub struct DeviceWatch {
    watched: Arc<AtomicBool>,
    asked: Arc<AtomicBool>,
}

impl DeviceWatch {
    /// Whether the device menu, Logcat or a run is showing or using the list.
    pub fn set_watched(&self, watched: bool) {
        self.watched.store(watched, Ordering::Relaxed);
    }

    /// Checks at once, and reports the list even when it has not changed.
    pub fn ask(&self) {
        self.asked.store(true, Ordering::Relaxed);
    }
}

/// Whether the device list is due for a check.
pub fn devices_due(since: Duration, watched: bool, asked: bool) -> bool {
    asked || since >= if watched { DEVICES_WATCHED } else { DEVICES_IDLE }
}

/// Checks adb in the background and reports when the device list changes,
/// or when asked to. The emulators are listed on every tenth check.
pub fn watch_devices(sdk: Sdk, watch: DeviceWatch, tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut last: Option<(Vec<Device>, Vec<String>)> = None;
        let mut checks = 0u32;
        let mut avds = Vec::new();
        let mut checked: Option<std::time::Instant> = None;
        loop {
            let since = checked.map_or(Duration::MAX, |at| at.elapsed());
            let asked = watch.asked.swap(false, Ordering::Relaxed);
            if !devices_due(since, watch.watched.load(Ordering::Relaxed), asked) {
                // Waiting starts nothing.
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            if asked || checks.is_multiple_of(10) {
                avds = sdk.avds();
            }
            checks += 1;
            let now = (sdk.devices(), avds.clone());
            checked = Some(std::time::Instant::now());
            if asked || last.as_ref() != Some(&now) {
                if tx.send(Msg::Devices(now.0.clone(), now.1.clone())).is_err() {
                    return;
                }
                ctx.request_repaint();
                last = Some(now);
            }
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

/// Where Android Studio is when it is installed the usual way.
fn studio_apps() -> Vec<PathBuf> {
    let mut apps = vec![PathBuf::from("/Applications/Android Studio.app")];
    if let Some(home) = std::env::var_os("HOME") {
        apps.push(PathBuf::from(home).join("Applications/Android Studio.app"));
    }
    apps
}

/// Whether this Mac has Android Studio: looked for once.
pub fn has_studio() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| studio_apps().iter().any(|app| app.is_dir()))
}

/// The JDK to run Gradle with. Like Android Studio, prefer its bundled JDK:
/// whatever `java` is first on the PATH is often too new for the project's
/// Gradle version. `LIGHTDROID_JAVA_HOME` overrides; `JAVA_HOME` is the last resort.
pub fn gradle_java_home() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("LIGHTDROID_JAVA_HOME").map(PathBuf::from) {
        return Some(home);
    }
    studio_apps()
        .into_iter()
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

/// The apk the tasks made, among those in the module's `outputs/apk`. Gradle
/// leaves one alone that has not changed, so the newest may be of another
/// variant: the folders of the right one, as `demo/debug`, spell its name.
fn installed_apk(dir: &Path, gradle_args: &str) -> Option<PathBuf> {
    let tasks = gradle_args.split_whitespace().filter_map(|a| a.rsplit(':').next()?.strip_prefix("install"));
    let variants: Vec<String> = tasks.map(str::to_lowercase).collect();
    let spelled = |apk: &Path| {
        let folders = apk.parent()?.strip_prefix(dir).ok()?;
        Some(folders.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<String>())
    };
    newest_apk(dir, &|apk| spelled(apk).is_some_and(|name| variants.contains(&name)))
        .or_else(|| newest_apk(dir, &|_| true))
}

fn newest_apk(dir: &Path, wanted: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "apk") && wanted(&p) {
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
        let mut words = crate::testrun::words(&req.gradle_args).into_iter();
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
                    None => Command::new(&program),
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
    let package = installed_apk(&apk_dir, &req.gradle_args).and_then(|apk| {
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

/// The candidate that matches the variant Install builds, so tests run the same
/// variant: `:app:installDemoDebug` picks `testDemoDebugUnitTest` over
/// `testProdDebugUnitTest`. `None` unless exactly one candidate matches.
pub fn same_variant(install_command: &str, candidates: &[String]) -> Option<String> {
    let variant = install_command
        .split([':', ' '])
        .find_map(|word| word.strip_prefix("install"))
        .filter(|variant| variant.starts_with(char::is_uppercase))?;
    let mut matching = candidates.iter().filter(|task| task.contains(variant));
    match (matching.next(), matching.next()) {
        (Some(task), None) => Some(task.clone()),
        _ => None,
    }
}

/// The resource the name at char `at` stands for, as `R.drawable.icon`
/// gives `("drawable", "icon")`: for the cursor anywhere in the last name.
pub fn resource_at(text: &str, at: usize) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let at = at.min(chars.len());
    let start = at - chars[..at].iter().rev().take_while(|c| word(c)).count();
    let end = at + chars[at..].iter().take_while(|c| word(c)).count();
    if start == end {
        return None;
    }
    // Before it: a dot, the kind, a dot, and an R that is a whole name.
    let before = &chars[..start];
    let kind_end = before.len().checked_sub(1).filter(|i| before[*i] == '.')?;
    let kind_start = kind_end - before[..kind_end].iter().rev().take_while(|c| word(c)).count();
    let r = kind_start.checked_sub(2)?;
    if kind_start == kind_end
        || before[r] != 'R'
        || before[r + 1] != '.'
        || r.checked_sub(1).is_some_and(|i| word(&before[i]))
    {
        return None;
    }
    Some((before[kind_start..kind_end].iter().collect(), chars[start..end].iter().collect()))
}

/// Where the resource `kind`/`name` is for the code in `file`: a file of
/// its module's `res` folders, or the line of a values file that names it.
/// The main source set is looked in first.
pub fn find_resource(file: &Path, kind: &str, name: &str) -> Option<(PathBuf, Option<u32>)> {
    let src = file.ancestors().find(|a| a.file_name().is_some_and(|n| n == "src") && a.parent().is_some())?;
    let sorted = |dir: &Path| {
        let mut found: Vec<PathBuf> =
            std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        found.sort();
        found
    };
    let mut sets = sorted(src);
    sets.sort_by_key(|set| set.file_name().is_none_or(|n| n != "main"));
    let folders: Vec<PathBuf> = sets.iter().flat_map(|set| sorted(&set.join("res"))).filter(|p| p.is_dir()).collect();
    let of = |folder: &Path, what: &str| {
        let named = folder.file_name().unwrap_or_default().to_string_lossy().to_string();
        named == what || named.starts_with(&format!("{what}-"))
    };
    // A file of its own, as a drawable or a layout.
    for folder in folders.iter().filter(|f| of(f, kind)) {
        if let Some(found) =
            sorted(folder).into_iter().find(|p| p.is_file() && p.file_stem().is_some_and(|s| s == name))
        {
            return Some((found, None));
        }
    }
    // A value, as a string: styles are written with dots for the underscores.
    let wanted = name.replace('.', "_");
    for folder in folders.iter().filter(|f| of(f, "values")) {
        for xml in sorted(folder).into_iter().filter(|p| p.extension().is_some_and(|e| e == "xml")) {
            let Ok(text) = std::fs::read_to_string(&xml) else { continue };
            for (i, line) in text.lines().enumerate() {
                let Some(tag) = line.trim_start().strip_prefix('<') else { continue };
                let tag_kind = tag.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or_default();
                let said = tag.split_once("name=\"").and_then(|(_, rest)| rest.split('"').next());
                let fits = tag_kind == kind
                    || (tag_kind == "item" && tag.contains(&format!("type=\"{kind}\"")))
                    || (kind == "array" && tag_kind.ends_with("-array"))
                    || (kind == "styleable" && tag_kind == "declare-styleable");
                if fits && said.is_some_and(|said| said.replace('.', "_") == wanted) {
                    return Some((xml, Some(i as u32 + 1)));
                }
            }
        }
    }
    None
}

/// The resource named at byte `at` of `line`, a line of the code `text`:
/// `R.string.title`, `a.b.R.string.title`, or `CoreR.string.title` when the
/// file imports an `R` by that name.
pub fn code_resource<'a>(text: &str, line: &'a str, at: usize) -> Option<(&'a str, &'a str)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let end = line[at..].find(|c| !word(c)).map_or(line.len(), |p| at + p);
    let mut parts = line[..at].strip_suffix('.')?.rsplitn(3, |c| !word(c));
    let (kind, class) = (parts.next()?, parts.next()?);
    // The two are one name: nothing but a dot between them.
    let dotted = line[..at - 1 - kind.len()].strip_suffix('.').is_some_and(|before| before.ends_with(class));
    let is_r = class == "R"
        || class.ends_with('R')
            && text.lines().any(|l| {
                l.trim()
                    .strip_prefix("import ")
                    .and_then(|l| l.split_once(" as "))
                    .is_some_and(|(path, alias)| alias.trim() == class && path.trim().ends_with(".R"))
            });
    (dotted && is_r && !kind.is_empty() && end > at).then(|| (kind, &line[at..end]))
}

/// A resource named in an XML file.
#[derive(Debug, PartialEq)]
pub struct XmlName<'a> {
    pub kind: String,
    pub name: &'a str,
    pub line: u32,
    pub col: u32,
    /// `<string name="title">` or `@+id/title`, not a use of it.
    pub declares: bool,
}

/// Every resource one line of XML names: `@string/title`, `?attr/title`,
/// `@+id/title`, and in a `values` file what its tag declares. Those of the
/// Android SDK are left out.
pub fn xml_names(line: &str, number: u32, values: bool) -> Vec<XmlName<'_>> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let col = |at: usize| line[..at].chars().count() as u32 + 1;
    let mut out = Vec::new();
    for (i, _) in line.match_indices(['@', '?']) {
        let rest = &line[i + 1..];
        let (new, rest) = rest.strip_prefix('+').map_or((false, rest), |rest| (true, rest));
        let Some(slash) = rest.find(|c| !word(c) && c != ':' && c != '.') else { continue };
        if !rest[slash..].starts_with('/') {
            continue;
        }
        let kind = match rest[..slash].rsplit_once(':') {
            Some(("android", _)) => continue,
            Some((_, kind)) => kind,
            None => &rest[..slash],
        };
        let name = &rest[slash + 1..];
        let name = &name[..name.find(|c| !word(c) && c != '.').unwrap_or(name.len())];
        if !kind.is_empty() && !name.is_empty() {
            let at = line.len() - rest.len() + slash + 1;
            out.push(XmlName { kind: kind.to_string(), name, line: number, col: col(at), declares: new });
        }
    }
    let tag = line.trim_start().strip_prefix('<').filter(|_| values);
    let named = line.find("name=\"").map(|p| p + 6).and_then(|at| Some((at, line[at..].split('"').next()?)));
    if let (Some(tag), Some((at, name))) = (tag, named) {
        let tag_kind = tag.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or_default();
        let kind = match tag_kind {
            "string" | "plurals" | "color" | "dimen" | "bool" | "integer" | "style" | "attr" | "array" | "id" => {
                tag_kind
            }
            "string-array" | "integer-array" => "array",
            "declare-styleable" => "styleable",
            // `<item name="colorPrimary">` in a style sets one, it declares none.
            _ => tag.split_once("type=\"").and_then(|(_, rest)| rest.split('"').next()).unwrap_or_default(),
        };
        if !kind.is_empty() && !name.is_empty() && !name.contains(':') {
            out.push(XmlName { kind: kind.to_string(), name, line: number, col: col(at), declares: true });
        }
    }
    out
}

/// The module a file belongs to: the folder that holds its `src` or `res`.
pub fn module_dir(rel: &str) -> &str {
    ["/src/", "/res/"].iter().find_map(|at| rel.find(at)).map_or("", |i| &rel[..i])
}

/// Whether `rel` is an XML file that can name a resource.
pub fn names_resources(rel: &str) -> bool {
    rel.ends_with(".xml") && (rel.contains("res/") || rel.ends_with("AndroidManifest.xml"))
}

/// Whether the file `rel` is itself the resource, as a drawable is.
pub fn is_file_of(rel: &str, kind: &str, name: &str) -> bool {
    let mut parts = rel.rsplit('/');
    let (Some(file), Some(folder), Some("res")) = (parts.next(), parts.next(), parts.next()) else { return false };
    folder.split('-').next() == Some(kind) && file.split('.').next() == Some(name)
}

#[cfg(test)]
#[path = "./android_test.rs"]
mod android_test;
