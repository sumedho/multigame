//! The editor's panels (egui): file and history at the top; the map's settings and contents on
//! the left; the selection's properties, overlays and playtesting on the right.

use crate::overlay::{Overlay, OverlayMode, Playtest, Source};
use crate::state::{Built, Editor, Selection, feature_path, feature_path_mut, warnings};
use bevy::prelude::*;
use bevy_egui::egui::{self, LayerId, Ui, UiBuilder};
use bevy_egui::{EguiContexts, EguiPrimaryContextPass};
use shared::map::{Feature, StructureJson, StructureKind, SupplyJson, SupplyKind, VehicleJson};
use shared::vehicle::Vehicle;

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(EguiPrimaryContextPass, panels);
    }
}

fn panels(
    mut contexts: EguiContexts,
    mut editor: ResMut<Editor>,
    built: Res<Built>,
    mut overlay: ResMut<Overlay>,
    camera: Single<&crate::camera::Orbit>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut root = Ui::new(ctx.clone(), "editor".into(), UiBuilder::new().layer_id(LayerId::background()).max_rect(ctx.viewport_rect()));
    let focus = camera.focus;

    egui::Panel::top("top").show(&mut root, |ui| {
        ui.horizontal(|ui| {
            ui.strong(&editor.map.name);
            ui.label(format!("{}{}", editor.path.file_name().map(|f| f.to_string_lossy()).unwrap_or_default(), if editor.dirty { " *" } else { "" }));
            if ui.button("Save (Ctrl+S)").clicked() {
                editor.save();
            }
            if ui.button("Undo").clicked() {
                editor.undo();
            }
            if ui.button("Redo").clicked() {
                editor.redo();
            }
            ui.separator();
            ui.label(&editor.status);
        });
    });

    egui::Panel::left("map").resizable(true).default_size(290.0).show(&mut root, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| map_panel(ui, &mut editor, focus));
    });

    egui::Panel::right("inspector").resizable(true).default_size(320.0).show(&mut root, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            selection_panel(ui, &mut editor);
            ui.separator();
            overlay_panel(ui, &mut editor, &built, &mut overlay);
            ui.separator();
            ui.heading("Checks");
            let w = warnings(&editor.map, &built);
            if w.is_empty() {
                ui.label("No problems found.");
            }
            for line in w {
                ui.colored_label(egui::Color32::from_rgb(255, 180, 80), line);
            }
            ui.separator();
            ui.small("Right-drag: orbit   Middle / Shift+right-drag: pan   Scroll: zoom\nWASD: pan   T: top view   F: focus selection\nClick: select   Drag: move   Ctrl-click: add a path corner\nDelete: remove   Ctrl+Z / Ctrl+Shift+Z: undo / redo");
        });
    });
    Ok(())
}

/// Wrap an edit: undo checkpoint before, rebuild after, only if something actually changed.
fn edit<R>(editor: &mut Editor, f: impl FnOnce(&mut shared::map::MapDef) -> (R, bool)) -> R {
    let before = editor.map.clone();
    let (out, changed) = f(&mut editor.map);
    if changed {
        let after = std::mem::replace(&mut editor.map, before);
        editor.checkpoint();
        editor.map = after;
        editor.changed();
    }
    out
}

fn drag(ui: &mut Ui, label: &str, v: &mut f32, speed: f32) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(v).speed(speed)).changed()
    })
    .inner
}

