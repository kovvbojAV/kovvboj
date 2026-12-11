//! Lucide icons, stroked in the widget's own colour.
//!
//! The SVGs in `assets/icons/` are Lucide's, v1.89.0 (ISC,
//! `assets/icons/LICENSE-lucide.txt`). Each is parsed once with `usvg` into
//! polylines on Lucide's 24-unit grid, then stroked at whatever size and colour
//! the widget asks for: nothing to rasterise, and a preset's ink reaches an icon
//! the way it reaches text.
//!
//! These replace emoji, which egui draws from a monochrome emoji font in a style
//! of their own, and which a screen reader announces by their emoji names: 🗑 is
//! "wastebasket". An icon button carries its tooltip as its accessible name.

use std::sync::OnceLock;

/// Every icon the UI draws. Adding one: drop Lucide's SVG in `assets/icons/`,
/// add a variant here, an arm in [`Icon::svg`], and an entry in [`Icon::ALL`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    Plus,
    X,
    Trash,
    Save,
    Maximize,
    ChevronRight,
    ChevronDown,
    Play,
    Pause,
    Stop,
    Link,
    Folder,
    Alert,
    Camera,
    Monitor,
    Image,
    Film,
    Palette,
    Type,
    Radio,
}

impl Icon {
    /// In declaration order: the parsed strokes are indexed by discriminant.
    pub const ALL: [Self; 20] = [
        Self::Plus,
        Self::X,
        Self::Trash,
        Self::Save,
        Self::Maximize,
        Self::ChevronRight,
        Self::ChevronDown,
        Self::Play,
        Self::Pause,
        Self::Stop,
        Self::Link,
        Self::Folder,
        Self::Alert,
        Self::Camera,
        Self::Monitor,
        Self::Image,
        Self::Film,
        Self::Palette,
        Self::Type,
        Self::Radio,
    ];

    fn svg(self) -> &'static str {
        match self {
            Self::Plus => include_str!("../../assets/icons/plus.svg"),
            Self::X => include_str!("../../assets/icons/x.svg"),
            Self::Trash => include_str!("../../assets/icons/trash-2.svg"),
            Self::Save => include_str!("../../assets/icons/save.svg"),
            Self::Maximize => include_str!("../../assets/icons/maximize.svg"),
            Self::ChevronRight => include_str!("../../assets/icons/chevron-right.svg"),
            Self::ChevronDown => include_str!("../../assets/icons/chevron-down.svg"),
            Self::Play => include_str!("../../assets/icons/play.svg"),
            Self::Pause => include_str!("../../assets/icons/pause.svg"),
            Self::Stop => include_str!("../../assets/icons/square.svg"),
            Self::Link => include_str!("../../assets/icons/link.svg"),
            Self::Folder => include_str!("../../assets/icons/folder.svg"),
            Self::Alert => include_str!("../../assets/icons/triangle-alert.svg"),
            Self::Camera => include_str!("../../assets/icons/camera.svg"),
            Self::Monitor => include_str!("../../assets/icons/monitor.svg"),
            Self::Image => include_str!("../../assets/icons/image.svg"),
            Self::Film => include_str!("../../assets/icons/film.svg"),
            Self::Palette => include_str!("../../assets/icons/palette.svg"),
            Self::Type => include_str!("../../assets/icons/type.svg"),
            Self::Radio => include_str!("../../assets/icons/radio.svg"),
        }
    }
}

/// One icon as polylines on the 24-unit grid, each flagged closed or open.
type Strokes = Vec<(Vec<egui::Pos2>, bool)>;

fn strokes(icon: Icon) -> &'static Strokes {
    static PARSED: OnceLock<Vec<Strokes>> = OnceLock::new();
    let all = PARSED.get_or_init(|| Icon::ALL.iter().map(|i| parse(i.svg())).collect());
    &all[icon as usize]
}

fn parse(svg: &str) -> Strokes {
    let mut out = Strokes::new();
    if let Ok(tree) =
        usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())
    {
        walk(tree.root(), &mut out);
    }
    out
}

fn walk(group: &usvg::Group, out: &mut Strokes) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => walk(g, out),
            usvg::Node::Path(p) => {
                if let Some(data) = p.data().clone().transform(p.abs_transform()) {
                    flatten(&data, out);
                }
            }
            _ => {}
        }
    }
}

