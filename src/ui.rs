use crate::app::EduApp;
use crate::config::{self, ProviderId};
use crate::providers::{self, CardModel, StatusKind};
use crate::session::{self, Block, BlockKind, Span, Style};
use eframe::egui::{self, Color32, CornerRadius, FontId, Frame, Margin, RichText, Sense, Stroke};

const MAC: bool = cfg!(target_os = "macos");
/// La tecla de los atajos de la app.
const CMD: &str = if MAC { "Cmd" } else { "Ctrl" };

const BG: Color32 = Color32::from_rgb(13, 17, 23);
const SIDE: Color32 = Color32::from_rgb(16, 21, 28);
const TOP: Color32 = Color32::from_rgb(14, 18, 24);
const CARD: Color32 = Color32::from_rgb(22, 28, 38);
const CARD_ON: Color32 = Color32::from_rgb(24, 36, 42);
const LINE: Color32 = Color32::from_rgb(42, 52, 68);
const TEXT: Color32 = Color32::from_rgb(220, 228, 236);
const MUTED: Color32 = Color32::from_rgb(139, 152, 168);
const TEAL: Color32 = Color32::from_rgb(62, 207, 168);
const YELLOW: Color32 = Color32::from_rgb(224, 176, 72);
const RED: Color32 = Color32::from_rgb(230, 110, 90);
const GREEN: Color32 = Color32::from_rgb(70, 200, 140);
const OUT: Color32 = Color32::from_rgb(176, 196, 190);
const GIT: Color32 = Color32::from_rgb(120, 168, 176);

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".into());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".into());
    }
    ctx.set_fonts(fonts);
}

/// Ctrl+C copia si hay texto seleccionado; si no, interrumpe. egui solo sabe si copió al cerrar el cuadro.
pub fn install_interrupt(ctx: &egui::Context) {
    ctx.on_end_pass(
        "interrupt",
        std::sync::Arc::new(|ctx: &egui::Context| {
            if !ctx.input(|input| input.events.contains(&egui::Event::Copy)) {
                return;
            }
            let copied = ctx.output(|out| {
                out.commands
                    .iter()
                    .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
            });
            if copied {
                let mut selection = egui::text_selection::LabelSelectionState::load(ctx);
                selection.clear_selection();
                selection.store(ctx);
            } else if !MAC {
                // En macOS esto es Cmd+C; Ctrl+C llega al programa como cualquier tecla.
                ctx.data_mut(|data| data.insert_temp(interrupt_id(), true));
                ctx.request_repaint();
            }
        }),
    );
}

fn interrupt_id() -> egui::Id {
    egui::Id::new("interrupt")
}

pub fn install_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG;
    visuals.panel_fill = BG;
    visuals.faint_bg_color = SIDE;
    visuals.extreme_bg_color = CARD;
    visuals.code_bg_color = CARD;
    visuals.widgets.noninteractive.bg_fill = SIDE;
    visuals.widgets.noninteractive.fg_stroke.color = TEXT;
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.fg_stroke.color = TEXT;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(32, 42, 56);
    visuals.widgets.hovered.fg_stroke.color = TEXT;
    visuals.widgets.active.bg_fill = Color32::from_rgb(36, 48, 62);
    visuals.selection.bg_fill = Color32::from_rgb(30, 90, 80);
    visuals.hyperlink_color = TEAL;
    visuals.window_stroke = Stroke::new(1.0_f32, LINE);
    visuals.override_text_color = Some(TEXT);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    ctx.set_style(style);
}

pub fn draw(app: &mut EduApp, ctx: &egui::Context) {
    app.handle_keys(ctx);
    let interrupt = ctx.data_mut(|data| data.remove_temp::<bool>(interrupt_id()));
    if interrupt.is_some() && app.busy() && !app.settings {
        app.interrupt();
    }
    let cards = providers::build_cards(&app.config, &app.ledger, &app.snaps);
    top_bar(app, ctx, &cards);
    if app.config.sidebar {
        side_bar(app, ctx, &cards);
    }
    bottom_bar(app, ctx);
    center(app, ctx);
    if app.menu {
        menu(app, ctx);
    }
    if app.settings {
        settings(app, ctx);
    }
    app.menu_just_opened = false;
}

