#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod widget_data;

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use api::{ApiError, Application};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, RichText, Stroke,
    TextEdit, TextureHandle, Vec2,
};
use serde_json::{Value, json};
use widget_data::{DynamicField, config_metadata, extract_fields, sample_json};

const APP_NAME: &str = "widget identify dev";

const ACCENT: Color32 = Color32::from_rgb(215, 139, 198);
const ACCENT_2: Color32 = Color32::from_rgb(174, 143, 225);
const BACKGROUND: Color32 = Color32::from_rgb(8, 11, 23);
const SIDEBAR: Color32 = Color32::from_rgb(11, 14, 27);
const CARD: Color32 = Color32::from_rgb(20, 21, 37);
const CARD_SOFT: Color32 = Color32::from_rgb(25, 24, 43);
const BORDER: Color32 = Color32::from_rgb(69, 52, 81);
const TEXT: Color32 = Color32::from_rgb(247, 239, 247);
const MUTED: Color32 = Color32::from_rgb(184, 173, 190);
const SUCCESS: Color32 = Color32::from_rgb(139, 216, 195);
const WARNING: Color32 = Color32::from_rgb(232, 191, 143);
const ERROR: Color32 = Color32::from_rgb(226, 138, 158);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 680.0])
            .with_min_inner_size([780.0, 560.0])
            .with_icon(Arc::new(app_icon()))
            .with_title(APP_NAME),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(PhifiApp::new(cc)))),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Connection,
    Data,
    Publish,
}

enum Event {
    ApplicationLoaded(Result<Application, ApiError>),
    ConfigLoaded(Result<Value, ApiError>),
    IdentityApplied(Result<(), ApiError>),
    WidgetPublished(Result<(), ApiError>),
}

struct PhifiApp {
    screen: Screen,
    token: String,
    reveal_token: bool,
    app: Option<Application>,
    config: Option<Value>,
    config_json: String,
    fields: Vec<DynamicField>,
    config_errors: Vec<String>,
    sample_raw: String,
    busy: Option<&'static str>,
    notice: Option<(Color32, String)>,
    oauth_needed: bool,
    hero_texture: TextureHandle,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
}

