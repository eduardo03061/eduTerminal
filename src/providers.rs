use crate::config::{claude_usage_path, days_until_next_month, Config, Ledger, ProviderId};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SYSTEM: &str = "Eres el asistente de EduTerminal. Responde en español, claro y breve, en texto plano.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Tokens,
    Requests,
    Dollars,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Active,
    Renew,
    Near,
    Over,
    Offline,
    Loading,
}

#[derive(Clone, Debug)]
pub struct UsageSnap {
    pub id: ProviderId,
    pub plan: Option<String>,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub percent: Option<f64>,
    pub unit: Unit,
    pub renew_at: Option<SystemTime>,
    pub connected: bool,
    pub ok_note: String,
    pub err: Option<String>,
}

impl UsageSnap {
    fn empty(id: ProviderId) -> Self {
        Self {
            id,
            plan: None,
            used: None,
            limit: None,
            percent: None,
            unit: Unit::Tokens,
            renew_at: None,
            connected: false,
            ok_note: String::new(),
            err: None,
        }
    }

    pub fn loading(id: ProviderId) -> Self {
        let mut snap = Self::empty(id);
        snap.ok_note = "Leyendo…".into();
        if id == ProviderId::Cursor {
            snap.unit = Unit::Requests;
        }
        snap
    }
}

