use crate::config::{app_dir, claude_usage_path};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Command,
    Ai,
    Note,
}

#[derive(Clone)]
pub struct Block {
    pub id: u64,
    pub kind: BlockKind,
    pub cmd: String,
    pub cwd: String,
    pub branch: String,
    pub lines: Vec<String>,
    pub exit: Option<i32>,
    pub started: Instant,
    pub finished: Option<Duration>,
    pub model: String,
    pub tokens: Option<u64>,
    pub failed: bool,
    /// Salida de un comando, por tramos del mismo estilo.
    pub output: Vec<Span>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub fg: vt100::Color,
    pub bg: vt100::Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

pub struct PromptInfo {
    pub cwd: String,
    pub branch: String,
    pub exit: i32,
}

pub struct ShellOut {
    pub cwd: String,
    pub branch: String,
    pub blocks: Vec<Block>,
    term: vt100::Parser<Events>,
    booted: bool,
    next_id: u64,
}

/// Lo que la terminal avisa y vt100 no dibuja.
#[derive(Default)]
struct Events {
    prompt: Option<PromptInfo>,
    replies: Vec<u8>,
}

impl vt100::Callbacks for Events {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"633", rest @ ..] = params {
            self.prompt = parse_prompt(&String::from_utf8_lossy(&rest.join(&b';')));
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        match (i1, c) {
            (None, 'n') if params == [[6]] => {
                let (row, col) = screen.cursor_position();
                self.replies
                    .extend(format!("\x1b[{};{}R", row + 1, col + 1).bytes());
            }
            (None, 'c') => self.replies.extend(b"\x1b[?1;0c"),
            (Some(b'>'), 'c') => self.replies.extend(b"\x1b[>0;0;0c"),
            _ => {}
        }
    }
}

fn new_term(rows: NonZeroU16, cols: NonZeroU16) -> vt100::Parser<Events> {
    // shortcut: each command keeps the last 400 lines plus one screen; raise it if a build log gets cut off
    vt100::Parser::new_with_callbacks(rows, cols, 400, Events::default())
}

impl ShellOut {
    pub fn new(cwd: String) -> Self {
        Self {
            cwd,
            branch: String::new(),
            blocks: Vec::new(),
            term: new_term(START_ROWS, START_COLS),
            booted: false,
            next_id: 1,
        }
    }

    fn alloc(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn submit(&mut self, cmd: String) -> u64 {
        let id = self.alloc();
        self.blocks.push(Block {
            id,
            kind: BlockKind::Command,
            cmd,
            cwd: self.cwd.clone(),
            branch: self.branch.clone(),
            lines: Vec::new(),
            exit: None,
            started: Instant::now(),
            finished: None,
            model: String::new(),
            tokens: None,
            failed: false,
            output: Vec::new(),
        });
        id
    }

    /// `cls` y `clear` borran las tarjetas, que la shell no ve; lo que sigue en marcha se queda.
    pub fn try_clear(&mut self, cmd: &str) -> bool {
        let clear = ["cls", "clear"].iter().any(|name| cmd.eq_ignore_ascii_case(name));
        if clear {
            self.blocks.retain(|block| block.finished.is_none());
        }
        clear
    }

    pub fn push_ai(&mut self, model: String) -> u64 {
        let id = self.alloc();
        self.blocks.push(Block {
            id,
            kind: BlockKind::Ai,
            cmd: String::new(),
            cwd: self.cwd.clone(),
            branch: self.branch.clone(),
            lines: Vec::new(),
            exit: None,
            started: Instant::now(),
            finished: None,
            model,
            tokens: None,
            failed: false,
            output: Vec::new(),
        });
        id
    }

    pub fn push_note(&mut self, text: &str) {
        let id = self.alloc();
        self.blocks.push(Block {
            id,
            kind: BlockKind::Note,
            cmd: String::new(),
            cwd: self.cwd.clone(),
            branch: self.branch.clone(),
            lines: vec![text.to_string()],
            exit: None,
            started: Instant::now(),
            finished: Some(Duration::ZERO),
            model: String::new(),
            tokens: None,
            failed: false,
            output: Vec::new(),
        });
    }

    pub fn fail_running(&mut self, err: String) {
        let Some(block) = self.running_mut() else {
            return;
        };
        block.lines.push(err);
        block.exit = Some(1);
        block.failed = true;
        block.finished = Some(block.started.elapsed());
    }

    pub fn finish_ai_ok(&mut self, id: u64, model: String, tokens: u64, text: String) -> bool {
        let Some(block) = self.blocks.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        block.finished = Some(block.started.elapsed());
        block.model = model;
        block.tokens = Some(tokens);
        block.failed = false;
        block.lines = text.replace("\r\n", "\n").lines().map(|l| l.to_string()).collect();
        if block.lines.is_empty() {
            block.lines.push("(respuesta vacía)".into());
        }
        true
    }

    pub fn finish_ai_err(&mut self, id: u64, err: String) -> bool {
        let Some(block) = self.blocks.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        block.finished = Some(block.started.elapsed());
        block.failed = true;
        block.lines = vec![err];
        true
    }

    pub fn busy(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| block.kind == BlockKind::Command && block.finished.is_none())
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.term.screen()
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        // El aviso del prompt acaba en BEL: parar ahí deja la pantalla justo como la dejó el comando.
        for part in bytes.split_inclusive(|byte| *byte == 7) {
            self.term.process(part);
            if let Some(info) = self.term.callbacks_mut().prompt.take() {
                self.on_prompt(info);
            }
        }
        self.sync(true);
    }

