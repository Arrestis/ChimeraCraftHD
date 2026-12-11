//! The look: brushed grey panels, black drop-downs with gold text, pale blue fields.
use crate::settings::db_text;
use crate::timecode::{self as tc, FrameRate};
use eframe::egui::*;

/// The colours. The main window passes its own, so the tab follows its light and dark looks.
#[derive(Clone, Copy)]
pub struct Skin {
    pub bg: Color32, pub panel: Color32, pub inner: Color32, pub ink: Color32, pub note: Color32, pub line: Color32,
    pub field: Color32, pub readout: Color32, pub well: Color32, pub button: Color32, pub button_ink: Color32, pub on: Color32,
    pub gold: Color32, pub info: Color32, pub good: Color32, pub bad: Color32, pub bad_fill: Color32,
}
impl Default for Skin {
    fn default() -> Self {
        let c = Color32::from_rgb;
        Skin { bg: c(0xD6, 0xD7, 0xD6), panel: c(0xBD, 0xBE, 0xBD), inner: c(0xAC, 0xAD, 0xAE), ink: c(0x1E, 0x20, 0x24), note: c(0x50, 0x50, 0x50), line: c(0x78, 0x78, 0x78),
            field: c(0xD3, 0xE6, 0xF8), readout: c(0xAC, 0xCB, 0xE8), well: Color32::BLACK, button: c(0x3C, 0x3F, 0x44), button_ink: Color32::WHITE, on: c(0x1F, 0x6F, 0xC4),
            gold: c(0xFF, 0xBE, 0x2E), info: c(0x1F, 0x6F, 0xC4), good: c(0x0B, 0x6B, 0x22), bad: c(0xC8, 0x1E, 0x1E), bad_fill: c(0xFF, 0xB8, 0xB8) }
    }
}
thread_local! { static SKIN: std::cell::Cell<Skin> = std::cell::Cell::new(Skin::default()); }
pub fn set_skin(s: Skin) { SKIN.with(|x| x.set(s)); }
fn skin() -> Skin { SKIN.with(|x| x.get()) }
pub fn bg() -> Color32 { skin().bg }
pub fn panel_fill() -> Color32 { skin().panel }
pub fn inner_fill() -> Color32 { skin().inner }
pub fn inner_ink() -> Color32 { skin().ink }
pub fn ink() -> Color32 { skin().ink }
pub fn note_ink() -> Color32 { skin().note }
pub fn line() -> Color32 { skin().line }
pub fn field_fill() -> Color32 { skin().field }
pub fn readout_fill() -> Color32 { skin().readout }
pub fn well() -> Color32 { skin().well }
pub fn dark() -> Color32 { skin().button }
pub fn button_ink() -> Color32 { skin().button_ink }
pub fn blue() -> Color32 { skin().on }
pub fn gold() -> Color32 { skin().gold }
pub fn info() -> Color32 { skin().info }
pub fn good() -> Color32 { skin().good }
pub fn red() -> Color32 { skin().bad }
pub fn bad_fill() -> Color32 { skin().bad_fill }
/// Level meters, read-outs and height speakers: always on a dark background.
pub fn green() -> Color32 { Color32::from_rgb(0x35, 0xF0, 0x55) }