pub struct ChatReply {
    pub text: String,
    pub tokens: u64,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct CardModel {
    pub id: ProviderId,
    pub title: &'static str,
    pub subtitle: String,
    pub percent_label: String,
    pub percent: f64,
    pub bar: f64,
    pub usage_label: String,
    pub status: String,
    pub status_kind: StatusKind,
    pub note: String,
    pub note_warn: bool,
    pub selected: bool,
}

pub fn loading_snaps() -> Vec<UsageSnap> {
    [
        ProviderId::Claude,
        ProviderId::Gemini,
        ProviderId::Cursor,
        ProviderId::OpenAI,
    ]
    .into_iter()
    .map(UsageSnap::loading)
    .collect()
}

pub fn fetch_all(cfg: &Config) -> Vec<UsageSnap> {
    let cfg = cfg.clone();
    std::thread::scope(|scope| {
        let claude = cfg.clone();
        let gemini = cfg.clone();
        let openai = cfg.clone();
        let h1 = scope.spawn(move || fetch_claude(&claude));
        let h2 = scope.spawn(move || fetch_gemini(&gemini));
        let h3 = scope.spawn(fetch_cursor);
        let h4 = scope.spawn(move || fetch_openai(&openai));
        vec![
            h1.join().unwrap_or_else(|_| failed(ProviderId::Claude)),
            h2.join().unwrap_or_else(|_| failed(ProviderId::Gemini)),
            h3.join().unwrap_or_else(|_| failed(ProviderId::Cursor)),
            h4.join().unwrap_or_else(|_| failed(ProviderId::OpenAI)),
        ]
    })
}

fn failed(id: ProviderId) -> UsageSnap {
    let mut snap = UsageSnap::empty(id);
    snap.err = Some("Falló la consulta de uso.".into());
    snap
}

pub fn chat(cfg: &Config, id: ProviderId, prompt: &str) -> Result<ChatReply, String> {
    match id {
        ProviderId::Claude => chat_claude(cfg, prompt),
        ProviderId::Gemini => chat_gemini(cfg, prompt),
        ProviderId::OpenAI => chat_openai(cfg, prompt),
        ProviderId::Cursor => Err(
            "Cursor no tiene un chat público. El panel sí lee el uso real de tu cuenta. Para preguntar, elige Claude, Gemini u OpenAI."
                .into(),
        ),
    }
}

pub fn active_label(cfg: &Config) -> String {
    let id = cfg.provider();
    if id == ProviderId::Cursor {
        return "Cursor".into();
    }
    let model = short_model(cfg.model(id));
    if model.is_empty() {
        id.name().to_string()
    } else {
        format!("{} {model}", id.name())
    }
}

pub fn short_model(id: &str) -> String {
    let id = id.trim();
    if id.is_empty() {
        return String::new();
    }
    let lower = id.to_lowercase();
    if lower.contains("sonnet") && (lower.contains("3-7") || lower.contains("3.7")) {
        return "Sonnet 3.7".into();
    }
    if lower.contains("sonnet") && lower.contains("4-5") {
        return "Sonnet 4.5".into();
    }
    if lower.contains("sonnet") && lower.contains("4-6") {
        return "Sonnet 4.6".into();
    }
    if lower.contains("opus") {
        return "Opus".into();
    }
    if lower.contains("haiku") {
        return "Haiku".into();
    }
    if lower.contains("2.5-pro") || lower.contains("2.5_pro") {
        return "2.5 Pro".into();
    }
    if lower.contains("2.5-flash") {
        return "2.5 Flash".into();
    }
    if lower.contains("o3-mini") {
        return "o3-mini".into();
    }
    if lower.contains("gpt-4.1-mini") {
        return "GPT-4.1 mini".into();
    }
    if lower.contains("gpt-4o-mini") {
        return "GPT-4o mini".into();
    }
    id.to_string()
}

pub fn build_cards(cfg: &Config, ledger: &Ledger, snaps: &[UsageSnap]) -> Vec<CardModel> {
    [
        ProviderId::Claude,
        ProviderId::Gemini,
        ProviderId::Cursor,
        ProviderId::OpenAI,
    ]
    .into_iter()
    .map(|id| {
        let snap = snaps
            .iter()
            .find(|snap| snap.id == id)
            .cloned()
            .unwrap_or_else(|| UsageSnap::loading(id));
        build_card(cfg, ledger, &snap)
    })
    .collect()
}

pub fn build_card(cfg: &Config, ledger: &Ledger, snap: &UsageSnap) -> CardModel {
    let loading = snap.err.is_none()
        && snap.used.is_none()
        && !snap.connected
        && snap.ok_note == "Leyendo…";
    let subtitle = subtitle_for(cfg, snap);
    if loading {
        return CardModel {
            id: snap.id,
            title: snap.id.name(),
            subtitle,
            percent_label: "…".into(),
            percent: 0.0,
            bar: 0.0,
            usage_label: "Consultando…".into(),
            status: "…".into(),
            status_kind: StatusKind::Loading,
            note: String::new(),
            note_warn: false,
            selected: cfg.provider() == snap.id,
        };
    }

    let session = ledger.get(snap.id) as f64;
    let from_account = snap.used.is_some();
    let used = if from_account {
        snap.used.unwrap_or(0.0)
    } else if snap.id == ProviderId::Cursor {
        0.0
    } else {
        session
    };
    let unit = if from_account { snap.unit } else { Unit::Tokens };
    let configured = cfg.limit_for(snap.id) as f64;
    // Un límite manual en tokens no se puede comparar con un porcentaje del plan.
    let manual = cfg.manual_quota && unit != Unit::Percent;
    let api_limit = snap.limit.filter(|limit| *limit > 0.0).or_else(|| {
        match (snap.used, snap.percent) {
            (Some(used), Some(percent)) if percent > 0.5 => Some(used / (percent / 100.0)),
            _ => None,
        }
    });
    let limit = if snap.id == ProviderId::Cursor {
        if cfg.manual_quota && cfg.cursor_limit > 0 {
            cfg.cursor_limit as f64
        } else {
            api_limit.unwrap_or(0.0)
        }
    } else if manual {
        configured
    } else {
        api_limit.unwrap_or(configured)
    };
    let percent = if !from_account && snap.id == ProviderId::Cursor {
        0.0
    } else if manual && limit > 0.0 {
        used / limit * 100.0
    } else if let Some(percent) = snap.percent.filter(|_| !manual) {
        percent
    } else if limit > 0.0 {
        used / limit * 100.0
    } else {
        0.0
    };
    let offline = if snap.id == ProviderId::Cursor {
        !from_account
    } else {
        !snap.connected && !from_account
    };
    let renew_days = snap.renew_at.and_then(days_until).or_else(|| {
        if !from_account && snap.connected && snap.id != ProviderId::Cursor {
            Some(days_until_next_month())
        } else {
            None
        }
    });
    let (status_kind, status) = if offline {
        (StatusKind::Offline, "Sin conexión".into())
    } else {
        status_label(percent, renew_days)
    };
    let usage_label = if offline && used == 0.0 {
        "sin datos".into()
    } else if limit > 0.0 {
        format_pair(used, limit, unit)
    } else if used > 0.0 || from_account {
        format!("{} {}", format_compact(used), unit_word(unit))
    } else {
        "sin datos".into()
    };
    let mut note = if let Some(err) = &snap.err {
        err.clone()
    } else {
        snap.ok_note.clone()
    };
    if from_account && session > 0.0 && snap.id != ProviderId::Cursor {
        let extra = format!("sesión {}", format_compact(session));
        note = if note.is_empty() {
            extra
        } else {
            format!("{note} · {extra}")
        };
    }
    let percent_label = if offline {
        "—".into()
    } else {
        format!("{:.0}%", percent.max(0.0).round())
    };
    CardModel {
        id: snap.id,
        title: snap.id.name(),
        subtitle,
        percent_label,
        percent,
        bar: (percent / 100.0).clamp(0.0, 1.0),
        usage_label,
        status,
        status_kind,
        note,
        note_warn: snap.err.is_some(),
        selected: cfg.provider() == snap.id,
    }
}

fn subtitle_for(cfg: &Config, snap: &UsageSnap) -> String {
    if snap.id == ProviderId::Cursor {
        let plan = snap.plan.clone().unwrap_or_else(|| "Cursor".into());
        if plan.to_lowercase().starts_with("cursor") {
            plan
        } else {
            format!("Cursor {plan}")
        }
    } else {
        let plan = snap
            .plan
            .clone()
            .unwrap_or_else(|| cfg.plan_label(snap.id).to_string());
        let model = short_model(cfg.model(snap.id));
        if model.is_empty() || snap.unit == Unit::Percent {
            plan
        } else {
            format!("{plan} · {model}")
        }
    }
}

pub fn status_label(percent: f64, renew_days: Option<i64>) -> (StatusKind, String) {
    if percent >= 100.0 {
        return (StatusKind::Over, "Límite".into());
    }
    if percent >= 75.0 {
        return (StatusKind::Near, "Cerca límite".into());
    }
    if let Some(days) = renew_days {
        return (StatusKind::Renew, format!("Renueva {days}d"));
    }
    (StatusKind::Active, "Activo".into())
}

pub fn format_compact(value: f64) -> String {
    let sign = if value < 0.0 { "-" } else { "" };
    let value = value.abs();
    if value >= 1_000_000.0 {
        return format!("{sign}{:.1}M", value / 1_000_000.0);
    }
    if value >= 1_000.0 {
        let rounded = value.round();
        if (value - rounded).abs() < 0.05 && (rounded as u64).is_multiple_of(1000) {
            return format!("{sign}{}k", (value / 1000.0).round() as u64);
        }
        let kilos = value / 1000.0;
        if (kilos - kilos.round()).abs() < 0.05 {
            return format!("{sign}{}k", kilos.round() as u64);
        }
        return format!("{sign}{kilos:.1}k");
    }
    format!("{sign}{}", value.round() as u64)
}

fn format_pair(used: f64, limit: f64, unit: Unit) -> String {
    match unit {
        Unit::Tokens => format!("{} / {} tokens", format_compact(used), format_compact(limit)),
        Unit::Requests => format!(
            "{} / {} peticiones",
            format_compact(used),
            format_compact(limit)
        ),
        Unit::Dollars => format!("${used:.2} / ${limit:.2}"),
        Unit::Percent => format!("{used:.0}% del plan"),
    }
}

fn unit_word(unit: Unit) -> &'static str {
    match unit {
        Unit::Tokens => "tokens",
        Unit::Requests => "peticiones",
        Unit::Dollars => "USD",
        Unit::Percent => "%",
    }
}

