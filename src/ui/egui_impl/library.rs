//! The library: everything you can put on a layer or into a chain, plus
//! your favourites, folders and tags.

use super::*;
use crate::library_meta::LibraryMeta;

impl AnyEguiTab for EffectsTab {
    fn name(&self) -> &str {
        "Effects"
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        app_state: &mut dyn std::any::Any,
        engine: &mut EngineState,
    ) {
        let state = app_state
            .downcast_mut::<KovvbojAppState>()
            .expect("EffectsTab expects KovvbojAppState");

        // Poll async file picker result.
        if let Ok(mut guard) = self.pending_effect.lock()
            && let Some(req) = guard.take()
        {
            state.pending_effects.push(req);
        }

        // No target selector: a source's ➕ makes a new layer, and an
        // effect's ➕ goes to the selected one.

        // Library listing — clicking "➕" queues a PendingDeck for materialisation in prepare().
        // ISF shaders are grouped by role: a filter (header declares an
        // `inputImage` input) can be dragged onto any FX strip; a generator
        // is only meaningful as a deck source.
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Library").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("⟳")
                    .on_hover_text("Rescan folders and devices")
                    .clicked()
                {
                    // Folders can change under us, so the rescan walks them
                    // as well as re-polling cameras/NDI/Syphon.
                    state.rescan_library();
                }
            });
        });
        ui.horizontal(|ui| {
            let clear = ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search…")
                        .desired_width((ui.available_width() - 22.0).max(40.0)),
                )
                .has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Escape));
            if icon_button(ui, Icon::X, "Clear search").clicked() || clear {
                self.search.clear();
            }
        });
        // Tag chips: picking one shows only what carries it.
        let tags: Vec<String> = state
            .library_meta
            .all_tags()
            .into_iter()
            .map(String::from)
            .collect();
        if self.tag_filter.as_ref().is_some_and(|t| !tags.contains(t)) {
            self.tag_filter = None;
        }
        if !tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for tag in tags {
                    let on = self.tag_filter.as_ref() == Some(&tag);
                    let hint = if on {
                        "Show everything again"
                    } else {
                        "Show only what is tagged this"
                    };
                    if ui
                        .selectable_label(on, format!("#{tag}"))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.tag_filter = (!on).then_some(tag);
                    }
                }
            });
        }
        // A search shows every section whether or not it is collapsed —
        // hits hidden behind a folded heading read as "no results".
        let query = self.search.trim().to_lowercase();
        let searching = !query.is_empty() || self.tag_filter.is_some();
        // ponytail: cloned each frame so rows can read it while `state` is
        // borrowed; fine for hundreds of tags, keep a generation if it grows.
        let meta = state.library_meta.clone();
        let tag_filter = self.tag_filter.clone();
        let hit = |name: &str, id: &str| {
            tag_filter.as_ref().is_none_or(|t| meta.has_tag(id, t))
                && (query.is_empty()
                    || name.to_lowercase().contains(&query)
                    || meta.tag_matches(id, &query))
        };
        // Folder and tag edits from the menus, saved once the list is drawn.
        let edited: std::cell::RefCell<Option<LibraryMeta>> = Default::default();
        let edit = |f: &dyn Fn(&mut LibraryMeta)| {
            f(edited.borrow_mut().get_or_insert_with(|| meta.clone()))
        };
        // Fill the panel, leaving room for the buttons below. The old fixed
        // 140px was sized for the pre-shell layout and now hides most of the
        // library while the panel beneath it sits empty.
        let list_height = (ui.available_height() - 110.0).max(120.0);
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .show(ui, |ui| {
                // Which layer an effect's ➕ targets.
                let selected_layer = match &state.selection {
                    crate::Selection::Layer { layer }
                    | crate::Selection::Source { layer }
                    | crate::Selection::LayerFx { layer, .. } => Some(layer.clone()),
                    _ => None,
                };
                // A selected group takes the effect instead: adding to "the
                // selection" landed on the top member before, which looks
                // like the group swallowing it into the wrong chain.
                let selected_group = match &state.selection {
                    crate::Selection::Group { group } | crate::Selection::GroupFx { group, .. } => {
                        Some(group.clone())
                    }
                    _ => None,
                };
                let mut queue_layer: Option<crate::PendingLayer> = None;
                // Which deck the ➕/A/B click targeted, carried to the
                // file-picker branch where the layer is actually built.
                let mut pending_deck: Option<usize> = None;
                let decked = state
                    .mixer
                    .lock()
                    .map(|m| m.decks.is_some())
                    .unwrap_or(false);
                let mut queue_fx: Option<crate::PendingEffect> = None;
                // Cloned so the row closure can read them while `state` is
                // borrowed by the registry iteration; the toggle is applied
                // afterwards, as with the queues above.
                let favourites = state.favourites.clone();
                let mut toggle_fav: Option<String> = None;
                let mut queue_layer_delete: Option<String> = None;
                // Separate from the pair above: `row` holds those mutably
                // for as long as it lives, and the saved-layer rows are
                // drawn while it does. Merged once it is out of scope.
                let mut queue_saved: Option<crate::PendingLayer> = None;
                let mut toggle_fav_saved: Option<String> = None;
                #[cfg(feature = "mixer")]
                let mut queue_chain_recall: Option<crate::scene::SavedChain> = None;
                let mut queue_chain_delete: Option<String> = None;
                #[cfg(feature = "mixer")]
                let mut queue_group_recall: Option<(
                    crate::scene::SavedGroup,
                    Option<usize>,
                )> = None;
                let mut queue_group_delete: Option<String> = None;
                // One library row: label (optionally a drag source for FX
                // strips) plus the "➕ new deck" button.
                // Two verbs. A source's ➕ makes a layer; an effect's ➕
                // appends to the selected layer. Only effects drag, and only
                // into a chain — a filter has no input as a layer source,
                // which is what used to produce a black, source-less layer.
                let pending_file = self.pending_file.clone();
                // Weight and compile status per shader, resolved once for
                // the whole frame. The path-to-hash memo means a row costs
                // a map lookup rather than re-reading and re-hashing its
                // file every frame.
                // Bands are a share of the frame budget, so they follow
                // whatever frame rate is actually being targeted: the same
                // shader is judged harder at 120fps than at 60.
                let target_fps = if engine.target_fps > 0 {
                    engine.target_fps as f32
                } else {
                    60.0
                };
                if self.previs_keys_generation != state.library_generation {
                    self.previs_keys.clear();
                    self.previs_keys_generation = state.library_generation;
                }
                let mut bands: std::collections::HashMap<
                    std::path::PathBuf,
                    (crate::previs::Band, Option<f32>, Option<String>),
                > = std::collections::HashMap::new();
                for entry in &state.registry.shaders {
                    let Some(path) = entry.path.as_ref() else {
                        continue;
                    };
                    let key = match self.previs_keys.get(path) {
                        Some(k) => k.clone(),
                        None => {
                            let Ok(src) = std::fs::read_to_string(path) else {
                                continue;
                            };
                            let k = crate::previs::hash_source(&src);
                            self.previs_keys.insert(path.clone(), k.clone());
                            k
                        }
                    };
                    let record = state.previs.get(&key);
                    let band = crate::previs::Band::of(record, target_fps);
                    let ms = record.and_then(|r| r.ms);
                    let err = record.and_then(|r| match &r.status {
                        crate::previs::Status::Failed(e) => Some(e.clone()),
                        crate::previs::Status::Ok => None,
                    });
                    bands.insert(path.clone(), (band, ms, err));
                }

                // `place` tells apart the same entry in a folder and in its
                // own section, which would otherwise share an id.
                let mut row = |ui: &mut egui::Ui,
                               entry: &crate::sources::SourceEntry,
                               is_effect: bool,
                               place: &str| {
                    // The right-click menu's anchor: the row's own rect,
                    // sensed before its widgets so their clicks stay theirs,
                    // with an id of its own so the menu stays open when
                    // rows above it come and go.
                    let mut name: Option<egui::Response> = None;
                    let response = ui.horizontal(|ui| {
                        let menu = ui.interact(
                            ui.max_rect(),
                            egui::Id::unique(("librow", place, &entry.id)),
                            egui::Sense::click(),
                        );
                        // The star leads: the panel's right edge already
                        // carries the scroll bar and the resize grip, and a
                        // star tucked under either is unclickable.
                        let starred = favourites.contains(&entry.id);
                        if ui
                            .add(
                                egui::Button::new(if starred { "★" } else { "☆" })
                                    .small()
                                    .frame(false),
                            )
                            .on_hover_text(if starred {
                                "Remove from favourites"
                            } else {
                                "Favourite — keeps it at the top"
                            })
                            .clicked()
                        {
                            toggle_fav = Some(entry.id.clone());
                        }
                        // Buttons first, in the left gutter beside the
                        // star, so the name is what truncates — an NDI
                        // source named after a hostname used to push the
                        // button off the panel. They were laid out
                        // right-to-left for that reason, which put them
                        // against an edge that also carries the scroll bar
                        // and the resize grip: with two of them the second
                        // was clipped away entirely and could not be
                        // clicked. The left gutter has no such neighbours.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if is_effect {
                                let enabled = selected_layer.is_some() || selected_group.is_some();
                                let label = if selected_group.is_some() {
                                    "Add to the selected group's chain"
                                } else {
                                    "Add to the selected layer"
                                };
                                let btn = ui
                                    .add_enabled_ui(enabled, |ui| {
                                        icon_button(ui, Icon::Plus, label)
                                    })
                                    .inner;
                                let btn = if enabled {
                                    btn
                                } else {
                                    btn.on_disabled_hover_text("Select a layer or group first")
                                };
                                if btn.clicked()
                                    && let Some(path) = entry.path.clone()
                                {
                                    let target = match (&selected_group, &selected_layer) {
                                        (Some(g), _) => Some(crate::EffectTarget::Group {
                                            group_uuid: g.clone(),
                                        }),
                                        (None, Some(l)) => Some(crate::EffectTarget::Layer {
                                            layer_uuid: l.clone(),
                                        }),
                                        _ => None,
                                    };
                                    if let Some(target) = target {
                                        queue_fx = Some(crate::PendingEffect {
                                            path,
                                            target,
                                            index: None,
                                        });
                                    }
                                }
                            } else if let Some(deck) = super::deck_add_buttons(
                                ui,
                                decked,
                                if wants_a_file(entry) {
                                    "Pick a clip"
                                } else {
                                    "New layer"
                                },
                            ) {
                                pending_deck = deck;
                                // The "Video…" entry has no file yet:
                                // ask for one, and the picked-file path
                                // below builds the layer.
                                if wants_a_file(entry) {
                                    let pending = pending_file.clone();
                                    let ctx = ui.ctx().clone();
                                    std::thread::spawn(move || {
                                        if let Some(path) = rfd::FileDialog::new()
                                            .add_filter(
                                                "Video",
                                                &["mp4", "mov", "avi", "mkv", "webm", "m4v"],
                                            )
                                            .set_title("Pick a clip")
                                            .pick_file()
                                        {
                                            if let Ok(mut guard) = pending.lock() {
                                                *guard = Some(path);
                                            }
                                            ctx.request_repaint();
                                        }
                                    });
                                } else {
                                    queue_layer = Some(crate::PendingLayer {
                                        source: entry.clone(),
                                        saved: None,
                                        deck,
                                    });
                                }
                            }

                            // Weight dot, then the name. A shader that
                            // does not compile is greyed and struck
                            // through: until now it looked identical to
                            // a working one and only revealed itself by
                            // rendering nothing once loaded.
                            let previs = entry.path.as_ref().and_then(|p| bands.get(p));
                            let text = entry.name.clone();
                            let size =
                                egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                            ui.allocate_ui_with_layout(
                                size,
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if let Some((band, ms, err)) = previs {
                                        let [r, g, b] = band.colour();
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(9.0, ui.available_height()),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            rect.center(),
                                            3.5,
                                            egui::Color32::from_rgb(r, g, b),
                                        );
                                        let tip = match err {
                                            Some(e) => {
                                                format!("{}\n{e}", band.describe(*ms))
                                            }
                                            None => band.describe(*ms),
                                        };
                                        resp.on_hover_text(tip);
                                    }
                                    let broken =
                                        matches!(previs, Some((crate::previs::Band::Broken, _, _)));
                                    icon(ui, source_icon(entry.kind));
                                    let text = if broken {
                                        egui::RichText::new(text).strikethrough().weak()
                                    } else {
                                        egui::RichText::new(text)
                                    };
                                    // Not selectable, or it takes the right-click.
                                    let label = egui::Label::new(text).truncate().selectable(false);
                                    match (is_effect, &entry.path) {
                                        (true, Some(path)) => {
                                            // Clicks as well as drags: a
                                            // drag-only widget on top keeps
                                            // the right-click from the row.
                                            let dragged = ui
                                                .dnd_drag_source(
                                                    ui.scope_id().with(("libfx", &entry.id)),
                                                    ChainDrag::LibraryIsf { path: path.clone() },
                                                    |ui| {
                                                        ui.add(label);
                                                    },
                                                )
                                                .response
                                                .on_hover_text("Drag onto a layer's chain");
                                            name = Some(dragged.interact(egui::Sense::click()));
                                        }
                                        _ => {
                                            // Truncation is common here, so
                                            // the full name is a hover away.
                                            ui.add(label).on_hover_text(&entry.name);
                                        }
                                    }
                                },
                            );
                        });
                        menu
                    });
                    let anchor = match name {
                        Some(name) => response.inner.union(name),
                        None => response.inner,
                    };
                    item_menu(
                        &anchor,
                        &entry.id,
                        &meta,
                        &edit,
                        &mut self.new_folder,
                        &mut self.new_tag,
                    );
                };

                // A shader is an effect if it declares an inputImage;
                // otherwise it generates and can stand as a layer source.
                let mut is_effect = |entry: &crate::sources::SourceEntry| -> bool {
                    entry
                        .path
                        .as_ref()
                        .map(|p| {
                            *self
                                .isf_filters
                                .entry(p.clone())
                                .or_insert_with(|| isf_is_filter(p))
                        })
                        .unwrap_or(false)
                };

                // Returns whether the section's rows should be drawn. The
                // open flag lives in egui memory keyed by the heading text,
                // so it survives a relayout without a field to thread down.
                // Also hands back the heading's button, for a folder's menu.
                let heading = |ui: &mut egui::Ui, text: &str, hint: &str| {
                    let id = ui.make_persistent_id(("libsec", text));
                    let mut open = ui.data_mut(|d| *d.get_temp_mut_or(id, true));
                    let button = ui.horizontal(|ui| {
                        let arrow = if open { "▼" } else { "▶" };
                        let button = ui.add(
                            egui::Button::new(super::group_label(
                                egui::RichText::new(format!("{arrow} {text}"))
                                    .size(10.0)
                                    .color(rustjay_gui::egui_theme::colors::ink_3()),
                            ))
                            .small()
                            .frame(false),
                        );
                        if button.clicked() {
                            open = !open;
                            ui.data_mut(|d| d.insert_temp(id, open));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(hint)
                                    .size(9.0)
                                    .color(rustjay_gui::egui_theme::colors::ink_4()),
                            );
                            super::group_rule(ui);
                        });
                        button
                    });
                    (open || searching, button.inner)
                };

                // Favourites rise to the top of their own category. A
                // stable sort, so everything else keeps the order the
                // category chose (discovered devices before generic ones,
                // shaders alphabetical).
                fn starred_first<'a>(
                    mut v: Vec<&'a crate::sources::SourceEntry>,
                    favs: &std::collections::HashSet<String>,
                ) -> Vec<&'a crate::sources::SourceEntry> {
                    v.sort_by_key(|e| !favs.contains(&e.id));
                    v
                }

                // Your own folders first. What is in one can be anything
                // the sections below list, found again by id.
                let find = |id: &String| {
                    let r = &state.registry;
                    r.builtins
                        .iter()
                        .chain(&r.images)
                        .chain(&r.videos)
                        .chain(&r.streams)
                        .chain(&r.shaders)
                        .find(|e| &e.id == id)
                };
                for (name, ids) in &meta.folders {
                    let entries: Vec<_> = ids
                        .iter()
                        .filter_map(find)
                        .filter(|e| hit(&e.name, &e.id))
                        .collect();
                    if searching && entries.is_empty() {
                        continue;
                    }
                    let (open, button) = heading(ui, name, &entries.len().to_string());
                    folder_menu(&button, name, &edit, &mut self.folder_rename);
                    if open && ids.is_empty() {
                        ui.label(
                            egui::RichText::new("Empty: right-click anything below to put it here")
                                .size(10.0)
                                .color(rustjay_gui::egui_theme::colors::ink_4()),
                        );
                    }
                    for entry in entries.into_iter().filter(|_| open) {
                        let fx = is_effect(entry);
                        row(ui, entry, fx, name);
                    }
                    ui.add_space(4.0);
                }

                // Layers saved from the stack, offered before anything else
                // — they are the user's own, and the most specific thing in
                // the library.
                #[cfg(feature = "mixer")]
                if !state.saved_layers.is_empty() {
                    let (open, _) = heading(ui, "LAYERS", "➕ new layer");
                    let mut saved: Vec<&crate::scene::SavedLayer> = state
                        .saved_layers
                        .iter()
                        .filter(|s| open && hit(&s.name, &s.name))
                        .collect();
                    saved.sort_by_key(|s| !favourites.contains(&s.name));
                    for saved in saved {
                        ui.horizontal(|ui| {
                            let starred = favourites.contains(&saved.name);
                            if ui
                                .add(
                                    egui::Button::new(if starred { "★" } else { "☆" })
                                        .small()
                                        .frame(false),
                                )
                                .clicked()
                            {
                                toggle_fav_saved = Some(saved.name.clone());
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(ui, Icon::X, "Delete this saved layer").clicked()
                                    {
                                        queue_layer_delete = Some(saved.name.clone());
                                    }
                                    if let Some(deck) = super::deck_add_buttons(
                                        ui,
                                        decked,
                                        "New layer from this saved one",
                                    ) {
                                        queue_saved = Some(crate::PendingLayer {
                                            source: saved.layer.source.clone(),
                                            saved: Some((*saved).clone()),
                                            deck,
                                        });
                                    }
                                    let fx = saved.layer.fx.len();
                                    // The source's own icon, so a saved
                                    // layer reads like the rest of the
                                    // library rather than a foreign glyph.
                                    let text = saved.name.as_str();
                                    let size = egui::vec2(
                                        ui.available_width(),
                                        ui.spacing().interact_size.y,
                                    );
                                    ui.allocate_ui_with_layout(
                                        size,
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            icon(ui, source_icon(saved.layer.source.kind));
                                            ui.add(egui::Label::new(text).truncate())
                                                .on_hover_text(format!(
                                                    "{} · {} effect{}",
                                                    saved.layer.source.name,
                                                    fx,
                                                    if fx == 1 { "" } else { "s" }
                                                ));
                                        },
                                    );
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                }

                // Saved decks and saved groups: the same file on disk, but
                // a whole deck is not a group of layers and does not read
                // like one, so the library lists them apart. Which is which
                // is `SavedGroup::is_deck` — the top-level uuid, derived.
                #[cfg(feature = "mixer")]
                for (title, hint, decks_only) in [
                    ("DECKS", "A / B replaces that deck", true),
                    ("GROUPS", "A / B adds it to that deck", false),
                ] {
                    if !state.saved_groups.iter().any(|g| g.is_deck() == decks_only) {
                        continue;
                    }
                    let (open, _) = heading(ui, title, hint);
                    let mut groups: Vec<&crate::scene::SavedGroup> = state
                        .saved_groups
                        .iter()
                        .filter(|g| g.is_deck() == decks_only && open && hit(&g.name, &g.name))
                        .collect();
                    groups.sort_by_key(|g| !favourites.contains(&g.name));
                    for g in groups {
                        ui.horizontal(|ui| {
                            let starred = favourites.contains(&g.name);
                            if ui
                                .add(
                                    egui::Button::new(if starred { "★" } else { "☆" })
                                        .small()
                                        .frame(false),
                                )
                                .clicked()
                            {
                                toggle_fav_saved = Some(g.name.clone());
                            }
                            // Left gutter, like the source rows: two deck
                            // buttons and a delete do not fit against the
                            // panel's right edge — see `deck_add_buttons`.
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if let Some(deck) = super::deck_add_buttons(
                                        ui,
                                        decked,
                                        // One replaces, the other adds.
                                        // Say which: a destructive click
                                        // should not look identical to an
                                        // additive one sitting above it.
                                        if decks_only {
                                            "Replace everything on deck"
                                        } else {
                                            "Add this group to deck"
                                        },
                                    ) {
                                        queue_group_recall = Some(((*g).clone(), deck));
                                    }
                                    if icon_button(ui, Icon::X, "Delete this saved group").clicked()
                                    {
                                        queue_group_delete = Some(g.name.clone());
                                    }
                                    let n = g.layers.len();
                                    let size = egui::vec2(
                                        ui.available_width(),
                                        ui.spacing().interact_size.y,
                                    );
                                    ui.allocate_ui_with_layout(
                                        size,
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            // A stack for a deck, a frame
                                            // for a group. Both are in the
                                            // font the app ships with; 🎛
                                            // was not, and drew as a box.
                                            let icon = if decks_only { "≡" } else { "⛶" };
                                            ui.add(
                                                egui::Label::new(format!("{icon} {}", g.name))
                                                    .truncate(),
                                            )
                                            .on_hover_text(format!("{n} layers"));
                                        },
                                    );
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                }

                // Saved master chains, next to saved layers — both are the
                // user's own work rather than something discovered on disk.
                #[cfg(feature = "mixer")]
                if !state.saved_chains.is_empty() {
                    let (open, _) = heading(ui, "CHAINS", "➕ replaces master");
                    let mut chains: Vec<&crate::scene::SavedChain> = state
                        .saved_chains
                        .iter()
                        .filter(|c| open && hit(&c.name, &c.name))
                        .collect();
                    chains.sort_by_key(|c| !favourites.contains(&c.name));
                    for chain in chains {
                        ui.horizontal(|ui| {
                            let starred = favourites.contains(&chain.name);
                            if ui
                                .add(
                                    egui::Button::new(if starred { "★" } else { "☆" })
                                        .small()
                                        .frame(false),
                                )
                                .clicked()
                            {
                                toggle_fav_saved = Some(chain.name.clone());
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(ui, Icon::X, "Delete this saved chain").clicked()
                                    {
                                        queue_chain_delete = Some(chain.name.clone());
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Plus,
                                        "Load into the master chain, replacing it",
                                    )
                                    .clicked()
                                    {
                                        queue_chain_recall = Some((*chain).clone());
                                    }
                                    let n = chain.fx.len();
                                    let size = egui::vec2(
                                        ui.available_width(),
                                        ui.spacing().interact_size.y,
                                    );
                                    ui.allocate_ui_with_layout(
                                        size,
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            icon(ui, Icon::Link);
                                            ui.add(
                                                egui::Label::new(chain.name.as_str()).truncate(),
                                            )
                                            .on_hover_text(format!(
                                                "{n} effect{}",
                                                if n == 1 { "" } else { "s" }
                                            ));
                                        },
                                    );
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                }

                // Live inputs: cameras, plus NDI/Syphon/Spout. The generic
                // entries come last in each kind so the discovered ones read
                // first.
                let (open, _) = heading(ui, "DEVICES", "➕ new layer");
                for entry in starred_first(
                    state
                        .registry
                        .builtins
                        .iter()
                        .filter(|e| is_device(e) && !is_generic_device(e))
                        .chain(
                            state
                                .registry
                                .builtins
                                .iter()
                                .filter(|e| is_device(e) && is_generic_device(e)),
                        )
                        .filter(|e| open && hit(&e.name, &e.id))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, false, "");
                }

                // Files and streams.
                let media: Vec<&crate::sources::SourceEntry> = starred_first(
                    state
                        .registry
                        .builtins
                        .iter()
                        .filter(|e| wants_a_file(e))
                        .chain(state.registry.images.iter())
                        .chain(state.registry.videos.iter())
                        .chain(state.registry.streams.iter())
                        .filter(|e| hit(&e.name, &e.id))
                        .collect(),
                    &favourites,
                );
                if !media.is_empty() {
                    ui.add_space(4.0);
                    if heading(ui, "MEDIA", "➕ new layer").0 {
                        for entry in media {
                            row(ui, entry, false, "");
                        }
                    }
                }

                // Shaders that generate rather than filter.
                ui.add_space(4.0);
                let (open, _) = heading(ui, "GENERATORS", "➕ new layer");
                for entry in starred_first(
                    state
                        .registry
                        .builtins
                        .iter()
                        .filter(|e| !is_device(e) && !wants_a_file(e))
                        .chain(state.registry.shaders.iter().filter(|e| !is_effect(e)))
                        .filter(|e| open && hit(&e.name, &e.id))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, false, "");
                }

                // EFFECTS — filters, which need something to filter.
                ui.add_space(4.0);
                let (open, _) = heading(ui, "EFFECTS", "➕ to selected layer");
                for entry in starred_first(
                    state
                        .registry
                        .shaders
                        .iter()
                        .filter(|e| is_effect(e) && open && hit(&e.name, &e.id))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, true, "");
                }

                let toggle_fav = toggle_fav.or(toggle_fav_saved);
                let queue_layer = queue_layer.or(queue_saved);
                if let Some(id) = toggle_fav {
                    if !state.favourites.remove(&id) {
                        state.favourites.insert(id);
                    }
                    if let Err(e) = state.workspace.save_favourites(&state.favourites) {
                        log::warn!("[Library] could not save favourites: {e}");
                    }
                }
                #[cfg(feature = "mixer")]
                if let Some(g) = queue_group_recall {
                    state.pending_group_recall = Some(g);
                }
                #[cfg(feature = "mixer")]
                if let Some(name) = queue_group_delete {
                    match state.workspace.delete_group(&name) {
                        Ok(()) => state.saved_groups = state.workspace.load_groups(),
                        Err(e) => log::warn!("[Groups] delete failed: {e}"),
                    }
                }
                #[cfg(feature = "mixer")]
                if let Some(chain) = queue_chain_recall {
                    state.pending_chain_recall = Some(chain);
                }
                #[cfg(feature = "mixer")]
                if let Some(name) = queue_chain_delete {
                    match state.workspace.delete_chain(&name) {
                        Ok(()) => state.saved_chains = state.workspace.load_chains(),
                        Err(e) => log::warn!("[Chains] delete failed: {e}"),
                    }
                }
                #[cfg(feature = "mixer")]
                if let Some(name) = queue_layer_delete {
                    match state.workspace.delete_layer(&name) {
                        Ok(()) => {
                            state.saved_layers = state.workspace.load_layers();
                            engine.notify(
                                format!("Deleted saved layer '{name}'"),
                                rustjay_core::NotificationLevel::Info,
                                std::time::Duration::from_secs(3),
                            );
                        }
                        Err(e) => engine.notify(
                            format!("Could not delete '{name}': {e}"),
                            rustjay_core::NotificationLevel::Error,
                            std::time::Duration::from_secs(4),
                        ),
                    }
                }
                if let Some(req) = queue_layer {
                    let name = req.source.name.clone();
                    state.pending_layers.push(req);
                    engine.notify(
                        format!("Added layer '{name}'"),
                        rustjay_core::NotificationLevel::Info,
                        std::time::Duration::from_secs(3),
                    );
                }
                if let Some(req) = queue_fx {
                    state.pending_effects.push(req);
                }
            });
        if let Some(meta) = edited.into_inner() {
            if let Err(e) = meta.save() {
                log::warn!("[Library] could not save folders and tags: {e}");
            }
            state.library_meta = meta;
        }

        // Arbitrary file — the registry only lists what it scanned, so
        // picking a file from anywhere still needs a native dialog.
        if let Ok(mut guard) = self.pending_file.lock()
            && let Some(mut path) = guard.take()
        {
            // A shader picked from anywhere is copied into the library, so
            // adding it once is enough: it is in the list next launch, and
            // hot-reload watches the copy the layer is actually using.
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("fs"))
            {
                match crate::sources::registry::install_shader(&path, &crate::shaders_dir()) {
                    Ok(installed) => path = installed,
                    Err(e) => log::warn!(
                        "[Library] could not install {}: {e} — using it where it is",
                        path.display()
                    ),
                }
            }
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string();
            let kind = match path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase()
                .as_str()
            {
                "png" | "jpg" | "jpeg" => crate::sources::SourceKind::Image,
                "fs" => crate::sources::SourceKind::Isf,
                _ => crate::sources::SourceKind::Video,
            };
            {
                state.pending_layers.push(crate::PendingLayer {
                    deck: None,
                    source: crate::sources::SourceEntry {
                        id: name.to_lowercase().replace(' ', "_"),
                        name,
                        kind,
                        path: Some(path),
                        device_index: 0,
                        text: None,
                    },
                    saved: None,
                });
            }
        }
        if ui.button("Add file\u{2026}").clicked() {
            let pending = self.pending_file.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Video", &["mp4", "mov", "avi", "mkv", "webm", "m4v"])
                    .add_filter("Image", &["png", "jpg", "jpeg"])
                    .add_filter("ISF Shader", &["fs"])
                    .pick_file()
                {
                    if let Ok(mut guard) = pending.lock() {
                        *guard = Some(path);
                    }
                    ctx.request_repaint();
                }
            });
        }

        // Folders the library scans, on top of the two bundled ones. Down
        // here with the other management UI rather than in the list itself.
        // Taken out of the mutex first: the guard borrows `state`, and
        // adding the folder needs it mutably.
        let picked = state
            .pending_library_folder
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some(dir) = picked
            && !state.library_folders.contains(&dir)
        {
            state.library_folders.push(dir);
            if let Err(e) = state.workspace.save_folders(&state.library_folders) {
                log::warn!("[Library] could not save folders: {e}");
            }
            state.rescan_library();
        }
        ui.collapsing("Folders", |ui| {
            let mut remove: Option<usize> = None;
            for (i, dir) in state.library_folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    if icon_button(ui, Icon::X, "Stop scanning this folder").clicked() {
                        remove = Some(i);
                    }
                    // The leaf name, with the full path a hover away — a
                    // path is far wider than this panel ever is.
                    let label = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| dir.display().to_string());
                    icon(ui, Icon::Folder);
                    ui.add(egui::Label::new(label.as_str()).truncate())
                        .on_hover_text(dir.display().to_string());
                });
            }
            if let Some(i) = remove {
                state.library_folders.remove(i);
                if let Err(e) = state.workspace.save_folders(&state.library_folders) {
                    log::warn!("[Library] could not save folders: {e}");
                }
                state.rescan_library();
            }
            if ui
                .button("Add folder…")
                .on_hover_text("Scan a folder for shaders, images and videos")
                .clicked()
            {
                let pending = state.pending_library_folder.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        if let Ok(mut guard) = pending.lock() {
                            *guard = Some(dir);
                        }
                        ctx.request_repaint();
                    }
                });
            }
        });

        // Manual stream input
        ui.collapsing("Add Stream URL", |ui| {
            ui.horizontal(|ui| {
                ui.label("URL:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.stream_url)
                        .hint_text("https://… / rtsp://… / srt://…"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Name (optional):");
                ui.text_edit_singleline(&mut self.stream_name);
            });
            let url_error = if self.stream_url.trim().is_empty() {
                None
            } else {
                crate::sources::classify_stream_url(&self.stream_url).err()
            };
            if let Some(error) = url_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let can_add = !self.stream_url.trim().is_empty() && url_error.is_none();
            if ui
                .add_enabled(can_add, egui::Button::new("Add Stream"))
                .clicked()
                && queue_stream_deck(state, engine, &self.stream_name, &self.stream_url).is_ok()
            {
                self.stream_url.clear();
                self.stream_name.clear();
            }
        });
        ui.separator();
    }
}