    fn on_prompt(&mut self, info: PromptInfo) {
        // El primer prompt es el arranque; un comando escrito antes todavía no ha corrido.
        if std::mem::replace(&mut self.booted, true) {
            self.sync(false);
            if let Some(block) = self.running_mut() {
                block.exit = Some(info.exit);
                block.failed = info.exit != 0;
                block.finished = Some(block.started.elapsed());
            }
        }
        self.cwd = info.cwd;
        self.branch = info.branch;
        let (rows, cols) = self.term.screen().size();
        let replies = std::mem::take(&mut self.term.callbacks_mut().replies);
        self.term = new_term(rows, cols);
        self.term.callbacks_mut().replies = replies;
    }

    fn sync(&mut self, live: bool) {
        if !self.booted || !self.busy() {
            return;
        }
        let full_screen = self.screen().alternate_screen();
        let mut lines = read_lines(self.term.screen_mut(), live);
        if let Some(block) = self.running_mut() {
            if !full_screen {
                strip_blank(&mut lines);
                strip_echo(&mut lines, &block.cmd);
            }
            block.output = join_lines(lines, live);
        }
    }

    fn running_mut(&mut self) -> Option<&mut Block> {
        self.blocks
            .iter_mut()
            .rev()
            .find(|b| b.kind == BlockKind::Command && b.finished.is_none())
    }
}

struct Line {
    spans: Vec<Span>,
    /// Sigue en la fila de abajo: se partió solo por el ancho.
    wrapped: bool,
}

fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// Todas las filas, con las que ya salieron por arriba. En vivo también pinta el cursor.
fn read_lines(screen: &mut vt100::Screen, live: bool) -> Vec<Line> {
    let (rows, cols) = (screen.size().0.get(), screen.size().1.get());
    let history = screen.scrollback_len();
    let cursor = (live && !screen.hide_cursor()).then(|| screen.cursor_position());
    let mut lines: Vec<Line> = Vec::new();
    let total = history + usize::from(rows);
    let mut index = 0;
    while index < total {
        // vt100 solo deja leer una ventana de `rows` filas; se va bajando por páginas.
        let offset = history.saturating_sub(index);
        screen.set_scrollback(offset);
        let first = (index - (history - offset)) as u16;
        for row in first..rows {
            let cursor = cursor
                .filter(|(at, _)| index == history + usize::from(*at))
                .map(|(_, col)| col.min(cols - 1));
            lines.push(read_row(screen, row, cols, cursor));
            index += 1;
        }
    }
    screen.set_scrollback(0);
    while lines.last().is_some_and(|line| line.spans.is_empty()) {
        lines.pop();
    }
    lines
}

