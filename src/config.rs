use chrono::Datelike;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderId {
    Claude,
    Gemini,
    Cursor,
    OpenAI,
}

impl ProviderId {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::Cursor => "Cursor",
            Self::OpenAI => "OpenAI",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Cursor => "cursor",
            Self::OpenAI => "openai",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "gemini" => Self::Gemini,
            "cursor" => Self::Cursor,
            "openai" => Self::OpenAI,
            _ => Self::Claude,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub manual_quota: bool,
    #[serde(default = "default_active")]
    pub active: String,
    #[serde(default = "default_true")]
    pub sidebar: bool,

    #[serde(default)]
    pub claude_key: String,
    #[serde(default)]
    pub claude_admin_key: String,
    #[serde(default = "def_claude_model")]
    pub claude_model: String,
    #[serde(default = "def_claude_plan")]
    pub claude_plan: String,
    #[serde(default = "def_claude_limit")]
    pub claude_limit: u64,

    #[serde(default)]
    pub gemini_key: String,
    #[serde(default = "def_gemini_model")]
    pub gemini_model: String,
    #[serde(default = "def_gemini_plan")]
    pub gemini_plan: String,
    #[serde(default = "def_gemini_limit")]
    pub gemini_limit: u64,

    #[serde(default)]
    pub openai_key: String,
    #[serde(default)]
    pub openai_admin_key: String,
    #[serde(default = "def_openai_model")]
    pub openai_model: String,
    #[serde(default = "def_openai_plan")]
    pub openai_plan: String,
    #[serde(default = "def_openai_limit")]
    pub openai_limit: u64,

    /// 0 = usar el límite que devuelva la cuenta de Cursor.
    #[serde(default)]
    pub cursor_limit: u64,
}

fn default_true() -> bool {
    true
}
fn default_active() -> String {
    "claude".into()
}
fn def_claude_model() -> String {
    "claude-sonnet-4-5".into()
}
fn def_claude_plan() -> String {
    "API".into()
}
fn def_claude_limit() -> u64 {
    200_000
}
fn def_gemini_model() -> String {
    "gemini-2.5-pro".into()
}
fn def_gemini_plan() -> String {
    "API".into()
}
fn def_gemini_limit() -> u64 {
    1_000_000
}
fn def_openai_model() -> String {
    "gpt-4.1-mini".into()
}
fn def_openai_plan() -> String {
    "API".into()
}
fn def_openai_limit() -> u64 {
    150_000
}

impl Default for Config {
    fn default() -> Self {
        Self {
            manual_quota: true,
            active: default_active(),
            sidebar: true,
            claude_key: String::new(),
            claude_admin_key: String::new(),
            claude_model: def_claude_model(),
            claude_plan: def_claude_plan(),
            claude_limit: def_claude_limit(),
            gemini_key: String::new(),
            gemini_model: def_gemini_model(),
            gemini_plan: def_gemini_plan(),
            gemini_limit: def_gemini_limit(),
            openai_key: String::new(),
            openai_admin_key: String::new(),
            openai_model: def_openai_model(),
            openai_plan: def_openai_plan(),
            openai_limit: def_openai_limit(),
            cursor_limit: 0,
        }
    }
}

impl Config {
    pub fn load() -> (Self, Option<String>) {
        let path = config_path();
        if !path.exists() {
            let cfg = Config::default();
            let err = cfg.save().err();
            return (cfg, err);
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(cfg) => {
                    let mut cfg = cfg;
                    cfg.normalize();
                    (cfg, None)
                }
                Err(err) => (Config::default(), Some(format!("No pude leer {path:?}: {err}"))),
            },
            Err(err) => (Config::default(), Some(err.to_string())),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = app_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let text = format!(
            "# EduTerminal. Claves locales de este usuario. No las subas a un repositorio.\n{body}"
        );
        std::fs::write(config_path(), text).map_err(|e| e.to_string())
    }

    pub fn normalize(&mut self) {
        fill(&mut self.claude_model, &def_claude_model());
        fill(&mut self.claude_plan, &def_claude_plan());
        fill(&mut self.gemini_model, &def_gemini_model());
        fill(&mut self.gemini_plan, &def_gemini_plan());
        fill(&mut self.openai_model, &def_openai_model());
        fill(&mut self.openai_plan, &def_openai_plan());
        if self.claude_limit == 0 {
            self.claude_limit = def_claude_limit();
        }
        if self.gemini_limit == 0 {
            self.gemini_limit = def_gemini_limit();
        }
        if self.openai_limit == 0 {
            self.openai_limit = def_openai_limit();
        }
        self.active = self.provider().key().into();
    }

    pub fn provider(&self) -> ProviderId {
        ProviderId::parse(&self.active)
    }