fn map_panel(ui: &mut Ui, editor: &mut Editor, focus: Vec3) {
    ui.heading("Map");
    edit(editor, |m| {
        let mut c = false;
        ui.horizontal(|ui| {
            ui.label("Name");
            c |= ui.text_edit_singleline(&mut m.name).changed();
        });
        c |= drag(ui, "Half size (m)", &mut m.half_size, 1.0);
        egui::CollapsingHeader::new("Terrain").default_open(true).show(ui, |ui| {
            let t = &mut m.terrain;
            ui.horizontal(|ui| {
                ui.label("Seed");
                c |= ui.add(egui::DragValue::new(&mut t.seed)).changed();
            });
            c |= ui.add(egui::Slider::new(&mut t.amplitude, 0.0..=40.0).text("hill height")).changed();
            c |= ui.add(egui::Slider::new(&mut t.scale, 20.0..=300.0).text("hill size")).changed();
            c |= ui.add(egui::Slider::new(&mut t.octaves, 1..=5).text("detail")).changed();
            c |= ui.add(egui::Slider::new(&mut t.edge_rise, -40.0..=60.0).text("edge rise")).changed();
            c |= ui.add(egui::Slider::new(&mut t.edge_width, 5.0..=60.0).text("edge width")).changed();
            ui.horizontal(|ui| {
                let mut sea = t.sea_level.is_some();
                if ui.checkbox(&mut sea, "sea").changed() {
                    t.sea_level = sea.then_some(-6.0);
                    c = true;
                }
                if let Some(level) = &mut t.sea_level {
                    c |= ui.add(egui::Slider::new(level, -30.0..=10.0).text("sea level")).changed();
                }
            });
            c |= ui.add(egui::Slider::new(&mut t.base, -20.0..=10.0).text("base height")).changed();
            ui.small("Edge rise below zero sinks the edge: with a sea, an island. Or sink the base under the sea and raise land features out of it, in any shape.");
        });
        egui::CollapsingHeader::new("Crates").show(ui, |ui| {
            c |= ui.add(egui::Slider::new(&mut m.crates.count, 0..=400).text("count")).changed();
            ui.horizontal(|ui| {
                ui.label("Seed");
                c |= ui.add(egui::DragValue::new(&mut m.crates.seed)).changed();
            });
        });
        ((), c)
    });

    ui.separator();
    // Lists: click to select.
    let sel = editor.selection;
    let mut pick = None;
    egui::CollapsingHeader::new(format!("Control points ({})", editor.map.points.len())).default_open(true).show(ui, |ui| {
        for (i, p) in editor.map.points.iter().enumerate() {
            let home = p.home.map(|t| format!(" - {} base", t.name())).unwrap_or_default();
            if ui.selectable_label(sel == Some(Selection::Point(i)), format!("{}{home}", p.name)).clicked() {
                pick = Some(Selection::Point(i));
            }
        }
    });
    egui::CollapsingHeader::new(format!("Vehicles ({})", editor.map.vehicles.len())).default_open(true).show(ui, |ui| {
        for (i, v) in editor.map.vehicles.iter().enumerate() {
            if ui.selectable_label(sel == Some(Selection::Vehicle(i)), format!("{} at ({:.0}, {:.0})", v.kind.spec().name, v.x, v.z)).clicked() {
                pick = Some(Selection::Vehicle(i));
            }
        }
    });
    egui::CollapsingHeader::new(format!("Structures ({})", editor.map.structures.len())).default_open(true).show(ui, |ui| {
        for (i, s) in editor.map.structures.iter().enumerate() {
            if ui.selectable_label(sel == Some(Selection::Structure(i)), format!("{} at ({:.0}, {:.0})", s.kind, s.x, s.z)).clicked() {
                pick = Some(Selection::Structure(i));
            }
        }
    });
    egui::CollapsingHeader::new(format!("Supplies ({})", editor.map.supplies.len())).default_open(false).show(ui, |ui| {
        for (i, s) in editor.map.supplies.iter().enumerate() {
            let up = if s.h > 0.0 { format!(", {:.1} up", s.h) } else { String::new() };
            if ui.selectable_label(sel == Some(Selection::Supply(i)), format!("{} at ({:.0}, {:.0}{up})", s.kind.name(), s.x, s.z)).clicked() {
                pick = Some(Selection::Supply(i));
            }
        }
    });
    egui::CollapsingHeader::new(format!("Terrain features ({})", editor.map.features.len())).default_open(true).show(ui, |ui| {
        for (i, f) in editor.map.features.iter().enumerate() {
            let selected = matches!(sel, Some(Selection::Feature(j) | Selection::FeatureVertex(j, _)) if j == i);
            if ui.selectable_label(selected, format!("{} #{i}", f.name())).clicked() {
                pick = Some(Selection::Feature(i));
            }
        }
    });
    if pick.is_some() {
        editor.selection = pick;
    }

    ui.separator();
    ui.heading("Add (at the view's centre)");
    let (x, z) = ((focus.x * 2.0).round() / 2.0, (focus.z * 2.0).round() / 2.0);
    ui.horizontal_wrapped(|ui| {
        for kind in Vehicle::ALL {
            if ui.button(kind.spec().name).clicked() {
                editor.checkpoint();
                editor.map.vehicles.push(VehicleJson { kind, x, z, yaw: 0.0 });
                editor.selection = Some(Selection::Vehicle(editor.map.vehicles.len() - 1));
                editor.changed();
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        for kind in StructureKind::ALL {
            if ui.button(kind.name()).clicked() {
                let (w, h, d) = match kind {
                    StructureKind::House => (12.0, 0.0, 10.0),
                    StructureKind::Compound => (30.0, 2.6, 26.0),
                    StructureKind::Wall => (12.0, 3.0, 1.0),
                    StructureKind::Sandbags => (8.0, 1.1, 1.0),
                    StructureKind::Ruin => (14.0, 3.5, 10.0),
                    StructureKind::Rocks => (6.0, 3.0, 6.0),
                    StructureKind::Bridge => (8.0, 0.0, 20.0),
                    StructureKind::Tree => (0.0, 8.0, 0.0),
                    // The building set: their own default sizes.
                    other => {
                        let (w, d) = StructureJson { kind: other, ..Default::default() }.size();
                        (w, 0.0, d)
                    }
                };
                editor.checkpoint();
                editor.map.structures.push(StructureJson {
                    kind,
                    x,
                    z,
                    w,
                    h,
                    d,
                    seed: editor.map.structures.len() as u32 + 1,
                    ..Default::default()
                });
                editor.selection = Some(Selection::Structure(editor.map.structures.len() - 1));
                editor.changed();
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        for kind in SupplyKind::ALL {
            if ui.button(kind.name()).clicked() {
                editor.checkpoint();
                editor.map.supplies.push(SupplyJson { kind, x, z, h: 0.0 });
                editor.selection = Some(Selection::Supply(editor.map.supplies.len() - 1));
                editor.changed();
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        let path = vec![[x - 20.0, z], [x + 20.0, z]];
        let new = [
            ("ridge", Feature::Ridge { points: path.clone(), width: 16.0, height: 6.0 }),
            ("trench", Feature::Trench { points: path.clone(), width: 6.0, depth: 2.5 }),
            ("road", Feature::Road { points: path, width: 8.0 }),
            ("plateau", Feature::Plateau { x, z, radius: 15.0, height: 5.0, ramp: shared::map::DEFAULT_RAMP }),
            ("river", Feature::River { points: vec![[x, z - 40.0], [x, z + 40.0]], width: 12.0, depth: 3.0, fords: vec![] }),
            ("lake", Feature::Lake { x, z, radius: 10.0, depth: 2.5 }),
            ("land", Feature::Land { points: vec![[x - 30.0, z], [x + 30.0, z]], width: 40.0, height: 8.0, shore: 12.0 }),
        ];
        for (label, f) in new {
            if ui.button(label).clicked() {
                editor.checkpoint();
                editor.map.features.push(f);
                editor.selection = Some(Selection::Feature(editor.map.features.len() - 1));
                editor.changed();
            }
        }
    });
}

fn selection_panel(ui: &mut Ui, editor: &mut Editor) {
    ui.heading("Selected");
    let Some(sel) = editor.selection else {
        ui.label("Nothing. Click something in the view or the list.");
        return;
    };
    edit(editor, |m| {
        let mut c = false;
        match sel {
            Selection::Point(i) => {
                let p = &mut m.points[i];
                ui.label(format!("Control point {}{}", p.name, p.home.map(|t| format!(" ({} base)", t.name())).unwrap_or_default()));
                c |= drag(ui, "x", &mut p.x, 0.5);
                c |= drag(ui, "z", &mut p.z, 0.5);
                c |= drag(ui, "radius", &mut p.radius, 0.1);
                c |= drag(ui, "zone height", &mut p.height, 0.1);
                c |= drag(ui, "flag height", &mut p.flag_height, 0.1);
            }
            Selection::Vehicle(i) => {
                let v = &mut m.vehicles[i];
                egui::ComboBox::from_label("kind").selected_text(v.kind.spec().name).show_ui(ui, |ui| {
                    for k in Vehicle::ALL {
                        c |= ui.selectable_value(&mut v.kind, k, k.spec().name).changed();
                    }
                });
                c |= drag(ui, "x", &mut v.x, 0.5);
                c |= drag(ui, "z", &mut v.z, 0.5);
                c |= ui.add(egui::Slider::new(&mut v.yaw, -180.0..=180.0).text("facing (deg)")).changed();
            }
            Selection::Structure(i) => {
                let s = &mut m.structures[i];
                egui::ComboBox::from_label("kind").selected_text(s.kind.name()).show_ui(ui, |ui| {
                    for k in StructureKind::ALL {
                        c |= ui.selectable_value(&mut s.kind, k, k.name()).changed();
                    }
                });
                c |= drag(ui, "x", &mut s.x, 0.5);
                c |= drag(ui, "z", &mut s.z, 0.5);
                let (wl, hl, dl) = match s.kind {
                    StructureKind::Rocks => ("radius", "max size", "count"),
                    StructureKind::Tower | StructureKind::Bunker | StructureKind::Mast => ("", "", ""),
                    StructureKind::House | StructureKind::Hab | StructureKind::Depot | StructureKind::Hangar | StructureKind::Containers | StructureKind::Gatehouse | StructureKind::Pillbox => ("width", "", "depth"),
                    _ => ("width (x)", "height", "depth (z)"),
                };
                if !wl.is_empty() {
                    c |= drag(ui, wl, &mut s.w, 0.1);
                    if !hl.is_empty() {
                        c |= drag(ui, hl, &mut s.h, 0.1);
                    }
                    c |= drag(ui, dl, &mut s.d, 0.1);
                }
                if !matches!(s.kind, StructureKind::Tower | StructureKind::Bunker | StructureKind::Mast | StructureKind::Wall | StructureKind::Sandbags | StructureKind::Bridge) {
                    ui.horizontal(|ui| {
                        ui.label("variation");
                        c |= ui.add(egui::DragValue::new(&mut s.seed)).changed();
                    });
                }
                if !matches!(s.kind, StructureKind::Ruin | StructureKind::Rocks | StructureKind::Bridge | StructureKind::Tree) {
                    ui.horizontal(|ui| {
                        ui.label("turn (quarters)");
                        let mut rot = s.rot as u32;
                        if ui.add(egui::DragValue::new(&mut rot).range(0..=3)).changed() {
                            s.rot = rot as u8;
                            c = true;
                        }
                    });
                    c |= ui.checkbox(&mut s.ruined, "ruined").changed();
                }
            }
            Selection::Supply(i) => {
                let s = &mut m.supplies[i];
                egui::ComboBox::from_label("kind").selected_text(s.kind.name()).show_ui(ui, |ui| {
                    for k in SupplyKind::ALL {
                        c |= ui.selectable_value(&mut s.kind, k, k.name()).changed();
                    }
                });
                c |= drag(ui, "x", &mut s.x, 0.5);
                c |= drag(ui, "z", &mut s.z, 0.5);
                c |= drag(ui, "height (floor)", &mut s.h, 0.1);
                ui.label(match s.kind {
                    SupplyKind::Ammo => "Refills ammo and grenades / charges for the team holding the nearest point.",
                    SupplyKind::Pad => "Rearms and repairs vehicles of the team holding the nearest point.",
                    _ => "Heals anyone who walks over it hurt; comes back after a while. Set the height to put it on an upper floor.",
                });
            }
            Selection::Feature(i) | Selection::FeatureVertex(i, _) => {
                let f = &mut m.features[i];
                ui.label(format!("{} #{i}", f.name()));
                match f {
                    Feature::Ridge { width, height, .. } => {
                        c |= drag(ui, "width", width, 0.2);
                        c |= drag(ui, "height", height, 0.1);
                    }
                    Feature::Trench { width, depth, .. } => {
                        c |= drag(ui, "width", width, 0.1);
                        c |= drag(ui, "depth", depth, 0.1);
                    }
                    Feature::Road { width, .. } => c |= drag(ui, "width", width, 0.1),
                    Feature::River { points, width, depth, fords } => {
                        c |= drag(ui, "width", width, 0.1);
                        c |= drag(ui, "depth", depth, 0.1);
                        ui.horizontal(|ui| {
                            ui.label(format!("Fords (shallow crossings): {}", fords.len()));
                            if ui.small_button("add").clicked() {
                                // Half way along; then drag the numbers to place it.
                                let mid = points[points.len() / 2];
                                fords.push(mid);
                                c = true;
                            }
                        });
                        let mut remove = None;
                        for (k, f) in fords.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                c |= ui.add(egui::DragValue::new(&mut f[0]).speed(0.5).prefix("x ")).changed();
                                c |= ui.add(egui::DragValue::new(&mut f[1]).speed(0.5).prefix("z ")).changed();
                                if ui.small_button("x").clicked() {
                                    remove = Some(k);
                                }
                            });
                        }
                        if let Some(k) = remove {
                            fords.remove(k);
                            c = true;
                        }
                    }
                    Feature::Lake { x, z, radius, depth } => {
                        c |= drag(ui, "x", x, 0.5);
                        c |= drag(ui, "z", z, 0.5);
                        c |= drag(ui, "radius", radius, 0.2);
                        c |= drag(ui, "depth", depth, 0.1);
                    }
                    Feature::Plateau { x, z, radius, height, ramp } => {
                        c |= drag(ui, "x", x, 0.5);
                        c |= drag(ui, "z", z, 0.5);
                        c |= drag(ui, "radius", radius, 0.2);
                        c |= drag(ui, "height", height, 0.1);
                        c |= drag(ui, "ramp", ramp, 0.5);
                    }
                    Feature::Land { width, height, shore, .. } => {
                        c |= drag(ui, "width", width, 0.5);
                        c |= drag(ui, "height", height, 0.1);
                        c |= drag(ui, "shore", shore, 0.2);
                    }
                }
                if let Some(path) = feature_path_mut(f) {
                    ui.label(format!("Path: {} corners (Ctrl-click in the view to add)", path.len()));
                    for (k, corner) in path.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{k}"));
                            c |= ui.add(egui::DragValue::new(&mut corner[0]).speed(0.5).prefix("x ")).changed();
                            c |= ui.add(egui::DragValue::new(&mut corner[1]).speed(0.5).prefix("z ")).changed();
                        });
                    }
                }
            }
        }
        ((), c)
    });
    if !matches!(sel, Selection::Point(_)) && ui.button("Delete").clicked() {
        editor.delete_selection();
    }
    let _ = feature_path;
}

