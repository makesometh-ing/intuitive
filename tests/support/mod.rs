//! Runs the compiled binary in a pseudo-terminal against a test CLI and a test HTTP server.
//!
//! Every dependency of a test is created by the test: a temporary directory, an `infisical` shell
//! script that is the only executable in `PATH`, and an HTTP server on `127.0.0.1` in the test
//! process. The screen is parsed by `vt100` from the bytes the binary writes to the terminal.

#![allow(
    dead_code,
    reason = "each test binary uses a different part of the harness"
)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::num::NonZeroU16;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

pub mod writing;

pub const TOKEN: &str = "test-token-3f9a";
const TIMEOUT: Duration = Duration::from_secs(10);

/// A temporary directory that is deleted when the test ends.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "intuitive-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("the temporary directory can be created");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes an `infisical` script to `dir` that prints `version`, a verified session for `domain` and [`TOKEN`].
pub fn write_cli(dir: &Path, version: &str, domain: &str) {
    Cli::verified(version, domain).write(dir);
}

/// The output of one command of the test CLI.
pub struct Reply {
    pub stdout: String,
    pub stderr: String,
    pub exit: i32,
}

impl Reply {
    pub fn ok(stdout: &str) -> Self {
        Self {
            stdout: stdout.to_owned(),
            stderr: String::new(),
            exit: 0,
        }
    }

    pub fn fail(stdout: &str, stderr: &str) -> Self {
        Self {
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
            exit: 1,
        }
    }
}

/// The replies of the test `infisical` script. Each call is appended to `calls.log` in its directory.
pub struct Cli {
    pub version: Reply,
    pub status: Reply,
    pub token: Reply,
}

impl Cli {
    /// A CLI with a verified user session for `domain`.
    pub fn verified(version: &str, domain: &str) -> Self {
        Self {
            version: Reply::ok(&format!("infisical version {version}")),
            status: Reply::ok(&session_json("authenticated", domain, "verified")),
            token: Reply::ok(TOKEN),
        }
    }

    pub fn write(&self, dir: &Path) {
        let log = dir.join("calls.log");
        let mut script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in\n",
            log.display()
        );
        let commands = [
            ("--version", &self.version),
            ("login status --json --silent", &self.status),
            ("user get token --plain --silent", &self.token),
        ];
        // A single quote ends a single-quoted shell string. `'\''` writes a literal single quote.
        let quote = |text: &str| text.replace('\'', r"'\''");
        for (args, reply) in commands {
            script.push_str(&format!(
                "  \"{args}\") printf '%s\\n' '{}'; printf '%s' '{}' >&2; exit {} ;;\n",
                quote(&reply.stdout),
                quote(&reply.stderr),
                reply.exit
            ));
        }
        script.push_str("  *) echo \"unexpected arguments: $*\" >&2; exit 2 ;;\nesac\n");
        let path = dir.join("infisical");
        std::fs::write(&path, script).expect("the test CLI can be written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("the test CLI can be made executable");
    }
}

/// Writes test clipboard commands to `dir` for every platform: `pbcopy`, `wl-copy` and `xclip`.
///
/// When `works` is true, each command writes its standard input to `clipboard.txt` in `dir`.
/// Otherwise each command exits with status 1.
pub fn write_clipboard(dir: &Path, works: bool) {
    let file = dir.join("clipboard.txt");
    let body = if works {
        format!("/bin/cat > '{}'", file.display())
    } else {
        "/bin/cat > /dev/null; exit 1".to_owned()
    };
    for name in ["pbcopy", "wl-copy", "xclip"] {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))
            .expect("the test clipboard can be written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("the test clipboard can be made executable");
    }
}

/// Returns the text that the test clipboard in `dir` received.
pub fn clipboard(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("clipboard.txt")).ok()
}

/// Returns the commands that the test CLI in `dir` received.
pub fn cli_calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Returns `infisical login status --json` output with one user session.
pub fn session_json(status: &str, domain: &str, verification: &str) -> String {
    format!(
        r#"{{"sessions":[{{"principalType":"user","status":"{status}","domain":"{domain}","verification":{{"state":"{verification}"}}}}]}}"#
    )
}

/// A request received by the [`Server`].
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub authorization: Option<String>,
    /// The JSON body of the request, or `Null` when it doesn't have one.
    pub body: serde_json::Value,
}