    pub fn model(&self, id: ProviderId) -> &str {
        match id {
            ProviderId::Claude => &self.claude_model,
            ProviderId::Gemini => &self.gemini_model,
            ProviderId::OpenAI => &self.openai_model,
            ProviderId::Cursor => "",
        }
    }

    pub fn plan_label(&self, id: ProviderId) -> &str {
        match id {
            ProviderId::Claude => &self.claude_plan,
            ProviderId::Gemini => &self.gemini_plan,
            ProviderId::OpenAI => &self.openai_plan,
            ProviderId::Cursor => "Cursor",
        }
    }

    pub fn limit_for(&self, id: ProviderId) -> u64 {
        match id {
            ProviderId::Claude => self.claude_limit,
            ProviderId::Gemini => self.gemini_limit,
            ProviderId::OpenAI => self.openai_limit,
            ProviderId::Cursor => self.cursor_limit,
        }
    }

    pub fn claude_api_key(&self) -> String {
        first_nonempty(&self.claude_key, &env_var("ANTHROPIC_API_KEY"))
    }

    pub fn claude_usage_key(&self) -> String {
        let admin = first_nonempty(&self.claude_admin_key, &env_var("ANTHROPIC_ADMIN_KEY"));
        if admin.is_empty() {
            self.claude_api_key()
        } else {
            admin
        }
    }

    pub fn gemini_api_key(&self) -> String {
        let own = first_nonempty(&self.gemini_key, &env_var("GEMINI_API_KEY"));
        if own.is_empty() {
            env_var("GOOGLE_API_KEY")
        } else {
            own
        }
    }

    pub fn openai_api_key(&self) -> String {
        first_nonempty(&self.openai_key, &env_var("OPENAI_API_KEY"))
    }

    pub fn openai_usage_key(&self) -> String {
        let admin = first_nonempty(&self.openai_admin_key, &env_var("OPENAI_ADMIN_KEY"));
        if admin.is_empty() {
            self.openai_api_key()
        } else {
            admin
        }
    }
}

fn fill(slot: &mut String, default: &str) {
    if slot.trim().is_empty() {
        *slot = default.to_string();
    }
}

fn env_var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn first_nonempty(a: &str, b: &str) -> String {
    let a = a.trim();
    if !a.is_empty() {
        return a.to_string();
    }
    b.trim().to_string()
}

/// Donde las apps guardan sus datos. En macOS, ~/Library es privada; el resto de la home no siempre.
pub fn data_dir() -> Option<PathBuf> {
    let (var, sub) = if cfg!(target_os = "macos") {
        ("HOME", "Library/Application Support")
    } else {
        ("APPDATA", "")
    };
    let base = std::env::var(var).ok().filter(|base| !base.is_empty())?;
    Some(PathBuf::from(base).join(sub))
}

pub fn app_dir() -> PathBuf {
    if let Some(dir) = data_dir() {
        return dir.join("eduterminal");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".eduterminal");
    }
    PathBuf::from("eduterminal")
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

pub fn claude_usage_path() -> PathBuf {
    app_dir().join("claude-usage.json")
}

pub fn ledger_path() -> PathBuf {
    app_dir().join("usage.json")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ledger {
    pub month: String,
    pub claude: u64,
    pub gemini: u64,
    pub openai: u64,
}

impl Default for Ledger {
    fn default() -> Self {
        Self {
            month: current_month(),
            claude: 0,
            gemini: 0,
            openai: 0,
        }
    }
}

impl Ledger {
    pub fn load() -> Self {
        let mut ledger: Ledger = std::fs::read_to_string(ledger_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        ledger.rollover();
        ledger
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(ledger_path(), text).map_err(|e| e.to_string())
    }

    pub fn rollover(&mut self) {
        let month = current_month();
        if self.month != month {
            self.month = month;
            self.claude = 0;
            self.gemini = 0;
            self.openai = 0;
            let _ = self.save();
        }
    }

    pub fn add(&mut self, id: ProviderId, tokens: u64) {
        self.rollover();
        match id {
            ProviderId::Claude => self.claude = self.claude.saturating_add(tokens),
            ProviderId::Gemini => self.gemini = self.gemini.saturating_add(tokens),
            ProviderId::OpenAI => self.openai = self.openai.saturating_add(tokens),
            ProviderId::Cursor => {}
        }
    }

    pub fn get(&self, id: ProviderId) -> u64 {
        match id {
            ProviderId::Claude => self.claude,
            ProviderId::Gemini => self.gemini,
            ProviderId::OpenAI => self.openai,
            ProviderId::Cursor => 0,
        }
    }
}

pub fn current_month() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

pub fn days_until_next_month() -> i64 {
    let today = chrono::Local::now().date_naive();
    let (year, month) = if today.month() == 12 {
        (today.year() + 1, 1)
    } else {
        (today.year(), today.month() + 1)
    };
    let next = chrono::NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(today);
    (next - today).num_days().max(0)
}