impl PhifiApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_style(&cc.egui_ctx);
        let hero_texture = load_texture(
            &cc.egui_ctx,
            "phifi-hero",
            include_bytes!("../assets/phifi-hero-app.png"),
        );
        let (sender, receiver) = mpsc::channel();
        Self {
            screen: Screen::Connection,
            token: String::new(),
            reveal_token: false,
            app: None,
            config: None,
            config_json: String::new(),
            fields: Vec::new(),
            config_errors: Vec::new(),
            sample_raw: serde_json::to_string_pretty(&json!({"data":{"dynamic":[]}}))
                .unwrap_or_default(),
            busy: None,
            notice: None,
            oauth_needed: false,
            hero_texture,
            sender,
            receiver,
        }
    }

    fn connect(&mut self, ctx: egui::Context) {
        if self.token.trim().len() < 30 {
            self.notice = Some((ERROR, "El token parece incompleto.".to_owned()));
            return;
        }
        self.busy = Some("Comprobando acceso…");
        self.notice = None;
        let token = self.token.trim().to_owned();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let _ = sender.send(Event::ApplicationLoaded(api::load_application(&token)));
            ctx.request_repaint();
        });
    }

    fn load_config(&mut self, ctx: egui::Context) {
        let Some(app) = self.app.clone() else {
            return;
        };
        self.busy = Some("Cargando configuración del widget…");
        let token = self.token.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = api::load_widget_configs(&token, &app.id);
            let _ = sender.send(Event::ConfigLoaded(result));
            ctx.request_repaint();
        });
    }

    fn apply_identity(&mut self, ctx: egui::Context) {
        let parsed = match serde_json::from_str::<Value>(&self.sample_raw) {
            Ok(value) => value,
            Err(error) => {
                self.notice = Some((ERROR, format!("JSON de muestra inválido: {error}")));
                return;
            }
        };
        let errors = widget_data::validate_sample(&parsed, &self.fields);
        if !errors.is_empty() || !self.config_errors.is_empty() {
            self.notice = Some((
                ERROR,
                "Corrige los errores antes de aplicar la identidad.".to_owned(),
            ));
            return;
        }
        let Some(app) = self.app.clone() else {
            return;
        };
        self.busy = Some("Aplicando identidad en Discord…");
        self.notice = None;
        self.oauth_needed = false;
        let token = self.token.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = api::apply_identity(&token, &app.id, &app.owner_id, &parsed);
            let _ = sender.send(Event::IdentityApplied(result));
            ctx.request_repaint();
        });
    }

    fn publish(&mut self, ctx: egui::Context) {
        let (Some(app), Some(config)) = (self.app.clone(), self.config.as_ref()) else {
            return;
        };
        let Some((config_id, _)) = config_metadata(config) else {
            self.notice = Some((
                ERROR,
                "No se encontró el identificador de la configuración.".to_owned(),
            ));
            return;
        };
        self.busy = Some("Publicando widget…");
        self.notice = None;
        let token = self.token.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = api::publish_widget(&token, &app.id, &config_id);
            let _ = sender.send(Event::WidgetPublished(result));
            ctx.request_repaint();
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.receiver.try_recv() {
            self.busy = None;
            match event {
                Event::ApplicationLoaded(Ok(app)) => {
                    self.notice = Some((SUCCESS, format!("Conectado con «{}».", app.name)));
                    self.app = Some(app);
                    self.screen = Screen::Data;
                    self.load_config(ctx.clone());
                }
                Event::ApplicationLoaded(Err(error)) => self.show_error(error),
                Event::ConfigLoaded(Ok(config)) => {
                    let (fields, config_errors) = extract_fields(&config);
                    self.config_json = serde_json::to_string_pretty(&config).unwrap_or_default();
                    self.fields = fields;
                    self.config_errors = config_errors;
                    self.sample_raw = serde_json::to_string_pretty(&sample_json(&self.fields))
                        .unwrap_or_default();
                    self.config = Some(config);
                    self.notice =
                        Some((SUCCESS, "Configuración cargada correctamente.".to_owned()));
                }
                Event::ConfigLoaded(Err(error)) => self.show_error(error),
                Event::IdentityApplied(Ok(())) => {
                    self.notice = Some((
                        SUCCESS,
                        "La identidad se actualizó correctamente.".to_owned(),
                    ));
                    self.screen = Screen::Publish;
                }
                Event::IdentityApplied(Err(error)) => {
                    self.oauth_needed = error.is_missing_oauth();
                    self.show_error(error);
                }
                Event::WidgetPublished(Ok(())) => {
                    self.notice =
                        Some((SUCCESS, "El widget fue publicado correctamente.".to_owned()));
                    self.load_config(ctx.clone());
                }
                Event::WidgetPublished(Err(error)) => self.show_error(error),
            }
        }
    }

    fn show_error(&mut self, error: ApiError) {
        self.notice = Some((ERROR, error.user_message()));
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        section_label(ui, "FLUJO DE TRABAJO");
        ui.add_space(9.0);

        if nav_item(
            ui,
            1,
            "Conectar",
            "Conecta tu aplicación",
            self.screen == Screen::Connection,
            self.app.is_some(),
            true,
        )
        .clicked()
        {
            self.screen = Screen::Connection;
        }
        if nav_item(
            ui,
            2,
            "Datos dinámicos",
            "Campos y contenido",
            self.screen == Screen::Data,
            self.config.is_some(),
            self.app.is_some(),
        )
        .clicked()
        {
            self.screen = Screen::Data;
        }
        if nav_item(
            ui,
            3,
            "Revisar y publicar",
            "Estado y publicación",
            self.screen == Screen::Publish,
            false,
            self.config.is_some(),
        )
        .clicked()
        {
            self.screen = Screen::Publish;
        }

        ui.add_space(20.0);
        ui.separator();
        ui.add_space(18.0);
        Frame::new()
            .fill(CARD_SOFT)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(RichText::new("¿NECESITAS AYUDA?").size(11.0).color(ACCENT));
                ui.add_space(5.0);
                ui.label(RichText::new("No hay, de nada xd").size(12.0).color(MUTED));
            });
        ui.add_space(12.0);
        ui.hyperlink_to("@qvsphifi", "https://github.com/qvsphifi");
    }

    fn connection_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        card(ui, |ui| {
            ui.label(
                RichText::new("Token del bot")
                    .size(19.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(4.0);
            ui.label(RichText::new("Pega aquí el token del Developer Portal").color(MUTED));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let edit = TextEdit::singleline(&mut self.token)
                            .password(!self.reveal_token)
                            .hint_text("Token privado de tu aplicación")
                            .desired_width(f32::INFINITY);
                        ui.add_sized([ui.available_width() - 105.0, 42.0], edit);
                        ui.checkbox(&mut self.reveal_token, "Mostrar");
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "No compartas este token ni publiques capturas que lo contengan.",
                        )
                        .size(12.0)
                        .color(MUTED),
                    );
                    ui.add_space(14.0);
                    let enabled = self.busy.is_none() && !self.token.trim().is_empty();
                    if ui
                        .add_enabled(enabled, primary_button("Conectar con Discord"))
                        .clicked()
                    {
                        self.connect(ctx.clone());
                    }
                });
            });
        });
    }

    fn data_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.config.is_none() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Esperando la configuración de Discord…");
                });
                if self.busy.is_none() && ui.button("Volver a intentar").clicked() {
                    self.load_config(ctx.clone());
                }
            });
            return;
        }
        let validation = serde_json::from_str::<Value>(&self.sample_raw)
            .map(|value| widget_data::validate_sample(&value, &self.fields))
            .unwrap_or_else(|error| vec![format!("JSON inválido: {error}")]);
        let can_apply =
            validation.is_empty() && self.config_errors.is_empty() && self.busy.is_none();
        let mut refresh_requested = false;
        let mut apply_requested = false;

        ui.label(
            RichText::new("Datos dinámicos")
                .size(22.0)
                .strong()
                .color(TEXT),
        );
        ui.add_space(8.0);
        if let Some(app) = &self.app {
            egui::Grid::new("application_details")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Nombre de aplicación:").color(MUTED));
                    ui.label(&app.name);
                    ui.end_row();
                    ui.label(RichText::new("ID de aplicación:").color(MUTED));
                    ui.label(&app.id);
                    ui.end_row();
                    ui.label(RichText::new("ID del propietario:").color(MUTED));
                    ui.label(&app.owner_id);
                    ui.end_row();
                });
        }
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.label(RichText::new("La configuración del widget está a la izquierda. Edita los datos de muestra a la derecha y aplícalos cuando sean válidos.").size(12.0).color(MUTED));
        ui.add_space(8.0);

        ui.columns(2, |columns| {
            columns[0].label(
                RichText::new("Configuración del widget")
                    .strong()
                    .color(TEXT),
            );
            columns[0].add_enabled(
                false,
                TextEdit::multiline(&mut self.config_json)
                    .code_editor()
                    .desired_rows(18)
                    .desired_width(f32::INFINITY),
            );
            if columns[0].button("Actualizar configuración").clicked() {
                refresh_requested = true;
            }

            columns[1].label(RichText::new("Datos de muestra").strong().color(TEXT));
            columns[1].add(
                TextEdit::multiline(&mut self.sample_raw)
                    .code_editor()
                    .desired_rows(15)
                    .desired_width(f32::INFINITY),
            );
            if validation.is_empty() && self.config_errors.is_empty() {
                columns[1].label(
                    RichText::new("Los datos coinciden con la configuración.")
                        .strong()
                        .color(SUCCESS),
                );
            } else {
                columns[1].label(
                    RichText::new("Revisa los datos antes de aplicarlos.")
                        .strong()
                        .color(ERROR),
                );
                for error in validation.iter().chain(self.config_errors.iter()).take(3) {
                    columns[1].label(RichText::new(error).size(11.0).color(ERROR));
                }
            }
            if columns[1]
                .add_enabled(can_apply, primary_button("Aplicar identidad"))
                .clicked()
            {
                apply_requested = true;
            }
        });

        if refresh_requested && self.busy.is_none() {
            self.load_config(ctx.clone());
        }
        if apply_requested {
            self.apply_identity(ctx.clone());
        }
    }

    fn publish_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        hero_panel(
            ui,
            &self.hero_texture,
            "Revisar y publicar",
            "Confirma el estado final del widget y publícalo cuando esté listo.",
        );
        ui.add_space(16.0);
        card(ui, |ui| {
            if let Some(app) = &self.app {
                ui.label(RichText::new(&app.name).size(20.0).strong().color(TEXT));
                ui.label(RichText::new(format!("Aplicación {}", app.id)).color(MUTED));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    status_chip(ui, "Identidad", "Aplicada", SUCCESS);
                    status_chip(
                        ui,
                        "Social SDK",
                        if app.social_sdk_enabled() {
                            "Activo"
                        } else {
                            "Sin confirmar"
                        },
                        if app.social_sdk_enabled() {
                            SUCCESS
                        } else {
                            WARNING
                        },
                    );
                });
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            let metadata = self.config.as_ref().and_then(config_metadata);
            match metadata {
                Some((_, status)) if status.eq_ignore_ascii_case("draft") => {
                    ui.label(
                        RichText::new("El widget todavía es un borrador")
                            .size(17.0)
                            .strong()
                            .color(WARNING),
                    );
                    ui.add_space(5.0);
                    ui.label(RichText::new("Mientras siga en borrador, solo los desarrolladores de la aplicación podrán verlo.").color(MUTED));
                    ui.add_space(14.0);
                    if ui
                        .add_enabled(self.busy.is_none(), primary_button("Publicar widget"))
                        .clicked()
                    {
                        self.publish(ctx.clone());
                    }
                }
                Some((_, status)) => {
                    ui.label(
                        RichText::new("Widget disponible")
                            .size(17.0)
                            .strong()
                            .color(SUCCESS),
                    );
                    ui.label(
                        RichText::new(format!("Estado informado por Discord: {status}"))
                            .color(MUTED),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("No se pudo leer el estado de publicación.").color(WARNING),
                    );
                }
            }
        });
        ui.add_space(12.0);
        if let Some(app) = &self.app {
            let portal = format!("https://discord.com/developers/applications/{}", app.id);
            ui.hyperlink_to("Abrir esta aplicación en Discord Developer Portal", portal);
        }
        ui.add_space(12.0);
        if ui.button("Volver a editar los datos").clicked() {
            self.screen = Screen::Data;
        }
    }
}