fn top_bar(app: &mut EduApp, ctx: &egui::Context, cards: &[CardModel]) {
    egui::TopBottomPanel::top("tabs")
        .exact_height(48.0)
        .frame(Frame::new().fill(TOP).inner_margin(Margin::symmetric(10, 6)))
        .show(ctx, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let burger = hamburger(ui);
                if burger.clicked() {
                    app.menu = !app.menu;
                    app.menu_pos = burger.rect.left_bottom() + egui::vec2(0.0, 6.0);
                    app.menu_just_opened = app.menu;
                }
                ui.add_space(4.0);
                let pill_w = 230.0;
                let scroll_w = (ui.available_width() - pill_w).max(120.0);
                ui.allocate_ui(egui::vec2(scroll_w, 34.0), |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt("tabs")
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                let mut select = None;
                                let mut close = None;
                                for (index, tab) in app.tabs.iter().enumerate() {
                                    let folder = session::folder_name(&tab.shell.cwd);
                                    let title = ellipsize(
                                        &format!("{folder} · {}", tab.shell_name),
                                        28,
                                    );
                                    let (clicked, closed) = tab_chip(ui, &title, index == app.active);
                                    if closed {
                                        close = Some(index);
                                    } else if clicked {
                                        select = Some(index);
                                    }
                                }
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("+").size(18.0).color(MUTED))
                                            .frame(false),
                                    )
                                    .clicked()
                                {
                                    app.new_tab();
                                }
                                if let Some(index) = close {
                                    app.close_index(index);
                                } else if let Some(index) = select {
                                    app.select_tab(index);
                                }
                            });
                        });
                });
                let kind = cards
                    .iter()
                    .find(|card| card.selected)
                    .map(|card| card.status_kind)
                    .unwrap_or(StatusKind::Offline);
                pill(ui, &providers::active_label(&app.config), kind);
            });
        });
}

fn side_bar(app: &mut EduApp, ctx: &egui::Context, cards: &[CardModel]) {
    egui::SidePanel::left("providers")
        .resizable(false)
        .exact_width(300.0)
        .frame(
            Frame::new()
                .fill(SIDE)
                .stroke(Stroke::new(1.0_f32, LINE))
                .inner_margin(Margin::same(12)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Proveedores IA").strong().size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let resp = toggle(ui, app.config.manual_quota);
                    if resp.clicked() {
                        app.set_manual(!app.config.manual_quota);
                    }
                    ui.label(RichText::new("Cuota manual").size(11.0).color(MUTED));
                });
            });
            if app.config.manual_quota {
                ui.label(
                    RichText::new("El límite lo defines tú. El consumo sigue siendo el real.")
                        .size(11.0)
                        .color(MUTED),
                );
            }
            ui.add_space(4.0);
            let scroll_h = (ui.available_height() - 22.0).max(40.0);
            egui::ScrollArea::vertical()
                .id_salt("providers")
                .max_height(scroll_h)
                .show(ui, |ui| {
                    for card in cards {
                        if provider_card(ui, card) {
                            app.select_provider(card.id);
                        }
                        ui.add_space(8.0);
                    }
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if app.fetching {
                    "Actualizando…".to_string()
                } else if let Some(when) = app.fetched_at {
                    format!("Actualizado {}", when.format("%H:%M"))
                } else {
                    String::new()
                };
                ui.label(RichText::new(label).size(11.0).color(MUTED));
            });
        });
}

fn forward_program_keys(app: &mut EduApp, ctx: &egui::Context) {
    let Some(screen) = app.tabs.get(app.active).map(|tab| tab.shell.screen()) else {
        return;
    };
    let (app_cursor, bracketed) = (screen.application_cursor(), screen.bracketed_paste());
    let bytes = ctx.input(|input| {
        input
            .events
            .iter()
            .flat_map(|event| event_bytes(event, input.modifiers, app_cursor, bracketed))
            .collect::<Vec<u8>>()
    });
    if !bytes.is_empty() {
        app.write_raw(&bytes);
    }
}