fn strip_blank(lines: &mut Vec<Line>) {
    let blank = lines.iter().take_while(|line| line.spans.is_empty()).count();
    lines.drain(..blank);
}

fn read_row(screen: &vt100::Screen, row: u16, cols: u16, cursor: Option<u16>) -> Line {
    let wrapped = screen.row_wrapped(row);
    let mut line: Vec<Span> = Vec::new();
    let mut keep = (0, 0);
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let style = Style {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse() != (cursor == Some(col)),
        };
        let text = if cell.has_contents() { cell.contents() } else { " " };
        match line.last_mut() {
            Some(last) if last.style == style => last.text.push_str(text),
            _ => line.push(Span { text: text.into(), style }),
        }
        if wrapped || text != " " || style.inverse || style.bg != vt100::Color::Default {
            keep = (line.len(), line.last().map_or(0, |span| span.text.len()));
        }
    }
    line.truncate(keep.0);
    if let Some(last) = line.last_mut() {
        last.text.truncate(keep.1);
    }
    Line { spans: line, wrapped }
}

/// Quita el comando que la shell repite, aunque ocupe varias filas.
fn strip_echo(lines: &mut Vec<Line>, cmd: &str) {
    let squash = |text: &str| text.split_whitespace().collect::<String>();
    let cmd = squash(cmd);
    let mut seen = String::new();
    for index in 0..lines.len() {
        seen.push_str(&squash(&plain_text(&lines[index].spans)));
        if seen == cmd {
            lines.drain(..=index);
            strip_blank(lines);
            return;
        }
        if !cmd.starts_with(&seen) {
            return;
        }
    }
}

/// En vivo respeta las filas; al terminar une las que se partieron por el ancho.
fn join_lines(lines: Vec<Line>, live: bool) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut new_line = false;
    for line in lines {
        if new_line {
            match out.last_mut() {
                Some(last) => last.text.push('\n'),
                None => out.push(Span { text: "\n".into(), style: Style::default() }),
            }
        }
        new_line = live || !line.wrapped;
        for span in line.spans {
            match out.last_mut() {
                Some(last) if last.style == span.style => last.text.push_str(&span.text),
                _ => out.push(span),
            }
        }
    }
    out
}

pub fn parse_prompt(line: &str) -> Option<PromptInfo> {
    let rest = line.trim().strip_prefix("EDUTERM|")?;
    let mut parts = rest.splitn(3, '|');
    let cwd = parts.next()?.to_string();
    let branch = parts.next().unwrap_or("").trim().to_string();
    let exit = parts.next().unwrap_or("0").trim().parse::<i32>().unwrap_or(0);
    let branch = if branch == "HEAD" { String::new() } else { branch };
    Some(PromptInfo { cwd, branch, exit })
}

pub struct Tab {
    pub id: u64,
    pub shell_name: String,
    pub shell: ShellOut,
    pub alive: bool,
    writer: Option<Arc<Mutex<Box<dyn Write + Send>>>>,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    rx: mpsc::Receiver<Vec<u8>>,
}

