//! OpenIDEA's run configurations: the programs it can start for the project
//! folders picked in Settings, listed and started from the Run tab.
//!
//! The list comes from OpenIDEA's own built-in MCP server. It writes how to
//! reach it (address, port, token, pid) to `mcp/server.json` in its settings
//! folder while it runs; without that file, or with OpenIDEA closed, the
//! folders simply say so.
//!
//! A started program is followed by its processes: the ones OpenIDEA's
//! process gained while the call ran. While any is alive the Run tab shows it
//! as running, and can stop it through the same server.

pub mod panel;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{CloseHandle, UNICODE_STRING};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess};

use crate::events::{AppEvent, EventSender};
use crate::i18n::tr;
use crate::net::{self, Net};

const PROTOCOL: &str = "2025-06-18";
/// In OpenIDEA's settings folder (under `%APPDATA%`), where its MCP server's
/// address, port, token and process id are kept while it runs.
const SERVER_FILE: &str = r"ai.l0ng.openidea\mcp\server.json";
/// How often the processes of a started program are looked at.
const WATCH_EVERY: Duration = Duration::from_millis(900);
/// How many short waits for the started program's processes to appear (a
/// program that ends before that is simply finished already).
const WATCH_TRIES: u32 = 4;
const WATCH_STEP: Duration = Duration::from_millis(150);

/// One program OpenIDEA can start.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RunConfig {
    pub name: String,
    /// What it runs: `pnpm run dev`, `java -cp ...`, and so on.
    #[serde(rename = "commandLine", default)]
    pub command: String,
    /// Its kind: `npm`, `spring-boot`, `maven`, ...
    #[serde(default)]
    pub description: String,
    /// Where it runs, relative to the project folder or absolute; none means
    /// the project folder itself.
    #[serde(rename = "workingDirectory", default)]
    pub working_directory: Option<String>,
}

/// A configuration OpenIDEA is running now, found among its own processes
/// (started before this island began, or from OpenIDEA's own window).
#[derive(Clone, Debug, PartialEq)]
pub struct FoundRun {
    pub name: String,
    /// Its processes: the one that runs it and all of its descendants.
    pub pids: Vec<u32>,
}

/// What a project folder has to show: its programs, or why there are none.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRuns {
    pub path: String,
    pub configs: Vec<RunConfig>,
    pub error: Option<String>,
    /// Its configurations found running in OpenIDEA when the list was asked for.
    pub running: Vec<FoundRun>,
}

/// A program OpenIDEA started, and what was seen of its processes.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchInfo {
    /// OpenIDEA's name for the run, which `stop_run` takes; none once it ended.
    pub run_id: Option<i64>,
    /// Its processes: OpenIDEA's descendants that were not there before the
    /// call and are still alive.
    pub pids: Vec<u32>,
    /// Whether OpenIDEA's own process id was known, so its new processes could
    /// be told apart.
    pub watched: bool,
    /// Set when the program ended before the call returned.
    pub exit_code: Option<i64>,
}

/// Sent to the Run tab from the background threads.
#[derive(Debug)]
pub enum News {
    /// Every folder has been asked (or none could be, and carries why).
    Configs(Vec<ProjectRuns>),
    /// A program was asked to start, and how that went.
    Launched { path: String, name: String, result: Result<LaunchInfo, String> },
    /// Every process of a started program has ended; `run_id` is the run
    /// OpenIDEA gave it, so an old program's end isn't taken for a new one's.
    Exited { path: String, name: String, run_id: Option<i64> },
    /// A running program was asked to stop (`true`: it is still stopping).
    Stopped { path: String, name: String, result: Result<bool, String> },
}

/// Asks OpenIDEA what each of `folders` can run, in the background, and
/// which of those programs its own processes are running now.
pub fn refresh(tx: EventSender, folders: Vec<String>) {
    net::spawn("run-configs", move || {
        let mut mcp = Mcp::connect();
        let ide_pid = mcp.as_ref().map(|c| c.pid).unwrap_or(0);
        let procs = if ide_pid != 0 { openidea_processes(ide_pid) } else { Vec::new() };
        let mut out = Vec::with_capacity(folders.len());
        for path in folders {
            let (configs, error) = match &mut mcp {
                Ok(client) => match list(client, &path) {
                    Ok(configs) => (configs, None),
                    Err(e) => (Vec::new(), Some(e)),
                },
                Err(_) => (Vec::new(), Some(tr("OpenIDEA isn't running, or its MCP server is off.").to_string())),
            };
            let running = if configs.is_empty() || procs.is_empty() { Vec::new() } else { detect_running(&configs, &procs) };
            out.push(ProjectRuns { path, configs, error, running });
        }
        tx.send(AppEvent::Launcher(News::Configs(out)));
    });
}