/// Lo que una terminal le manda al programa por cada evento. Fuera de macOS, Ctrl+C va aparte, en `install_interrupt`.
fn event_bytes(event: &egui::Event, held: egui::Modifiers, app_cursor: bool, bracketed: bool) -> Vec<u8> {
    match event {
        // Alt+letra ya sale como Esc+letra en el evento de tecla. En macOS, Option escribe símbolos como @ o {.
        egui::Event::Text(text) if (MAC || !held.alt) && !text.chars().any(char::is_control) => text.clone().into_bytes(),
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => text.clone().into_bytes(),
        egui::Event::Cut if !MAC => vec![0x18],
        egui::Event::Paste(text) => {
            // Sin Esc, lo pegado no puede cerrar el pegado ni mandar órdenes a la terminal.
            let text = text.replace('\x1b', "").replace("\r\n", "\r").replace('\n', "\r");
            if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.into_bytes()
            }
        }
        egui::Event::Key { key, pressed: true, modifiers, .. } => key_bytes(*key, *modifiers, app_cursor),
        _ => Vec::new(),
    }
}

fn key_bytes(key: egui::Key, mods: egui::Modifiers, app_cursor: bool) -> Vec<u8> {
    use egui::Key;
    let code = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let arrow = |end: char| match (code, app_cursor) {
        (1, true) => format!("\x1bO{end}").into_bytes(),
        (1, false) => format!("\x1b[{end}").into_bytes(),
        _ => format!("\x1b[1;{code}{end}").into_bytes(),
    };
    let plain: &[u8] = match key {
        Key::ArrowUp => return arrow('A'),
        Key::ArrowDown => return arrow('B'),
        Key::ArrowRight => return arrow('C'),
        Key::ArrowLeft => return arrow('D'),
        Key::Home => return arrow('H'),
        Key::End => return arrow('F'),
        Key::Delete => return b"\x1b[3~".to_vec(),
        Key::PageUp => return b"\x1b[5~".to_vec(),
        Key::PageDown => return b"\x1b[6~".to_vec(),
        Key::Tab if mods.shift => return b"\x1b[Z".to_vec(),
        Key::Tab => b"\t",
        Key::Enter => b"\r",
        Key::Escape => b"\x1b",
        Key::Backspace => b"\x7f",
        _ => {
            let [letter @ b'A'..=b'Z'] = key.name().as_bytes() else {
                return Vec::new();
            };
            return match (mods.ctrl, mods.alt, mods.shift) {
                (true, false, false) => vec![letter & 0x1f],
                (false, true, false) if !MAC => vec![0x1b, letter.to_ascii_lowercase()],
                (false, true, true) if !MAC => vec![0x1b, *letter],
                _ => Vec::new(),
            };
        }
    };
    if mods.alt {
        [b"\x1b", plain].concat()
    } else {
        plain.to_vec()
    }
}