fn fetch_claude(cfg: &Config) -> UsageSnap {
    let mut snap = UsageSnap::empty(ProviderId::Claude);
    let plan = std::fs::read_to_string(claude_usage_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    if plan.is_some_and(|value| apply_claude_plan(&mut snap, &value)) {
        return snap;
    }
    let chat = cfg.claude_api_key();
    let usage_key = cfg.claude_usage_key();
    snap.connected = !chat.is_empty() || !usage_key.is_empty();
    if usage_key.is_empty() {
        snap.err = Some("Abre claude en una pestaña y envía un mensaje para ver el uso de tu plan, o pon una clave de API en Ajustes.".into());
        return snap;
    }
    match claude_usage(&usage_key) {
        Ok(tokens) => {
            snap.used = Some(tokens);
            snap.connected = true;
            snap.ok_note = "cuenta · últimos 30 días".into();
        }
        Err(err) if is_denied(&err) => {
            snap.ok_note =
                "la clave no puede leer el uso de la organización; mostrando esta app".into();
        }
        Err(err) => snap.err = Some(err),
    }
    snap
}

/// Muestra la ventana más gastada de las que siguen vigentes.
fn apply_claude_plan(snap: &mut UsageSnap, value: &Value) -> bool {
    let mut notes = Vec::new();
    let mut top: Option<f64> = None;
    for (key, label) in [("five_hour", "5 h"), ("seven_day", "semana")] {
        let window = &value["rate_limits"][key];
        let (Some(used), Some(reset)) = (
            as_f64(&window["used_percentage"]),
            parse_time_value(&window["resets_at"]),
        ) else {
            continue;
        };
        if reset <= SystemTime::now() {
            continue;
        }
        let when = chrono::DateTime::<chrono::Local>::from(reset).format("%d/%m %H:%M");
        notes.push(format!("{label}: {used:.0}%, renueva {when}"));
        top = Some(top.map_or(used, |top| top.max(used)));
    }
    if top.is_none() {
        return false;
    }
    snap.plan = Some("Claude Code".into());
    snap.used = top;
    snap.limit = Some(100.0);
    snap.percent = top;
    snap.unit = Unit::Percent;
    snap.connected = true;
    snap.ok_note = notes.join("\n");
    true
}

fn fetch_openai(cfg: &Config) -> UsageSnap {
    let mut snap = UsageSnap::empty(ProviderId::OpenAI);
    let chat = cfg.openai_api_key();
    let usage_key = cfg.openai_usage_key();
    snap.connected = !chat.is_empty() || !usage_key.is_empty();
    if usage_key.is_empty() {
        snap.err = Some("Falta OPENAI_API_KEY o la clave en Ajustes.".into());
        return snap;
    }
    match openai_usage(&usage_key) {
        Ok(tokens) => {
            snap.used = Some(tokens);
            snap.connected = true;
            snap.ok_note = "cuenta · últimos 30 días".into();
        }
        Err(err) if is_denied(&err) => {
            snap.ok_note =
                "la clave no puede leer el uso de la organización; mostrando esta app".into();
        }
        Err(err) => snap.err = Some(err),
    }
    snap
}

fn fetch_gemini(cfg: &Config) -> UsageSnap {
    let mut snap = UsageSnap::empty(ProviderId::Gemini);
    let key = cfg.gemini_api_key();
    if key.is_empty() {
        snap.err = Some("Falta GEMINI_API_KEY o la clave en Ajustes.".into());
        return snap;
    }
    // shortcut: Gemini no publica la cuota de una API key; el contador es el uso real de esta app
    match gemini_ping(&key) {
        Ok(()) => {
            snap.connected = true;
            snap.ok_note =
                "Gemini no publica la cuota de la cuenta. Esto es el uso real dentro de EduTerminal."
                    .into();
        }
        Err(err) => snap.err = Some(err),
    }
    snap
}

fn fetch_cursor() -> UsageSnap {
    // El medidor de Cursor no está documentado. Es el mismo endpoint que usa la app, con el token local.
    let mut snap = UsageSnap::empty(ProviderId::Cursor);
    snap.unit = Unit::Dollars;
    let token = match cursor_token() {
        Ok(token) => token,
        Err(err) => {
            snap.err = Some(err);
            return snap;
        }
    };
    let client = http(20);
    let checksum = cursor_checksum();
    if let Ok(plan) = cursor_post(
        &client,
        &token,
        checksum.as_deref(),
        "/aiserver.v1.DashboardService/GetPlanInfo",
    ) {
        snap.plan = extract_plan_name(&plan);
    }
    if snap.plan.is_none() {
        if let Ok(membership) = cursor_membership() {
            if !membership.trim().is_empty() {
                snap.plan = Some(pretty_membership(membership.trim()));
            }
        }
    }
    let mut failures: Vec<String> = Vec::new();
    let sum = checksum.as_deref();
    let reads: [Result<Value, String>; 5] = [
        cursor_post(
            &client,
            &token,
            sum,
            "/aiserver.v1.DashboardService/GetCurrentPeriodUsage",
        ),
        cursor_get(&client, &token, sum, "https://api2.cursor.sh/auth/usage"),
        cursor_get(&client, &token, sum, "https://cursor.com/api/usage-summary"),
        cursor_get_cookie(&client, &token, "https://cursor.com/api/usage-summary"),
        cursor_get(&client, &token, sum, "https://cursor.com/api/usage"),
    ];
    for read in reads {
        match read {
            Ok(value) => {
                if apply_cursor_usage(&mut snap, &value) {
                    snap.err = None;
                    break;
                }
            }
            Err(err) => failures.push(err),
        }
    }
    if snap.used.is_none() {
        let detail = failures
            .iter()
            .map(|err| clip(&redact(err), 80))
            .collect::<Vec<_>>()
            .join(" | ");
        snap.err = Some(if detail.is_empty() {
            "Cursor respondió sin datos de uso.".into()
        } else if snap.plan.is_some() {
            "La sesión leyó el plan, pero Cursor rechazó el medidor de uso. Cierra Cursor y ábrelo otra vez.".into()
        } else {
            friendly_cursor_err(&detail)
        });
    }
    if snap.plan.is_none() {
        snap.plan = Some("Cursor".into());
    }
    if snap.used.is_none() && snap.err.is_none() {
        snap.err = Some("Cursor respondió sin datos de uso.".into());
    }
    snap
}

fn claude_usage(key: &str) -> Result<f64, String> {
    let client = http(20);
    let start = (chrono::Utc::now() - chrono::Duration::days(30))
        .format("%Y-%m-%dT00:00:00Z")
        .to_string();
    let mut last = String::from("sin respuesta");
    for version in ["2023-06-01", "2026-10-21"] {
        let response = client
            .get("https://api.anthropic.com/v1/organizations/usage_report/messages")
            .header("x-api-key", key)
            .header("anthropic-version", version)
            .query(&[
                ("starting_at", start.as_str()),
                ("bucket_width", "1d"),
                ("limit", "31"),
            ])
            .send()
            .map_err(|err| redact(&err.to_string()))?;
        let status = response.status();
        let text = response.text().map_err(|err| redact(&err.to_string()))?;
        if status.as_u16() == 400 && version == "2023-06-01" {
            last = format!("400: {}", clip(&redact(&text), 160));
            continue;
        }
        if !status.is_success() {
            return Err(format!("{status}: {}", clip(&redact(&text), 180)));
        }
        let value: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
        if value.get("data").is_none() {
            return Err(format!(
                "respuesta de uso no reconocida ({})",
                clip(&value.to_string(), 120)
            ));
        }
        return Ok(sum_anthropic(&value));
    }
    Err(last)
}

fn openai_usage(key: &str) -> Result<f64, String> {
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|err| err.to_string())?
        .as_secs()
        .saturating_sub(30 * 24 * 3600);
    let response = http(20)
        .get("https://api.openai.com/v1/organization/usage/completions")
        .bearer_auth(key)
        .query(&[
            ("start_time", start.to_string()),
            ("bucket_width", "1d".into()),
            ("limit", "31".into()),
        ])
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    let value = parse_resp(response)?;
    if value.get("data").is_none() {
        return Err(format!(
            "respuesta de uso no reconocida ({})",
            clip(&value.to_string(), 120)
        ));
    }
    Ok(sum_openai(&value))
}

