use crate::{TARGETS, execute, plan};
use anyhow::Result;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, pos2, vec2,
};
use std::{path::PathBuf, sync::mpsc};

const PAPER: Color32 = Color32::from_rgb(242, 244, 248);
const CARD: Color32 = Color32::from_rgb(253, 253, 254);
const TEXT: Color32 = Color32::from_rgb(24, 34, 52);
const MUTED: Color32 = Color32::from_rgb(88, 101, 124);
const LINE: Color32 = Color32::from_rgb(215, 222, 233);
const BLUE: Color32 = Color32::from_rgb(54, 90, 231);
const SELECTED: Color32 = Color32::from_rgb(228, 235, 255);
const INK: Color32 = Color32::from_rgb(22, 33, 55);
const RAIL_TEXT: Color32 = Color32::from_rgb(249, 251, 255);
const RAIL_MUTED: Color32 = Color32::from_rgb(177, 191, 215);
const RAIL_RULE: Color32 = Color32::from_rgb(58, 74, 103);
const ROW_HEIGHT: f32 = 57.;

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("app-icon.png"))
        .expect("embedded File Convert icon")
}

fn options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080., 686.])
            .with_min_inner_size([775., 530.])
            .with_app_id("file-convert")
            .with_icon(icon()),
        ..Default::default()
    }
}

fn configure(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = vec2(9., 9.);
    style.spacing.button_padding = vec2(13., 7.);
    style.spacing.interact_size.y = 34.;
    style.interaction.selectable_labels = false;
    let mut visual = egui::Visuals::light();
    visual.panel_fill = PAPER;
    visual.window_fill = CARD;
    visual.override_text_color = Some(TEXT);
    visual.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visual.selection.bg_fill = SELECTED;
    visual.widgets.inactive.weak_bg_fill = CARD;
    visual.widgets.inactive.bg_stroke = Stroke::new(1., LINE);
    visual.widgets.hovered.weak_bg_fill = Color32::from_rgb(236, 241, 251);
    visual.widgets.hovered.bg_stroke = Stroke::new(1., BLUE);
    style.visuals = visual;
    ctx.set_global_style(style);
}

pub fn open() -> Result<()> {
    eframe::run_native(
        "File Convert",
        options(),
        Box::new(|cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(Desktop::default()))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))
}

#[derive(Default)]
struct Desktop {
    rows: Vec<Row>,
    selected: Option<usize>,
    output: Option<PathBuf>,
    worker: Option<mpsc::Receiver<(usize, Outcome)>>,
    destination_picker: Option<mpsc::Receiver<Option<PathBuf>>>,
    inputs_picker: Option<mpsc::Receiver<Vec<PathBuf>>>,
    target: usize,
    remaining: usize,
    saved: usize,
    brand: Option<egui::TextureHandle>,
}

struct Row {
    path: PathBuf,
    outcome: Outcome,
}

enum Outcome {
    Ready,
    Waiting,
    Saved(PathBuf),
    Failed(String),
}

impl Outcome {
    fn is_pending(&self) -> bool {
        matches!(self, Self::Ready | Self::Failed(_))
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Waiting => "Queued",
            Self::Saved(_) => "Saved",
            Self::Failed(_) => "Review",
        }
    }

    fn style(&self) -> (Color32, Color32) {
        match self {
            Self::Ready => (
                Color32::from_rgb(235, 239, 246),
                Color32::from_rgb(65, 84, 116),
            ),
            Self::Waiting => (
                Color32::from_rgb(234, 238, 252),
                Color32::from_rgb(57, 77, 151),
            ),
            Self::Saved(_) => (
                Color32::from_rgb(224, 243, 234),
                Color32::from_rgb(29, 98, 71),
            ),
            Self::Failed(_) => (
                Color32::from_rgb(253, 236, 217),
                Color32::from_rgb(124, 68, 16),
            ),
        }
    }
}

impl Row {
    fn format(&self) -> String {
        self.path
            .extension()
            .filter(|ext| !ext.is_empty())
            .map(|ext| ext.to_string_lossy().to_ascii_uppercase())
            .unwrap_or_else(|| "File".into())
    }
}