impl Tab {
    pub fn pump(&mut self) {
        let mut bytes = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(chunk) => bytes.extend(chunk),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.alive = false;
                    break;
                }
            }
        }
        if !bytes.is_empty() {
            self.shell.feed(&bytes);
            let replies = std::mem::take(&mut self.shell.term.callbacks_mut().replies);
            if !replies.is_empty() {
                let _ = self.write_raw(&replies);
            }
        }
        if !self.alive {
            self.shell.fail_running("La shell se cerró.".into());
        }
    }

    pub fn write(&mut self, cmd: &str) -> Result<(), String> {
        self.write_raw(format!("{cmd}\r").as_bytes())
    }

    pub fn write_raw(&mut self, bytes: &[u8]) -> Result<(), String> {
        let Some(writer) = &self.writer else {
            return Err("La shell no está activa.".into());
        };
        let mut writer = writer
            .lock()
            .map_err(|_| "El canal de la shell está bloqueado.".to_string())?;
        writer.write_all(bytes).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (Some(new_rows), Some(new_cols)) = (NonZeroU16::new(rows), NonZeroU16::new(cols)) else {
            return;
        };
        if self.shell.screen().size() == (new_rows, new_cols) {
            return;
        }
        let Some(master) = &self.master else {
            return;
        };
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        if master.resize(size).is_ok() {
            self.shell.term.set_size(new_rows, new_cols);
        }
    }

    pub fn interrupt(&mut self) {
        let _ = self.write_raw(&[0x03]);
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let child = self.child.take();
        let writer = self.writer.take();
        let master = self.master.take();
        // shortcut: killing the PTY on this thread can stall the frame while a program is still reading it
        let _ = std::thread::Builder::new().name("shell-kill".into()).spawn(move || {
            drop(writer);
            if let Some(mut child) = child {
                if let Some(pid) = child.process_id() {
                    kill_tree(pid);
                }
                let _ = child.kill();
            }
            drop(master);
        });
    }
}

pub fn spawn_shell(id: u64, ctx: eframe::egui::Context) -> Tab {
    match try_spawn(id, ctx) {
        Ok(tab) => tab,
        Err(err) => dead_tab(id, err),
    }
}

/// Lanzada desde otra herramienta, la app puede heredar "ignorar Ctrl+C" y pasárselo a cada shell.
#[cfg(windows)]
fn allow_ctrl_c() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: *const std::ffi::c_void, add: i32) -> i32;
    }
    // SAFETY: con un puntero nulo solo cambia ese ajuste del proceso.
    unsafe { SetConsoleCtrlHandler(std::ptr::null(), 0) };
}
#[cfg(not(windows))]
fn allow_ctrl_c() {}

fn try_spawn(id: u64, ctx: eframe::egui::Context) -> Result<Tab, String> {
    allow_ctrl_c();
    let script = init_script()?;
    let cwd = start_cwd();
    let system = native_pty_system();
    let pair = system
        .openpty(PtySize {
            rows: START_ROWS.get(),
            cols: START_COLS.get(),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())?;
    let mut cmd = shell_command(&script);
    cmd.cwd(&cwd);
    cmd.env("EDUTERM_CLAUDE_SETTINGS", claude_settings()?);
    cmd.env("EDUTERM_CLAUDE_USAGE", claude_usage_path());
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = Arc::new(Mutex::new(
        pair.master.take_writer().map_err(|e| e.to_string())?,
    ));
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("shell-{id}"))
        .spawn(move || {
            read_loop(reader, tx, &ctx);
            // `tx` ya se soltó: este cuadro muestra que la shell se cerró.
            ctx.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(Tab {
        id,
        shell_name: shell_name(),
        shell: ShellOut::new(cwd),
        alive: true,
        writer: Some(writer),
        master: Some(pair.master),
        child: Some(child),
        rx,
    })
}

fn dead_tab(id: u64, err: String) -> Tab {
    let (_tx, rx) = mpsc::channel();
    let mut shell = ShellOut::new(start_cwd());
    shell.push_note(&format!("No pude abrir la shell: {err}"));
    Tab {
        id,
        shell_name: shell_name(),
        shell,
        alive: false,
        writer: None,
        master: None,
        child: None,
        rx,
    }
}

fn read_loop(mut reader: Box<dyn Read + Send>, tx: mpsc::Sender<Vec<u8>>, ctx: &eframe::egui::Context) {
    let mut buf = [0u8; 8192];
    while let Ok(n @ 1..) = reader.read(&mut buf) {
        if tx.send(buf[..n].to_vec()).is_err() {
            break;
        }
        ctx.request_repaint();
    }
}

fn init_script() -> Result<PathBuf, String> {
    let dir = app_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(script_file());
    std::fs::write(&path, script_body()).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Claude Code le pasa a su statusLine el uso del plan. Aquí solo se guarda; no se lee ningún token.
fn claude_settings() -> Result<PathBuf, String> {
    // shortcut: en Windows necesita Git Bash y tapa un statusLine propio; pasar a un script si alguno falta
    let command = r#"j=$(cat); case $j in *'"rate_limits"'*) printf %s "$j" > "$EDUTERM_CLAUDE_USAGE";; esac"#;
    let settings = serde_json::json!({"statusLine": {"type": "command", "command": command}});
    let path = app_dir().join("claude-settings.json");
    std::fs::write(&path, settings.to_string()).map_err(|e| e.to_string())?;
    Ok(path)
}

fn start_cwd() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    std::env::current_dir()
        .ok()
        .filter(|dir| !is_launcher_dir(dir, &exe))
        .map_or_else(home_dir, |p| p.display().to_string())
}

/// El acceso directo de Windows abre la app en su propia carpeta y el Finder en `/`: nadie eligió esa carpeta.
fn is_launcher_dir(dir: &Path, exe: &Path) -> bool {
    dir == Path::new("/") || exe.parent() == Some(dir)
}

fn home_dir() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default()
}

#[cfg(windows)]
fn shell_name() -> String {
    "powershell".into()
}
#[cfg(not(windows))]
fn shell_name() -> String {
    "bash".into()
}

#[cfg(windows)]
fn script_file() -> &'static str {
    "prompt.ps1"
}
#[cfg(not(windows))]
fn script_file() -> &'static str {
    "prompt.sh"
}

