//! The library: everything you can put on a layer or into a chain, plus
//! your favourites, folders and tags.

use super::*;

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
        // A search shows every section whether or not it is collapsed —
        // hits hidden behind a folded heading read as "no results".
        let query = self.search.trim().to_lowercase();
        let searching = !query.is_empty();
        let hit = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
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

                let mut row = |ui: &mut egui::Ui,
                               entry: &crate::sources::SourceEntry,
                               is_effect: bool| {
                    ui.horizontal(|ui| {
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
                                    let label = egui::Label::new(text).truncate();
                                    match (is_effect, &entry.path) {
                                        (true, Some(path)) => {
                                            ui.dnd_drag_source(
                                                ui.scope_id().with(("libfx", &entry.id)),
                                                ChainDrag::LibraryIsf { path: path.clone() },
                                                |ui| {
                                                    ui.add(label);
                                                },
                                            )
                                            .response
                                            .on_hover_text("Drag onto a layer's chain");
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
                    });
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
                let heading = |ui: &mut egui::Ui, text: &str, hint: &str| -> bool {
                    let id = ui.make_persistent_id(("libsec", text));
                    let mut open = ui.data_mut(|d| *d.get_temp_mut_or(id, true));
                    ui.horizontal(|ui| {
                        let arrow = if open { "▼" } else { "▶" };
                        if ui
                            .add(
                                egui::Button::new(super::group_label(
                                    egui::RichText::new(format!("{arrow} {text}"))
                                        .size(10.0)
                                        .color(rustjay_gui::egui_theme::colors::ink_3()),
                                ))
                                .small()
                                .frame(false),
                            )
                            .clicked()
                        {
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
                    });
                    open || searching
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

                // Layers saved from the stack, offered before anything else
                // — they are the user's own, and the most specific thing in
                // the library.
                #[cfg(feature = "mixer")]
                if !state.saved_layers.is_empty() {
                    let open = heading(ui, "LAYERS", "➕ new layer");
                    let mut saved: Vec<&crate::scene::SavedLayer> = state
                        .saved_layers
                        .iter()
                        .filter(|s| open && hit(&s.name))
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
                    let open = heading(ui, title, hint);
                    let mut groups: Vec<&crate::scene::SavedGroup> = state
                        .saved_groups
                        .iter()
                        .filter(|g| g.is_deck() == decks_only && open && hit(&g.name))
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
                    let open = heading(ui, "CHAINS", "➕ replaces master");
                    let mut chains: Vec<&crate::scene::SavedChain> = state
                        .saved_chains
                        .iter()
                        .filter(|c| open && hit(&c.name))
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
                let open = heading(ui, "DEVICES", "➕ new layer");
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
                        .filter(|e| open && hit(&e.name))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, false);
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
                        .filter(|e| hit(&e.name))
                        .collect(),
                    &favourites,
                );
                if !media.is_empty() {
                    ui.add_space(4.0);
                    if heading(ui, "MEDIA", "➕ new layer") {
                        for entry in media {
                            row(ui, entry, false);
                        }
                    }
                }

                // Shaders that generate rather than filter.
                ui.add_space(4.0);
                let open = heading(ui, "GENERATORS", "➕ new layer");
                for entry in starred_first(
                    state
                        .registry
                        .builtins
                        .iter()
                        .filter(|e| !is_device(e) && !wants_a_file(e))
                        .chain(state.registry.shaders.iter().filter(|e| !is_effect(e)))
                        .filter(|e| open && hit(&e.name))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, false);
                }

                // EFFECTS — filters, which need something to filter.
                ui.add_space(4.0);
                let open = heading(ui, "EFFECTS", "➕ to selected layer");
                for entry in starred_first(
                    state
                        .registry
                        .shaders
                        .iter()
                        .filter(|e| is_effect(e) && open && hit(&e.name))
                        .collect(),
                    &favourites,
                ) {
                    row(ui, entry, true);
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
