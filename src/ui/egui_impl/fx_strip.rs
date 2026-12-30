//! A chain strip: its chips, the gaps to drop into, and the ➕ that offers
//! the library's effects, or a shader from anywhere on disk.

use super::*;

/// A drop gap between chips in a chain strip. While a drag is in flight
/// this is a `dnd_drop_zone` whose hover highlight (plus an amber insertion
/// line) marks the drop point; at rest it draws the plain link dash so the
/// idle strip is unchanged.
fn strip_gap(ui: &mut egui::Ui) -> Option<std::sync::Arc<ChainDrag>> {
    use rustjay_gui::egui_theme::colors::*;
    if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
        strip_link(ui);
        return None;
    }
    let (inner, payload) = ui.dnd_drop_zone::<ChainDrag, _>(egui::Frame::NONE, |ui| {
        ui.allocate_exact_size(egui::vec2(24.0, 26.0), egui::Sense::hover());
    });
    // Every gap advertises itself as soon as something is lifted — waiting
    // for hover means you have to guess where the targets are. The hovered
    // one is then the bright, wider one.
    let rect = inner.response.rect;
    let hovered = inner.response.dnd_hover_payload::<ChainDrag>().is_some();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, 0.0, amber().gamma_multiply(0.25));
        painter.vline(
            rect.center().x,
            rect.y_range(),
            egui::Stroke::new(3.0, amber()),
        );
    } else {
        painter.vline(
            rect.center().x,
            rect.y_range().shrink(4.0),
            egui::Stroke::new(1.0, amber().gamma_multiply(0.45)),
        );
    }
    payload
}

/// What one chain strip wants the caller to do, applied once borrows allow.
#[derive(Default)]
pub(super) struct StripOutcome {
    pub(super) toggle: Option<usize>,
    pub(super) remove: Option<usize>,
    /// UUID of the FX chip clicked for selection.
    pub(super) select: Option<String>,
    /// `(gap index, payload)` drops landed on the strip.
    pub(super) drops: Vec<(usize, ChainDrag)>,
}

/// What a chain's ➕ offers, and where a pick goes: the tab's own slot, which
/// it drains next frame. One nothing drains drops the pick on the floor.
pub(super) struct AddFx<'a> {
    pub(super) slot: &'a std::sync::Arc<std::sync::Mutex<Option<crate::PendingEffect>>>,
    pub(super) shaders: &'a [crate::sources::SourceEntry],
    pub(super) meta: &'a crate::library_meta::LibraryMeta,
    pub(super) favourites: &'a std::collections::HashSet<String>,
}

/// Draw one FX chain strip: drop gaps between draggable chips, a remove ✖
/// per chip, and a trailing ➕ that offers the library's effects. Shared by
/// deck, group, layer and master chains. Source chips are deliberately NOT
/// draggable — they own decoders/cameras/receivers and stay put.
pub(super) fn fx_strip(
    ui: &mut egui::Ui,
    chain: &[rustjay_mixer::EffectSlot],
    chain_ref: &crate::ChainRef,
    selected_fx: Option<&str>,
    add: &AddFx,
) -> StripOutcome {
    let mut out = StripOutcome::default();
    if let Some(p) = strip_gap(ui) {
        out.drops.push((0, (*p).clone()));
    }
    for (i, slot) in chain.iter().enumerate() {
        let payload = ChainDrag::Fx {
            chain: chain_ref.clone(),
            slot: slot.uuid.clone(),
        };
        let id = ui.scope_id().with(("fxchip", &slot.uuid));
        let selected = selected_fx == Some(slot.uuid.as_str());
        let label = slot.effect.label();
        let dragging = ui.ctx().is_being_dragged(id);

        let (resp, toggled) = if dragging {
            // Carry the payload for as long as the drag lives, and draw the
            // chip into a tooltip-order layer translated to the cursor so it
            // visibly follows the pointer. Mirrors what `dnd_drag_source`
            // does internally; we do it by hand because that helper's own
            // drag sense would eat the click we need for selection.
            egui::DragAndDrop::set_payload(ui.ctx(), payload);
            let layer = egui::LayerId::new(egui::Order::Tooltip, id);
            let ir = ui.scope_builder(egui::UiBuilder::new().layer_id(layer), |ui| {
                chip(ui, id, label, None, selected, Some(slot.enabled))
            });
            if let Some(pos) = ui.ctx().pointer_interact_pos() {
                let delta = pos - ir.response.rect.center();
                ui.ctx().transform_layer_shapes(
                    layer,
                    egui::emath::TSTransform::from_translation(delta),
                );
            }
            ir.inner
        } else {
            chip(ui, id, label, None, selected, Some(slot.enabled))
        };

        if toggled {
            out.toggle = Some(i);
        } else if resp.clicked() {
            out.select = Some(slot.uuid.clone());
        }
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if icon_button(ui, Icon::X, "Remove effect").clicked() {
            out.remove = Some(i);
        }
        if let Some(p) = strip_gap(ui) {
            out.drops.push((i + 1, (*p).clone()));
        }
    }
    let plus = icon_button(ui, Icon::Plus, "Add FX…");
    add_fx_popup(&plus, add, chain_ref.effect_target());
    out
}