/// Which edit to make to the library's folders and tags; see `edit` in the tab.
type Edit<'a> = dyn Fn(&dyn Fn(&mut LibraryMeta)) + 'a;

/// A row's right-click menu: a tick per folder and per tag, and a field for
/// each to make a new one. Stays open while you tick and type.
fn item_menu(
    row: &egui::Response,
    id: &str,
    meta: &LibraryMeta,
    edit: &Edit,
    new_folder: &mut String,
    new_tag: &mut String,
) {
    egui::Popup::context_menu(row)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            menu_heading(ui, "FOLDERS");
            for (name, items) in &meta.folders {
                let mut inside = items.iter().any(|i| i == id);
                if ui.checkbox(&mut inside, name).changed() {
                    edit(&|m| m.toggle_in_folder(name, id));
                }
            }
            if let Some(name) = entry_field(ui, new_folder, "New folder…") {
                edit(&|m| m.toggle_in_folder(&name, id));
            }
            ui.separator();
            menu_heading(ui, "TAGS");
            for tag in meta.all_tags() {
                let mut on = meta.has_tag(id, tag);
                if ui.checkbox(&mut on, format!("#{tag}")).changed() {
                    edit(&|m| {
                        if on {
                            m.add_tag(id, tag)
                        } else {
                            m.remove_tag(id, tag)
                        }
                    });
                }
            }
            if let Some(tag) = entry_field(ui, new_tag, "New tag…") {
                edit(&|m| m.add_tag(id, &tag));
            }
        });
}