impl Desktop {
    fn add(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if !self.rows.iter().any(|row| row.path == path) {
                self.rows.push(Row {
                    path,
                    outcome: Outcome::Ready,
                });
            }
        }
        if self.selected.is_none() && !self.rows.is_empty() {
            self.selected = Some(0);
        }
    }

    fn pick_files(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.inputs_picker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(rfd::FileDialog::new().pick_files().unwrap_or_default());
            ctx.request_repaint();
        });
    }

    fn choose_destination(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.destination_picker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(rfd::FileDialog::new().pick_folder());
            ctx.request_repaint();
        });
    }

    fn remove_selected(&mut self) {
        if let Some(index) = self.selected.take() {
            if matches!(self.rows.remove(index).outcome, Outcome::Saved(_)) {
                self.saved -= 1;
            }
            self.selected = self.rows.len().checked_sub(1).map(|last| last.min(index));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.inputs_picker.as_ref().map(|rx| rx.try_recv()) {
            match result {
                Ok(paths) => {
                    self.inputs_picker = None;
                    self.add(paths);
                }
                Err(mpsc::TryRecvError::Disconnected) => self.inputs_picker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(result) = self.destination_picker.as_ref().map(|rx| rx.try_recv()) {
            match result {
                Ok(path) => {
                    self.destination_picker = None;
                    if path.is_some() {
                        if path != self.output {
                            self.reset_outcomes();
                        }
                        self.output = path;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.destination_picker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(reports) = &self.worker {
            let mut disconnected = false;
            for _ in 0..64 {
                match reports.try_recv() {
                    Ok((row, outcome)) => {
                        if matches!(outcome, Outcome::Saved(_)) {
                            self.saved += 1;
                        }
                        self.rows[row].outcome = outcome;
                        self.remaining -= 1;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            if disconnected || self.remaining == 0 {
                if self.remaining > 0 {
                    for row in &mut self.rows {
                        if matches!(row.outcome, Outcome::Waiting) {
                            row.outcome = Outcome::Failed(
                                "Conversion worker stopped before this file completed.".into(),
                            );
                        }
                    }
                }
                self.remaining = 0;
                self.worker = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(32));
            }
        }
    }

    fn reset_outcomes(&mut self) {
        self.saved = 0;
        for row in &mut self.rows {
            row.outcome = Outcome::Ready;
        }
    }

    fn run_batch(&mut self, ctx: &egui::Context) {
        let Some(output) = self.output.clone() else {
            return;
        };
        let inputs: Vec<_> = self
            .rows
            .iter_mut()
            .enumerate()
            .filter(|(_, row)| row.outcome.is_pending())
            .map(|(index, row)| {
                row.outcome = Outcome::Waiting;
                (index, row.path.clone())
            })
            .collect();
        let target = TARGETS[self.target];
        let (tx, rx) = mpsc::sync_channel(128);
        self.remaining = inputs.len();
        self.worker = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (index, input) in inputs {
                let outcome = match plan(&input, target, &output).and_then(|job| execute(&job)) {
                    Ok(path) => Outcome::Saved(path),
                    Err(error) => Outcome::Failed(format!("{error:#}")),
                };
                if tx.send((index, outcome)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }

    fn title(&mut self, ui: &mut egui::Ui) {
        let brand = self.brand.get_or_insert_with(|| {
            let data = icon();
            ui.ctx().load_texture(
                "File Convert mark",
                egui::ColorImage::from_rgba_unmultiplied(
                    [data.width as usize, data.height as usize],
                    &data.rgba,
                ),
                egui::TextureOptions::LINEAR,
            )
        });
        ui.horizontal(|ui| {
            ui.image((brand.id(), vec2(33., 33.)));
            ui.label(RichText::new("File Convert").size(20.).strong().color(TEXT));
        });
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let mut rail = egui::Visuals::dark();
        rail.override_text_color = Some(RAIL_TEXT);
        rail.interact_cursor = Some(egui::CursorIcon::PointingHand);
        rail.window_fill = INK;
        rail.widgets.inactive.weak_bg_fill = Color32::from_rgb(33, 48, 76);
        rail.widgets.inactive.bg_stroke = Stroke::new(1., RAIL_RULE);
        rail.widgets.hovered.weak_bg_fill = Color32::from_rgb(45, 62, 92);
        rail.widgets.hovered.bg_stroke = Stroke::new(1., Color32::from_rgb(113, 146, 222));
        ui.style_mut().visuals = rail;
        ui.label(RichText::new("Output").size(23.).color(RAIL_TEXT).strong());
        ui.add_space(10.);
        ui.label(RichText::new("Format").color(RAIL_MUTED).size(12.));
        let previous_target = self.target;
        ui.add_enabled_ui(self.worker.is_none(), |ui| {
            egui::ComboBox::from_id_salt("output-format")
                .width(ui.available_width())
                .selected_text(if self.target == 0 {
                    "Keep original format".into()
                } else {
                    TARGETS[self.target].to_ascii_uppercase()
                })
                .show_ui(ui, |ui| {
                    for (index, target) in TARGETS.iter().enumerate() {
                        let text = if *target == "same" {
                            "Keep original format".into()
                        } else {
                            target.to_ascii_uppercase()
                        };
                        ui.selectable_value(&mut self.target, index, text);
                    }
                });
        });
        if self.target != previous_target {
            self.reset_outcomes();
        }
        ui.add_space(9.);
        ui.label(RichText::new("Destination").color(RAIL_MUTED).size(12.));
        let choose = if let Some(path) = &self.output {
            format!(
                "{}  ›",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            )
        } else {
            "Choose folder…".into()
        };
        if ui
            .add_enabled_ui(
                self.worker.is_none() && self.destination_picker.is_none(),
                |ui| {
                    ui.add_sized(
                        [ui.available_width(), 36.],
                        egui::Button::new(choose).truncate(),
                    )
                },
            )
            .inner
            .clicked()
        {
            self.choose_destination(ui.ctx());
        }
        if let Some(path) = &self.output {
            ui.add(
                egui::Label::new(
                    RichText::new(path.to_string_lossy())
                        .color(RAIL_MUTED)
                        .size(11.),
                )
                .truncate(),
            )
            .on_hover_text(path.to_string_lossy());
        }
        ui.add_space(8.);
        let pending = self.rows.len() - self.saved;
        let title = match (self.remaining, pending) {
            (remaining, _) if remaining > 0 => format!("Converting · {remaining} left"),
            (_, 0) if self.rows.is_empty() => "Convert files".into(),
            (_, 0) => "Batch complete".into(),
            (_, 1) => "Convert 1 file".into(),
            (_, n) => format!("Convert {n} files"),
        };
        let ready = self.worker.is_none() && self.output.is_some() && pending > 0;
        let action = egui::Button::new(RichText::new(title).strong().color(RAIL_TEXT))
            .fill(if ready {
                BLUE
            } else {
                Color32::from_rgb(42, 57, 87)
            })
            .stroke(Stroke::NONE);
        if ui
            .add_enabled_ui(ready, |ui| {
                ui.add_sized([ui.available_width(), 42.], action)
            })
            .inner
            .clicked()
        {
            self.run_batch(ui.ctx());
        }
        ui.add_space(18.);
        ui.separator();
        ui.add_space(12.);
        ui.label(
            RichText::new("File details")
                .size(16.)
                .color(RAIL_TEXT)
                .strong(),
        );
        if let Some(row) = self.selected.and_then(|index| self.rows.get(index)) {
            ui.label(
                RichText::new(row.path.file_name().unwrap_or_default().to_string_lossy())
                    .color(RAIL_TEXT)
                    .strong(),
            );
            ui.label(
                RichText::new(format!("{} · {}", row.format(), row.outcome.label()))
                    .color(RAIL_MUTED)
                    .size(12.),
            );
            match &row.outcome {
                Outcome::Saved(path) => {
                    ui.label(
                        RichText::new(path.to_string_lossy())
                            .color(RAIL_MUTED)
                            .size(12.),
                    );
                }
                Outcome::Failed(error) => {
                    ui.label(
                        RichText::new(error)
                            .color(Color32::from_rgb(255, 209, 153))
                            .size(12.),
                    );
                }
                _ => {}
            }
        } else {
            ui.label(
                RichText::new("Select a file to see its status.")
                    .color(RAIL_MUTED)
                    .size(12.),
            );
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui, can_add: bool, dropping: bool) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Conversion queue")
                    .size(29.)
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        can_add,
                        egui::Button::new(
                            RichText::new("+  Add files").color(Color32::WHITE).strong(),
                        )
                        .fill(BLUE)
                        .stroke(Stroke::NONE),
                    )
                    .clicked()
                {
                    self.pick_files(ui.ctx());
                }
                if ui
                    .add_enabled(
                        self.worker.is_none() && self.selected.is_some(),
                        egui::Button::new("Remove"),
                    )
                    .clicked()
                {
                    self.remove_selected();
                }
            });
        });
        ui.label(
            RichText::new(match self.rows.len() {
                0 => "No files in this batch".into(),
                1 => "1 file".into(),
                n => format!("{n} files"),
            })
            .size(13.)
            .color(MUTED),
        );
        ui.add_space(9.);

        if self.rows.is_empty() {
            let frame = Frame::new()
                .fill(if dropping { SELECTED } else { CARD })
                .stroke(Stroke::new(1., if dropping { BLUE } else { LINE }))
                .inner_margin(28)
                .corner_radius(9);
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.add_space(30.);
                    ui.label(
                        RichText::new("Drop files here")
                            .size(22.)
                            .color(TEXT)
                            .strong(),
                    );
                    if ui
                        .add_enabled(can_add, egui::Button::new("Browse files…"))
                        .clicked()
                    {
                        self.pick_files(ui.ctx());
                    }
                    ui.add_space(25.);
                });
            });
            return;
        }

        let surface = Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1., if dropping { BLUE } else { LINE }))
            .corner_radius(9)
            .inner_margin(Margin::symmetric(10, 8));
        surface.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.;
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 35.), Sense::hover());
            let headings = [
                ("File", head.left() + 13.),
                ("Format", head.right() - 202.),
                ("Status", head.right() - 109.),
            ];
            for (label, x) in headings {
                ui.painter().text(
                    pos2(x, head.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    MUTED,
                );
            }
            ui.painter()
                .hline(head.x_range(), head.bottom(), Stroke::new(1., LINE));
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show_rows(ui, ROW_HEIGHT, self.rows.len(), |ui, range| {
                    for index in range {
                        let (rect, hit) = ui.allocate_exact_size(
                            vec2(ui.available_width(), ROW_HEIGHT),
                            Sense::click(),
                        );
                        let selected = self.selected == Some(index);
                        let row = &self.rows[index];
                        let painter = ui.painter();
                        if selected {
                            painter.rect_filled(rect.shrink2(vec2(0., 3.)), 6., SELECTED);
                        } else {
                            let hover = ui.ctx().animate_bool_with_time(
                                ui.scope_id().with(&row.path),
                                hit.hovered(),
                                0.10,
                            );
                            if hover > 0. {
                                let fade = egui::lerp(
                                    egui::Rgba::from(CARD)..=egui::Rgba::from(PAPER),
                                    hover,
                                );
                                painter.rect_filled(
                                    rect.shrink2(vec2(0., 3.)),
                                    6.,
                                    Color32::from(fade),
                                );
                            }
                        }
                        if selected {
                            painter.rect_filled(
                                Rect::from_center_size(
                                    pos2(rect.left() + 2., rect.center().y),
                                    vec2(3., 24.),
                                ),
                                2.,
                                BLUE,
                            );
                        }
                        if hit.has_focus() {
                            painter.rect_stroke(
                                rect.shrink(2.),
                                6.,
                                Stroke::new(1., BLUE),
                                StrokeKind::Inside,
                            );
                        }
                        let name = row.path.file_name().unwrap_or_default().to_string_lossy();
                        let name_bounds = Rect::from_min_max(
                            rect.left_top(),
                            pos2(rect.right() - 219., rect.bottom()),
                        );
                        painter.with_clip_rect(name_bounds).text(
                            rect.left_center() + vec2(13., 0.),
                            Align2::LEFT_CENTER,
                            &name,
                            egui::FontId::proportional(15.),
                            TEXT,
                        );
                        painter.text(
                            pos2(rect.right() - 202., rect.center().y),
                            Align2::LEFT_CENTER,
                            row.format(),
                            egui::FontId::monospace(11.),
                            MUTED,
                        );
                        let (fill, color) = row.outcome.style();
                        let chip = Rect::from_min_size(
                            pos2(rect.right() - 109., rect.center().y - 12.),
                            vec2(80., 24.),
                        );
                        painter.rect_filled(chip, CornerRadius::same(5), fill);
                        painter.text(
                            chip.center(),
                            Align2::CENTER_CENTER,
                            row.outcome.label(),
                            egui::FontId::proportional(11.),
                            color,
                        );
                        if index + 1 < self.rows.len() && !selected {
                            painter.hline(
                                (rect.left() + 13.)..=(rect.right() - 13.),
                                rect.bottom(),
                                Stroke::new(1., PAPER),
                            );
                        }
                        if hit
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(name)
                            .clicked()
                        {
                            self.selected = Some(index);
                        }
                    }
                });
        });
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.poll(ui.ctx());
        let can_add = self.worker.is_none() && self.inputs_picker.is_none();
        let dropping = can_add && ui.ctx().input(|input| !input.raw.hovered_files.is_empty());
        if can_add {
            let paths = ui.ctx().input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_owned())
                    .collect()
            });
            self.add(paths);
            if ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O))
            {
                self.pick_files(ui.ctx());
            }
        }
        egui::Panel::top("app-bar")
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1., LINE))
                    .inner_margin(Margin::symmetric(23, 12)),
            )
            .show(ui, |ui| self.title(ui));
        egui::Panel::right("output-inspector")
            .exact_size(285.)
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(Margin::symmetric(23, 25)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
            });
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(24, 25)),
            )
            .show(ui, |ui| self.workspace(ui, can_add, dropping));
    }
}

