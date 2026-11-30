use crate::{Input, Options, Request, TARGETS, batch, formats, options, route_for, source_format};
use anyhow::Result;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, pos2, vec2,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, mpsc},
};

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

fn clipboard() -> Result<Intake> {
    use anyhow::{Context, ensure};
    use image::{DynamicImage, RgbaImage};
    use std::io::Cursor;

    let mut clipboard = arboard::Clipboard::new().context("Open the system clipboard")?;
    if let Ok(paths) = clipboard.get().file_list()
        && !paths.is_empty()
    {
        return Ok(Intake::Files(batch::scan(&paths, true, "same")?));
    }
    if let Ok(image) = clipboard.get_image() {
        let width = u32::try_from(image.width)?;
        let height = u32::try_from(image.height)?;
        let pixels = RgbaImage::from_raw(width, height, image.bytes.into_owned())
            .context("The clipboard image had invalid dimensions")?;
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(pixels).write_to(&mut bytes, image::ImageFormat::Png)?;
        return Ok(Intake::ClipboardImage(bytes.into_inner().into()));
    }
    let text = clipboard
        .get_text()
        .context("The clipboard has no readable files, image, or text")?;
    let paths: Vec<PathBuf> = text
        .lines()
        .map(|line| line.trim().trim_matches('"'))
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect();
    if !paths.is_empty() && paths.iter().all(|path| path.is_absolute() && path.exists()) {
        return Ok(Intake::Files(batch::scan(&paths, true, "same")?));
    }
    ensure!(!text.is_empty(), "The clipboard is empty.");
    ensure!(
        text.len() <= batch::MAX_INLINE_INPUT,
        "Clipboard text exceeds 16 MiB. Save it to a file and add it."
    );
    Ok(Intake::ClipboardText(PasteDraft::new(text)))
}

fn open_folder(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::{ffi::c_void, ptr};
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                operation: *const u16,
                file: *const u16,
                params: *const u16,
                directory: *const u16,
                show: i32,
            ) -> *mut c_void;
        }
        let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // The path is UTF-16, null-terminated, and alive for the call. Leaving
        // the operation null lets Windows use the registered folder handler.
        let result = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                ptr::null(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                1,
            )
        };
        anyhow::ensure!(result as usize > 32, "Could not open the output folder.");
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/open")
        .arg(path)
        .spawn()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(path).spawn()?;
    Ok(())
}

struct PasteDraft {
    data: Arc<[u8]>,
    preview: String,
    format: &'static str,
}

impl PasteDraft {
    fn new(text: String) -> Self {
        let preview: String = text.chars().take(1500).collect();
        Self {
            data: text.into_bytes().into(),
            preview,
            format: "txt",
        }
    }
}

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
    inputs_picker: Option<mpsc::Receiver<Result<Intake>>>,
    intake_error: Option<String>,
    clipboard_draft: Option<PasteDraft>,
    clipboard_number: usize,
    review_expand: bool,
    target: usize,
    remaining: usize,
    saved: usize,
    brand: Option<egui::TextureHandle>,
}

struct Row {
    path: PathBuf,
    clipboard: Option<Input>,
    rule: Option<Request>,
    outcome: Outcome,
}

enum Intake {
    Files(Vec<PathBuf>),
    Manifest(Vec<Request>),
    ClipboardImage(Arc<[u8]>),
    ClipboardText(PasteDraft),
}

#[derive(Clone, Copy)]
enum Picker {
    Files,
    Folder,
    Manifest,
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
    fn target<'a>(&'a self, batch_target: &'static str) -> &'a str {
        self.rule
            .as_ref()
            .map_or(batch_target, |request| request.target.as_str())
    }

    fn request(&self, target: &'static str) -> Request {
        self.rule
            .clone()
            .unwrap_or_else(|| self.default_request(target))
    }