/// Starts `name` of the project at `path` through OpenIDEA, in the background;
/// once started, follows its processes and says when they have all ended.
pub fn launch(tx: EventSender, path: String, name: String) {
    net::spawn("run-launch", move || {
        let ask = || -> Result<(LaunchInfo, Vec<u32>), String> {
            let mut client = Mcp::connect().map_err(|_| tr("OpenIDEA isn't running, or its MCP server is off.").to_string())?;
            let can_watch = client.pid != 0;
            let before = if can_watch { descendants(client.pid) } else { Vec::new() };
            let text = client.tool(
                "execute_run_configuration",
                &json!({ "projectPath": path, "configurationName": name, "waitForExit": false }),
            )?;
            let answer = parse_launch(&text)?;
            let mut pids = Vec::new();
            if answer.exit_code.is_none() {
                // The children OpenIDEA gained while the program started are its own.
                for _ in 0..WATCH_TRIES {
                    if can_watch {
                        pids = descendants(client.pid).into_iter().filter(|p| !before.contains(p)).collect();
                        let table = process_table();
                        pids.retain(|p| table.iter().any(|(q, _)| q == p));
                    }
                    if !pids.is_empty() || !can_watch {
                        break;
                    }
                    std::thread::sleep(WATCH_STEP);
                }
            }
            let info = LaunchInfo { run_id: answer.run_id, pids: pids.clone(), watched: can_watch, exit_code: answer.exit_code };
            Ok((info, pids))
        };
        match ask() {
            Ok((info, pids)) => {
                let run_id = info.run_id;
                tx.send(AppEvent::Launcher(News::Launched { path: path.clone(), name: name.clone(), result: Ok(info) }));
                if !pids.is_empty() {
                    while any_alive(&pids) {
                        std::thread::sleep(WATCH_EVERY);
                    }
                    tx.send(AppEvent::Launcher(News::Exited { path, name, run_id }));
                }
            }
            Err(why) => {
                tx.send(AppEvent::Launcher(News::Launched { path, name, result: Err(why) }));
            }
        }
    });
}

/// Stops the run OpenIDEA started under `run_id`, in the background.
pub fn stop(tx: EventSender, path: String, name: String, run_id: i64) {
    net::spawn("run-stop", move || {
        let result = (|| -> Result<bool, String> {
            let mut client = Mcp::connect().map_err(|_| tr("OpenIDEA isn't running, or its MCP server is off.").to_string())?;
            let text = client.tool("stop_run", &json!({ "runId": run_id }))?;
            Ok(parse_stop(&text))
        })();
        tx.send(AppEvent::Launcher(News::Stopped { path, name, result }));
    });
}

/// The working folder of `config` in `project`.
pub fn run_dir(project: &str, config: &RunConfig) -> String {
    match config.working_directory.as_deref().map(str::trim) {
        Some(dir) if !dir.is_empty() => {
            let p = PathBuf::from(dir);
            if p.is_absolute() { p } else { Path::new(project).join(p) }
        }
        _ => PathBuf::from(project),
    }
    .to_string_lossy()
    .into_owned()
}

/// The command to run locally, `${classpath}` filled with `jar`. None when
/// the command still has a placeholder this side cannot fill.
pub fn local_command(config: &RunConfig, jar: Option<&str>) -> Option<String> {
    let mut cmd = config.command.clone();
    if cmd.contains("${classpath}") {
        let jar = jar?;
        let quoted = if jar.contains(' ') { format!("\"{jar}\"") } else { jar.to_string() };
        cmd = cmd.replace("'${classpath}'", &quoted).replace("\"${classpath}\"", &quoted).replace("${classpath}", &quoted);
    }
    (!cmd.contains("${")).then_some(cmd)
}