fn gemini_ping(key: &str) -> Result<(), String> {
    let response = http(15)
        .get("https://generativelanguage.googleapis.com/v1beta/models")
        .query(&[("pageSize", "1"), ("key", key)])
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    let status = response.status();
    let text = response.text().unwrap_or_default();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!("{status}: {}", clip(&redact(&text), 160)))
    }
}

fn chat_claude(cfg: &Config, prompt: &str) -> Result<ChatReply, String> {
    let key = cfg.claude_api_key();
    if key.is_empty() {
        return Err("Falta la clave de Claude. Ábrela en el menú → Ajustes, o define ANTHROPIC_API_KEY.".into());
    }
    let model = cfg.claude_model.clone();
    let response = http(90)
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &key)
        .header("anthropic-version", "2023-06-01")
        .json(&serde_json::json!({
            "model": model,
            "max_tokens": 1200,
            "system": SYSTEM,
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    let value = parse_resp(response)?;
    if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(message.to_string());
    }
    let text = value
        .get("content")
        .and_then(|c| c.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err("Claude respondió vacío.".into());
    }
    let input = value.pointer("/usage/input_tokens").and_then(as_f64).unwrap_or(0.0);
    let output = value.pointer("/usage/output_tokens").and_then(as_f64).unwrap_or(0.0);
    let cache = value
        .pointer("/usage/cache_read_input_tokens")
        .and_then(as_f64)
        .unwrap_or(0.0)
        + value
            .pointer("/usage/cache_creation_input_tokens")
            .and_then(as_f64)
            .unwrap_or(0.0);
    Ok(ChatReply {
        text,
        tokens: (input + output + cache).round() as u64,
        model: value
            .get("model")
            .and_then(|m| m.as_str())
            .unwrap_or(&model)
            .to_string(),
    })
}

fn chat_openai(cfg: &Config, prompt: &str) -> Result<ChatReply, String> {
    let key = cfg.openai_api_key();
    if key.is_empty() {
        return Err(
            "Falta la clave de OpenAI. Ábrela en el menú → Ajustes, o define OPENAI_API_KEY."
                .into(),
        );
    }
    let model = cfg.openai_model.clone();
    let mut body = serde_json::json!({
        "model": model,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": prompt}
        ]
    });
    if model.starts_with('o') || model.starts_with("gpt-5") {
        body["max_completion_tokens"] = serde_json::json!(1200);
    } else {
        body["max_tokens"] = serde_json::json!(1200);
    }
    let response = http(90)
        .post("https://api.openai.com/v1/chat/completions")
        .bearer_auth(key)
        .json(&body)
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    let value = parse_resp(response)?;
    if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(message.to_string());
    }
    let content = value.pointer("/choices/0/message/content");
    let text = match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return Err("OpenAI respondió vacío.".into());
    }
    let tokens = value
        .pointer("/usage/total_tokens")
        .and_then(as_f64)
        .unwrap_or(0.0)
        .round() as u64;
    Ok(ChatReply { text, tokens, model })
}

