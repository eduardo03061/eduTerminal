use crate::config::{Config, Ledger, ProviderId};
use crate::providers::{self, ChatReply, UsageSnap};
use crate::session::{self, Tab};
use eframe::egui;
use std::sync::mpsc;
use std::time::Duration;

pub struct DraftLimits {
    pub claude: String,
    pub gemini: String,
    pub openai: String,
    pub cursor: String,
}

impl DraftLimits {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            claude: cfg.claude_limit.to_string(),
            gemini: cfg.gemini_limit.to_string(),
            openai: cfg.openai_limit.to_string(),
            cursor: cfg.cursor_limit.to_string(),
        }
    }
}

/// Comandos de esta sesión. `pos == items.len()` es la línea que se está escribiendo.
#[derive(Default)]
pub struct History {
    items: Vec<String>,
    pos: usize,
    draft: String,
}

impl History {
    fn push(&mut self, cmd: &str) {
        if self.items.last().map(String::as_str) != Some(cmd) {
            self.items.push(cmd.to_string());
        }
        self.pos = self.items.len();
    }

    /// Cambia `input` por el comando anterior o siguiente. Devuelve si lo cambió.
    pub fn step(&mut self, older: bool, input: &mut String) -> bool {
        let pos = if older { self.pos.checked_sub(1) } else { Some(self.pos + 1) };
        let Some(pos) = pos.filter(|pos| *pos <= self.items.len()) else {
            return false;
        };
        if self.pos == self.items.len() {
            self.draft = std::mem::take(input);
        }
        self.pos = pos;
        *input = self.items.get(pos).unwrap_or(&self.draft).clone();
        true
    }
}

/// Líneas que Tab va rotando. Valen mientras sigan la carpeta y la línea que dejó el último Tab.
#[derive(Default)]
pub struct Completion {
    cwd: String,
    lines: Vec<String>,
    pos: usize,
}

impl Completion {
    /// Cambia `input` por la ruta siguiente o anterior. Devuelve si había alguna.
    pub fn step(&mut self, back: bool, cwd: &str, input: &mut String) -> bool {
        if self.cwd != cwd || self.lines.get(self.pos) != Some(input) {
            self.cwd = cwd.to_string();
            self.lines = session::complete_path(cwd, input);
            self.pos = if back { 0 } else { self.lines.len().saturating_sub(1) };
        }
        let len = self.lines.len();
        if len == 0 {
            return false;
        }
        self.pos = (self.pos + if back { len - 1 } else { 1 }) % len;
        input.clone_from(&self.lines[self.pos]);
        true
    }
}

struct AiDone {
    tab_id: u64,
    block_id: u64,
    provider: ProviderId,
    result: Result<ChatReply, String>,
}

pub struct EduApp {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub input: String,
    pub history: History,
    pub completion: Completion,
    pub menu: bool,
    pub menu_pos: egui::Pos2,
    pub menu_just_opened: bool,
    pub settings: bool,
    pub draft: Config,
    pub draft_limits: DraftLimits,
    pub config: Config,
    pub config_error: Option<String>,
    pub ledger: Ledger,
    pub snaps: Vec<UsageSnap>,
    pub fetching: bool,
    pub fetched_at: Option<chrono::DateTime<chrono::Local>>,
    pub focus_input: bool,
    usage_tx: mpsc::Sender<Config>,
    usage_rx: mpsc::Receiver<Vec<UsageSnap>>,
    /// Los hilos la usan para pedir un cuadro cuando traen algo nuevo.
    ctx: egui::Context,
    ai_tx: mpsc::Sender<AiDone>,
    ai_rx: mpsc::Receiver<AiDone>,
    next_tab: u64,
}