/// The classpath jar OpenIDEA gave a running Java program (`-cp …\openidea\classpath\….jar`).
pub fn classpath_jar(pids: &[u32]) -> Option<String> {
    for &pid in pids {
        let Some(cmd) = command_line(pid) else { continue };
        let words = words(&cmd);
        for (i, w) in words.iter().enumerate() {
            if w.eq_ignore_ascii_case("-cp") || w.eq_ignore_ascii_case("-classpath") {
                if let Some(next) = words.get(i + 1)
                    && next.to_ascii_lowercase().ends_with(".jar")
                    && Path::new(next).exists()
                {
                    return Some(next.clone());
                }
            }
        }
    }
    None
}

/// Windows' flag for a console program started without a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts `command` in `cwd` here, without OpenIDEA's confirmation, and
/// follows its processes like one OpenIDEA started.
pub fn launch_local(tx: EventSender, path: String, name: String, command: String, cwd: String) {
    net::spawn("run-launch-local", move || {
        let mut cmd = Command::new("cmd.exe");
        cmd.arg("/C").arg(&command).current_dir(&cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                tx.send(AppEvent::Launcher(News::Launched { path, name, result: Err(e.to_string()) }));
                return;
            }
        };
        let root = child.id();
        let mut below = Vec::new();
        for _ in 0..WATCH_TRIES {
            below = descendants(root);
            if !below.is_empty() {
                break;
            }
            std::thread::sleep(WATCH_STEP);
        }
        let mut pids = vec![root];
        pids.extend(below);
        pids.sort_unstable();
        pids.dedup();
        let alive = process_table().iter().any(|(p, _)| *p == root);
        if !alive && pids.len() == 1 {
            // Ended before it started anything: finished (or failed to start).
            let _ = tx.send(AppEvent::Launcher(News::Launched { path, name, result: Ok(LaunchInfo { run_id: None, pids: Vec::new(), watched: true, exit_code: Some(0) }) }));
            return;
        }
        tx.send(AppEvent::Launcher(News::Launched { path: path.clone(), name: name.clone(), result: Ok(LaunchInfo { run_id: None, pids: pids.clone(), watched: true, exit_code: None }) }));
        while any_alive(&pids) {
            std::thread::sleep(WATCH_EVERY);
        }
        drop(child);
        tx.send(AppEvent::Launcher(News::Exited { path, name, run_id: None }));
    });
}

/// Keeps a program found running under watch: says when all its processes
/// have ended.
pub fn watch(tx: EventSender, path: String, name: String, pids: Vec<u32>) {
    if pids.is_empty() {
        return;
    }
    net::spawn("run-watch", move || {
        while any_alive(&pids) {
            std::thread::sleep(WATCH_EVERY);
        }
        tx.send(AppEvent::Launcher(News::Exited { path, name, run_id: None }));
    });
}

/// Stops a program found running that has no run id of ours: ends its
/// processes, waits for them to go, and says it has ended.
pub fn stop_local(tx: EventSender, path: String, name: String, pids: Vec<u32>) {
    net::spawn("run-stop-local", move || {
        for _ in 0..20 {
            for &pid in &pids {
                terminate(pid);
            }
            if !any_alive(&pids) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        tx.send(AppEvent::Launcher(News::Exited { path, name, run_id: None }));
    });
}

fn terminate(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
        }
    }
}

/// A process below OpenIDEA and the command line it was started with.
#[derive(Clone, Debug)]
struct Proc {
    pid: u32,
    ppid: u32,
    cmd: String,
}

/// The command line `pid` was started with. `NtQueryInformationProcess`
/// writes a UNICODE_STRING at the start of the buffer and its text right
/// after it, so the two are given in one block.
fn command_line(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut raw = vec![0u8; size_of::<UNICODE_STRING>() + 65_536];
        let mut got = 0u32;
        let status = NtQueryInformationProcess(h, ProcessCommandLineInformation, raw.as_mut_ptr().cast(), raw.len() as u32, &mut got);
        let _ = CloseHandle(h);
        if status.0 < 0 {
            return None;
        }
        let us = &*(raw.as_ptr() as *const UNICODE_STRING);
        if us.Buffer.0.is_null() {
            return None;
        }
        let len = (us.Length as usize / 2).min((raw.len().saturating_sub(size_of::<UNICODE_STRING>())) / 2);
        if len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(us.Buffer.0, len)))
    }
}

