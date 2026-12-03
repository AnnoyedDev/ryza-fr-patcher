use crate::core::{self, Options, Status};
use eframe::egui::{self, Color32, RichText, Stroke};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

const ACCENT: Color32 = Color32::from_rgb(0xE6, 0x3C, 0x3C);
const BG: Color32 = Color32::from_rgb(0x16, 0x17, 0x19);
const SURFACE: Color32 = Color32::from_rgb(0x1E, 0x20, 0x23);
const TEXT: Color32 = Color32::from_rgb(0xE8, 0xE8, 0xE8);
const MUTED: Color32 = Color32::from_rgb(0x8A, 0x8D, 0x93);
const OK: Color32 = Color32::from_rgb(0x5F, 0xB8, 0x7A);
const WARN: Color32 = Color32::from_rgb(0xE0, 0xA1, 0x4B);

enum Msg {
    Log(String),
    Done(Result<(), String>),
}

struct App {
    game: String,
    source: String,
    opts: Options,
    log: Vec<String>,
    busy: Option<Receiver<Msg>>,
    pack: Option<(String, Result<crate::afr::Header, String>)>,
}

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([640.0, 600.0]).with_min_inner_size([520.0, 480.0]).with_title("Patch FR - Atelier Ryza 1 DX"),
        ..Default::default()
    };
    let _ = eframe::run_native("Patch FR - Atelier Ryza 1 DX", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
}

fn guess_pack() -> String {
    let here = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    [here, std::env::current_dir().ok()]
        .into_iter()
        .flatten()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|r| r.flatten().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("afr")))
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn guess_game() -> String {
    let here = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    let candidates = [
        here,
        Some(PathBuf::from(&home).join("Games/Atelier Ryza - Secret Trilogy DX/Atelier Ryza 1 DX")),
        Some(PathBuf::from("C:/Program Files (x86)/Steam/steamapps/common/Atelier Ryza DX")),
        Some(PathBuf::from(&home).join(".local/share/Steam/steamapps/common/Atelier Ryza DX")),
    ];
    candidates.into_iter().flatten().find(|p| p.join(core::EXE).exists()).map(|p| p.display().to_string()).unwrap_or_default()
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = Color32::from_rgb(0x10, 0x11, 0x12);
        let control = Color32::from_rgb(0x2B, 0x2E, 0x33);
        v.widgets.inactive.bg_fill = control;
        v.widgets.inactive.weak_bg_fill = control;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x3A, 0x3E, 0x44));
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x34, 0x38, 0x3E);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x34, 0x38, 0x3E);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        cc.egui_ctx.set_visuals(v);
        cc.egui_ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
        });
        App { game: guess_game(), source: guess_pack(), opts: Options::default(), log: vec![], busy: None, pack: None }
    }

    fn start(&mut self, uninstall: bool) {
        let (tx, rx) = channel();
        let (game, source, opts) = (PathBuf::from(&self.game), PathBuf::from(&self.source), self.opts.clone());
        self.log.clear();
        self.busy = Some(rx);
        std::thread::spawn(move || {
            let mut log = |m: String| {
                let _ = tx.send(Msg::Log(m));
            };
            let r = if uninstall {
                core::uninstall(&game, &mut log)
            } else {
                crate::load_dll(None).and_then(|dll| core::install_from(&game, &source, &opts, &dll, &mut log))
            };
            let _ = tx.send(Msg::Done(r));
        });
    }
}

fn path_row(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut String, enabled: bool, pack: bool) {
    ui.label(RichText::new(label).color(MUTED));
    ui.horizontal(|ui| {
        let w = ui.available_width() - 110.0;
        ui.add_enabled(enabled, egui::TextEdit::singleline(value).hint_text(hint).desired_width(w));
        if ui.add_enabled(enabled, egui::Button::new("Parcourir…")).clicked() {
            let start = std::path::Path::new(value.as_str());
            let start = if pack { start.parent() } else { Some(start) }.filter(|p| p.is_dir()).unwrap_or(std::path::Path::new("."));
            let dialog = rfd::FileDialog::new().set_directory(start);
            let picked = if pack { dialog.add_filter("Pack de traduction", &["afr"]).pick_file() } else { dialog.pick_folder() };
            if let Some(p) = picked {
                *value = p.display().to_string();
            }
        }
    });
}

