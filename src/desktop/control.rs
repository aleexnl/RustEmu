use super::*;
use std::time::Instant;

type Point = [u32; 2];

pub(super) struct Control {
    names: Vec<String>,
    texture: Option<egui::TextureHandle>,
    capture: Option<mpsc::Receiver<std::result::Result<egui::ColorImage, String>>>,
    next: Instant,
    pressed: Option<(Point, Instant)>,
    binding: Option<usize>,
    keys: [Option<Point>; 9],
    feedback: String,
    capture_error: String,
    sending: Option<mpsc::Receiver<String>>,
}

fn point(rect: egui::Rect, pos: egui::Pos2, size: [usize; 2]) -> Point {
    let relative = (pos - rect.min) / rect.size();
    std::array::from_fn(|i| ((relative[i] * size[i] as f32) as u32).min(size[i] as u32 - 1))
}

fn capture(manager: &Manager, name: &str) -> Result<egui::ColorImage> {
    let states = manager.list()?;
    let serial = states
        .get(name)
        .filter(|s| !s.is_empty())
        .ok_or("Preview device offline")?;
    let out = manager
        .tool("platform-tools/adb")
        .args(["-s", serial, "exec-out", "screencap", "-p"])
        .output()?;
    if !out.status.success() {
        return Err("Screen capture failed".into());
    }
    let frame =
        image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)?.into_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [frame.width() as usize, frame.height() as usize],
        frame.as_raw(),
    ))
}

impl Control {
    pub(super) fn new(names: Vec<String>) -> Self {
        Self {
            names,
            texture: None,
            capture: None,
            next: Instant::now(),
            pressed: None,
            binding: None,
            keys: [None; 9],
            feedback: String::new(),
            capture_error: String::new(),
            sending: None,
        }
    }