fn overlay_panel(ui: &mut Ui, editor: &mut Editor, built: &Built, overlay: &mut Overlay) {
    ui.heading("Overlay");
    let mut mode = overlay.mode;
    ui.horizontal_wrapped(|ui| {
        ui.radio_value(&mut mode, OverlayMode::None, "none");
        ui.radio_value(&mut mode, OverlayMode::Exposure, "exposure");
        ui.radio_value(&mut mode, OverlayMode::Deaths, "deaths");
        ui.radio_value(&mut mode, OverlayMode::Kills, "kills");
        ui.radio_value(&mut mode, OverlayMode::Advantage, "advantage");
        ui.radio_value(&mut mode, OverlayMode::Traffic, "traffic");
    });
    overlay.set_mode(mode);
    match mode {
        OverlayMode::Exposure => {
            ui.small("How much of the ground within 60 m can see each spot. Red: open killing ground. Blue: cover.");
            if let Some(job) = &overlay.job {
                let done = job.done.load(std::sync::atomic::Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(done as f32 / job.total as f32).text("computing..."));
                ui.ctx().request_repaint();
            } else {
                if overlay.exposure.is_some() && overlay.exposure_revision != built.revision {
                    ui.colored_label(egui::Color32::from_rgb(255, 180, 80), "Out of date: the map has changed since.");
                }
                if ui.button(if overlay.exposure.is_some() { "Recompute" } else { "Compute" }).clicked() {
                    overlay.compute_exposure(built, editor.map.half_size);
                }
            }
        }
        m if m.is_from_matches() => {
            ui.small(match m {
                OverlayMode::Deaths => "Where people died.",
                OverlayMode::Kills => "Where the killers stood.",
                OverlayMode::Advantage => {
                    "Kills made from each spot minus deaths there. Green: strong positions. Red: death traps."
                }
                _ => "Where people spent their time (alive).",
            });
            let mut source = overlay.source;
            ui.horizontal(|ui| {
                ui.label("From:");
                ui.radio_value(&mut source, Source::Playtest, "last playtest");
                ui.radio_value(&mut source, Source::Balance, "last balance run");
            });
            // Switching source loads it; the button reloads (after a new run outside the editor).
            let switched = source != overlay.source;
            let label = if overlay.deaths.is_some() { "Reload" } else { "Load" };
            if switched || ui.button(label).clicked() {
                let half = editor.map.half_size;
                if let Err(e) = overlay.load_matches(source, half) {
                    editor.status = e;
                }
                overlay.source = source;
            }
            ui.small("Both use the saved map, as it was when they ran.");
        }
        _ => {}
    }

    ui.separator();
    ui.heading("Bot matches");
    match &overlay.playtest {
        Some(p) => {
            let t = p.started.elapsed().as_secs_f32();
            let what = if p.source == Source::Balance { "simulating matches" } else { "bots playing" };
            ui.add(egui::ProgressBar::new((t / p.secs as f32).min(1.0)).text(format!("{what}... {t:.0} s")));
            ui.ctx().request_repaint();
        }
        None => {
            ui.small("Save the map, build the game with it, then either play one real 3-minute match with 16 bots (over the network), or simulate 12 matches (about a minute; much more data, for heatmaps and balance).");
            ui.horizontal(|ui| {
                if ui.button("Save and playtest").clicked() {
                    editor.save();
                    match Playtest::start(180, 16) {
                        Ok(p) => overlay.playtest = Some(p),
                        Err(e) => editor.status = e,
                    }
                }
                if ui.button("Save and simulate").clicked() {
                    editor.save();
                    match Playtest::balance(12) {
                        Ok(p) => overlay.playtest = Some(p),
                        Err(e) => editor.status = e,
                    }
                }
            });
        }
    }
    if !overlay.report.is_empty() {
        egui::CollapsingHeader::new("Last report").default_open(true).show(ui, |ui| {
            ui.monospace(&overlay.report);
        });
    }
}