fn bottom_bar(app: &mut EduApp, ctx: &egui::Context) {
    egui::TopBottomPanel::bottom("input")
        .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(12, 10)))
        .show(ctx, |ui| {
            let (path, branch, alive) = app
                .tabs
                .get(app.active)
                .map(|tab| {
                    (
                        session::pretty_path(&tab.shell.cwd),
                        tab.shell.branch.clone(),
                        tab.alive,
                    )
                })
                .unwrap_or_else(|| ("~".into(), String::new(), false));
            Frame::new()
                .fill(CARD)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(path)
                                .monospace()
                                .size(12.0)
                                .color(MUTED),
                        );
                        if !branch.is_empty() {
                            ui.label(
                                RichText::new(format!("git:({branch})"))
                                    .monospace()
                                    .size(12.0)
                                    .color(GIT),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("✦  IA: {}", providers::active_label(&app.config)))
                                    .size(12.0)
                                    .color(MUTED),
                            );
                        });
                    });
                    ui.add_space(2.0);
                    if app.busy() && !app.menu && !app.settings {
                        forward_program_keys(app, ui.ctx());
                        let label = ui.label(
                            RichText::new(format!(
                                "El programa está activo y recibe el teclado. Ctrl+C lo interrumpe. Atajos de la app: {CMD}+Shift+T, W, B.",
                            ))
                            .monospace()
                            .size(13.0)
                            .color(TEAL),
                        );
                        // Con el foco aquí, Tab y Enter no activan botones de la app.
                        let id = label.id.with("program");
                        ui.interact(label.rect, id, Sense::focusable_noninteractive());
                        ui.memory_mut(|memory| {
                            memory.request_focus(id);
                            memory.set_focus_lock_filter(
                                id,
                                egui::EventFilter {
                                    tab: true,
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    escape: true,
                                },
                            );
                        });
                        if MAC {
                            // Sin esto, macOS no compone los acentos (´ y luego a).
                            let rect = label.rect;
                            ui.output_mut(|out| out.ime = Some(egui::output::IMEOutput { rect, cursor_rect: rect }));
                        }
                        app.focus_input = true;
                    } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("$").color(TEAL).monospace().size(15.0));
                        let width = (ui.available_width() - 104.0).max(40.0);
                        let id = egui::Id::new("command");
                        if ui.memory(|memory| memory.has_focus(id)) {
                            // Shift+Tab primero: sin modificadores, egui también acepta Shift.
                            let (back, tab, up, down) = ui.input_mut(|input| {
                                (
                                    input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab),
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                )
                            });
                            let cwd = app.tabs.get(app.active).map_or("", |tab| &tab.shell.cwd);
                            if (up || down) && app.history.step(up, &mut app.input)
                                || (back || tab) && app.completion.step(back, cwd, &mut app.input)
                            {
                                let end = egui::text::CCursor::new(app.input.chars().count());
                                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                                state.store(ui.ctx(), id);
                            }
                        }
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut app.input)
                                .id(id)
                                .lock_focus(true)
                                .desired_width(width)
                                .frame(false)
                                .font(egui::TextStyle::Monospace)
                                .text_color(TEXT)
                                .hint_text(format!(
                                    "Escribe un comando o # para pedir ayuda a {}…",
                                    providers::active_label(&app.config)
                                )),
                        );
                        let button = ui.add(egui::Button::new(RichText::new("Ejecutar").color(TEAL)).fill(Color32::from_rgb(16, 40, 38)).stroke(Stroke::new(1.0_f32, TEAL)));
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        let submit = button.clicked() || (enter && (response.lost_focus() || response.has_focus()));
                        if app.focus_input || submit {
                            response.request_focus();
                            app.focus_input = false;
                        }
                        if submit && alive {
                            app.submit();
                        } else if submit {
                            app.submit();
                        }
                    });
                    }
                });
        });
}

fn center(app: &mut EduApp, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG).inner_margin(Margin::same(14)))
        .show(ctx, |ui| {
            if app.tabs.get(app.active).is_some() {
                let font = FontId::monospace(13.0);
                let (row_h, char_w) = ui.fonts(|fonts| {
                    (fonts.row_height(&font), fonts.glyph_width(&font, 'M'))
                });
                let (rows, cols) = session::pty_fit(
                    ui.available_width(),
                    ui.available_height(),
                    char_w,
                    row_h,
                );
                app.resize_active(rows, cols);
            }
            let Some(tab) = app.tabs.get(app.active) else {
                ui.add_space(28.0);
                ui.label(RichText::new("No hay pestañas.").size(18.0));
                ui.label(RichText::new(format!("Pulsa + o {CMD}+T para abrir una.")).color(MUTED));
                return;
            };
            egui::ScrollArea::vertical()
                .id_salt("blocks")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if tab.shell.blocks.is_empty() {
                        ui.add_space(28.0);
                        ui.label(RichText::new("La shell está lista.").size(18.0));
                        ui.label(
                            RichText::new(
                                "Escribe un comando abajo. Empieza con # para preguntarle al proveedor activo.",
                            )
                            .color(MUTED),
                        );
                    }
                    for block in &tab.shell.blocks {
                        match block.kind {
                            BlockKind::Command => command_card(ui, block),
                            BlockKind::Ai => ai_card(ui, block),
                            BlockKind::Note => {
                                ui.label(RichText::new(block.lines.join("\n")).italics().color(MUTED));
                            }
                        }
                        ui.add_space(10.0);
                    }
                });
        });
}