impl eframe::App for PhifiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        egui::SidePanel::left("sidebar")
            .exact_width(220.0)
            .frame(
                Frame::new()
                    .fill(SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(28, 29, 49)))
                    .inner_margin(Margin::symmetric(18, 12)),
            )
            .show(ctx, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACKGROUND).inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.screen {
                        Screen::Connection => self.connection_screen(ui, ctx),
                        Screen::Data => self.data_screen(ui, ctx),
                        Screen::Publish => self.publish_screen(ui, ctx),
                    }
                    if let Some(text) = self.busy {
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(text).color(MUTED));
                        });
                    }
                    if let Some((color, text)) = &self.notice {
                        ui.add_space(12.0);
                        message_box(ui, *color, "Estado", std::slice::from_ref(text));
                    }
                    if self.oauth_needed {
                        if let Some(app) = &self.app {
                            ui.add_space(10.0);
                            let url = format!(
                                "https://discord.com/oauth2/authorize?client_id={}&response_type=token&scope=sdk.social_layer_presence",
                                app.id
                            );
                            message_box(ui, WARNING, "Autorización necesaria", &["Autoriza la aplicación con el alcance sdk.social_layer_presence y vuelve a intentarlo.".to_owned()]);
                            if ui.button("Abrir autorización de Discord").clicked() {
                                let _ = webbrowser::open(&url);
                            }
                        }
                    }
                });
            });
    }
}