/// Switches to this suite's spacing and text sizes. Returns the style to put back afterwards.
pub fn enter(ctx: &Context) -> std::sync::Arc<Style> {
    let old = ctx.style();
    let mut s = (*old).clone();
    s.spacing.item_spacing = vec2(6.0, 5.0);
    s.spacing.button_padding = vec2(8.0, 3.0);
    s.visuals.extreme_bg_color = field_fill();
    for (k, size) in [(TextStyle::Body, 13.0), (TextStyle::Button, 13.0), (TextStyle::Small, 11.0), (TextStyle::Monospace, 13.0), (TextStyle::Heading, 18.0)] {
        if let Some(f) = s.text_styles.get_mut(&k) { f.size = size; }
    }
    ctx.set_style(s);
    old
}
/// Text cut to a width, with an ellipsis.
pub fn fitted(ui: &Ui, text: &str, width: f32) -> String {
    let font = TextStyle::Button.resolve(ui.style());
    let wide = |t: &str| ui.fonts(|f| f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x);
    if wide(text) <= width { return text.to_string(); }
    let c: Vec<char> = text.chars().collect();
    let (mut a, mut b) = (0, c.len());
    while a < b { let m = (a + b + 1) / 2; if wide(&format!("{}…", c[..m].iter().collect::<String>())) <= width { a = m } else { b = m - 1 } }
    format!("{}…", c[..a].iter().collect::<String>())
}
pub fn panel<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, title, panel_fill(), add)
}
pub fn inner<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, title, inner_fill(), add)
}
fn boxed<R>(ui: &mut Ui, title: &str, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !title.is_empty() && fill == panel_fill() { ui.label(RichText::new(title).strong().color(ink())); }
    Frame::none().fill(fill).stroke(Stroke::new(1.0_f32, line())).rounding(6.0).inner_margin(9.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !title.is_empty() && fill == inner_fill() { ui.label(RichText::new(title).strong().color(inner_ink())); }
        add(ui)
    }).inner
}
fn raw_button(ui: &mut Ui, text: &str, fill: Color32, enabled: bool, size: Vec2) -> Response {
    ui.add_enabled(enabled, Button::new(RichText::new(text).color(button_ink()).size(12.0).strong()).fill(fill)
        .stroke(Stroke::new(1.0_f32, line())).min_size(size))
}
pub fn button(ui: &mut Ui, text: &str, enabled: bool) -> bool { raw_button(ui, text, dark(), enabled, vec2(0.0, 22.0)).clicked() }
pub fn wide_button(ui: &mut Ui, text: &str, enabled: bool, width: f32) -> bool { raw_button(ui, text, dark(), enabled, vec2(width, 26.0)).clicked() }
/// Blue when on.
pub fn toggle(ui: &mut Ui, text: &str, on: &mut bool, enabled: bool) -> bool {
    let r = raw_button(ui, text, if *on { blue() } else { dark() }, enabled, vec2(0.0, 22.0)).clicked();
    if r { *on = !*on; }
    r
}
pub fn tab(ui: &mut Ui, text: &str, on: bool, enabled: bool) -> bool {
    raw_button(ui, text, if on { blue() } else { dark() }, enabled, vec2(96.0, 26.0)).clicked()
}
pub fn caption(ui: &mut Ui, text: &str) { ui.label(RichText::new(text).size(12.0).strong().color(ink())); }
/// Black drop-down with gold text.
pub fn combo<R>(ui: &mut Ui, id: &str, text: &str, width: f32, enabled: bool, list: impl FnOnce(&mut Ui) -> R) {
    ui.add_enabled_ui(enabled, |ui| {
        let w = &mut ui.visuals_mut().widgets;
        for s in [&mut w.inactive, &mut w.hovered, &mut w.open, &mut w.active, &mut w.noninteractive] {
            s.weak_bg_fill = well();
            s.bg_fill = well();
            s.fg_stroke.color = gold();
        }
        ComboBox::from_id_source(id).width(width).height(340.0).selected_text(RichText::new(text).color(gold())).show_ui(ui, |ui| {
            let w = &mut ui.visuals_mut().widgets;
            for s in [&mut w.inactive, &mut w.noninteractive] { s.fg_stroke.color = ink(); s.weak_bg_fill = Color32::TRANSPARENT; s.bg_stroke = Stroke::NONE; }
            ui.visuals_mut().widgets.hovered.fg_stroke.color = ink();
            ui.visuals_mut().widgets.hovered.weak_bg_fill = readout_fill();
            list(ui)
        });
    });
}
pub fn field(ui: &mut Ui, text: &mut String, width: f32, enabled: bool, bad: bool) -> Response {
    ui.scope(|ui| {
        ui.set_min_width(width);
        if bad { ui.visuals_mut().extreme_bg_color = bad_fill(); }
        ui.add_enabled(enabled, TextEdit::singleline(text).desired_width(width - 8.0).text_color(if bad { red() } else { ink() }))
    }).inner
}
/// A timecode box: tidies what was typed into HH:MM:SS:FF when the person leaves it.
pub fn tc_field(ui: &mut Ui, text: &mut String, rate: FrameRate, enabled: bool, bad: bool) -> bool {
    let wrong = bad || (enabled && tc::parse(text, rate).is_err());
    let r = field(ui, text, 92.0, enabled, wrong);
    if r.lost_focus() { *text = tc::mask(text, rate); return true; }
    false
}
pub fn readout(ui: &mut Ui, text: &str, width: f32) {
    Frame::none().fill(readout_fill()).stroke(Stroke::new(1.0_f32, line())).rounding(3.0).inner_margin(Margin::symmetric(4.0, 2.0)).show(ui, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.add(Label::new(RichText::new(if text.is_empty() { " " } else { text }).size(12.0).color(ink())).truncate(true));
    });
}
/// Vertical fader with a number box, and a phase button when `flip` is given.
pub fn fader(ui: &mut Ui, v: &mut f32, lo: f32, label: &str, height: f32, enabled: bool, flip: Option<&mut bool>) {
    ui.allocate_ui(vec2(48.0, height + 74.0), |ui| ui.vertical_centered(|ui| {
        ui.label(RichText::new(label).size(11.0).strong().color(ink()));
        let (r, resp) = ui.allocate_exact_size(vec2(26.0, height), if enabled { Sense::click_and_drag() } else { Sense::hover() });
        let y = |v: f32| remap_clamp(v, lo..=0.0, r.bottom() - 7.0..=r.top() + 7.0);
        if let (true, Some(p)) = (resp.dragged() || resp.clicked(), resp.interact_pointer_pos()) {
            *v = (remap_clamp(p.y, r.top() + 7.0..=r.bottom() - 7.0, 0.0..=lo) * 10.0).round() / 10.0;
        }
        let p = ui.painter();
        p.rect_filled(Rect::from_center_size(r.center(), vec2(5.0, height)), 2.0, Color32::from_gray(if enabled { 0x18 } else { 0x70 }));
        let k = Rect::from_center_size(pos2(r.center().x, y(*v)), vec2(22.0, 11.0));
        p.rect_filled(k, 2.0, Color32::from_gray(if enabled { 0xE6 } else { 0xAA }));
        p.rect_stroke(k, 2.0, Stroke::new(1.0_f32, Color32::from_gray(0x50)));
        p.hline(k.x_range(), k.center().y, Stroke::new(1.0_f32, Color32::from_gray(0x50)));
        ui.add_enabled(enabled, DragValue::new(v).clamp_range(lo..=0.0).speed(0.1).custom_formatter(|v, _| db_text(v as f32))
            .custom_parser(|t| if t.to_uppercase().contains("INF") { Some(-61.0) } else { t.parse::<f64>().ok().map(|x| if x > 0.0 { -x } else { x }) }));
        if let Some(f) = flip {
            let b = ui.add_enabled(enabled, Button::new(RichText::new("Ø").color(button_ink())).fill(if *f { blue() } else { dark() }).rounding(10.0).min_size(vec2(22.0, 20.0)));
            if b.on_hover_text("Invert phase 180°").clicked() { *f = !*f; }
        }
    }));
}