fn palette(index: u8) -> Color32 {
    const BASE: [u32; 16] = [
        0x2b3442, 0xe66e5a, 0x46c88c, 0xe0b048, 0x5a9cf0, 0xc07ae0, 0x4cc3d0, 0xc8d2dc, 0x6b7a8f, 0xff8f7d, 0x6fe3ab,
        0xf5cb6b, 0x84b8ff, 0xd9a0f2, 0x7ce0ea, 0xffffff,
    ];
    match index {
        0..=15 => {
            let [_, r, g, b] = BASE[usize::from(index)].to_be_bytes();
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            let n = index - 16;
            Color32::from_rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        _ => Color32::from_gray(8 + 10 * (index - 232)),
    }
}

fn text_format(style: Style) -> egui::TextFormat {
    let color = |color, default| match color {
        vt100::Color::Default => default,
        vt100::Color::Idx(index) => palette(index),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    };
    // No hay fuente negrita cargada: se aclara el color, como en las terminales clásicas.
    let mut fg = match style.fg {
        vt100::Color::Default if style.bold => TEXT,
        vt100::Color::Idx(index @ 0..=7) if style.bold => palette(index + 8),
        other => color(other, OUT),
    };
    let mut bg = color(style.bg, Color32::TRANSPARENT);
    if style.inverse {
        (fg, bg) = (color(style.bg, CARD), fg);
    }
    if style.dim {
        fg = fg.gamma_multiply(0.6);
    }
    egui::TextFormat {
        font_id: FontId::monospace(13.0),
        color: fg,
        background: bg,
        italics: style.italic,
        underline: if style.underline { Stroke::new(1.0_f32, fg) } else { Stroke::NONE },
        ..Default::default()
    }
}

fn output_job(spans: &[Span]) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for span in spans {
        job.append(&span.text, 0.0, text_format(span.style));
    }
    job
}

fn command_card(ui: &mut egui::Ui, block: &Block) {
    let mut job = output_job(&block.output);
    for line in &block.lines {
        let text = if job.is_empty() { line.clone() } else { format!("\n{line}") };
        job.append(&text, 0.0, text_format(Style::default()));
    }
    let (right, color) = if block.finished.is_none() {
        if let Some(host) = session::find_localhost(&job.text) {
            (format!("activo · {host}"), GREEN)
        } else {
            ("activo".into(), GREEN)
        }
    } else {
        let code = block.exit.unwrap_or(if block.failed { 1 } else { 0 });
        let elapsed = block
            .finished
            .map(session::format_elapsed)
            .unwrap_or_else(|| "0s".into());
        let color = if code == 0 { GREEN } else { RED };
        (format!("exit {code} · {elapsed}"), color)
    };
    card_frame(ui, LINE, CARD, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(session::pretty_path(&block.cwd))
                    .monospace()
                    .size(12.0)
                    .color(MUTED),
            );
            if !block.branch.is_empty() {
                ui.label(
                    RichText::new(format!("git:({})", block.branch))
                        .monospace()
                        .size(12.0)
                        .color(GIT),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(right).monospace().size(12.0).color(color));
            });
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("$").monospace().color(TEAL));
            ui.label(RichText::new(&block.cmd).monospace().color(TEXT));
        });
        if job.is_empty() && block.finished.is_none() {
            ui.label(RichText::new("…").monospace().color(MUTED));
        } else if !job.is_empty() {
            let wrap = if block.finished.is_none() {
                egui::TextWrapMode::Extend
            } else {
                egui::TextWrapMode::Wrap
            };
            ui.add(egui::Label::new(job).wrap_mode(wrap));
        }
    });
}

fn ai_card(ui: &mut egui::Ui, block: &Block) {
    let right = if block.finished.is_none() {
        ("pensando…".into(), TEAL)
    } else if block.failed {
        let elapsed = block.finished.map(session::format_elapsed).unwrap_or_default();
        (format!("error · {elapsed}"), RED)
    } else {
        let elapsed = block.finished.map(session::format_elapsed).unwrap_or_default();
        (format!("aplicado · {elapsed}"), GREEN)
    };
    card_frame(ui, Color32::from_rgb(48, 92, 96), CARD, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("✦").color(TEAL));
            ui.label(RichText::new(&block.model).strong());
            if let Some(tokens) = block.tokens {
                let label = if tokens == 0 {
                    "sin conteo".into()
                } else {
                    format!("{} tokens", format_int(tokens))
                };
                ui.label(RichText::new(label).size(12.0).color(MUTED));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(right.0).monospace().size(12.0).color(right.1));
            });
        });
        if !block.lines.is_empty() {
            ui.add_space(4.0);
            let color = if block.failed { RED } else { TEXT };
            ui.add(
                egui::Label::new(RichText::new(block.lines.join("\n")).size(13.5).color(color))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
        } else if block.finished.is_none() {
            ui.label(RichText::new("…").color(MUTED));
        }
    });
}