#[cfg(windows)]
fn shell_command(script: &std::path::Path) -> CommandBuilder {
    let mut cmd = CommandBuilder::new("powershell.exe");
    cmd.arg("-NoLogo");
    cmd.arg("-NoExit");
    cmd.arg("-ExecutionPolicy");
    cmd.arg("Bypass");
    cmd.arg("-File");
    cmd.arg(script);
    cmd.env("TERM", "xterm-256color");
    cmd
}

#[cfg(not(windows))]
fn shell_command(script: &std::path::Path) -> CommandBuilder {
    let mut cmd = CommandBuilder::new("bash");
    // bash exige las opciones largas antes que -i.
    cmd.arg("--noprofile");
    cmd.arg("--rcfile");
    cmd.arg(script);
    cmd.arg("-i");
    cmd
}

#[cfg(windows)]
fn script_body() -> &'static str {
    // shortcut: git runs on every prompt; drop it if a repo enorme vuelve lenta la shell
    r#"$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false
$OutputEncoding = [Console]::OutputEncoding
# La app ya edita la línea y guarda el historial; PSReadLine solo la repintaría.
Remove-Module PSReadLine -ErrorAction SilentlyContinue
$global:EdutermClaude = Get-Command claude -CommandType Application, ExternalScript -ErrorAction SilentlyContinue | Select-Object -First 1
if ($EdutermClaude) {
    function global:claude {
        if ($MyInvocation.ExpectingInput) { $input | & $EdutermClaude --settings $env:EDUTERM_CLAUDE_SETTINGS @args }
        else { & $EdutermClaude --settings $env:EDUTERM_CLAUDE_SETTINGS @args }
    }
}
function global:prompt {
    # $? primero: LASTEXITCODE conserva el código del último programa aunque lo siguiente salga bien.
    $code = if ($?) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { 1 }
    $path = (Get-Location).Path
    $branch = ''
    if (Get-Command git -ErrorAction SilentlyContinue) {
        $prev = $global:LASTEXITCODE
        $out = & git rev-parse --abbrev-ref HEAD 2>$null
        if ($LASTEXITCODE -eq 0 -and $out -and "$out" -ne 'HEAD') { $branch = "$out".Trim() }
        $global:LASTEXITCODE = $prev
    }
    # Aviso invisible y pantalla limpia: así la app y la consola empiezan cada comando en la misma fila.
    $esc = [char]27
    "$esc]633;EDUTERM|$path|$branch|$code$([char]7)$esc[H$esc[J"
}
"#
}