/// Every process below OpenIDEA that says what it was started with.
fn openidea_processes(ide: u32) -> Vec<Proc> {
    let table = process_table();
    descendants_in(ide, &table)
        .into_iter()
        .filter_map(|pid| {
            let ppid = table.iter().find(|(p, _)| *p == pid).map(|(_, pp)| *pp).unwrap_or(0);
            let cmd = command_line(pid).unwrap_or_default();
            (!cmd.is_empty()).then_some(Proc { pid, ppid, cmd })
        })
        .collect()
}

/// A command line's words: quoted parts stay whole, the quotes are dropped.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted: Option<char> = None;
    for ch in line.chars() {
        match quoted {
            Some(q) if ch == q => quoted = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quoted = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a word of a process command line is the word a configuration asks
/// for: the same word, the same program file (`pnpm` / `pnpm.cmd`),
/// whichever folder it is in.
fn token_matches(want: &str, got: &str) -> bool {
    let clean = |s: &str| s.trim_matches('"').to_ascii_lowercase();
    let base = |s: &str| s.rsplit(['\\', '/']).next().unwrap_or(s).to_string();
    let stem = |s: &str| {
        let lower = s.to_ascii_lowercase();
        [".exe", ".cmd", ".bat", ".com", ".ps1"].iter().find_map(|ext| lower.strip_suffix(ext)).map(str::to_string).unwrap_or(lower)
    };
    let (w, g) = (clean(want), clean(got));
    w == g || w == base(&g) || stem(&w) == stem(&base(&g))
}

/// Whether a process started with `proc_cmd` runs the configuration's
/// `command`: its words come in order, placeholders (`${classpath}`) left out,
/// so `java -cp '${classpath}' com.x.Main` matches `java.exe … -cp … com.x.Main`.
fn runs_command(command: &str, proc_cmd: &str) -> bool {
    let want: Vec<String> = words(command).into_iter().filter(|w| !w.contains("${") && !w.contains('%')).collect();
    if want.is_empty() {
        return false;
    }
    let have = words(proc_cmd);
    let mut at = 0;
    for w in &want {
        let Some(found) = have[at..].iter().position(|g| token_matches(w, g)) else { return false };
        at += found + 1;
    }
    true
}

/// Finds the configurations OpenIDEA's own processes are running now. A
/// process belongs to one program only: a run's launcher is met first (it
/// sits nearer OpenIDEA) and claims its children.
fn detect_running(configs: &[RunConfig], procs: &[Proc]) -> Vec<FoundRun> {
    let depth = |p: &Proc| {
        let (mut d, mut cur) = (0usize, p.ppid);
        while d < 64 && let Some(parent) = procs.iter().find(|q| q.pid == cur) {
            d += 1;
            cur = parent.ppid;
        }
        d
    };
    let below = |pid: u32, ancestor: u32| {
        let mut cur = procs.iter().find(|p| p.pid == pid).map(|p| p.ppid).unwrap_or(0);
        for _ in 0..64 {
            if cur == ancestor {
                return true;
            }
            match procs.iter().find(|p| p.pid == cur) {
                Some(parent) => cur = parent.ppid,
                None => return false,
            }
        }
        false
    };
    let mut order: Vec<usize> = (0..procs.len()).collect();
    order.sort_by_key(|&i| depth(&procs[i]));
    let mut claimed: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for config in configs {
        let found = order.iter().find(|&&i| !claimed.contains(&procs[i].pid) && runs_command(&config.command, &procs[i].cmd));
        let Some(&i) = found else { continue };
        let root = procs[i].pid;
        let pids: Vec<u32> = procs.iter().filter(|p| p.pid == root || below(p.pid, root)).map(|p| p.pid).collect();
        claimed.extend(pids.iter().copied());
        out.push(FoundRun { name: config.name.clone(), pids });
    }
    out
}

fn list(client: &mut Mcp, path: &str) -> Result<Vec<RunConfig>, String> {
    let text = client.tool("get_run_configurations", &json!({ "projectPath": path, "limit": 200 }))?;
    parse_configurations(&text)
}

#[derive(Deserialize)]
struct ListFile {
    #[serde(default)]
    configurations: Vec<RunConfig>,
}

/// The JSON OpenIDEA answers `get_run_configurations` with.
fn parse_configurations(text: &str) -> Result<Vec<RunConfig>, String> {
    serde_json::from_str::<ListFile>(text)
        .map(|file| file.configurations)
        .map_err(|_| if text.trim().is_empty() { tr("OpenIDEA gave no answer.").to_string() } else { text.trim().to_string() })
}

#[derive(Debug, Deserialize, Default)]
struct LaunchAnswer {
    #[serde(rename = "runId", default)]
    run_id: Option<i64>,
    #[serde(rename = "exitCode", default)]
    exit_code: Option<i64>,
}

/// What `execute_run_configuration` answered: the run's id while it goes on,
/// or its exit code when it ended before the answer.
fn parse_launch(text: &str) -> Result<LaunchAnswer, String> {
    serde_json::from_str::<LaunchAnswer>(text)
        .map_err(|_| if text.trim().is_empty() { tr("OpenIDEA gave no answer.").to_string() } else { text.trim().to_string() })
}

/// Whether `stop_run`'s answer says the program is still on its way out.
fn parse_stop(text: &str) -> bool {
    #[derive(Deserialize, Default)]
    struct StopAnswer {
        #[serde(default)]
        state: String,
    }
    serde_json::from_str::<StopAnswer>(text).is_ok_and(|a| a.state == "stopping")
}

/// Every process now: (process id, parent process id).
fn process_table() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            out.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    out
}

/// Every child, grandchild and so on of `root`.
fn descendants(root: u32) -> Vec<u32> {
    if root == 0 {
        return Vec::new();
    }
    descendants_in(root, &process_table())
}

fn descendants_in(root: u32, table: &[(u32, u32)]) -> Vec<u32> {
    // 0 is no process: idle processes whose parent has ended point at it.
    if root == 0 {
        return Vec::new();
    }
    let mut out: Vec<u32> = Vec::new();
    let mut frontier: Vec<u32> = vec![root];
    while let Some(parent) = frontier.pop() {
        for &(pid, ppid) in table {
            if ppid == parent && pid != root && !out.contains(&pid) && !frontier.contains(&pid) {
                out.push(pid);
                frontier.push(pid);
            }
        }
    }
    out
}

fn any_alive(pids: &[u32]) -> bool {
    let table = process_table();
    pids.iter().any(|p| table.iter().any(|(q, _)| q == p))
}

/// The `server.json` OpenIDEA writes while its MCP server is up.
#[derive(Deserialize)]
struct ServerFile {
    #[serde(default)]
    address: Option<String>,
    port: u16,
    token: String,
    #[serde(default)]
    pid: u32,
}

fn server_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(SERVER_FILE))
}