fn card_frame(ui: &mut egui::Ui, stroke: Color32, fill: Color32, body: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

fn provider_card(ui: &mut egui::Ui, card: &CardModel) -> bool {
    let fill = if card.selected { CARD_ON } else { CARD };
    let stroke = if card.selected { TEAL } else { LINE };
    let inner = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                provider_icon(ui, card.id);
                ui.label(RichText::new(card.title).strong().size(14.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&card.percent_label).size(13.0).color(TEXT));
                });
            });
            ui.label(RichText::new(&card.subtitle).size(12.0).color(MUTED));
            bar(ui, card.bar, bar_color(card.percent));
            ui.horizontal(|ui| {
                ui.label(RichText::new(&card.usage_label).size(11.5).color(MUTED).monospace());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(&card.status)
                            .size(11.5)
                            .color(status_color(card.status_kind)),
                    );
                });
            });
            if !card.note.is_empty() {
                let color = if card.note_warn { YELLOW } else { MUTED };
                ui.label(RichText::new(&card.note).size(10.5).color(color));
            }
        });
    inner.response.interact(Sense::click()).clicked()
}

fn menu(app: &mut EduApp, ctx: &egui::Context) {
    let response = egui::Area::new(egui::Id::new("burger"))
        .order(egui::Order::Foreground)
        .fixed_pos(app.menu_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(Color32::from_rgb(20, 26, 36))
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(230.0);
                    if menu_item(ui, &format!("Nueva pestaña          {CMD}+T")) {
                        app.new_tab();
                    }
                    if menu_item(ui, &format!("Cerrar pestaña        {CMD}+W")) {
                        app.close_tab();
                    }
                    let side = if app.config.sidebar {
                        format!("Ocultar proveedores   {CMD}+B")
                    } else {
                        format!("Mostrar proveedores   {CMD}+B")
                    };
                    if menu_item(ui, &side) {
                        app.config.sidebar = !app.config.sidebar;
                        let _ = app.config.save();
                        app.menu = false;
                    }
                    ui.separator();
                    if menu_item(ui, "Actualizar uso") {
                        app.refresh();
                        app.menu = false;
                    }
                    if menu_item(ui, "Ajustes de proveedores…") {
                        app.open_settings();
                    }
                    ui.separator();
                    if menu_item(ui, "Salir") {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
        });
    let outside = ctx.input(|input| input.pointer.any_click())
        && !response.response.hovered()
        && !app.menu_just_opened;
    if outside {
        app.menu = false;
    }
}