fn chat_gemini(cfg: &Config, prompt: &str) -> Result<ChatReply, String> {
    let key = cfg.gemini_api_key();
    if key.is_empty() {
        return Err(
            "Falta la clave de Gemini. Ábrela en el menú → Ajustes, o define GEMINI_API_KEY."
                .into(),
        );
    }
    let model = cfg.gemini_model.clone();
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
    );
    let response = http(90)
        .post(url)
        .query(&[("key", key.as_str())])
        .json(&serde_json::json!({
            "systemInstruction": {"parts": [{"text": SYSTEM}]},
            "contents": [{"role": "user", "parts": [{"text": prompt}]}]
        }))
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    let value = parse_resp(response)?;
    if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(message.to_string());
    }
    let text = value
        .pointer("/candidates/0/content/parts")
        .and_then(|parts| parts.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        let reason = value
            .pointer("/candidates/0/finishReason")
            .and_then(|v| v.as_str())
            .unwrap_or("sin texto");
        return Err(format!("Gemini no devolvió texto ({reason})."));
    }
    let usage = value.get("usageMetadata");
    let tokens = usage
        .map(|usage| {
            usage.get("promptTokenCount").and_then(as_f64).unwrap_or(0.0)
                + usage.get("candidatesTokenCount").and_then(as_f64).unwrap_or(0.0)
                + usage.get("thoughtsTokenCount").and_then(as_f64).unwrap_or(0.0)
        })
        .unwrap_or(0.0)
        .round() as u64;
    Ok(ChatReply { text, tokens, model })
}

fn http(seconds: u64) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(seconds))
        .user_agent("EduTerminal/0.1")
        .build()
        .expect("cliente http")
}

fn parse_resp(response: reqwest::blocking::Response) -> Result<Value, String> {
    let status = response.status();
    let text = response.text().map_err(|err| redact(&err.to_string()))?;
    if !status.is_success() {
        return Err(format!("{status}: {}", clip(&redact(&text), 180)));
    }
    serde_json::from_str(&text).map_err(|err| format!("JSON: {err}"))
}

fn cursor_post(
    client: &reqwest::blocking::Client,
    token: &str,
    checksum: Option<&str>,
    path: &str,
) -> Result<Value, String> {
    let mut request = client
        .post(format!("https://api2.cursor.sh{path}"))
        .bearer_auth(token)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1");
    if let Some(checksum) = checksum {
        request = request.header("x-cursor-checksum", checksum);
    }
    let response = request
        .body("{}")
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    parse_resp(response)
}

fn cursor_get(
    client: &reqwest::blocking::Client,
    token: &str,
    checksum: Option<&str>,
    url: &str,
) -> Result<Value, String> {
    let mut request = client.get(url).bearer_auth(token);
    if let Some(checksum) = checksum {
        request = request.header("x-cursor-checksum", checksum);
    }
    let response = request.send().map_err(|err| redact(&err.to_string()))?;
    parse_resp(response)
}

fn cursor_checksum() -> Option<String> {
    let path = cursor_db()?;
    let machine = ["telemetry.machineId", "storage.serviceMachineId"]
        .into_iter()
        .find_map(|key| read_state(&path, key).ok())?;
    let machine = machine.trim().trim_matches('"').trim();
    if machine.is_empty() {
        None
    } else {
        Some(make_checksum(machine))
    }
}

fn make_checksum(machine_id: &str) -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() / 1_000_000)
        .unwrap_or(0);
    let mut bytes = [
        ((timestamp >> 40) & 255) as u8,
        ((timestamp >> 32) & 255) as u8,
        ((timestamp >> 24) & 255) as u8,
        ((timestamp >> 16) & 255) as u8,
        ((timestamp >> 8) & 255) as u8,
        (timestamp & 255) as u8,
    ];
    let mut salt = 165u8;
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (*byte ^ salt).wrapping_add((index % 256) as u8);
        salt = *byte;
    }
    format!("{}{machine_id}", b64_encode(&bytes))
}

fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    if i < data.len() {
        let rest = data.len() - i;
        let mut n = (data[i] as u32) << 16;
        if rest == 2 {
            n |= (data[i + 1] as u32) << 8;
        }
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if rest == 2 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        }
    }
    out
}

fn cursor_get_cookie(
    client: &reqwest::blocking::Client,
    token: &str,
    url: &str,
) -> Result<Value, String> {
    let cookie = session_cookie(token).ok_or_else(|| "sin cookie de sesión".to_string())?;
    let response = client
        .get(url)
        .header("Cookie", cookie)
        .send()
        .map_err(|err| redact(&err.to_string()))?;
    parse_resp(response)
}

fn apply_cursor_usage(snap: &mut UsageSnap, value: &Value) -> bool {
    if let Some(period) = extract_period(value) {
        snap.used = Some(period.used_dollars);
        if period.limit_dollars > 0.0 {
            snap.limit = Some(period.limit_dollars);
        }
        snap.percent = period.percent;
        snap.renew_at = period.renew_at.or(snap.renew_at);
        snap.unit = Unit::Dollars;
        snap.connected = true;
        snap.ok_note = "cuenta".into();
        return true;
    }
    if let Some((used, limit)) = extract_requests(value) {
        snap.used = Some(used);
        snap.limit = Some(limit);
        snap.percent = Some(used / limit * 100.0);
        snap.unit = Unit::Requests;
        snap.connected = true;
        snap.ok_note = "cuenta".into();
        return true;
    }
    if let Some(summary) = extract_summary(value) {
        snap.used = Some(summary.used);
        snap.limit = Some(summary.limit);
        snap.percent = Some(summary.used / summary.limit * 100.0);
        snap.unit = summary.unit;
        snap.renew_at = summary.renew_at.or(snap.renew_at);
        snap.connected = true;
        snap.ok_note = "cuenta".into();
        return true;
    }
    false
}

struct Summary {
    used: f64,
    limit: f64,
    unit: Unit,
    renew_at: Option<SystemTime>,
}