#[cfg(not(windows))]
fn script_body() -> &'static str {
    r#"export TERM=xterm-256color
claude() { command claude --settings "$EDUTERM_CLAUDE_SETTINGS" "$@"; }
prompt_cmd() {
  local code=$?
  local branch
  branch=$(git rev-parse --abbrev-ref HEAD 2>/dev/null || true)
  if [ "$branch" = "HEAD" ]; then branch=""; fi
  printf '\033]633;EDUTERM|%s|%s|%s\a\033[H\033[J' "$PWD" "$branch" "$code"
}
PROMPT_COMMAND=prompt_cmd
PS1=''
"#
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

const START_ROWS: NonZeroU16 = NonZeroU16::new(40).unwrap();
const START_COLS: NonZeroU16 = NonZeroU16::new(120).unwrap();

pub fn pty_fit(width: f32, height: f32, char_w: f32, row_h: f32) -> (u16, u16) {
    let char_w = char_w.max(1.0);
    let row_h = row_h.max(1.0);
    // The card title and the typed command sit above the screen text.
    let cols = ((width - 36.0) / char_w).floor() as i32;
    let rows = ((height - 108.0) / row_h).floor() as i32;
    (
        rows.clamp(8, 200) as u16,
        cols.clamp(40, 400) as u16,
    )
}

pub fn pretty_path(path: &str) -> String {
    pretty_path_home(path, &home_dir())
}

pub fn pretty_path_home(path: &str, home: &str) -> String {
    let norm = path.replace('\\', "/");
    if home.is_empty() {
        return norm;
    }
    let home = home.replace('\\', "/");
    if norm.eq_ignore_ascii_case(&home) {
        return "~".into();
    }
    let prefix = if home.ends_with('/') {
        home
    } else {
        format!("{home}/")
    };
    if norm.len() >= prefix.len() && norm[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        return format!("~/{}", &norm[prefix.len()..]);
    }
    norm
}

/// La línea con su última palabra completada, una por cada archivo o carpeta que encaja.
// shortcut: solo rutas y al final de la línea; preguntar a TabExpansion2 si hacen falta comandos o parámetros
pub fn complete_path(cwd: &str, input: &str) -> Vec<String> {
    let (mut start, mut quote, mut word) = (0, None, String::new());
    for (index, c) in input.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c.is_whitespace() => {
                start = index + c.len_utf8();
                word.clear();
            }
            _ => word.push(c),
        }
    }
    // Entre comillas la shell no siempre expande ~.
    if let Some(rest) = word.strip_prefix('~').filter(|rest| rest.starts_with(std::path::is_separator)) {
        word = home_dir() + rest;
    }
    let (dir, stem) = word.split_at(word.rfind(std::path::is_separator).map_or(0, |at| at + 1));
    let Ok(entries) = std::fs::read_dir(std::path::Path::new(cwd).join(dir)) else {
        return Vec::new();
    };
    // Con .\ delante, un script se puede ejecutar y un nombre con guion no parece una opción.
    let here = format!(".{}", std::path::MAIN_SEPARATOR);
    let dir = if dir.is_empty() { &here } else { dir };
    let stem = stem.to_lowercase();
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.to_lowercase().starts_with(&stem))
        .filter(|name| !name.starts_with('.') || stem.starts_with('.'))
        // Un salto de línea en el nombre ejecutaría la línea a medias.
        .filter(|name| !name.chars().any(char::is_control))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
        .iter()
        .map(|name| format!("{}{}", &input[..start], quote_path(&format!("{dir}{name}"))))
        .collect()
}