fn settings(app: &mut EduApp, ctx: &egui::Context) {
    let mut open = true;
    let mut save = false;
    let mut close = false;
    egui::Window::new("Ajustes de proveedores")
        .collapsible(false)
        .resizable(true)
        .default_width(540.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .show(ctx, |ui| {
            if let Some(err) = &app.config_error {
                ui.label(RichText::new(err).color(RED));
            }
            ui.label(RichText::new("Las claves se guardan solo en este usuario:").color(MUTED).size(12.0));
            ui.label(RichText::new(config::config_path().display().to_string()).monospace().size(11.0).color(GIT));
            egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Claude").strong());
                secret(ui, "Clave de API", &mut app.draft.claude_key, "ANTHROPIC_API_KEY");
                secret(ui, "Clave de administración (uso de la cuenta)", &mut app.draft.claude_admin_key, "ANTHROPIC_ADMIN_KEY");
                field(ui, "Modelo", &mut app.draft.claude_model);
                field(ui, "Plan que se muestra", &mut app.draft.claude_plan);
                field(ui, "Límite de tokens", &mut app.draft_limits.claude);
                ui.add_space(8.0);
                ui.label(RichText::new("Gemini").strong());
                secret(ui, "Clave de API", &mut app.draft.gemini_key, "GEMINI_API_KEY");
                field(ui, "Modelo", &mut app.draft.gemini_model);
                field(ui, "Plan que se muestra", &mut app.draft.gemini_plan);
                field(ui, "Límite de tokens", &mut app.draft_limits.gemini);
                ui.label(RichText::new("Gemini no informa la cuota de la cuenta. El número es lo que consumas aquí.").size(11.0).color(MUTED));
                ui.add_space(8.0);
                ui.label(RichText::new("OpenAI").strong());
                secret(ui, "Clave de API", &mut app.draft.openai_key, "OPENAI_API_KEY");
                secret(ui, "Clave de administración (uso de la cuenta)", &mut app.draft.openai_admin_key, "OPENAI_ADMIN_KEY");
                field(ui, "Modelo", &mut app.draft.openai_model);
                field(ui, "Plan que se muestra", &mut app.draft.openai_plan);
                field(ui, "Límite de tokens", &mut app.draft_limits.openai);
                ui.add_space(8.0);
                ui.label(RichText::new("Cursor").strong());
                ui.label(RichText::new("Se lee la sesión local de Cursor. No hace falta una clave.").size(12.0).color(MUTED));
                field(ui, "Límite manual (0 = el de la cuenta, en su misma unidad)", &mut app.draft_limits.cursor);
                ui.add_space(8.0);
                ui.label(RichText::new("Si la cuota manual está apagada y la cuenta trae un límite, ese gana. La API de uso de Claude puede tardar unos 30 minutos.").size(11.0).color(MUTED));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Guardar").clicked() {
                    save = true;
                }
                if ui.button("Cerrar").clicked() {
                    close = true;
                }
                if ui.button("Abrir carpeta").clicked() {
                    let _ = std::process::Command::new("explorer")
                        .arg(config::app_dir())
                        .spawn();
                }
            });
        });
    if save {
        app.save_settings();
    } else if close || !open {
        app.settings = false;
    }
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(RichText::new(label).size(12.0).color(MUTED));
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
}

fn secret(ui: &mut egui::Ui, label: &str, value: &mut String, env_name: &str) {
    ui.label(RichText::new(label).size(12.0).color(MUTED));
    ui.add(
        egui::TextEdit::singleline(value)
            .password(true)
            .desired_width(f32::INFINITY)
            .hint_text(format!("o la variable {env_name}")),
    );
}

fn menu_item(ui: &mut egui::Ui, label: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).size(13.0).color(TEXT))
            .frame(false)
            .min_size(egui::vec2(220.0, 28.0)),
    )
    .clicked()
}

fn hamburger(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(32, 40, 52));
    }
    let color = if response.hovered() { TEXT } else { MUTED };
    let center = rect.center();
    for dy in [-5.0, 0.0, 5.0] {
        ui.painter().hline(
            (center.x - 7.0)..=(center.x + 7.0),
            center.y + dy,
            Stroke::new(1.6_f32, color),
        );
    }
    response
}

fn tab_chip(ui: &mut egui::Ui, title: &str, active: bool) -> (bool, bool) {
    let fill = if active {
        Color32::from_rgb(28, 36, 48)
    } else {
        Color32::TRANSPARENT
    };
    let text = if active { TEXT } else { MUTED };
    let mut clicked = false;
    let mut close = false;
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(
                    rect.center(),
                    3.5,
                    if active { TEAL } else { Color32::from_rgb(90, 100, 112) },
                );
                clicked = ui
                    .add(
                        egui::Button::new(RichText::new(title).size(13.0).color(text)).frame(false),
                    )
                    .clicked();
                close = ui
                    .add_sized(
                        egui::vec2(22.0, 22.0),
                        egui::Button::new(RichText::new("×").size(16.0).color(text)).frame(false),
                    )
                    .clicked();
            });
        });
    (clicked, close)
}

fn pill(ui: &mut egui::Ui, text: &str, kind: StatusKind) {
    Frame::new()
        .fill(Color32::from_rgb(20, 32, 36))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 80, 78)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, status_color(kind));
                ui.label(RichText::new(text).size(12.5).color(TEXT));
            });
        });
}

fn toggle(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(36.0, 20.0), Sense::click());
    let bg = if on { TEAL } else { Color32::from_rgb(55, 66, 80) };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let x = if on { rect.right() - 10.0 } else { rect.left() + 10.0 };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7.0, Color32::WHITE);
    response
}