/// The ➕'s popup: the library's effects, searchable, under your folders and
/// tag chips as the library has them, and the file browser for a shader from
/// anywhere else.
fn add_fx_popup(plus: &egui::Response, add: &AddFx, target: crate::EffectTarget) {
    // What is typed and which chip is on, kept while the popup is open and
    // cleared each time it opens.
    let id = plus.id.with("add_fx");
    if plus.clicked() {
        plus.ctx
            .data_mut(|d| d.remove::<(String, Option<String>)>(id));
    }
    egui::Popup::menu(plus)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            let (mut search, mut tag) = ui
                .data(|d| d.get_temp::<(String, Option<String>)>(id))
                .unwrap_or_default();
            let field = ui.add(egui::TextEdit::singleline(&mut search).hint_text("Search…"));
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            let tags = add.meta.all_tags();
            if !tags.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for t in tags {
                        let on = tag.as_deref() == Some(t);
                        if ui.selectable_label(on, format!("#{t}")).clicked() {
                            tag = (!on).then(|| t.to_string());
                        }
                    }
                });
            }
            let query = search.trim().to_lowercase();
            let shown = |e: &crate::sources::SourceEntry| {
                tag.as_ref().is_none_or(|t| add.meta.has_tag(&e.id, t))
                    && (query.is_empty()
                        || e.name.to_lowercase().contains(&query)
                        || add.meta.tag_matches(&e.id, &query))
            };
            let mut effects: Vec<&crate::sources::SourceEntry> = add
                .shaders
                .iter()
                .filter(|e| e.path.as_deref().is_some_and(|p| is_filter(ui.ctx(), p)))
                .collect();
            effects.sort_by_key(|e| !add.favourites.contains(&e.id));
            let mut picked = None;
            let mut list = |ui: &mut egui::Ui, e: &crate::sources::SourceEntry| {
                if ui.add(egui::Button::new(&e.name).frame(false)).clicked() {
                    picked = e.path.clone();
                }
            };
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for (name, ids) in &add.meta.folders {
                        let inside: Vec<_> = ids
                            .iter()
                            .filter_map(|id| effects.iter().find(|e| &e.id == id))
                            .filter(|e| shown(e))
                            .collect();
                        if !inside.is_empty() {
                            popup_heading(ui, name);
                            inside.into_iter().for_each(|e| list(ui, e));
                        }
                    }
                    popup_heading(ui, "EFFECTS");
                    effects
                        .iter()
                        .filter(|e| shown(e))
                        .for_each(|e| list(ui, e));
                });
            ui.separator();
            if ui
                .button("Browse files…")
                .on_hover_text("A shader from anywhere: it is copied into the library too")
                .clicked()
            {
                let known = add.shaders.iter().filter_map(|e| e.path.clone()).collect();
                spawn_effect_picker(add.slot, ui.ctx(), target.clone(), known);
                ui.close();
            }
            if let Some(path) = picked
                && let Ok(mut slot) = add.slot.lock()
            {
                *slot = Some(crate::PendingEffect {
                    path,
                    target: target.clone(),
                    index: None,
                });
                ui.close();
            }
            ui.data_mut(|d| d.insert_temp(id, (search, tag)));
        });
}

fn popup_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(10.0)
            .color(rustjay_gui::egui_theme::colors::ink_3()),
    );
}

/// Whether a shader filters (declares an `inputImage`), remembered in egui's
/// memory: the popup would otherwise parse every header in the library on
/// every frame it is open.
///
/// ponytail: never forgets, so a shader edited to gain or lose its input
/// keeps the role it had at first sight, as the library tab's own cache
/// does. Key on the file's mtime if that bites.
fn is_filter(ctx: &egui::Context, path: &std::path::Path) -> bool {
    type Cache = std::collections::HashMap<std::path::PathBuf, bool>;
    let id = egui::Id::unique("kovvboj_isf_filters");
    if let Some(known) = ctx.data(|d| d.get_temp::<Cache>(id)?.get(path).copied()) {
        return known;
    }
    let filter = isf_is_filter(path);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Cache>(id)
            .insert(path.to_path_buf(), filter)
    });
    filter
}