/// Where each speaker stands: (x, y) from -1 to 1, front at the top.
fn speaker_spot(c: &str) -> (f32, f32) {
    match c {
        "L" | "Lt" => (-0.5, -0.66), "R" | "Rt" => (0.5, -0.66), "C" => (0.0, -0.80), "LFE" => (0.80, -0.82),
        "Lh" => (-0.5, -0.98), "Rh" => (0.5, -0.98), "Lw" => (-0.85, -0.42), "Rw" => (0.85, -0.42), "Ch" => (0.0, -1.06),
        "Ls" => (-0.82, 0.42), "Rs" => (0.82, 0.42), "Lss" => (-0.9, 0.02), "Rss" => (0.9, 0.02),
        "Lsr" => (-0.5, 0.84), "Rsr" => (0.5, 0.84), "Cs" | "S" => (0.0, 0.88), "Lhs" => (-0.55, 0.12), "Rhs" => (0.55, 0.12), "Oh" => (0.0, -0.38),
        _ => (0.0, 0.0),
    }
}
/// The speaker picture. `lit` gives each channel's level, when something is playing.
pub fn speakers(ui: &mut Ui, size: Vec2, channels: &[&str], matrix: bool, lit: &dyn Fn(&str) -> Option<f32>) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 10.0, well());
    p.rect_stroke(r, 10.0, Stroke::new(2.0_f32, line()));
    let c = r.center() + vec2(0.0, 5.0);
    // The listener, facing the front.
    let s = Stroke::new(2.0_f32, Color32::from_gray(0xC0));
    p.line_segment([c + vec2(0.0, 14.0), c + vec2(0.0, -12.0)], s);
    p.line_segment([c + vec2(-7.0, -4.0), c + vec2(0.0, -13.0)], s);
    p.line_segment([c + vec2(7.0, -4.0), c + vec2(0.0, -13.0)], s);
    let one = |name: &str, label: &str, ghost: bool| {
        let (x, y) = speaker_spot(name);
        let at = c + vec2(x * (r.width() / 2.0 - 20.0), y * (r.height() / 2.0 - 25.0));
        let mut col = if crate::formats::is_height(name) { green() } else { gold() };
        if ghost { col = col.gamma_multiply(0.5); }
        if let Some(l) = lit(name) { col = col.gamma_multiply(0.45 + 0.55 * l.sqrt()); }
        if name == "LFE" { p.rect_filled(Rect::from_center_size(at, vec2(13.0, 13.0)), 1.0, col); p.circle_filled(at, 4.0, well()); }
        else {
            // A cone pointing at the listener.
            let d = (c - at).normalized();
            let n = vec2(-d.y, d.x);
            p.add(Shape::convex_polygon(vec![at - d * 6.0 + n * 3.0, at - d * 6.0 - n * 3.0, at + d * 6.0 - n * 8.0, at + d * 6.0 + n * 8.0],
                if ghost { Color32::TRANSPARENT } else { col }, Stroke::new(1.0_f32, col)));
        }
        let below = if y < -0.7 { vec2(0.0, 15.0) } else { vec2(0.0, if y > 0.6 { -16.0 } else { 15.0 }) };
        let below = if name == "C" || name == "Ch" { vec2(if name == "Ch" { 16.0 } else { 14.0 }, 4.0) } else { below };
        p.text(at + below, Align2::CENTER_CENTER, label, FontId::proportional(10.5), col);
    };
    for n in channels { if !(matrix && *n == "Cs") { one(n, n, false); } }
    if matrix { one("Cs", "(Cs)", true); }
}
/// Short text centered in what's left of the space.
pub fn note(ui: &mut Ui, text: &str) { ui.label(RichText::new(text).size(12.0).italics().color(note_ink())); }