impl Request {
    /// Returns the method and the path, for example `POST /api/v4/secrets/API_KEY`.
    pub fn target(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

/// A test HTTP server that returns a fixed JSON body for each route.
pub struct Server {
    pub url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    /// Starts a server that returns `routes[path]` for a request with the Bearer token [`TOKEN`].
    ///
    /// A route is matched by method, path and every query parameter in its key, for example
    /// `/api/v4/secrets?environment=dev` or `POST /api/v4/secrets/API_KEY`. A key without a
    /// method matches `GET`. When several routes match, each is returned once in order, and the
    /// last one is returned again after that. Other `GET` requests return 404. Other `POST`,
    /// `PATCH` and `DELETE` requests return 200 with `{}`. Requests with another token return 401.
    /// `/api/v2/folders` returns an empty folder list when `routes` doesn't define it.
    pub fn start(mut routes: Vec<(&str, String)>) -> Self {
        if !routes
            .iter()
            .any(|(key, _)| key.starts_with("/api/v2/folders"))
        {
            routes.push(("/api/v2/folders", r#"{"folders":[]}"#.to_owned()));
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("the test server can bind a port");
        let url = format!(
            "http://{}",
            listener
                .local_addr()
                .expect("the test server has an address")
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let routes: Vec<(Request, String, AtomicBool)> = routes
            .into_iter()
            .map(|(key, body)| {
                let (method, target) = match key.split_once(' ') {
                    Some((method, target)) => (method, target),
                    None => ("GET", key),
                };
                (parse_target(method, target), body, AtomicBool::new(false))
            })
            .collect();
        let log = Arc::clone(&requests);
        thread::spawn(move || {
            let routes = Arc::new(routes);
            for stream in listener.incoming().flatten() {
                let (routes, log) = (Arc::clone(&routes), Arc::clone(&log));
                thread::spawn(move || respond(stream, &routes, &log));
            }
        });
        Self { url, requests }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests
            .lock()
            .expect("the request log isn't poisoned")
            .clone()
    }
}

fn parse_target(method: &str, target: &str) -> Request {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .map(|(k, v)| (k.to_owned(), v.replace("%2F", "/")))
        .collect();
    Request {
        method: method.to_owned(),
        path: path.to_owned(),
        query,
        authorization: None,
        body: serde_json::Value::Null,
    }
}

fn respond(
    mut stream: TcpStream,
    routes: &[(Request, String, AtomicBool)],
    log: &Mutex<Vec<Request>>,
) {
    let mut reader = BufReader::new(stream.try_clone().expect("the stream can be cloned"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let mut request = parse_target(parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("authorization") {
                request.authorization = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    if length > 0 {
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_ok() {
            request.body = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
        }
    }
    log.lock()
        .expect("the request log isn't poisoned")
        .push(request.clone());
    let matching: Vec<&(Request, String, AtomicBool)> = routes
        .iter()
        .filter(|(route, _, _)| {
            route.method == request.method
                && route.path == request.path
                && route
                    .query
                    .iter()
                    .all(|(k, v)| request.query.get(k) == Some(v))
        })
        .collect();
    let unused = matching
        .iter()
        .find(|(_, _, used)| !used.swap(true, Ordering::SeqCst));
    let write_default = "{}".to_owned();
    let body = unused
        .or(matching.last())
        .map(|(_, body, _)| body)
        .or((request.method != "GET").then_some(&write_default));
    // A body that starts with `DELAY <milliseconds>` and a newline is returned after that delay.
    let body = body.map(|body| {
        match body
            .strip_prefix("DELAY ")
            .and_then(|rest| rest.split_once('\n'))
        {
            Some((ms, rest)) => {
                thread::sleep(Duration::from_millis(
                    ms.parse().expect("the delay is a number of milliseconds"),
                ));
                rest
            }
            None => body.as_str(),
        }
    });
    let (status, body) = match body {
        _ if request.authorization.as_deref() != Some(&format!("Bearer {TOKEN}")) => {
            ("401 Unauthorized", r#"{"message":"invalid token"}"#)
        }
        // A body of `HTTP <status>` returns that status with an error message.
        Some(body) if body.starts_with("HTTP ") => (
            body.trim_start_matches("HTTP "),
            r#"{"message":"test error"}"#,
        ),
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", r#"{"message":"not found"}"#),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// The compiled binary running in a pseudo-terminal.
pub struct Tui {
    parser: Arc<Mutex<vt100::Parser>>,
    output: Arc<Mutex<Vec<u8>>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
}

impl Tui {
    /// Starts the binary in `cwd` with `path_dir` as the only `PATH` entry.
    pub fn start(cwd: &Path, path_dir: &Path, rows: u16, cols: u16) -> Self {
        Self::start_with_env(cwd, path_dir, rows, cols, &[])
    }

    /// Starts the binary like [`Tui::start`], with the extra environment variables in `env`.
    pub fn start_with_env(
        cwd: &Path,
        path_dir: &Path,
        rows: u16,
        cols: u16,
        env: &[(&str, &str)],
    ) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a pseudo-terminal can be opened");
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_intuitive"));
        command.env_clear();
        command.env("PATH", path_dir);
        command.env("HOME", cwd);
        command.env("TERM", "xterm-256color");
        for (name, value) in env {
            command.env(name, value);
        }
        command.cwd(cwd);
        let child = pair
            .slave
            .spawn_command(command)
            .expect("the binary starts");
        drop(pair.slave);
        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            NonZeroU16::new(rows).expect("rows isn't zero"),
            NonZeroU16::new(cols).expect("cols isn't zero"),
            0,
        )));
        let output = Arc::new(Mutex::new(Vec::new()));
        let mut reader = pair
            .master
            .try_clone_reader()
            .expect("the terminal output can be read");
        let (screen, raw) = (Arc::clone(&parser), Arc::clone(&output));
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(n) = reader.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                raw.lock()
                    .expect("the output isn't poisoned")
                    .extend_from_slice(&buffer[..n]);
                screen
                    .lock()
                    .expect("the screen isn't poisoned")
                    .process(&buffer[..n]);
            }
        });
        let writer = pair
            .master
            .take_writer()
            .expect("the terminal input can be written");
        Self {
            parser,
            output,
            writer,
            child,
            master: pair.master,
        }
    }

    /// Returns the text of the screen.
    pub fn screen(&self) -> String {
        self.parser
            .lock()
            .expect("the screen isn't poisoned")
            .screen()
            .contents()
    }

    /// Returns whether the alternate screen, which full-screen mode uses, is active.
    pub fn alternate_screen(&self) -> bool {
        self.parser
            .lock()
            .expect("the screen isn't poisoned")
            .screen()
            .alternate_screen()
    }

    /// Returns the foreground and background colors of the first character of `text` on the screen.
    pub fn colors_of(&self, text: &str) -> (vt100::Color, vt100::Color) {
        let parser = self.parser.lock().expect("the screen isn't poisoned");
        let screen = parser.screen();
        let (_, cols) = screen.size();
        for (row, line) in screen.rows(0, cols.get()).enumerate() {
            if let Some(byte) = line.find(text) {
                let col = line[..byte].chars().count();
                let cell = screen
                    .cell(
                        u16::try_from(row).expect("the row fits"),
                        u16::try_from(col).expect("the column fits"),
                    )
                    .expect("the cell exists");
                return (cell.fgcolor(), cell.bgcolor());
            }
        }
        panic!("the screen doesn't show {text:?}:\n{}", screen.contents());
    }

    /// Returns every byte the binary has written to the terminal.
    pub fn output(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().expect("the output isn't poisoned"))
            .into_owned()
    }

    /// Waits until the screen contains every item of `texts`, and returns the screen.
    pub fn wait_for(&self, texts: &[&str]) -> String {
        let start = Instant::now();
        loop {
            let screen = self.screen();
            if texts.iter().all(|t| screen.contains(t)) {
                return screen;
            }
            assert!(
                start.elapsed() < TIMEOUT,
                "the screen didn't show {texts:?} within {TIMEOUT:?}:\n{screen}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Resizes the terminal to `rows` and `cols`. The binary receives `SIGWINCH`.
    pub fn resize(&self, rows: u16, cols: u16) {
        // The parser is resized first. The output that the binary writes after `SIGWINCH` is then
        // parsed at the new size.
        self.parser
            .lock()
            .expect("the screen isn't poisoned")
            .set_size(
                NonZeroU16::new(rows).expect("rows isn't zero"),
                NonZeroU16::new(cols).expect("cols isn't zero"),
            );
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("the pseudo-terminal can be resized");
    }

    /// Types `keys` into the terminal.
    pub fn send(&mut self, keys: &str) {
        self.writer
            .write_all(keys.as_bytes())
            .expect("the keys can be written");
        self.writer.flush().expect("the keys can be flushed");
    }

    /// Waits until the binary exits, and returns whether it exited successfully.
    pub fn wait_exit(&mut self) -> bool {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("the exit status can be read") {
                // The reader thread can still be applying the last bytes of output.
                thread::sleep(Duration::from_millis(100));
                return status.success();
            }
            assert!(
                start.elapsed() < TIMEOUT,
                "the binary didn't exit within {TIMEOUT:?}:\n{}",
                self.screen()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Prints `screen` between labelled rules, so `cargo test -- --nocapture` shows it as proof.
pub fn print_capture(label: &str, screen: &str) {
    println!("----- {label} -----\n{screen}\n----- end of {label} -----");
}