    fn default_request(&self, target: &'static str) -> Request {
        let mut request = Request::new(&self.path, target);
        if let Some(clipboard) = &self.clipboard {
            request.source = clipboard.clone();
        }
        request
    }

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
        let mut known: HashSet<_> = self
            .rows
            .iter()
            .filter(|row| row.clipboard.is_none())
            .map(|row| row.path.clone())
            .collect();
        for path in paths {
            if known.insert(path.clone()) {
                self.rows.push(Row {
                    path,
                    clipboard: None,
                    rule: None,
                    outcome: Outcome::Ready,
                });
            }
        }
        if self.selected.is_none() && !self.rows.is_empty() {
            self.selected = Some(0);
        }
    }

    fn add_clipboard(&mut self, kind: &str, format: &str, payload: Arc<[u8]>) {
        self.clipboard_number += 1;
        let path = PathBuf::from(format!(
            "Clipboard {kind} {}.{format}",
            self.clipboard_number
        ));
        let source = Input::Bytes {
            name: path.as_os_str().to_owned(),
            payload,
            default_directory: std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|home| PathBuf::from(home).join("Documents").join("Converted")),
        };
        self.rows.push(Row {
            path,
            clipboard: Some(source),
            rule: None,
            outcome: Outcome::Ready,
        });
        self.selected = Some(self.rows.len() - 1);
    }

    fn clipboard_dialog(&mut self, ctx: &egui::Context) {
        let Some(draft) = &mut self.clipboard_draft else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("paste-text"))
            .backdrop_color(Color32::from_rgba_unmultiplied(22, 33, 55, 140))
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1., LINE))
                    .inner_margin(20)
                    .corner_radius(10),
            )
            .show(ctx, |ui| {
                ui.set_min_width(365.);
                ui.heading("Paste text");
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    ui.label("Source format");
                    egui::ComboBox::from_id_salt("clipboard-format")
                        .selected_text(format_label(draft.format))
                        .show_ui(ui, |ui| {
                            for format in
                                ["txt", "md", "csv", "tsv", "json", "jsonl", "yaml", "html"]
                            {
                                ui.selectable_value(
                                    &mut draft.format,
                                    format,
                                    format_label(format),
                                );
                            }
                        });
                });
                ui.add_space(8.);
                egui::Frame::new()
                    .fill(PAPER)
                    .inner_margin(10)
                    .corner_radius(6)
                    .show(ui, |ui| {
                        ui.set_min_width(345.);
                        egui::ScrollArea::vertical()
                            .max_height(128.)
                            .show(ui, |ui| {
                                ui.label(RichText::new(&draft.preview).monospace().size(12.));
                            });
                    });
                ui.add_space(10.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Add to queue").color(Color32::WHITE).strong(),
                            )
                            .fill(BLUE),
                        )
                        .clicked()
                    {
                        return Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        return Some(false);
                    }
                    None
                })
                .inner
            });
        if modal.inner.is_some() || modal.should_close() {
            if let Some(draft) = self.clipboard_draft.take()
                && modal.inner == Some(true)
            {
                self.add_clipboard("text", draft.format, draft.data);
            }
        }
    }

    fn intake(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce() -> Result<Intake> + Send + 'static,
    ) {
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.intake_error = None;
        self.inputs_picker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn pick(&mut self, ctx: &egui::Context, kind: Picker) {
        self.intake(ctx, move || {
            let dialog = rfd::FileDialog::new();
            match kind {
                Picker::Files => Ok(Intake::Files(dialog.pick_files().unwrap_or_default())),
                Picker::Folder => match dialog.pick_folder() {
                    Some(folder) => Ok(Intake::Files(batch::scan(&[folder], true, "same")?)),
                    None => Ok(Intake::Files(Vec::new())),
                },
                Picker::Manifest => match dialog
                    .add_filter("Conversion manifest", &["json"])
                    .pick_file()
                {
                    Some(path) => Ok(Intake::Manifest(batch::read_manifest(
                        &path,
                        &Options::default(),
                    )?)),
                    None => Ok(Intake::Files(Vec::new())),
                },
            }
        });
    }

    fn pick_files(&mut self, ctx: &egui::Context) {
        self.pick(ctx, Picker::Files);
    }

    fn add_manifest(&mut self, requests: Vec<Request>) {
        for request in requests {
            let Some(path) = request.source.path().map(|path| path.to_owned()) else {
                continue;
            };
            self.rows.push(Row {
                path,
                clipboard: None,
                rule: Some(request),
                outcome: Outcome::Ready,
            });
        }
        if self.selected.is_none() && !self.rows.is_empty() {
            self.selected = Some(0);
        }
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
                Ok(result) => {
                    self.inputs_picker = None;
                    match result {
                        Ok(Intake::Files(paths)) => self.add(paths),
                        Ok(Intake::Manifest(requests)) => self.add_manifest(requests),
                        Ok(Intake::ClipboardImage(bytes)) => {
                            self.add_clipboard("image", "png", bytes)
                        }
                        Ok(Intake::ClipboardText(draft)) => self.clipboard_draft = Some(draft),
                        Err(error) => self.intake_error = Some(format!("{error:#}")),
                    }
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
        let output = self.output.clone();
        let target = TARGETS[self.target];
        let mut requests = Vec::new();
        let mut indices = Vec::new();
        for (index, row) in self
            .rows
            .iter_mut()
            .enumerate()
            .filter(|(_, row)| row.outcome.is_pending())
        {
            row.outcome = Outcome::Waiting;
            indices.push(index);
            requests.push(row.request(target));
        }
        let (tx, rx) = mpsc::sync_channel(128);
        self.remaining = indices.len();
        self.worker = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || match batch::plan(requests, output.as_deref()) {
            Ok(items) => {
                for (index, plan) in indices.into_iter().zip(items) {
                    let result = batch::execute_one(&plan);
                    let outcome = if result["status"] == "converted" {
                        Outcome::Saved(plan.job.expect("a converted job has an output").output)
                    } else {
                        Outcome::Failed(
                            result["error"]
                                .as_str()
                                .unwrap_or("Conversion did not finish.")
                                .to_owned(),
                        )
                    };
                    if tx.send((index, outcome)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            }
            Err(error) => {
                let message = format!("{error:#}");
                for index in indices {
                    if tx.send((index, Outcome::Failed(message.clone()))).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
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
        ui.label(RichText::new("Batch format").color(RAIL_MUTED).size(12.));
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
            "Converted folder beside each input".into()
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
        if self.output.is_some()
            && ui
                .add_enabled(
                    self.worker.is_none(),
                    egui::Button::new("Restore default folder"),
                )
                .clicked()
        {
            self.output = None;
            self.reset_outcomes();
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
        let ready = self.worker.is_none() && pending > 0;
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
        if let Some(index) = self.selected {
            let row = &self.rows[index];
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
                    if ui.button("Open output folder").clicked() {
                        if let Err(error) = open_folder(path.parent().unwrap_or(Path::new("."))) {
                            self.intake_error = Some(format!("{error:#}"));
                        }
                    }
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
            self.file_controls(ui, index);
        } else {
            ui.label(
                RichText::new("Select a file to see its status.")
                    .color(RAIL_MUTED)
                    .size(12.),
            );
        }
    }

    fn file_controls(&mut self, ui: &mut egui::Ui, index: usize) {
        let batch_target = TARGETS[self.target];
        let row = &self.rows[index];
        let mut request = row.request(batch_target);
        let source = request
            .source_format
            .clone()
            .unwrap_or_else(|| source_format(&row.path));
        let was_override = row.rule.is_some();
        let mut follow_batch = !was_override;
        let mut changed = false;
        ui.add_enabled_ui(self.worker.is_none(), |ui| {
            ui.add_space(8.);
            ui.label(
                RichText::new("This file’s format")
                    .color(RAIL_MUTED)
                    .size(12.),
            );
            egui::ComboBox::from_id_salt("file-format")
                .width(ui.available_width())
                .selected_text(if follow_batch {
                    "Use batch format".into()
                } else {
                    format_label(&request.target)
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(follow_batch, "Use batch format")
                        .clicked()
                    {
                        follow_batch = true;
                        request = self.rows[index].default_request(batch_target);
                        changed = was_override;
                    }
                    for format in formats(&source) {
                        if ui
                            .selectable_label(
                                !follow_batch && request.target == format,
                                format_label(format),
                            )
                            .clicked()
                        {
                            follow_batch = false;
                            if request.target != format {
                                request.target = format.to_owned();
                                request.options = Options::default();
                                request.output = None;
                            }
                            changed = true;
                        }
                    }
                });
            let route_target = if request.target == "same" {
                source.as_str()
            } else {
                request.target.as_str()
            };
            if let Some(engine) = route_for(&source, route_target) {
                let fields = options::settings(&source, route_target, engine);
                if !fields.is_empty() {
                    egui::CollapsingHeader::new("Conversion settings")
                        .default_open(self.review_expand)
                        .show(ui, |ui| {
                            let mut values = serde_json::to_value(&request.options)
                                .expect("serializable conversion options");
                            let mut edited = false;
                            for field in fields {
                                edited |= ui
                                    .push_id(field.name, |ui| {
                                        option_control(
                                            ui,
                                            route_target,
                                            field,
                                            &mut values[field.name],
                                        )
                                    })
                                    .inner;
                            }
                            if edited && let Ok(values) = serde_json::from_value(values) {
                                request.options = values;
                                changed = true;
                                follow_batch = false;
                            }
                        });
                }
            }
        });
        if changed {
            let row = &mut self.rows[index];
            if matches!(row.outcome, Outcome::Saved(_)) {
                self.saved -= 1;
            }
            row.outcome = Outcome::Ready;
            row.rule = (!follow_batch).then_some(request);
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(match self.rows.len() {
                    0 => "No files in this batch".into(),
                    1 => "1 file".into(),
                    n => format!("{n} files"),
                })
                .size(13.)
                .color(MUTED),
            );
            if ui
                .add_enabled(can_add, egui::Button::new("Add folder"))
                .clicked()
            {
                self.pick(ui.ctx(), Picker::Folder);
            }
            if ui
                .add_enabled(can_add, egui::Button::new("Open manifest"))
                .clicked()
            {
                self.pick(ui.ctx(), Picker::Manifest);
            }
            if ui
                .add_enabled(can_add, egui::Button::new("Paste"))
                .clicked()
            {
                self.intake(ui.ctx(), clipboard);
            }
        });
        if let Some(error) = &self.intake_error {
            ui.label(RichText::new(error).color(Color32::from_rgb(124, 68, 16)));
        }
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
                                ui.scope_id().with(index),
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
                            match row.target(TARGETS[self.target]) {
                                "same" => row.format(),
                                output => {
                                    format!("{} → {}", row.format(), output.to_ascii_uppercase())
                                }
                            },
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

fn format_label(format: &str) -> String {
    if format == "same" {
        "Keep original format".into()
    } else {
        format.to_ascii_uppercase()
    }
}

fn option_control(
    ui: &mut egui::Ui,
    target: &str,
    field: &crate::options::OptionSpec,
    value: &mut serde_json::Value,
) -> bool {
    use serde_json::Value;
    if field.kind == "toggle" {
        let mut enabled = value.as_bool().unwrap_or(false);
        let changed = ui.checkbox(&mut enabled, field.label).changed();
        if changed {
            *value = Value::Bool(enabled);
        }
        return changed;
    }
    let mut changed = false;
    ui.label(RichText::new(field.label).size(12.).color(RAIL_MUTED));
    static DEFAULTS: OnceLock<serde_json::Value> = OnceLock::new();
    let defaults = DEFAULTS.get_or_init(|| {
        serde_json::to_value(Options::default()).expect("serializable conversion defaults")
    });
    let default = &defaults[field.name];
    let choices = options::choices(field, target);
    if !choices.is_empty() {
        egui::ComboBox::from_id_salt("setting")
            .selected_text(value.as_str().unwrap_or("Automatic"))
            .show_ui(ui, |ui| {
                if default.is_null() && ui.selectable_label(value.is_null(), "Automatic").clicked()
                {
                    *value = Value::Null;
                    changed = true;
                }
                for choice in choices {
                    if ui
                        .selectable_label(value.as_str() == Some(choice), choice)
                        .clicked()
                    {
                        *value = choice.into();
                        changed = true;
                    }
                }
            });
    } else if let Some((low, high)) = options::range(field, target) {
        let mut number = value.as_f64().unwrap_or(low);
        if value.is_null() {
            changed = ui.small_button("Set a value").clicked();
        } else {
            changed = ui
                .add(
                    egui::DragValue::new(&mut number)
                        .range(low..=high)
                        .max_decimals(if field.kind == "integer" { 0 } else { 2 }),
                )
                .changed();
        }
        if changed {
            *value = if field.kind == "integer" {
                (number.round() as i64).into()
            } else {
                number.into()
            };
        }
        if !value.is_null() && default.is_null() && ui.small_button("Automatic").clicked() {
            *value = Value::Null;
            changed = true;
        }
    } else {
        let mut text = value.as_str().unwrap_or("").to_owned();
        changed = ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("Automatic")
                    .desired_width(ui.available_width()),
            )
            .changed();
        if changed {
            *value = if text.is_empty() {
                default.clone()
            } else {
                text.into()
            };
        }
    }
    changed
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.poll(ui.ctx());
        let can_add =
            self.worker.is_none() && self.inputs_picker.is_none() && self.clipboard_draft.is_none();
        let dropping = can_add && ui.ctx().input(|input| !input.raw.hovered_files.is_empty());
        if can_add {
            let paths: Vec<PathBuf> = ui.ctx().input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_owned())
                    .collect()
            });
            if !paths.is_empty() {
                self.intake(ui.ctx(), move || {
                    Ok(Intake::Files(batch::scan(&paths, true, "same")?))
                });
            }
            if self.inputs_picker.is_none()
                && ui
                    .ctx()
                    .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O))
            {
                self.pick_files(ui.ctx());
            }
            if self.inputs_picker.is_none()
                && !ui.ctx().text_edit_focused()
                && ui.ctx().input(|input| {
                    input.events.iter().any(|event| {
                        matches!(event, egui::Event::Paste(_) | egui::Event::PasteImage(_))
                    })
                })
            {
                self.intake(ui.ctx(), clipboard);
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
        self.clipboard_dialog(ui.ctx());
    }
}

pub fn capture(output: PathBuf, scenario: &str) -> Result<()> {
    anyhow::ensure!(!output.exists(), "Choose a new PNG destination");
    let verify = output.clone();
    let mut options = options();
    let mut viewport = options.viewport.with_visible(false).with_active(false);
    if scenario == "compact" {
        viewport = viewport.with_inner_size([790., 550.]);
    } else if scenario == "options" {
        viewport = viewport.with_inner_size([1080., 820.]);
    }
    options.viewport = viewport;
    let mut app = Desktop::default();
    if scenario != "empty" {
        let fixtures = if scenario == "unicode" {
            ["Čaj and notes 音.png", "Καλημέρα.wav", "春の記録.mov"]
        } else {
            ["Harbor photograph.png", "Interview.wav", "Short film.mov"]
        };
        app.add(fixtures.into_iter().map(PathBuf::from).collect());
        let destination = PathBuf::from("Exports").join("Harbor batch");
        app.output = Some(destination.clone());
        if scenario == "options" {
            app.output = None;
            let mut request = Request::new(&app.rows[0].path, "webp");
            request.options.lossless = true;
            request.options.width = Some(1200);
            app.rows[0].rule = Some(request);
            app.review_expand = true;
        }
        if scenario == "paste" {
            app.clipboard_draft = Some(PasteDraft::new(
                "asset,count\nHarbor,12\nMeadow,6".to_owned(),
            ));
            app.clipboard_draft.as_mut().unwrap().format = "csv";
        }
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
        if self.frames == 18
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