/// Ask for an ISF shader on a background thread. One that isn't in the
/// library (`known`) yet is copied in, as the library's own file picker does,
/// so it is in the list from then on. The pick lands in `pending`; see
/// [`AddFx`].
pub(super) fn spawn_effect_picker(
    pending: &std::sync::Arc<std::sync::Mutex<Option<crate::PendingEffect>>>,
    ctx: &egui::Context,
    target: crate::EffectTarget,
    known: std::collections::HashSet<std::path::PathBuf>,
) {
    let pending = pending.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(mut path) = pick_shader() {
            if !known.contains(&path) {
                match crate::sources::registry::install_shader(&path, &crate::shaders_dir()) {
                    Ok(installed) => path = installed,
                    Err(e) => log::warn!(
                        "[Library] could not install {}: {e}; using it where it is",
                        path.display()
                    ),
                }
            }
            if let Ok(mut guard) = pending.lock() {
                *guard = Some(crate::PendingEffect {
                    path,
                    target,
                    index: None,
                });
            }
            ctx.request_repaint();
        }
    });
}

#[cfg(not(test))]
fn pick_shader() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("ISF Shader", &["fs"])
        .set_title("Pick an ISF shader (.fs)")
        .pick_file()
}

/// A test can't drive a native dialog, so this one picks at once.
#[cfg(test)]
fn pick_shader() -> Option<std::path::PathBuf> {
    Some("picked.fs".into())
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use egui_kittest::kittest::Queryable;

    /// A deck's ➕ handed the picker a slot nothing read, so the shader you
    /// picked was dropped and the deck's chain never changed.
    #[test]
    fn plus_on_a_deck_chain_adds_to_that_deck() {
        let app = KovvbojAppState::default();
        crate::ensure_decks(&mut app.mixer.lock().unwrap());
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, (tab, app, engine): &mut (DeckTab, KovvbojAppState, EngineState)| {
                tab.draw(ui, app, engine)
            },
            (DeckTab::for_deck(1), app, EngineState::new()),
        );
        harness.get_by_label("Add FX…").click();
        harness.run();
        harness.get_by_label("Browse files…").click();
        // The pick arrives from a thread; the tab collects it on a later frame.
        for _ in 0..200 {
            harness.run();
            if !harness.state().1.pending_effects.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let queued: Vec<_> = harness.state().1.pending_effects.iter().collect();
        assert!(
            matches!(
                queued.as_slice(),
                [crate::PendingEffect { target: crate::EffectTarget::Group { group_uuid }, .. }]
                    if group_uuid == crate::DECK_B
            ),
            "the pick should go to deck B's chain, got {queued:?}"
        );
    }

    /// The ➕ offers the library's effects, never its generators (a chain can
    /// only take a filter), and a click adds one to the chain it was opened
    /// from. A search narrows the list.
    #[test]
    fn plus_offers_the_librarys_effects_and_adds_the_one_clicked() {
        let dir = std::env::temp_dir().join(format!("kovvboj-addfx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shader = |name: &str, filter: bool| {
            let path = dir.join(format!("{name}.fs"));
            let inputs = if filter {
                r#"{"NAME":"inputImage","TYPE":"image"}"#
            } else {
                ""
            };
            std::fs::write(
                &path,
                format!("/*{{\"INPUTS\":[{inputs}]}}*/\nvoid main(){{}}\n"),
            )
            .unwrap();
            crate::sources::SourceEntry {
                id: name.into(),
                name: name.into(),
                kind: crate::sources::SourceKind::Isf,
                path: Some(path),
                device_index: 0,
                text: None,
            }
        };
        let shaders = vec![
            shader("riso", true),
            shader("contour", true),
            shader("plasma", false),
        ];
        let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (meta, favourites) = (Default::default(), Default::default());
        let probe = slot.clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size([400.0, 600.0])
            .build_ui(move |ui| {
                let add = AddFx {
                    slot: &slot,
                    shaders: &shaders,
                    meta: &meta,
                    favourites: &favourites,
                };
                ui.horizontal(|ui| fx_strip(ui, &[], &crate::ChainRef::Master, None, &add));
            });
        harness.get_by_label("Add FX…").click();
        harness.run();
        assert!(
            harness.query_by_label("plasma").is_none(),
            "a generator offered to a chain"
        );
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .type_text("con");
        harness.run();
        assert!(
            harness.query_by_label("riso").is_none(),
            "the search let riso through"
        );
        harness.get_by_label("contour").click();
        harness.run();
        let picked = probe.lock().unwrap().take();
        assert!(
            matches!(
                &picked,
                Some(crate::PendingEffect { path, target: crate::EffectTarget::Master, .. })
                    if path.ends_with("contour.fs")
            ),
            "got {picked:?}"
        );
        assert!(
            harness.query_by_label("Browse files…").is_none(),
            "the popup stays open"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