fn extract_summary(value: &Value) -> Option<Summary> {
    let bucket = value
        .get("individualUsage")
        .or_else(|| value.get("teamUsage"))?;
    let pool = bucket.get("plan").or_else(|| bucket.get("overall"))?;
    let used = pool.get("used").and_then(as_f64)?;
    let limit = pool.get("limit").and_then(as_f64)?;
    if limit <= 0.0 {
        return None;
    }
    let unit = if used.fract() > 0.001 || limit.fract() > 0.001 || limit > 10_000.0 {
        Unit::Dollars
    } else {
        Unit::Requests
    };
    Some(Summary {
        used,
        limit,
        unit,
        renew_at: value.get("billingCycleEnd").and_then(parse_time_value),
    })
}

fn session_cookie(token: &str) -> Option<String> {
    let sub = jwt_payload(token)?.get("sub")?.as_str()?.to_string();
    let user = sub.rsplit('|').next().unwrap_or(&sub);
    if user.is_empty() {
        return None;
    }
    Some(format!("WorkosCursorSessionToken={user}%3A%3A{token}"))
}

fn jwt_payload(token: &str) -> Option<Value> {
    let part = token.split('.').nth(1)?;
    let bytes = b64url_decode(part)?;
    serde_json::from_slice(&bytes).ok()
}

fn b64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut text = input.replace('-', "+").replace('_', "/");
    while text.len() % 4 != 0 {
        text.push('=');
    }
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let n = |c: u8| -> Option<u8> {
            match c {
                b'A'..=b'Z' => Some(c - b'A'),
                b'a'..=b'z' => Some(c - b'a' + 26),
                b'0'..=b'9' => Some(c - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                b'=' => Some(0),
                _ => None,
            }
        };
        let a = n(bytes[i])?;
        let b = n(bytes[i + 1])?;
        let c = n(bytes[i + 2])?;
        let d = n(bytes[i + 3])?;
        out.push((a << 2) | (b >> 4));
        if bytes[i + 2] != b'=' {
            out.push((b << 4) | (c >> 2));
        }
        if bytes[i + 3] != b'=' {
            out.push((c << 6) | d);
        }
        i += 4;
    }
    Some(out)
}

fn cursor_token() -> Result<String, String> {
    let path = cursor_db().ok_or_else(|| {
        "No encuentro la sesión de Cursor. Ábrelo e inicia sesión en este usuario.".to_string()
    })?;
    let mut last_err = None;
    for key in [
        "cursorAuth/accessToken",
        "cursorAuth/cachedAccessToken",
        "cursorAuth/token",
    ] {
        match read_state(&path, key) {
            Ok(value) => {
                let token = value.trim().trim_matches('"').trim().to_string();
                if token.len() > 20 {
                    return Ok(token);
                }
            }
            Err(err) => last_err = Some(err),
        }
    }
    if let Some(err) = last_err.filter(|err| err != "sin valor") {
        return Err(format!("No pude leer la sesión de Cursor: {err}"));
    }
    Err("Cursor está instalado, pero no hay una sesión. Inicia sesión en Cursor.".into())
}

fn cursor_membership() -> Result<String, String> {
    let path = cursor_db().ok_or_else(|| "sin base".to_string())?;
    read_state(&path, "cursorAuth/stripeMembershipType")
}

fn cursor_db() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let path = PathBuf::from(appdata).join("Cursor/User/globalStorage/state.vscdb");
    path.exists().then_some(path)
}

fn read_state(path: &Path, key: &str) -> Result<String, String> {
    let conn = open_cursor_db(path)?;
    let mut saw_table = false;
    for table in ["ItemTable", "cursorDiskKV"] {
        let sql = format!("SELECT value FROM {table} WHERE key = ?1");
        let mut stmt = match conn.prepare(&sql) {
            Ok(stmt) => stmt,
            Err(_) => continue,
        };
        saw_table = true;
        let mut rows = stmt.query([key]).map_err(|err| err.to_string())?;
        let Some(row) = rows.next().map_err(|err| err.to_string())? else {
            continue;
        };
        let bytes = match row.get::<_, Vec<u8>>(0) {
            Ok(bytes) => bytes,
            Err(_) => row
                .get::<_, String>(0)
                .map_err(|err| err.to_string())?
                .into_bytes(),
        };
        let text = String::from_utf8_lossy(&bytes).trim().to_string();
        if !text.is_empty() {
            return Ok(text);
        }
    }
    if saw_table {
        Err("sin valor".into())
    } else {
        Err("La base de Cursor no tiene la tabla de sesión.".into())
    }
}

fn open_cursor_db(path: &Path) -> Result<Connection, String> {
    let uri = sqlite_ro_uri(path);
    let conn = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .or_else(|_| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY))
    .map_err(|err| format!("No pude leer la base de Cursor: {err}"))?;
    conn.busy_timeout(Duration::from_secs(2)).ok();
    Ok(conn)
}

fn sqlite_ro_uri(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    if let Some(rest) = text.strip_prefix("//?/") {
        text = rest.to_string();
    }
    let text = text.replace(' ', "%20").replace('#', "%23");
    format!("file:///{text}?mode=ro")
}

pub struct Period {
    pub used_dollars: f64,
    pub limit_dollars: f64,
    pub percent: Option<f64>,
    pub renew_at: Option<SystemTime>,
}

pub fn extract_period(value: &Value) -> Option<Period> {
    let plan = value.get("planUsage")?;
    let included = plan
        .get("includedSpend")
        .and_then(as_f64)
        .or_else(|| plan.get("totalSpend").and_then(as_f64))
        .unwrap_or(0.0);
    let limit = plan.get("limit").and_then(as_f64).unwrap_or(0.0);
    let percent = plan
        .get("totalPercentUsed")
        .and_then(as_f64)
        .filter(|p| p.is_finite());
    if limit == 0.0 && included == 0.0 && percent.unwrap_or(0.0) == 0.0 {
        return None;
    }
    Some(Period {
        used_dollars: included / 100.0,
        limit_dollars: limit / 100.0,
        percent,
        renew_at: value.get("billingCycleEnd").and_then(parse_time_value),
    })
}