impl EduApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::ui::install_fonts(&cc.egui_ctx);
        crate::ui::install_style(&cc.egui_ctx);
        crate::ui::install_interrupt(&cc.egui_ctx);
        let (config, config_error) = Config::load();
        let ledger = Ledger::load();
        let (usage_tx, usage_rx) = start_usage(cc.egui_ctx.clone());
        let (ai_tx, ai_rx) = mpsc::channel();
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            input: String::new(),
            history: History::default(),
            completion: Completion::default(),
            menu: false,
            menu_pos: egui::Pos2::ZERO,
            menu_just_opened: false,
            settings: false,
            draft: config.clone(),
            draft_limits: DraftLimits::from_config(&config),
            config,
            config_error,
            ledger,
            snaps: providers::loading_snaps(),
            fetching: true,
            fetched_at: None,
            focus_input: true,
            usage_tx,
            usage_rx,
            ctx: cc.egui_ctx.clone(),
            ai_tx,
            ai_rx,
            next_tab: 1,
        };
        app.tabs.push(session::spawn_shell(0, cc.egui_ctx.clone()));
        app.refresh();
        app
    }

    pub fn pump(&mut self) {
        self.ledger.rollover();
        for tab in &mut self.tabs {
            tab.pump();
        }
        while let Ok(done) = self.ai_rx.try_recv() {
            self.apply_ai(done);
        }
        while let Ok(snaps) = self.usage_rx.try_recv() {
            self.snaps = snaps;
            self.fetching = false;
            self.fetched_at = Some(chrono::Local::now());
        }
    }

    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        let busy = self.busy();
        let (new_tab, close_tab, sidebar, escape) = ctx.input(|input| {
            // Con un programa activo, Ctrl+letra es suyo; la app responde a Ctrl+Shift+letra.
            let cmd = input.modifiers.command && !input.modifiers.alt && (input.modifiers.shift || !busy);
            (
                cmd && input.key_pressed(egui::Key::T),
                cmd && input.key_pressed(egui::Key::W),
                cmd && input.key_pressed(egui::Key::B),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if self.settings {
            if escape {
                self.settings = false;
            }
            return;
        }
        if escape {
            self.menu = false;
        }
        if new_tab {
            self.new_tab();
        }
        if close_tab {
            self.close_tab();
        }
        if sidebar {
            self.config.sidebar = !self.config.sidebar;
            let _ = self.config.save();
        }
    }

    pub fn busy(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| tab.shell.busy())
    }

    pub fn new_tab(&mut self) {
        let id = self.next_tab;
        self.next_tab += 1;
        self.tabs.push(session::spawn_shell(id, self.ctx.clone()));
        self.active = self.tabs.len() - 1;
        self.focus_input = true;
        self.menu = false;
    }

    pub fn close_tab(&mut self) {
        if self.tabs.is_empty() {
            self.new_tab();
            return;
        }
        self.close_index(self.active.min(self.tabs.len() - 1));
    }

    pub fn close_index(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.active = 0;
            self.menu = false;
            return;
        }
        if self.active > index {
            self.active -= 1;
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.menu = false;
    }

    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
            self.focus_input = true;
        }
    }

    pub fn submit(&mut self) {
        let cmd = self.input.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        self.input.clear();
        self.history.push(&cmd);
        self.completion = Completion::default();
        if let Some(prompt) = cmd.strip_prefix('#') {
            let prompt = prompt.trim().to_string();
            if prompt.is_empty() {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.shell.push_note(
                        "Escribe # y tu pregunta. El proveedor activo está arriba a la derecha.",
                    );
                }
                return;
            }
            self.ask(prompt);
            return;
        }
        if self.tabs.is_empty() {
            self.new_tab();
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if tab.shell.try_clear(&cmd) {
            return;
        }
        if !tab.alive {
            tab.shell.push_note("Esta shell ya no está activa. Abre otra pestaña.");
            return;
        }
        tab.shell.submit(cmd.clone());
        if let Err(err) = tab.write(&cmd) {
            tab.shell.fail_running(err);
        }
    }

    fn ask(&mut self, prompt: String) {
        let provider = self.config.provider();
        let label = providers::active_label(&self.config);
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let block_id = tab.shell.push_ai(label);
        let tab_id = tab.id;
        let cfg = self.config.clone();
        let tx = self.ai_tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = providers::chat(&cfg, provider, &prompt);
            let _ = tx.send(AiDone {
                tab_id,
                block_id,
                provider,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn apply_ai(&mut self, done: AiDone) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == done.tab_id) else {
            return;
        };
        match done.result {
            Ok(reply) => {
                let model = providers::short_model(&reply.model);
                let model = if model.is_empty() { reply.model } else { model };
                let label = format!("{} {model}", done.provider.name());
                tab.shell
                    .finish_ai_ok(done.block_id, label, reply.tokens, reply.text);
                if reply.tokens > 0 && done.provider != ProviderId::Cursor {
                    self.ledger.add(done.provider, reply.tokens);
                    let _ = self.ledger.save();
                }
            }
            Err(err) => {
                tab.shell.finish_ai_err(done.block_id, err);
            }
        }
    }

    pub fn interrupt(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.interrupt();
        }
    }

    pub fn resize_active(&mut self, rows: u16, cols: u16) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.resize(rows, cols);
        }
    }

    pub fn write_raw(&mut self, bytes: &[u8]) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let _ = tab.write_raw(bytes);
        }
    }

    pub fn refresh(&mut self) {
        self.fetching = true;
        let _ = self.usage_tx.send(self.config.clone());
    }

    pub fn set_manual(&mut self, on: bool) {
        self.config.manual_quota = on;
        let _ = self.config.save();
    }

    pub fn select_provider(&mut self, id: ProviderId) {
        self.config.active = id.key().into();
        let _ = self.config.save();
    }

    pub fn open_settings(&mut self) {
        self.draft = self.config.clone();
        self.draft_limits = DraftLimits::from_config(&self.config);
        self.settings = true;
        self.menu = false;
    }

    pub fn save_settings(&mut self) {
        self.draft.claude_limit = parse_limit(&self.draft_limits.claude, self.draft.claude_limit);
        self.draft.gemini_limit = parse_limit(&self.draft_limits.gemini, self.draft.gemini_limit);
        self.draft.openai_limit = parse_limit(&self.draft_limits.openai, self.draft.openai_limit);
        self.draft.cursor_limit = parse_limit(&self.draft_limits.cursor, self.draft.cursor_limit);
        self.draft.normalize();
        self.config = self.draft.clone();
        self.draft_limits = DraftLimits::from_config(&self.config);
        match self.config.save() {
            Ok(()) => self.config_error = None,
            Err(err) => self.config_error = Some(err),
        }
        self.settings = false;
        self.refresh();
    }
}