fn configure_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = CARD;
    visuals.faint_bg_color = CARD_SOFT;
    visuals.extreme_bg_color = Color32::from_rgb(6, 8, 18);
    visuals.override_text_color = Some(TEXT);
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(29, 28, 48);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(54, 42, 65);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_fill = ACCENT_2.gamma_multiply(0.65);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 9.0);
    style.spacing.button_padding = Vec2::new(16.0, 10.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    ctx.set_style(style);
}

fn load_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let decoded = image::load_from_memory(bytes)
        .expect("el recurso visual integrado debe ser una imagen válida")
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR)
}

fn hero_panel(ui: &mut egui::Ui, texture: &TextureHandle, title: &str, subtitle: &str) {
    let size = Vec2::new(ui.available_width(), 168.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let source_aspect = texture.size()[0] as f32 / texture.size()[1] as f32;
    let destination_aspect = rect.width() / rect.height();
    let uv = if destination_aspect > source_aspect {
        let visible = source_aspect / destination_aspect;
        let top = 0.0;
        egui::Rect::from_min_max(egui::pos2(0.0, top), egui::pos2(1.0, top + visible))
    } else {
        let visible = destination_aspect / source_aspect;
        let left = (1.0 - visible) / 2.0;
        egui::Rect::from_min_max(egui::pos2(left, 0.0), egui::pos2(left + visible, 1.0))
    };
    ui.painter().rect_filled(rect, 14.0, CARD);
    ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    ui.painter()
        .rect_filled(rect, 14.0, Color32::from_black_alpha(30));
    ui.painter().text(
        rect.left_top() + Vec2::new(30.0, 42.0),
        Align2::LEFT_TOP,
        title,
        FontId::new(31.0, FontFamily::Proportional),
        TEXT,
    );
    ui.painter().text(
        rect.left_top() + Vec2::new(31.0, 91.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::new(14.0, FontFamily::Proportional),
        Color32::from_rgb(214, 204, 218),
    );
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(Margin::same(20))
        .show(ui, content);
}

fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(Color32::from_rgb(177, 105, 190))
        .stroke(Stroke::new(1.0_f32, ACCENT))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(210.0, 42.0))
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.5).strong().color(MUTED));
}