pub fn extract_plan_name(value: &Value) -> Option<String> {
    for candidate in [
        value.pointer("/planInfo/planName"),
        value.pointer("/plan/planName"),
        value.get("planName"),
    ] {
        if let Some(name) = candidate.and_then(|v| v.as_str()) {
            let name = name.trim();
            if !name.is_empty() && !name.eq_ignore_ascii_case("null") {
                return Some(name.to_string());
            }
        }
    }
    None
}

pub fn extract_requests(value: &Value) -> Option<(f64, f64)> {
    let mut used = 0.0;
    let mut limit = 0.0;
    let mut found = false;
    walk_requests(value, &mut used, &mut limit, &mut found);
    (found && limit > 0.0).then_some((used, limit))
}

fn walk_requests(value: &Value, used: &mut f64, limit: &mut f64, found: &mut bool) {
    match value {
        Value::Array(items) => {
            for item in items {
                walk_requests(item, used, limit, found);
            }
        }
        Value::Object(map) => {
            if let Some(requests) = map.get("numRequests").and_then(as_f64) {
                *used += requests;
                *found = true;
                if let Some(max) = map.get("maxRequestUsage").and_then(as_f64) {
                    if max > *limit {
                        *limit = max;
                    }
                }
            }
            for child in map.values() {
                if child.is_object() || child.is_array() {
                    walk_requests(child, used, limit, found);
                }
            }
        }
        _ => {}
    }
}

pub fn sum_openai(value: &Value) -> f64 {
    let mut total = 0.0;
    let Some(data) = value.get("data").and_then(|d| d.as_array()) else {
        return 0.0;
    };
    for bucket in data {
        let Some(results) = bucket.get("results").and_then(|r| r.as_array()) else {
            continue;
        };
        for result in results {
            total += result.get("input_tokens").and_then(as_f64).unwrap_or(0.0);
            total += result.get("output_tokens").and_then(as_f64).unwrap_or(0.0);
        }
    }
    total
}

pub fn sum_anthropic(value: &Value) -> f64 {
    let mut total = 0.0;
    let Some(data) = value.get("data").and_then(|d| d.as_array()) else {
        return 0.0;
    };
    for bucket in data {
        let Some(results) = bucket.get("results").and_then(|r| r.as_array()) else {
            continue;
        };
        for result in results {
            total += result
                .get("uncached_input_tokens")
                .and_then(as_f64)
                .unwrap_or(0.0);
            total += result.get("output_tokens").and_then(as_f64).unwrap_or(0.0);
            total += result
                .get("cache_read_input_tokens")
                .and_then(as_f64)
                .unwrap_or(0.0);
            total += result
                .get("cache_creation_input_tokens")
                .and_then(as_f64)
                .unwrap_or(0.0);
            if let Some(cache) = result.get("cache_creation") {
                total += cache
                    .get("ephemeral_5m_input_tokens")
                    .and_then(as_f64)
                    .unwrap_or(0.0);
                total += cache
                    .get("ephemeral_1h_input_tokens")
                    .and_then(as_f64)
                    .unwrap_or(0.0);
            }
        }
    }
    total
}

fn as_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_i64().map(|n| n as f64))
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

fn parse_time_value(value: &Value) -> Option<SystemTime> {
    if let Some(n) = value.as_i64() {
        return unix_to_system(n);
    }
    if let Some(n) = value.as_f64() {
        return unix_to_system(n as i64);
    }
    let text = value.as_str()?;
    if let Ok(n) = text.parse::<i64>() {
        return unix_to_system(n);
    }
    let dt = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    unix_to_system(dt.timestamp())
}

fn unix_to_system(n: i64) -> Option<SystemTime> {
    if n <= 0 {
        return None;
    }
    let secs = if n > 10_000_000_000 { n / 1000 } else { n };
    UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
}

pub fn days_until(time: SystemTime) -> Option<i64> {
    let dur = time.duration_since(SystemTime::now()).ok()?;
    let secs = dur.as_secs();
    if secs == 0 {
        Some(0)
    } else {
        Some(((secs + 86_399) / 86_400) as i64)
    }
}

fn pretty_membership(value: &str) -> String {
    match value.to_ascii_lowercase().as_str() {
        "pro" | "pro_plus" => "Pro".into(),
        "ultra" => "Ultra".into(),
        "free" | "free_trial" => "Free".into(),
        "business" | "team" => "Team".into(),
        "enterprise" => "Enterprise".into(),
        other => other.to_string(),
    }
}

fn friendly_cursor_err(err: &str) -> String {
    if is_denied(err) {
        "La sesión de Cursor caducó. Ábrelo de nuevo para renovarla.".into()
    } else {
        err.to_string()
    }
}

fn is_denied(err: &str) -> bool {
    let err = err.to_ascii_lowercase();
    err.contains("401") || err.contains("403") || err.contains("unauthorized")
}