/// Comillas simples si la ruta lleva algo que la shell podría interpretar.
fn quote_path(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || std::path::is_separator(c) || ":._-".contains(c)) {
        return path.to_string();
    }
    let mut out = String::from("'");
    for c in path.chars() {
        match c {
            // PowerShell también cierra la cadena con comillas tipográficas.
            '\'' | '‘' | '’' | '‚' | '‛' if cfg!(windows) => out.extend([c, c]),
            '\'' => out.push_str(r"'\''"),
            _ => out.push(c),
        }
    }
    out + "'"
}

pub fn folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("terminal")
        .to_string()
}

pub fn find_localhost(text: &str) -> Option<String> {
    for key in ["localhost:", "127.0.0.1:"] {
        if let Some(index) = text.find(key) {
            let rest = &text[index + key.len()..];
            let port: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !port.is_empty() {
                return Some(format!("localhost:{port}"));
            }
        }
    }
    None
}

pub fn format_elapsed(duration: Duration) -> String {
    let secs = duration.as_secs_f64();
    if secs < 10.0 {
        format!("{secs:.2}s")
    } else if secs < 60.0 {
        format!("{secs:.1}s")
    } else {
        let whole = duration.as_secs();
        format!("{}m {:02}s", whole / 60, whole % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "\x1b]633;EDUTERM|C:\\repo;x|dev|0\x07\x1b[H\x1b[J";

    fn ready(cmd: &str) -> ShellOut {
        let mut shell = ShellOut::new(String::new());
        shell.feed(b"perfil\r\n");
        shell.feed(PROMPT.as_bytes());
        shell.submit(cmd.into());
        shell
    }

    fn text(shell: &ShellOut) -> String {
        plain_text(&shell.blocks[0].output)
    }

    #[test]
    fn only_a_launcher_dir_is_replaced_by_home() {
        let exe = Path::new("/apps/EduTerminal/eduterminal");
        assert!(is_launcher_dir(Path::new("/"), exe));
        assert!(is_launcher_dir(Path::new("/apps/EduTerminal"), exe));
        assert!(!is_launcher_dir(Path::new("/repo"), exe));
    }

    #[test]
    fn splits_commands_and_keeps_color() {
        let mut shell = ready("echo hola");
        // Un byte por vez: ni el aviso ni el UTF-8 dependen de cómo llegue la lectura.
        for byte in format!("echo hola\r\n\x1b[31mñandú\x1b[0m\r\n50%\r100%\r\n{PROMPT}").bytes() {
            shell.feed(&[byte]);
        }
        assert_eq!(text(&shell), "ñandú\n100%");
        assert_eq!(shell.blocks[0].output[0].style.fg, vt100::Color::Idx(1));
        assert_eq!(shell.blocks[0].exit, Some(0));
        assert_eq!((shell.cwd.as_str(), shell.branch.as_str()), (r"C:\repo;x", "dev"));
    }

    #[test]
    fn cls_and_clear_keep_only_what_is_running() {
        for cmd in ["cls", "clear", "CLS"] {
            let mut shell = ready("echo hola");
            shell.feed(format!("echo hola\r\nhola\r\n{PROMPT}").as_bytes());
            assert!(!shell.try_clear("clear-host x"));
            assert_eq!(shell.blocks.len(), 1);
            let ai = shell.push_ai("modelo".into());
            assert!(shell.try_clear(cmd));
            assert_eq!(shell.blocks.iter().map(|block| block.id).collect::<Vec<_>>(), [ai]);
        }
    }

    #[test]
    fn command_typed_before_the_first_prompt_keeps_running() {
        let mut shell = ShellOut::new(String::new());
        shell.submit("echo hola".into());
        shell.feed(PROMPT.as_bytes());
        assert!(shell.busy());
        shell.feed(format!("echo hola\r\nhola\r\n{PROMPT}").as_bytes());
        assert!(!shell.busy());
        assert_eq!(text(&shell), "hola");
    }

    #[test]
    fn long_output_and_wrapped_lines_survive() {
        let cmd = "x".repeat(300);
        let mut shell = ready(&cmd);
        let long = format!("{} {}", "y".repeat(119), "y".repeat(180));
        let body: String = (0..200).map(|n| format!("{n}\r\n")).collect();
        shell.feed(format!("{cmd}\r\n{long}\r\n{body}{PROMPT}").as_bytes());
        let expected: Vec<String> = std::iter::once(long).chain((0..200).map(|n| n.to_string())).collect();
        assert_eq!(text(&shell), expected.join("\n"));
    }

    #[test]
    fn full_screen_program_repaints_and_restores() {
        let mut shell = ready("vim");
        shell.feed(b"vim\r\n\x1b[?1049h\x1b[2J\x1b[3;3HNo, exit\x1b[4;3HYes\x1b[4;1H>\x1b[6n");
        assert_eq!(text(&shell), "\n\n  No, exit\n> Yes");
        assert_eq!(shell.term.callbacks().replies, b"\x1b[4;2R");
        shell.feed(format!("\x1b[?1049lfin\r\n{PROMPT}").as_bytes());
        assert_eq!(text(&shell), "fin");
    }

    #[test]
    fn tab_completes_and_rotates_paths() {
        let root = std::env::temp_dir().join(format!("eduterminal-tab-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Mis cosas").join("sub")).unwrap();
        for name in ["main.rs", ".oculto", "a;b", "l’s"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        let cwd = root.to_str().unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        let mut tab = crate::app::Completion::default();
        let mut line = String::from("cd M");
        let mut seen = Vec::new();
        for back in [false, false, false, true] {
            assert!(tab.step(back, cwd, &mut line));
            seen.push(line.clone());
        }
        let deeper = complete_path(cwd, &format!("cd '.{sep}Mis cosas'{sep}"));
        let risky = complete_path(cwd, "cat a");
        let curly = complete_path(cwd, "cat l");
        let hidden = complete_path(cwd, "cat .o");
        let none = tab.step(false, cwd, &mut String::from("cd zzz"));
        std::fs::remove_dir_all(&root).unwrap();

        let (main, mine) = (format!("cd .{sep}main.rs"), format!("cd '.{sep}Mis cosas'"));
        assert_eq!(seen, [main.clone(), mine.clone(), main, mine]);
        assert_eq!(deeper, [format!("cd '.{sep}Mis cosas{sep}sub'")]);
        assert_eq!(risky, [format!("cat '.{sep}a;b'")]);
        assert_eq!(curly, [format!("cat '.{sep}{}'", if cfg!(windows) { "l’’s" } else { "l’s" })]);
        assert_eq!(hidden, [format!("cat .{sep}.oculto")]);
        assert!(!none);
    }

    #[cfg(not(windows))]
    #[test]
    fn real_shell_runs_and_interrupts_commands() {
        let mut tab = spawn_shell(0, Default::default());
        let mut run = |cmd: &str, stop: bool| {
            tab.shell.submit(cmd.into());
            tab.write(cmd).unwrap();
            let start = Instant::now();
            while tab.shell.busy() && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(50));
                tab.pump();
                if stop && start.elapsed() > Duration::from_secs(1) {
                    tab.interrupt();
                }
            }
            let block = tab.shell.blocks.last().unwrap();
            (plain_text(&block.output), block.exit)
        };
        assert_eq!(run("echo hola; (exit 3)", false), ("hola".into(), Some(3)));
        assert_eq!(run("sleep 60", true).1, Some(130));
    }

    #[test]
    fn pty_fit_leaves_room_for_the_card_header() {
        let (rows, cols) = pty_fit(800.0, 600.0, 8.0, 18.0);
        assert_eq!(rows, 27);
        assert_eq!(cols, 95);
    }

    #[test]
    fn pretty_home_and_port() {
        assert_eq!(
            pretty_path_home(r"C:\Users\A\repo", r"C:\Users\A"),
            "~/repo"
        );
        assert_eq!(
            find_localhost("ready at http://localhost:5173/"),
            Some("localhost:5173".into())
        );
    }
}