/// One short-lived MCP session with OpenIDEA's built-in server.
struct Mcp {
    net: Net,
    url: String,
    token: String,
    session: Option<String>,
    next_id: u64,
    /// OpenIDEA's own process id; the programs it starts are its descendants.
    pid: u32,
}

impl Mcp {
    fn connect() -> Result<Mcp, String> {
        let path = server_file().ok_or("APPDATA is not set")?;
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let file: ServerFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let address = file.address.unwrap_or_else(|| "127.0.0.1".into());
        let mut mcp = Mcp {
            net: Net::new().map_err(|e| e.to_string())?,
            url: format!("http://{address}:{}/mcp", file.port),
            token: file.token,
            session: None,
            next_id: 0,
            pid: file.pid,
        };
        mcp.start()?;
        Ok(mcp)
    }

    fn send(&self, body: &Value, session: Option<&str>) -> Result<net::Posted, String> {
        let bearer = format!("Bearer {}", self.token);
        let mut headers = vec![("accept", "application/json, text/event-stream"), ("authorization", bearer.as_str())];
        if let Some(sid) = session {
            headers.push(("mcp-session-id", sid));
            headers.push(("mcp-protocol-version", PROTOCOL));
        }
        self.net.post_with_headers(&self.url, &headers, body).map_err(|e| e.to_string())
    }