/// Curves to polylines. ponytail: fixed steps per curve (6 quad, 10 cubic),
/// plenty at icon sizes; adaptive flattening if icons are ever drawn large.
fn flatten(path: &usvg::tiny_skia_path::Path, out: &mut Strokes) {
    use usvg::tiny_skia_path::PathSegment as Seg;
    fn end(cur: &mut Vec<egui::Pos2>, closed: bool, out: &mut Strokes) {
        let line = std::mem::take(cur);
        if line.len() > 1 {
            out.push((line, closed));
        }
    }
    let mut cur = Vec::new();
    let mut last = egui::Pos2::ZERO;
    for seg in path.segments() {
        match seg {
            Seg::MoveTo(p) => {
                end(&mut cur, false, out);
                last = egui::pos2(p.x, p.y);
                cur.push(last);
            }
            Seg::LineTo(p) => {
                last = egui::pos2(p.x, p.y);
                cur.push(last);
            }
            Seg::QuadTo(c, p) => {
                let (c, p) = (egui::pos2(c.x, c.y), egui::pos2(p.x, p.y));
                for i in 1..=6 {
                    let t = i as f32 / 6.0;
                    let u = 1.0 - t;
                    cur.push(
                        (last.to_vec2() * (u * u)
                            + c.to_vec2() * (2.0 * u * t)
                            + p.to_vec2() * (t * t))
                            .to_pos2(),
                    );
                }
                last = p;
            }
            Seg::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = (
                    egui::pos2(c1.x, c1.y),
                    egui::pos2(c2.x, c2.y),
                    egui::pos2(p.x, p.y),
                );
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    let u = 1.0 - t;
                    cur.push(
                        (last.to_vec2() * (u * u * u)
                            + c1.to_vec2() * (3.0 * u * u * t)
                            + c2.to_vec2() * (3.0 * u * t * t)
                            + p.to_vec2() * (t * t * t))
                            .to_pos2(),
                    );
                }
                last = p;
            }
            Seg::Close => end(&mut cur, true, out),
        }
    }
    end(&mut cur, false, out);
}

/// Stroke `icon` into `rect`, kept square and centred, in `color`.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    let side = rect.width().min(rect.height());
    let scale = side / 24.0;
    let origin = rect.center() - egui::vec2(side, side) * 0.5;
    // Lucide's stroke is 2 of its 24 units; thinner than a pixel and a quarter
    // it greys out on a dark ground.
    let stroke = egui::Stroke::new((2.0 * scale).max(1.25), color);
    for (points, closed) in strokes(icon) {
        let points = points
            .iter()
            .map(|p| origin + p.to_vec2() * scale)
            .collect();
        painter.add(if *closed {
            egui::Shape::closed_line(points, stroke)
        } else {
            egui::Shape::line(points, stroke)
        });
    }
}

/// An icon at text height, in `color`. Decoration only: not announced, so the
/// words beside it have to say what it means.
pub fn icon_colored(ui: &mut egui::Ui, icon: Icon, color: egui::Color32) -> egui::Response {
    let side = ui.text_style_height(&egui::TextStyle::Body);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect.shrink(1.0), icon, color);
    }
    resp
}

/// [`icon_colored`] in the current text colour.
pub fn icon(ui: &mut egui::Ui, icon: Icon) -> egui::Response {
    let color = ui.visuals().text_color();
    icon_colored(ui, icon, color)
}

/// A small square button showing `icon`. `label` is both its tooltip and the
/// name a screen reader announces.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    button(ui, icon, label, None)
}

/// [`icon_button`] that shows, and announces, whether something is on.
pub fn icon_toggle(ui: &mut egui::Ui, icon: Icon, label: &str, on: bool) -> egui::Response {
    button(ui, icon, label, Some(on))
}

fn button(ui: &mut egui::Ui, icon: Icon, label: &str, on: Option<bool>) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
    });
    if ui.is_rect_visible(rect) {
        let visuals = match on {
            Some(on) => ui.style().interact_selectable(&resp, on),
            None => *ui.style().interact(&resp),
        };
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            visuals.weak_bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        paint(
            ui.painter(),
            rect.shrink(side * 0.22),
            icon,
            visuals.text_color(),
        );
    }
    resp.on_hover_text(label)
}

/// A button with `icon` before its words, at least `min_size`. The words are
/// its accessible name, so the icon needs none.
pub fn icon_text_button(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    min_size: egui::Vec2,
) -> egui::Response {
    let pad = ui.spacing().button_padding;
    let glyph = ui.text_style_height(&egui::TextStyle::Button);
    let gap = ui.spacing().icon_spacing;
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let size = egui::vec2(
        pad.x * 2.0 + glyph + gap + galley.size().x,
        (pad.y * 2.0 + galley.size().y).max(ui.spacing().interact_size.y),
    )
    .max(min_size);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&resp);
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            visuals.weak_bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        // Icon and words centred together, as egui centres a button's text.
        let content = glyph + gap + galley.size().x;
        let left = rect.center().x - content / 2.0;
        let glyph_rect = egui::Rect::from_center_size(
            egui::pos2(left + glyph / 2.0, rect.center().y),
            egui::vec2(glyph, glyph),
        );
        paint(
            ui.painter(),
            glyph_rect.shrink(glyph * 0.1),
            icon,
            visuals.text_color(),
        );
        ui.painter().galley(
            egui::pos2(left + glyph + gap, rect.center().y - galley.size().y / 2.0),
            galley,
            visuals.text_color(),
        );
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A missing or unparseable SVG, or `ALL` out of step with the enum, would
    /// draw nothing or the wrong glyph.
    #[test]
    fn every_icon_parses_to_strokes_in_its_own_slot() {
        for (i, icon) in Icon::ALL.iter().enumerate() {
            assert_eq!(*icon as usize, i, "{icon:?} is out of order in ALL");
            let s = strokes(*icon);
            assert!(!s.is_empty(), "{icon:?} parsed to nothing");
            for (points, _) in s {
                for p in points {
                    assert!(
                        (-0.5..=24.5).contains(&p.x) && (-0.5..=24.5).contains(&p.y),
                        "{icon:?} has a point off Lucide's 24 grid: {p:?}"
                    );
                }
            }
        }
    }
}