fn status_dot(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        ui.label(RichText::new(text).color(MUTED).size(13.0));
    });
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        if let Some(rx) = &self.busy {
            for m in rx.try_iter() {
                match m {
                    Msg::Log(s) => self.log.push(s),
                    Msg::Done(Ok(())) => {
                        self.log.push("Terminé.".into());
                        self.busy = None;
                        break;
                    }
                    Msg::Done(Err(e)) => {
                        self.log.push(format!("Échec : {e}"));
                        self.busy = None;
                        break;
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let idle = self.busy.is_none();
        let status = core::status(std::path::Path::new(&self.game));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::same(24))).show(root, |ui| {
            ui.label(RichText::new("Patch FR").size(26.0).strong());
            ui.label(RichText::new("Atelier Ryza 1 DX : ajoute le français comme langue à part entière, sans toucher à l'anglais.").color(MUTED));
            ui.add_space(12.0);

            path_row(ui, "Dossier du jeu", "…/Atelier Ryza 1 DX (contient Atelier_Ryza_DX.exe)", &mut self.game, idle, false);
            let (color, text) = match &status {
                Status::NoGame => (MUTED, "Atelier_Ryza_DX.exe introuvable dans ce dossier".to_string()),
                Status::Clean => (OK, "Jeu détecté, version 1.0.0.2 prise en charge, patch non installé".to_string()),
                Status::Patched => (ACCENT, "Patch installé".to_string()),
                Status::UnknownExe(_) => (WARN, "Version de l'exécutable non prise en charge (attendu : Steam 1.0.0.2)".to_string()),
            };
            status_dot(ui, color, &text);
            ui.add_space(4.0);
            path_row(ui, "Pack de traduction", "fichier .afr téléchargé avec le patcheur", &mut self.source, idle, true);
            if self.pack.as_ref().is_none_or(|(p, _)| *p != self.source) {
                let p = std::path::Path::new(&self.source);
                let info = if self.source.trim().is_empty() { Err(String::new()) } else if p.is_dir() { Err("dossier de développement".into()) } else { crate::afr::peek(p) };
                self.pack = Some((self.source.clone(), info));
            }
            let pack_ok = match &self.pack {
                Some((_, Ok(h))) => {
                    status_dot(ui, OK, &format!("{} : pack officiel de l'équipe", h.line()));
                    true
                }
                Some((_, Err(e))) if e == "dossier de développement" => {
                    status_dot(ui, WARN, "Dossier de traduction (développement), pas un pack signé");
                    true
                }
                Some((_, Err(e))) if !e.is_empty() => {
                    status_dot(ui, ACCENT, e);
                    false
                }
                _ => false,
            };

            ui.add_space(12.0);
            egui::Frame::new().fill(SURFACE).corner_radius(10.0).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(idle, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Langue au lancement");
                        ui.radio_value(&mut self.opts.french_default, true, "Français");
                        ui.radio_value(&mut self.opts.french_default, false, "English");
                    });
                    ui.checkbox(&mut self.opts.fsr, "FSR 1.0 : upscaling vers la taille de la fenêtre et netteté");
                    ui.add_enabled_ui(self.opts.fsr, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Netteté").color(MUTED));
                            ui.add(egui::Slider::new(&mut self.opts.fsr_sharpness, 0.0..=2.0).step_by(0.1).text("0 = maximale"));
                        });
                    });
                    ui.checkbox(&mut self.opts.ultra, "Graphismes Ultra : deux niveaux au-dessus d'« Élevée » (très exigeant)");
                    if self.opts.ultra {
                        ui.label(RichText::new(format!("Nouveaux paramètres dans Paramètres > Graphismes : {}", core::GRAPHICS_ULTRA)).color(WARN).size(12.5));
                    }
                    ui.label(RichText::new(format!("Le patch ajoute {}", core::GRAPHICS_240)).color(MUTED).size(12.5));
                    ui.label(RichText::new("FSR et langue se règlent aussi en jeu avec la touche F10.").color(MUTED).size(12.5));
                });
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let can_install = idle && matches!(status, Status::Clean | Status::Patched) && pack_ok;
                let label = if status == Status::Patched { "Mettre à jour le patch" } else { "Installer le patch" };
                let primary = egui::Button::new(RichText::new(label).color(Color32::WHITE).strong()).fill(ACCENT).min_size(egui::vec2(180.0, 34.0));
                if ui.add_enabled(can_install, primary).clicked() {
                    self.start(false);
                }
                let can_remove = idle && status == Status::Patched;
                if ui.add_enabled(can_remove, egui::Button::new("Désinstaller").min_size(egui::vec2(120.0, 34.0))).clicked() {
                    self.start(true);
                }
                if !idle {
                    ui.spinner();
                }
            });

            ui.add_space(8.0);
            egui::Frame::new().fill(Color32::from_rgb(0x10, 0x11, 0x12)).corner_radius(8.0).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                    if self.log.is_empty() {
                        ui.label(RichText::new("Le journal d'installation s'affichera ici.").color(MUTED).monospace().size(12.0));
                    }
                    for l in &self.log {
                        let c = if l.starts_with("Échec") { ACCENT } else { Color32::from_rgb(0xB8, 0xBB, 0xC0) };
                        ui.label(RichText::new(l).monospace().size(12.0).color(c));
                    }
                });
            });
        });
    }
}