    /// Opens a session: `initialize`, then tells the server it is ready.
    fn start(&mut self) -> Result<(), String> {
        self.next_id += 1;
        let id = self.next_id;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": { "name": "Wyspa", "version": env!("CARGO_PKG_VERSION") },
            },
        });
        let posted = self.send(&body, None)?;
        if posted.status >= 400 {
            return Err(format!("HTTP {}", posted.status));
        }
        let answer = answer(&posted.text, id)?;
        if let Some(err) = answer.get("error") {
            return Err(error_text(err));
        }
        let session = posted.session.ok_or("no session")?;
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let posted = self.send(&note, Some(&session))?;
        if posted.status >= 400 {
            return Err(format!("HTTP {}", posted.status));
        }
        self.session = Some(session);
        Ok(())
    }

    /// One request; if the session has gone stale (OpenIDEA restarted), opens
    /// a new one and asks once more.
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let mut again = false;
        loop {
            let Some(session) = self.session.clone() else { return Err("no session".into()) };
            self.next_id += 1;
            let id = self.next_id;
            let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            let posted = self.send(&body, Some(&session))?;
            if (posted.status == 400 || posted.status == 404) && !again {
                again = true;
                self.start()?;
                continue;
            }
            if posted.status >= 400 {
                return Err(format!("HTTP {}", posted.status));
            }
            let answer = answer(&posted.text, id)?;
            if let Some(err) = answer.get("error") {
                return Err(error_text(err));
            }
            return Ok(answer.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Calls one of OpenIDEA's tools and gives back the text it answered, or
    /// what went wrong.
    fn tool(&mut self, name: &str, arguments: &Value) -> Result<String, String> {
        let result = self.rpc("tools/call", json!({ "name": name, "arguments": arguments }))?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(content_text(&result).unwrap_or_else(|| tr("OpenIDEA refused.").to_string()));
        }
        Ok(content_text(&result).unwrap_or_default())
    }
}

fn error_text(err: &Value) -> String {
    err.get("message").and_then(Value::as_str).unwrap_or("OpenIDEA error").to_string()
}