    fn refresh(&mut self, ctx: &egui::Context, m: &Manager) {
        if let Some(rx) = &self.capture
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(image) => {
                    self.capture_error.clear();
                    if let Some(t) = &mut self.texture {
                        if t.size() != image.size {
                            self.keys = [None; 9];
                            self.pressed = None;
                            self.binding = None;
                        }
                        t.set(image, egui::TextureOptions::LINEAR);
                    } else {
                        self.texture =
                            Some(ctx.load_texture("Android", image, egui::TextureOptions::LINEAR));
                    }
                }
                Err(e) => {
                    self.capture_error = e;
                    self.texture = None;
                    self.keys = [None; 9];
                    self.binding = None;
                    self.pressed = None;
                }
            }
            self.capture = None;
            self.next = Instant::now() + Duration::from_millis(450);
        }
        if self.capture.is_none() && Instant::now() >= self.next {
            let m = m.clone();
            let name = self.names[0].clone();
            let (tx, rx) = mpsc::channel();
            self.capture = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(capture(&m, &name).map_err(|e| e.to_string()));
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.sending
            && let Ok(msg) = rx.try_recv()
        {
            self.sending = None;
            self.feedback = msg;
        }
    }

    fn send(&mut self, m: &Manager, op: &'static str, params: &[u32]) {
        if self.sending.is_some() {
            return;
        }
        let args = params.iter().map(u32::to_string).collect::<Vec<_>>();
        let names = self.names.clone();
        let m = m.clone();
        let (tx, rx) = mpsc::channel();
        self.sending = Some(rx);
        self.feedback = format!("Sending {op}…");
        std::thread::spawn(move || {
            let _ = tx.send(m.group(&names, op, &args).unwrap_or_else(|e| e.to_string()));
        });
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, m: &Manager) -> bool {
        self.refresh(ctx, m);
        let mut close = false;
        egui::Modal::new(egui::Id::new("control")).show(ctx, |ui| {
            let available = ctx.screen_rect().size() - egui::vec2(80., 225.);
            ui.set_width(available.x.min(790.));
            ui.horizontal(|ui| {
                ui.heading(format!("Group control · {} selected", self.names.len()));
                ui.label(format!("Previewing {}", self.names[0]))
                    .on_hover_text(self.names.join(", "));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
            ui.label(
                "Click or drag to send input to every selected device. Match their layouts first.",
            );
            ui.add_space(6.);
            if let Some(texture) = &self.texture {
                let size = texture.size();
                let scale =
                    (available.y / size[1] as f32).min(ui.available_width() / size[0] as f32);
                let dims = texture.size_vec2() * scale;
                let response = ui
                    .vertical_centered(|ui| {
                        ui.add(
                            egui::Image::new(texture)
                                .fit_to_exact_size(dims)
                                .sense(egui::Sense::click_and_drag()),
                        )
                    })
                    .inner;
                let rect = response.rect;
                for (i, key) in self.keys.iter().enumerate() {
                    if let Some([x, y]) = key {
                        let p = rect.min + egui::vec2(*x as f32, *y as f32) * scale;
                        ui.painter().circle_filled(p, 10., BLUE);
                        ui.painter().text(
                            p,
                            egui::Align2::CENTER_CENTER,
                            (i + 1).to_string(),
                            egui::FontId::monospace(13.),
                            Color32::WHITE,
                        );
                    }
                }
                if response.hovered()
                    && self.sending.is_none()
                    && ctx.input(|i| i.pointer.primary_pressed())
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    self.pressed = Some((point(rect, pos, size), Instant::now()));
                }
                if ctx.input(|i| i.pointer.primary_released())
                    && let Some((start, time)) = self.pressed.take()
                    && let Some(pos) = ctx.pointer_latest_pos().filter(|p| rect.contains(*p))
                {
                    let end = point(rect, pos, size);
                    if let Some(index) = self.binding.take() {
                        self.keys[index] = Some(end);
                    } else if start[0].abs_diff(end[0]) + start[1].abs_diff(end[1]) < 10
                        && time.elapsed().as_millis() < 450
                    {
                        self.send(m, "tap", &end);
                    } else {
                        self.send(
                            m,
                            "swipe",
                            &[
                                start[0],
                                start[1],
                                end[0],
                                end[1],
                                time.elapsed().as_millis().clamp(50, 10000) as u32,
                            ],
                        );
                    }
                }
            } else {
                ui.label(if self.capture_error.is_empty() {
                    "Loading preview…"
                } else {
                    &self.capture_error
                });
            }
            ui.add_space(6.);
            ui.add_enabled_ui(self.texture.is_some() && self.sending.is_none(), |ui| {
                ui.horizontal(|ui| {
                    for (label, op) in [
                        ("Back", "back"),
                        ("Home", "home"),
                        ("Recent apps", "recent"),
                        ("Settings", "settings"),
                    ] {
                        if ui.button(label).clicked() {
                            self.send(m, op, &[]);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Map key");
                    use egui::Key::*;
                    for (i, key) in [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9]
                        .iter()
                        .enumerate()
                    {
                        if ui
                            .selectable_label(self.binding == Some(i), (i + 1).to_string())
                            .clicked()
                        {
                            self.binding = if self.binding == Some(i) {
                                None
                            } else {
                                Some(i)
                            };
                        }
                        if self.binding.is_none()
                            && ctx
                                .input(|input| input.modifiers.is_none() && input.key_pressed(*key))
                            && let Some(target) = self.keys[i]
                        {
                            self.send(m, "tap", &target);
                        }
                    }
                    if ui.button("Clear").clicked() {
                        self.keys = [None; 9];
                        self.binding = None;
                    }
                });
            });
            if let Some(i) = self.binding {
                ui.label(format!("Click the preview to assign key {}.", i + 1));
            } else {
                ui.label("Choose a number and click a spot. Press that key here to tap it.");
            }
            ui.label(&self.feedback);
        });
        close || ctx.input(|i| i.key_pressed(egui::Key::Escape))
    }
}

#[test]
fn preview_pixels_match_android_coordinates() {
    let rect = egui::Rect::from_min_size(egui::pos2(32., 64.), egui::vec2(180., 320.));
    assert_eq!(point(rect, rect.min, [720, 1280]), [0, 0]);
    assert_eq!(point(rect, rect.center(), [720, 1280]), [360, 640]);
    assert_eq!(point(rect, rect.max, [720, 1280]), [719, 1279]);
}