#[allow(clippy::too_many_arguments)]
fn nav_item(
    ui: &mut egui::Ui,
    number: u8,
    label: &str,
    subtitle: &str,
    active: bool,
    complete: bool,
    enabled: bool,
) -> egui::Response {
    let color = if active {
        TEXT
    } else if complete {
        SUCCESS
    } else {
        MUTED
    };
    let marker = if complete {
        "OK".to_owned()
    } else {
        number.to_string()
    };
    let text = format!("{marker}   {label}\n      {subtitle}");
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).size(12.5).color(color))
            .fill(if active {
                Color32::from_rgb(91, 57, 100)
            } else {
                Color32::TRANSPARENT
            })
            .stroke(if active {
                Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.75))
            } else {
                Stroke::NONE
            })
            .corner_radius(CornerRadius::same(10))
            .min_size(Vec2::new(ui.available_width(), 52.0)),
    )
}

fn status_chip(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.15))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.65)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{label}: {value}"))
                    .size(12.0)
                    .strong()
                    .color(color),
            );
        });
}

fn message_box(ui: &mut egui::Ui, color: Color32, title: &str, messages: &[String]) {
    Frame::new()
        .fill(color.gamma_multiply(0.1))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.label(RichText::new(title).strong().color(color));
            for message in messages {
                ui.label(RichText::new(message).size(13.0).color(TEXT));
            }
        });
}

fn app_icon() -> egui::IconData {
    let decoded = image::load_from_memory(include_bytes!("../assets/phifi-icon-app.png"))
        .expect("el icono integrado debe ser válido")
        .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    egui::IconData {
        rgba: decoded.into_raw(),
        width: 128,
        height: 128,
    }
}