/// The texts of a tool result's content.
fn content_text(result: &Value) -> Option<String> {
    let parts: Vec<&str> = result.get("content")?.as_array()?.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// The JSON-RPC message with `id` in a server answer, which may be plain
/// JSON or an event stream.
fn answer(text: &str, id: u64) -> Result<Value, String> {
    messages(text).into_iter().find(|m| m.get("id").and_then(Value::as_u64) == Some(id)).ok_or_else(|| "no answer".into())
}

fn messages(text: &str) -> Vec<Value> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return match value {
            Value::Array(items) => items,
            other => vec![other],
        };
    }
    let mut out = Vec::new();
    let mut data = String::new();
    let mut flush = |data: &mut String| {
        if !data.is_empty() {
            if let Ok(value) = serde_json::from_str::<Value>(data) {
                out.push(value);
            }
            data.clear();
        }
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.trim_start());
        } else if line.trim().is_empty() {
            flush(&mut data);
        }
    }
    flush(&mut data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configurations_come_out_of_openideas_answer() {
        let text = r#"{"configurations":[
            {"commandLine":"pnpm run dev","description":"npm","name":"frontcode: pnpm run dev","workingDirectory":"frontcode","supportsDynamicLaunchOverrides":true},
            {"commandLine":"mvnw.cmd test","description":"maven","name":"service: mvn test"}
        ],"total":2}"#;
        let list = parse_configurations(text).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "frontcode: pnpm run dev");
        assert_eq!(list[0].command, "pnpm run dev");
        assert_eq!(list[0].description, "npm");
        assert_eq!(list[0].working_directory.as_deref(), Some("frontcode"));
        assert_eq!(list[1].working_directory, None);
        assert_eq!(parse_configurations("").unwrap_err(), "OpenIDEA gave no answer.");
        assert_eq!(parse_configurations("not json").unwrap_err(), "not json");
    }

    #[test]
    fn a_command_line_is_read_from_its_process_and_placeholders_ignored() {
        let own = command_line(std::process::id()).expect("own command line");
        assert!(own.to_ascii_lowercase().contains("wyspa"), "{own}");
        assert!(runs_command("pnpm run dev", r#"C:\WINDOWS\system32\cmd.exe /c "C:\Program Files\nodejs\pnpm.cmd" run dev"#));
        assert!(runs_command("pnpm run dev", r#""C:\Program Files\nodejs\\node_modules\pnpm\pnpm.exe"    run dev"#));
        assert!(!runs_command("pnpm run build", r#"C:\WINDOWS\system32\cmd.exe /c "C:\Program Files\nodejs\pnpm.cmd" run dev"#));
        assert!(!runs_command("pnpm run build:dev", "cmd.exe /c pnpm.cmd run build"));
        assert!(runs_command("mvnw.cmd spring-boot:run", "C:\\WINDOWS\\system32\\cmd.exe /c mvnw.cmd spring-boot:run"));
        let java = r#""C:\Users\babyh\.jdks\corretto-21.0.7\bin\java.exe" -Dfile.encoding=UTF-8 -cp C:\Users\babyh\AppData\Local\Temp\openidea\classpath\classpath-30196-1-16.jar -javaagent:C:\openidea-spring-agent.jar=ports=47391-47398 com.ffzh.FfzhApplication"#;
        assert!(runs_command("java -cp '${classpath}' com.ffzh.FfzhApplication", java));
        assert!(!runs_command("java -cp '${classpath}' com.ffzh.monitor.admin.MonitorAdminApplication", java));
        assert!(runs_command("python -m uvicorn app:app --reload", r#""C:\Python\python.exe" -m uvicorn app:app --reload"#));
        assert!(runs_command("pnpm run preview", r#""C:\Program Files\nodejs\pnpm.exe" run preview"#));
    }

    #[test]
    fn a_command_runs_here_once_its_placeholders_are_filled() {
        let npm = RunConfig { name: "frontcode: pnpm run dev".into(), command: "pnpm run dev".into(), description: "npm".into(), working_directory: Some("frontcode".into()) };
        assert_eq!(run_dir(r"E:\供应商\code", &npm), r"E:\供应商\code\frontcode");
        assert_eq!(local_command(&npm, None).as_deref(), Some("pnpm run dev"));
        let java = RunConfig { name: "FfzhApplication".into(), command: "java -cp '${classpath}' com.ffzh.FfzhApplication".into(), description: "spring-boot".into(), working_directory: None };
        assert_eq!(run_dir(r"E:\供应商\code", &java), r"E:\供应商\code");
        assert_eq!(local_command(&java, None), None, "no classpath jar known yet");
        assert_eq!(local_command(&java, Some(r"C:\t\cp.jar")).as_deref(), Some("java -cp C:\\t\\cp.jar com.ffzh.FfzhApplication"));
        assert_eq!(local_command(&java, Some(r"C:\t\my cp.jar")).as_deref(), Some("java -cp \"C:\\t\\my cp.jar\" com.ffzh.FfzhApplication"));
        let abs = RunConfig { working_directory: Some(r"D:\work".into()), ..npm.clone() };
        assert_eq!(run_dir(r"E:\供应商\code", &abs), r"D:\work");
    }

    #[test]
    fn a_command_started_here_reports_its_start_and_end() {
        use crate::events::{AppEvent, EventSender};
        let (tx, rx) = EventSender::new(Default::default());
        launch_local(tx, r"E:\p".into(), "hello".into(), "echo hello".into(), std::env::temp_dir().to_string_lossy().into_owned());
        // A command that ends at once either finishes before the answer or
        // says it is running (with its process) and then ends.
        match rx.recv_timeout(Duration::from_secs(5)).expect("a launch answer") {
            AppEvent::Launcher(News::Launched { name, result: Ok(info), .. }) => {
                assert_eq!(name, "hello");
                assert_eq!(info.run_id, None);
                if info.exit_code.is_none() {
                    assert!(!info.pids.is_empty(), "a running command has its process");
                    match rx.recv_timeout(Duration::from_secs(5)).expect("its end") {
                        AppEvent::Launcher(News::Exited { name, run_id, .. }) => {
                            assert_eq!((name.as_str(), run_id), ("hello", None));
                        }
                        other => panic!("unexpected {other:?}"),
                    }
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn openideas_running_programs_are_told_apart_from_its_language_servers() {
        let configs = vec![
            RunConfig { name: "frontcode: pnpm run dev".into(), command: "pnpm run dev".into(), description: "npm".into(), working_directory: None },
            RunConfig { name: "FfzhApplication".into(), command: "java -cp '${classpath}' com.ffzh.FfzhApplication".into(), description: "spring-boot".into(), working_directory: None },
            RunConfig { name: "service: mvn spring-boot:run".into(), command: "mvnw.cmd spring-boot:run".into(), description: "maven".into(), working_directory: None },
        ];
        let procs = vec![
            Proc { pid: 100, ppid: 1, cmd: r#""C:\...\yaml-language-server\bin\yaml-language-server" --stdio"#.into() },
            Proc { pid: 10, ppid: 1, cmd: r#"C:\WINDOWS\system32\cmd.exe /c "C:\Program Files\nodejs\pnpm.cmd" run dev"#.into() },
            Proc { pid: 11, ppid: 10, cmd: r#""C:\Program Files\nodejs\node_modules\pnpm\pnpm.exe" run dev"#.into() },
            Proc { pid: 12, ppid: 11, cmd: r#"node "...\vite\bin\vite.js" serve --mode development"#.into() },
            Proc { pid: 20, ppid: 1, cmd: r#""C:\...\java.exe" -cp C:\...\classpath.jar com.ffzh.FfzhApplication"#.into() },
        ];
        let found = detect_running(&configs, &procs);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].name, "frontcode: pnpm run dev");
        assert_eq!(found[0].pids, vec![10, 11, 12]);
        assert_eq!(found[1].name, "FfzhApplication");
        assert_eq!(found[1].pids, vec![20]);
    }

    #[test]
    fn a_launch_answer_carries_the_run_or_its_exit() {
        let running = parse_launch(r#"{"fullOutputPath":"C:\\Temp\\run.log","output":"","runId":14}"#).unwrap();
        assert_eq!(running.run_id, Some(14));
        assert_eq!(running.exit_code, None);
        let ended = parse_launch(r#"{"output":"done","exitCode":0}"#).unwrap();
        assert_eq!(ended.run_id, None);
        assert_eq!(ended.exit_code, Some(0));
        assert_eq!(parse_launch("").unwrap_err(), "OpenIDEA gave no answer.");
        assert!(parse_stop(r#"{"state":"stopping"}"#));
        assert!(!parse_stop(r#"{"state":"stopped","exitCode":0}"#));
        assert!(!parse_stop(""));
    }

    #[test]
    fn responses_may_be_json_or_an_event_stream() {
        let plain = r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"ok"}]}}"#;
        let got = answer(plain, 2).unwrap();
        assert_eq!(content_text(&got["result"]).as_deref(), Some("ok"));
        assert!(answer(plain, 3).is_err());
        let stream = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"hello\"}]}}\n\n";
        let got = answer(stream, 7).unwrap();
        assert_eq!(content_text(&got["result"]).as_deref(), Some("hello"));
        assert!(content_text(&json!({"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]})).as_deref() == Some("a\nb"));
    }

    #[test]
    fn errors_are_read_from_either_place() {
        let refused = json!({"error":{"code":-32001,"message":"this folder isn't open in OpenIDEA"}});
        assert_eq!(error_text(&refused["error"]), "this folder isn't open in OpenIDEA");
        let failed = json!({"isError":true,"content":[{"type":"text","text":"Run configuration with name 'x' not found."}]});
        assert_eq!(content_text(&failed).as_deref(), Some("Run configuration with name 'x' not found."));
        assert_eq!(content_text(&json!({"isError":true,"content":[]})), None);
    }

    #[test]
    fn a_programs_processes_are_the_new_faces_in_the_tree() {
        // 1 = OpenIDEA; 10 and 20 were already its children; 30 is a child of
        // 10 that the launch started, 31 is 30's own child.
        let table = [(1, 0), (10, 1), (20, 1), (30, 10), (31, 30), (40, 30), (50, 99)];
        assert_eq!(descendants_in(1, &table), vec![10, 20, 30, 31, 40]);
        assert_eq!(descendants_in(30, &table), vec![31, 40]);
        assert!(descendants_in(0, &table).is_empty());
        assert_eq!(descendants_in(99, &table), vec![50]);
        assert!(descendants_in(50, &table).is_empty());
    }
}