fn provider_icon(ui: &mut egui::Ui, id: ProviderId) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
    let painter = ui.painter();
    match id {
        ProviderId::Claude => {
            painter.circle_filled(rect.center(), 10.0, Color32::from_rgb(204, 164, 122));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "✱",
                FontId::proportional(12.0),
                Color32::from_rgb(40, 24, 16),
            );
        }
        ProviderId::Gemini => {
            let c = rect.center();
            let d = 7.0;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x, c.y - d),
                    egui::pos2(c.x + d, c.y),
                    egui::pos2(c.x, c.y + d),
                    egui::pos2(c.x - d, c.y),
                ],
                Color32::from_rgb(80, 170, 230),
                Stroke::NONE,
            ));
        }
        ProviderId::Cursor => {
            painter.rect_filled(
                rect.shrink(2.0),
                CornerRadius::same(4),
                Color32::from_rgb(196, 148, 90),
            );
        }
        ProviderId::OpenAI => {
            painter.circle_stroke(rect.center(), 8.0, Stroke::new(1.6_f32, Color32::from_rgb(170, 220, 190)));
        }
    }
}

fn bar(ui: &mut egui::Ui, fraction: f64, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(28, 36, 48));
    let fill_w = rect.width() * fraction.clamp(0.0, 1.0) as f32;
    if fill_w > 0.5 {
        let mut fill = rect;
        fill.set_width(fill_w);
        ui.painter().rect_filled(fill, CornerRadius::same(3), color);
    }
}

fn bar_color(percent: f64) -> Color32 {
    if percent >= 90.0 {
        RED
    } else if percent >= 75.0 {
        YELLOW
    } else {
        TEAL
    }
}

fn status_color(kind: StatusKind) -> Color32 {
    match kind {
        StatusKind::Active => GREEN,
        StatusKind::Renew => Color32::from_rgb(130, 176, 166),
        StatusKind::Near => YELLOW,
        StatusKind::Over => RED,
        StatusKind::Offline | StatusKind::Loading => MUTED,
    }
}

fn ellipsize(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

fn format_int(value: u64) -> String {
    let text = value.to_string();
    let mut out = String::new();
    for (index, ch) in text.chars().rev().enumerate() {
        if index > 0 && index.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    #[test]
    fn keys_reach_the_program_like_in_a_terminal() {
        let key = |key, mods| key_bytes(key, mods, false);
        assert_eq!(key(Key::Tab, Modifiers::SHIFT), b"\x1b[Z");
        assert_eq!(key(Key::W, Modifiers::CTRL), [0x17]);
        assert_eq!(key(Key::W, Modifiers::CTRL | Modifiers::SHIFT), b"");
        // En macOS, Option+tecla es texto y Cmd+X no es Ctrl+X.
        assert_eq!(key(Key::V, Modifiers::ALT), if MAC { &b""[..] } else { b"\x1bv" });
        assert_eq!(event_bytes(&Event::Text("@".into()), Modifiers::ALT, false, false), if MAC { &b"@"[..] } else { b"" });
        assert_eq!(event_bytes(&Event::Cut, Modifiers::COMMAND, false, false), if MAC { &b""[..] } else { b"\x18" });
        assert_eq!(event_bytes(&Event::Ime(egui::ImeEvent::Commit("á".into())), Modifiers::NONE, false, false), "á".as_bytes());
        assert_eq!(key(Key::Enter, Modifiers::ALT), b"\x1b\r");
        assert_eq!(key(Key::ArrowLeft, Modifiers::CTRL), b"\x1b[1;5D");
        assert_eq!(key_bytes(Key::ArrowUp, Modifiers::NONE, true), b"\x1bOA");
        // La letra sin modificadores llega como texto, no como tecla.
        assert_eq!(key(Key::A, Modifiers::NONE), b"");
        let paste = Event::Paste("a\nb\x1b[201~c".into());
        assert_eq!(event_bytes(&paste, Modifiers::NONE, false, true), b"\x1b[200~a\rb[201~c\x1b[201~");
        assert_eq!(event_bytes(&paste, Modifiers::NONE, false, false), b"a\rb[201~c");
    }

    #[test]
    fn palette_covers_the_256_colors() {
        assert_eq!(palette(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(palette(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(palette(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(palette(255), Color32::from_gray(238));
    }
}