pub fn capture(output: PathBuf, scenario: &str) -> Result<()> {
    anyhow::ensure!(!output.exists(), "Choose a new PNG destination");
    let verify = output.clone();
    let mut options = options();
    let mut viewport = options.viewport.with_visible(false).with_active(false);
    if scenario == "compact" {
        viewport = viewport.with_inner_size([790., 550.]);
    }
    options.viewport = viewport;
    let mut app = Desktop::default();
    if scenario != "empty" {
        app.add(vec![
            "Harbor photograph.png".into(),
            "Interview.wav".into(),
            "Short film.mov".into(),
        ]);
        let destination = PathBuf::from("Exports").join("Harbor batch");
        app.output = Some(destination.clone());
        if scenario == "results" {
            app.rows[0].outcome = Outcome::Saved(destination.join("Harbor photograph.png"));
            app.rows[1].outcome = Outcome::Saved(destination.join("Interview.wav"));
            app.rows[2].outcome =
                Outcome::Failed("An output with this name already exists.".into());
            app.selected = Some(2);
            app.saved = 2;
        }
    }
    eframe::run_native(
        "File Convert review",
        options,
        Box::new(move |cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(Review {
                app,
                output: Some(output),
                frames: 0,
            }))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    anyhow::ensure!(
        verify.is_file(),
        "The hidden renderer did not return a screenshot"
    );
    Ok(())
}

struct Review {
    app: Desktop,
    output: Option<PathBuf>,
    frames: u8,
}

impl eframe::App for Review {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        self.frames = self.frames.saturating_add(1);
        if self.frames == 4
            && let Some(output) = self.output.take()
        {
            let ctx = ui.ctx().clone();
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        let pixels: Vec<_> = image
                            .pixels
                            .iter()
                            .flat_map(|color| color.to_array())
                            .collect();
                        let [width, height] = image.size;
                        let _ = image::save_buffer(
                            &output,
                            &pixels,
                            width as u32,
                            height as u32,
                            image::ColorType::Rgba8,
                        );
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }),
                ));
        }
        if self.frames == 120 {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