/// A folder heading's right-click menu: rename it, or delete it. Deleting
/// a folder leaves what was in it in the library.
fn folder_menu(heading: &egui::Response, name: &str, edit: &Edit, rename: &mut String) {
    egui::Popup::context_menu(heading)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if let Some(to) = entry_field(ui, rename, "Rename…") {
                edit(&|m| {
                    m.rename_folder(name, &to);
                });
                ui.close();
            }
            if ui
                .button("Delete folder")
                .on_hover_text("What is in it stays in the library")
                .clicked()
            {
                edit(&|m| {
                    m.folders.remove(name);
                });
                ui.close();
            }
        });
}

fn menu_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(10.0)
            .color(rustjay_gui::egui_theme::colors::ink_3()),
    );
}

/// A one-line field that hands back what was typed when Enter is pressed.
fn entry_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> Option<String> {
    let field = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(140.0),
    );
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    (entered && !text.trim().is_empty()).then(|| std::mem::take(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;

    /// `riso` and `contour`, both effects; `riso` is in the folder Live
    /// and tagged `print`.
    fn library(dir: &std::path::Path) -> KovvbojAppState {
        std::fs::create_dir_all(dir).unwrap();
        let mut app = KovvbojAppState::default();
        for name in ["riso", "contour"] {
            let path = dir.join(format!("{name}.fs"));
            std::fs::write(
                &path,
                "/*{\"INPUTS\":[{\"NAME\":\"inputImage\",\"TYPE\":\"image\"}]}*/\nvoid main(){}\n",
            )
            .unwrap();
            app.registry.shaders.push(crate::sources::SourceEntry {
                id: name.into(),
                name: name.into(),
                kind: crate::sources::SourceKind::Isf,
                path: Some(path),
                device_index: 0,
                text: None,
            });
        }
        app.library_meta.toggle_in_folder("Live", "riso");
        app.library_meta.add_tag("riso", "print");
        app
    }

    type State = (EffectsTab, KovvbojAppState, EngineState);

    /// The tab as the app draws it: its fonts, and egui's default of
    /// selectable labels, which take a right-click if a row lets them.
    fn harness(app: KovvbojAppState) -> egui_kittest::Harness<'static, State> {
        egui_kittest::Harness::builder()
            .with_context_setup(rustjay_gui::egui_theme::install_fonts)
            .with_size([400.0, 800.0])
            .build_ui_state(
                |ui, (tab, app, engine): &mut State| tab.draw(ui, app, engine),
                (EffectsTab::default(), app, EngineState::new()),
            )
    }

    fn menu_open(harness: &egui_kittest::Harness<'_, State>) -> bool {
        // The search box, plus the menu's two fields.
        harness.query_all_by_role(Role::TextInput).count() == 3
    }

    /// An effect's name opens the row menu, and the menu stays open while
    /// what you do in it moves the rows: filing into a folder above, and a
    /// new tag adding a row of chips.
    #[test]
    fn the_row_menu_opens_on_an_effects_name_and_stays_open_as_rows_move() {
        let dir = std::env::temp_dir().join(format!("kovvboj-libmenu-{}", std::process::id()));
        let mut harness = harness(library(&dir));
        harness.get_by_label("contour").click_secondary();
        harness.run();
        assert!(
            menu_open(&harness),
            "right-clicking an effect's name did nothing"
        );

        harness.get_by_label("Live").click();
        harness.run();
        assert_eq!(
            harness.state().1.library_meta.folders["Live"],
            ["riso", "contour"]
        );
        assert!(
            menu_open(&harness),
            "filing into the folder above closed the menu"
        );

        let field = harness.query_all_by_role(Role::TextInput).nth(2).unwrap();
        field.focus();
        harness.run();
        harness
            .query_all_by_role(Role::TextInput)
            .nth(2)
            .unwrap()
            .type_text("Glitch");
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().1.library_meta.has_tag("contour", "glitch"));
        assert!(menu_open(&harness), "a new tag closed the menu");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A row sits under its heading, not partway down the panel.
    #[test]
    fn rows_sit_under_their_headings() {
        let dir = std::env::temp_dir().join(format!("kovvboj-librows-{}", std::process::id()));
        let harness = harness(library(&dir));
        let riso: Vec<f32> = harness
            .query_all_by_label("riso")
            .map(|n| n.rect().top())
            .collect();
        let contour = harness.get_by_label("contour").rect().top();
        // In Live, then in EFFECTS with contour a row below it.
        assert_eq!(riso.len(), 2);
        assert!(riso[0] < 120.0, "the first row is at y={}", riso[0]);
        assert!(
            (contour - riso[1]).abs() < 40.0,
            "riso at y={}, contour at y={contour}",
            riso[1]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A folder lists what is in it, beside its own section; a tag chip
    /// hides whatever does not carry the tag.
    #[test]
    fn folders_list_their_items_and_a_tag_chip_filters() {
        let dir = std::env::temp_dir().join(format!("kovvboj-libtags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = KovvbojAppState::default();
        for name in ["riso", "contour"] {
            let path = dir.join(format!("{name}.fs"));
            std::fs::write(
                &path,
                "/*{\"INPUTS\":[{\"NAME\":\"inputImage\",\"TYPE\":\"image\"}]}*/\nvoid main(){}\n",
            )
            .unwrap();
            app.registry.shaders.push(crate::sources::SourceEntry {
                id: name.into(),
                name: name.into(),
                kind: crate::sources::SourceKind::Isf,
                path: Some(path),
                device_index: 0,
                text: None,
            });
        }
        app.library_meta.toggle_in_folder("Live", "riso");
        app.library_meta.add_tag("riso", "print");
        let mut harness = egui_kittest::Harness::builder()
            .with_context_setup(rustjay_gui::egui_theme::install_fonts)
            .with_size([400.0, 800.0])
            .build_ui_state(
                |ui, (tab, app, engine): &mut (EffectsTab, KovvbojAppState, EngineState)| {
                    tab.draw(ui, app, engine)
                },
                (EffectsTab::default(), app, EngineState::new()),
            );
        assert_eq!(
            harness.query_all_by_label("riso").count(),
            2,
            "in Live and in EFFECTS"
        );
        assert_eq!(harness.query_all_by_label("contour").count(), 1);

        harness.get_by_label("#print").click();
        harness.run();
        assert_eq!(harness.query_all_by_label("riso").count(), 2);
        assert_eq!(
            harness.query_all_by_label("contour").count(),
            0,
            "the chip let it through"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