fn parse_limit(text: &str, fallback: u64) -> u64 {
    text.trim().replace(['_', ' '], "").parse().unwrap_or(fallback)
}

fn start_usage(ctx: egui::Context) -> (mpsc::Sender<Config>, mpsc::Receiver<Vec<UsageSnap>>) {
    let (tx, rx) = mpsc::channel();
    let (snap_tx, snap_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("usage".into())
        .spawn(move || {
            let mut last: Option<Config> = None;
            loop {
                let incoming = match rx.recv_timeout(Duration::from_secs(45)) {
                    Ok(cfg) => cfg,
                    Err(mpsc::RecvTimeoutError::Timeout) => match &last {
                        Some(cfg) => cfg.clone(),
                        None => continue,
                    },
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let mut cfg = incoming;
                while let Ok(newer) = rx.try_recv() {
                    cfg = newer;
                }
                last = Some(cfg.clone());
                if snap_tx.send(providers::fetch_all(&cfg)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })
        .ok();
    (tx, snap_rx)
}

impl eframe::App for EduApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
        crate::ui::draw(self, ctx);
    }
}

pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([960.0, 640.0])
            .with_title("EduTerminal")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("assets/icon.png es un PNG válido"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "EduTerminal",
        options,
        Box::new(|cc| Ok(Box::new(EduApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_walks_back_and_returns_to_the_draft() {
        let mut history = History::default();
        let mut input = String::from("git s");
        assert!(!history.step(true, &mut input));
        for cmd in ["ls", "cargo test", "cargo test"] {
            history.push(cmd);
        }
        assert!(history.step(true, &mut input));
        assert_eq!(input, "cargo test");
        assert!(history.step(true, &mut input));
        assert_eq!(input, "ls");
        assert!(!history.step(true, &mut input));
        assert!(history.step(false, &mut input) && history.step(false, &mut input));
        assert_eq!(input, "git s");
        assert!(!history.step(false, &mut input));
    }
}
