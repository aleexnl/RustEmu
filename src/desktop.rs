mod control;
use super::*;
use eframe::egui::{self, Color32, RichText};
use std::collections::BTreeSet;
use std::{sync::mpsc, time::Duration};

struct Desktop {
    manager: Manager,
    images: Vec<String>,
    image: String,
    name: String,
    ram: u32,
    cores: u32,
    count: u32,
    screen: &'static str,
    states: BTreeMap<String, String>,
    status: String,
    error: String,
    updates: mpsc::Receiver<std::result::Result<BTreeMap<String, String>, String>>,
    pending: Option<mpsc::Receiver<String>>,
    selected: BTreeSet<String>,
    control: Option<control::Control>,
    apk: String,
    cloning: Option<(String, String)>,
}
pub fn run(manager: Manager) -> Result<()> {
    let images = manager.images();
    let (tx, updates) = mpsc::channel();
    let poll = manager.clone();
    std::thread::spawn(move || {
        loop {
            if tx.send(poll.list().map_err(|e| e.to_string())).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    let app = Desktop {
        manager,
        image: images.first().cloned().unwrap_or_default(),
        images,
        name: String::new(),
        ram: 2048,
        cores: 2,
        count: 1,
        screen: SCREENS[0],
        states: BTreeMap::new(),
        status: String::new(),
        error: String::new(),
        updates,
        pending: None,
        selected: BTreeSet::new(),
        control: None,
        apk: String::new(),
        cloning: None,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960., 620.])
            .with_min_inner_size([860., 580.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "RustEmu",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
const INK: Color32 = Color32::from_rgb(25, 46, 74);
const BLUE: Color32 = Color32::from_rgb(32, 84, 191);
fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(BLUE)
}
impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));
        for update in self.updates.try_iter() {
            match update {
                Ok(states) => {
                    self.selected.retain(|n| states.contains_key(n));
                    self.states = states;
                    self.error.clear()
                }
                Err(e) => self.error = e,
            }
        }
        if let Some(rx) = &self.pending
            && let Ok(msg) = rx.try_recv()
        {
            self.status = msg;
            self.pending = None
        }
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.apk = path.display().to_string();
        }
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().inner_margin(12).fill(INK))
            .show(ctx, |ui| {
                ui.colored_label(
                    Color32::WHITE,
                    if !self.error.is_empty() {
                        &self.error
                    } else if self.status.is_empty() {
                        "Drop an APK here, then choose Install on a running device."
                    } else {
                        &self.status
                    },
                );
            });
        egui::SidePanel::left("create")
            .exact_width(290.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .inner_margin(22)
                    .fill(Color32::from_rgb(230, 239, 252)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 9.;
                ui.spacing_mut().button_padding = egui::vec2(12., 8.);
                ui.label(RichText::new("RustEmu").size(30.).strong().color(INK));
                ui.add_space(16.);
                ui.heading("New instance");
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("e.g. player-1")
                        .char_limit(40),
                );
                ui.label("Android image");
                if self.images.is_empty() {
                    ui.label(format!(
                        "Install a system image in {} and reopen RustEmu.",
                        self.manager.sdk.display()
                    ));
                } else {
                    egui::ComboBox::from_id_salt("image")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(&self.image)
                        .show_ui(ui, |ui| {
                            for image in &self.images {
                                ui.selectable_value(&mut self.image, image.clone(), image);
                            }
                        })
                        .response
                        .on_hover_text(&self.image);
                }
                egui::ComboBox::from_label("Display")
                    .selected_text(self.screen)
                    .show_ui(ui, |ui| {
                        for screen in SCREENS {
                            ui.selectable_value(&mut self.screen, screen, screen);
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label("Instances");
                    ui.add(egui::DragValue::new(&mut self.count).range(1..=32));
                });
                if self.count > 1 {
                    ui.label(format!("Numbered from -01 to -{:02}", self.count));
                }
                ui.label("CPU cores");
                ui.add(egui::Slider::new(&mut self.cores, 1..=16));
                ui.label("Memory (MiB)");
                ui.add(egui::Slider::new(&mut self.ram, 1536..=16384).step_by(512.));
                ui.add_space(8.);
                if ui
                    .add_enabled(
                        !self.image.is_empty(),
                        primary(if self.count == 1 {
                            "Create instance"
                        } else {
                            "Create instances"
                        }),
                    )
                    .clicked()
                {
                    self.status = match self.manager.create(
                        &self.name,
                        self.count,
                        Profile {
                            image: &self.image,
                            cores: self.cores,
                            ram: self.ram,
                            screen: self.screen,
                        },
                    ) {
                        Ok(names) => {
                            self.name.clear();
                            format!(
                                "Created {} instance(s) starting with {}",
                                names.len(),
                                names[0]
                            )
                        }
                        Err(e) => e.to_string(),
                    };
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(24).fill(Color32::WHITE))
            .show(ctx, |ui| {
                ui.spacing_mut().button_padding = egui::vec2(12., 8.);
                ui.label(RichText::new("Instances").size(26.).color(INK).strong());
                ui.add_space(14.);
                ui.horizontal(|ui| {
                    ui.label("APK");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.apk)
                            .hint_text("Drop a file or paste its path")
                            .desired_width(ui.available_width()),
                    );
                });
                ui.add_space(10.);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} selected", self.selected.len()));
                    if ui.button("Select all").clicked() {
                        self.selected = self.states.keys().cloned().collect();
                    }
                    if ui.button("Clear").clicked() {
                        self.selected.clear();
                    }
                    let active = self
                        .selected
                        .iter()
                        .filter(|n| !self.states[*n].is_empty())
                        .count();
                    let all_online = active == self.selected.len();
                    ui.add_enabled_ui(
                        self.pending.is_none() && (1..=32).contains(&self.selected.len()),
                        |ui| {
                            let names = self.selected.iter().cloned().collect::<Vec<_>>();
                            if ui.add_enabled(all_online, primary("Control")).clicked() {
                                self.control = Some(control::Control::new(names.clone()));
                            }
                            let op = if ui
                                .add_enabled(active == 0, egui::Button::new("Start"))
                                .clicked()
                            {
                                "start"
                            } else if ui
                                .add_enabled(all_online, egui::Button::new("Stop"))
                                .clicked()
                            {
                                "stop"
                            } else if ui
                                .add_enabled(
                                    all_online && !self.apk.is_empty(),
                                    egui::Button::new("Install"),
                                )
                                .clicked()
                            {
                                "install"
                            } else {
                                return;
                            };
                            let args = if op == "install" {
                                vec![self.apk.clone()]
                            } else {
                                vec![]
                            };
                            let m = self.manager.clone();
                            let (tx, rx) = mpsc::channel();
                            self.pending = Some(rx);
                            self.status = format!("Sending {op} to {} devices…", names.len());
                            std::thread::spawn(move || {
                                let _ = tx.send(
                                    m.group(&names, op, &args).unwrap_or_else(|e| e.to_string()),
                                );
                            });
                        },
                    );
                });
                if self.states.is_empty() && self.error.is_empty() {
                    ui.label("Create your first instance to start Android.");
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (name, serial) in &self.states {
                        let online = !serial.is_empty();
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.set_min_height(66.);
                            let mut checked = self.selected.contains(name);
                            if ui
                                .checkbox(&mut checked, "")
                                .on_hover_text(format!("Select {name}"))
                                .changed()
                            {
                                if checked {
                                    self.selected.insert(name.clone());
                                } else {
                                    self.selected.remove(name);
                                }
                            }
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(26., 44.), egui::Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(r, 5., INK);
                            p.rect_filled(
                                r.shrink(2.),
                                4.,
                                if online {
                                    Color32::from_rgb(87, 218, 191)
                                } else {
                                    Color32::from_gray(223)
                                },
                            );
                            p.circle_filled(r.center_top() + egui::vec2(0., 5.), 1.8, INK);
                            ui.add_space(6.);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(name).strong().size(17.).color(INK));
                                ui.monospace(if online { serial } else { "Offline" });
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_enabled_ui(self.pending.is_none(), |ui| {
                                        let op = if online && ui.button("Stop").clicked() {
                                            "stop"
                                        } else if online
                                            && ui
                                                .add_enabled(
                                                    !self.apk.is_empty(),
                                                    primary("Install"),
                                                )
                                                .clicked()
                                        {
                                            "install"
                                        } else if !online && ui.button("Clone").clicked() {
                                            self.cloning =
                                                Some((name.clone(), format!("{name}-copy")));
                                            return;
                                        } else if !online && ui.add(primary("Start")).clicked() {
                                            "start"
                                        } else {
                                            return;
                                        };
                                        let m = self.manager.clone();
                                        let name = name.clone();
                                        let apk = self.apk.clone();
                                        let (tx, rx) = mpsc::channel();
                                        self.pending = Some(rx);
                                        self.status = format!("{name} • {op}…");
                                        std::thread::spawn(move || {
                                            let result = m
                                                .action(&name, op, Some(&apk))
                                                .unwrap_or_else(|e| e.to_string());
                                            let _ = tx.send(format!("{name} • {result}"));
                                        });
                                    });
                                },
                            );
                        });
                    }
                });
            });
        if let Some(control) = &mut self.control
            && control.show(ctx, &self.manager)
        {
            self.control = None;
        }
        if let Some((source, target)) = &mut self.cloning {
            let mut close = false;
            egui::Modal::new(egui::Id::new("clone")).show(ctx,|ui|{
                ui.set_width(360.);
                ui.heading(format!("Clone {source}"));
                ui.add_space(8.);
                ui.label("The copy includes installed apps, files, and potentially signed-in accounts. It uses additional disk space.");
                ui.add_space(10.);
                ui.label("New instance name");
                ui.add(egui::TextEdit::singleline(target).char_limit(40).desired_width(350.));
                ui.add_space(12.);
                ui.horizontal(|ui|{
                    if ui.add_enabled(valid(target) && !self.states.contains_key(target) && self.pending.is_none(),primary("Clone instance")).clicked(){
                        let m=self.manager.clone();
                        let source=source.clone();
                        let target=target.clone();
                        self.status=format!("Copying {source} to {target}…");
                        let (tx,rx)=mpsc::channel();
                        self.pending=Some(rx);
                        std::thread::spawn(move||{
                            let result=m.clone_device(&source,&target).unwrap_or_else(|e|e.to_string());
                            let _=tx.send(result);
                        });
                        close=true;
                    }
                    if ui.button("Cancel").clicked(){close=true;}
                });
                if !valid(target){ui.label("Use 1–40 lowercase ASCII letters, digits, - or _.");}
                else if self.states.contains_key(target){ui.label("That name is already in use.");}
            });
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cloning = None;
            }
        }
    }
}