fn redact(text: &str) -> String {
    let mut text = text.to_string();
    if let Some(q) = text.find('?') {
        let tail = &text[q + 1..];
        let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
        text.replace_range(q + 1..q + 1 + end, "…");
    }
    while let Some(i) = text.find("Bearer ") {
        let rest = &text[i + 7..];
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        text.replace_range(i..i + 7 + len, "Bearer [token]");
    }
    while let Some(i) = text.find("WorkosCursorSessionToken=") {
        let rest = &text[i..];
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        text.replace_range(i..i + len, "[cookie]");
    }
    while let Some(i) = text.find("sk-") {
        let rest = &text[i + 3..];
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        text.replace_range(i..i + 3 + len, "[clave]");
    }
    text
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.replace(['\n', '\r'], " ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_numbers_match_the_meter() {
        assert_eq!(format_compact(142_800.0), "142.8k");
        assert_eq!(format_compact(200_000.0), "200k");
        assert_eq!(format_compact(1_000_000.0), "1.0M");
        assert_eq!(format_compact(48_200.0), "48.2k");
        assert_eq!(format_compact(392.0), "392");
        assert_eq!(format_compact(150_000.0), "150k");
    }

    #[test]
    fn status_follows_percent_then_renewal() {
        assert_eq!(status_label(71.0, None).1, "Activo");
        assert_eq!(status_label(25.0, Some(12)).1, "Renueva 12d");
        assert_eq!(status_label(78.0, Some(3)).1, "Cerca límite");
        assert_eq!(status_label(110.0, Some(1)).1, "Límite");
    }

    #[test]
    fn sums_provider_usage_without_double_counting_cache() {
        let openai = serde_json::json!({
            "data": [{"results": [{"input_tokens": 100, "output_tokens": 40, "input_cached_tokens": 10}]}]
        });
        assert_eq!(sum_openai(&openai), 140.0);
        let claude = serde_json::json!({
            "data": [{"results": [{
                "uncached_input_tokens": 10,
                "output_tokens": 5,
                "cache_read_input_tokens": 2,
                "cache_creation": {"ephemeral_5m_input_tokens": 3, "ephemeral_1h_input_tokens": 0}
            }]}]
        });
        assert_eq!(sum_anthropic(&claude), 20.0);
    }

    #[test]
    fn parses_cursor_period_and_requests() {
        let period = serde_json::json!({
            "planUsage": {"includedSpend": "23222", "limit": "40000", "totalPercentUsed": 58.0},
            "billingCycleEnd": "1893456000000"
        });
        let parsed = extract_period(&period).unwrap();
        assert!((parsed.used_dollars - 232.22).abs() < 0.001);
        assert!((parsed.limit_dollars - 400.0).abs() < 0.001);
        assert_eq!(parsed.percent, Some(58.0));
        assert!(parsed.renew_at.is_some());
        let requests = serde_json::json!({"gpt-4": {"numRequests": 392, "maxRequestUsage": 500}});
        assert_eq!(extract_requests(&requests), Some((392.0, 500.0)));
    }

    #[test]
    fn cards_use_real_amounts_against_the_configured_scale() {
        let mut cfg = Config::default();
        cfg.manual_quota = false;
        cfg.claude_limit = 200_000;
        let snap = UsageSnap {
            id: ProviderId::Claude,
            plan: Some("Plan Max".into()),
            used: Some(142_800.0),
            limit: None,
            percent: None,
            unit: Unit::Tokens,
            renew_at: None,
            connected: true,
            ok_note: "cuenta · últimos 30 días".into(),
            err: None,
        };
        let card = build_card(&cfg, &Ledger::default(), &snap);
        assert_eq!(card.percent_label, "71%");
        assert_eq!(card.usage_label, "142.8k / 200k tokens");
        assert_eq!(card.status, "Activo");
        assert_eq!(card.subtitle, "Plan Max · Sonnet 4.5");

        cfg.manual_quota = true;
        cfg.gemini_limit = 1_000_000;
        let mut ledger = Ledger::default();
        ledger.gemini = 245_000;
        let gemini = UsageSnap {
            id: ProviderId::Gemini,
            plan: None,
            used: None,
            limit: None,
            percent: None,
            unit: Unit::Tokens,
            renew_at: None,
            connected: true,
            ok_note: "local".into(),
            err: None,
        };
        let card = build_card(&cfg, &ledger, &gemini);
        assert_eq!(card.usage_label, "245k / 1.0M tokens");
        assert_eq!(card.percent_label, "25%");
        assert!(card.status.starts_with("Renueva"));

        let cursor = UsageSnap {
            id: ProviderId::Cursor,
            plan: Some("Pro".into()),
            used: Some(392.0),
            limit: Some(500.0),
            percent: Some(78.4),
            unit: Unit::Requests,
            renew_at: None,
            connected: true,
            ok_note: "cuenta".into(),
            err: None,
        };
        cfg.manual_quota = false;
        let card = build_card(&cfg, &Ledger::default(), &cursor);
        assert_eq!(card.usage_label, "392 / 500 peticiones");
        assert_eq!(card.status, "Cerca límite");
        assert_eq!(card.percent_label, "78%");
    }

    #[test]
    fn claude_plan_shows_the_fullest_live_window() {
        let soon = chrono::Utc::now().timestamp() + 3600;
        let mut value = serde_json::json!({"rate_limits": {
            "five_hour": {"used_percentage": 23.5, "resets_at": soon},
            "seven_day": {"used_percentage": 80, "resets_at": soon}
        }});
        let mut snap = UsageSnap::empty(ProviderId::Claude);
        assert!(apply_claude_plan(&mut snap, &value));
        let cfg = Config::default();
        assert!(cfg.manual_quota);
        let card = build_card(&cfg, &Ledger::default(), &snap);
        assert_eq!(card.percent_label, "80%");
        assert_eq!(card.usage_label, "80% del plan");
        assert_eq!(card.status, "Cerca límite");
        assert_eq!(card.subtitle, "Claude Code");

        value["rate_limits"]["seven_day"]["resets_at"] = 1.into();
        assert!(apply_claude_plan(&mut snap, &value));
        assert_eq!(snap.percent, Some(23.5));
        value["rate_limits"]["five_hour"]["resets_at"] = 1.into();
        assert!(!apply_claude_plan(&mut snap, &value));
    }

    #[test]
    fn redacts_secrets() {
        let clean = redact("https://x.test/v1?key=SECRET sk-ant-abc failed");
        assert!(!clean.contains("SECRET"));
        assert!(!clean.contains("sk-ant"));
        assert!(clean.contains("[clave]"));
    }
}
