//! The dockable workspace: every panel can be dragged by its tab (or the
//! strip beside it) into any column, row, split or tab group, resized with
//! the dividers, collapsed, closed and reopened.
//!
//! The arrangement is a tree. A `Tabs` node is one frame holding one or more
//! panels; a `Split` divides its space between two nodes, side by side
//! (`Row`) or stacked (`Column`). Layout always hands out non-overlapping
//! rectangles that fill the workspace, and no frame is ever made smaller
//! than its panels' minimum, so a header or toolbar can't end up under a
//! neighbour. When the window is too small for every minimum the workspace
//! scrolls instead (see `Dock::min_size`).
//!
//! To add a panel: add it to `Panel` (and `Panel::ALL`), give it a minimum
//! size, and place it in `full_default()`.

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Panel {
    Queue,
    Encoding,
    Presets,
    Watch,
    PathMap,
}

impl Panel {
    pub const ALL: [Panel; 5] = [
        Panel::Queue,
        Panel::Encoding,
        Panel::Presets,
        Panel::Watch,
        Panel::PathMap,
    ];

    /// The smallest frame this panel stays usable in: its header, toolbar,
    /// table heading and a row or two.
    pub fn min_size(self) -> Vec2 {
        match self {
            Panel::Queue => Vec2::new(216.0, 94.0),
            Panel::Encoding => Vec2::new(200.0, 76.0),
            Panel::Presets => Vec2::new(216.0, 94.0),
            Panel::Watch => Vec2::new(200.0, 94.0),
            Panel::PathMap => Vec2::new(216.0, 92.0),
        }
    }
}

/// Space between neighbouring frames.
pub const GAP: f32 = 2.0;
/// Height of a frame's tab strip.
pub const HEADER: f32 = 22.0;
/// A tab is never squeezed narrower than this.
const TAB_MIN: f32 = 54.0;
/// Room kept for the panel menu at the right of the strip.
const MENU_W: f32 = 26.0;
/// Share of the workspace a panel takes when dropped on its outer edge.
const EDGE_SHARE: f32 = 0.3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Axis {
    /// Side by side.
    Row,
    /// Stacked.
    Column,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::Row,
            Side::Top | Side::Bottom => Axis::Column,
        }
    }
    /// The panel on this side comes first (left or top).
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Node {
    Tabs {
        tabs: Vec<Panel>,
        active: usize,
        #[serde(default)]
        collapsed: bool,
    },
    Split {
        axis: Axis,
        /// The first child's share of the space.
        frac: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

fn tab(panel: Panel) -> Node {
    Node::Tabs { tabs: vec![panel], active: 0, collapsed: false }
}

fn split(axis: Axis, frac: f32, first: Node, second: Node) -> Node {
    Node::Split { axis, frac, first: Box::new(first), second: Box::new(second) }
}

/// `old` with `new` placed on one side of it, taking `share` of the space.
fn beside(old: Node, new: Node, side: Side, share: f32) -> Node {
    if side.first() {
        split(side.axis(), share, new, old)
    } else {
        split(side.axis(), 1.0 - share, old, new)
    }
}

/// Where a panel is put when it is (re)opened: next to these panels.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Home {
    neighbours: Vec<Panel>,
    /// None = as a tab with them.
    side: Option<Side>,
    share: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    /// Along an outer edge of the whole workspace.
    Edge(Side),
    /// Splitting the frame that holds this panel.
    Beside(Panel, Side),
    /// As a tab in the frame that holds this panel.
    Tab(Panel, usize),
}

impl Node {
    fn collect(&self, out: &mut Vec<Panel>) {
        match self {
            Node::Tabs { tabs, .. } => out.extend(tabs),
            Node::Split { first, second, .. } => {
                first.collect(out);
                second.collect(out);
            }
        }
    }

    pub fn panels(&self) -> Vec<Panel> {
        let mut v = Vec::new();
        self.collect(&mut v);
        v
    }

    fn contains(&self, panel: Panel) -> bool {
        match self {
            Node::Tabs { tabs, .. } => tabs.contains(&panel),
            Node::Split { first, second, .. } => first.contains(panel) || second.contains(panel),
        }
    }

    fn is_collapsed(&self) -> bool {
        matches!(self, Node::Tabs { collapsed: true, .. })
    }

    /// Which children of a split are folded down to their header. Only in
    /// stacks, and never both: something has to fill the space.
    fn folded(axis: Axis, first: &Node, second: &Node) -> (bool, bool) {
        if axis == Axis::Row {
            return (false, false);
        }
        let f = first.is_collapsed();
        (f, second.is_collapsed() && !f)
    }

    pub fn min_size(&self) -> Vec2 {
        match self {
            Node::Tabs { tabs, .. } => {
                let mut m = Vec2::new(tabs.len() as f32 * TAB_MIN + MENU_W, HEADER);
                for t in tabs {
                    m = m.max(t.min_size());
                }
                m
            }
            Node::Split { axis, first, second, .. } => {
                let (mut a, mut b) = (first.min_size(), second.min_size());
                let (fa, fb) = Self::folded(*axis, first, second);
                if fa {
                    a.y = HEADER;
                }
                if fb {
                    b.y = HEADER;
                }
                match axis {
                    Axis::Row => Vec2::new(a.x + GAP + b.x, a.y.max(b.y)),
                    Axis::Column => Vec2::new(a.x.max(b.x), a.y + GAP + b.y),
                }
            }
        }
    }

    fn layout(&self, rect: Rect, path: &mut Vec<bool>, folded: bool, out: &mut Layout) {
        match self {
            Node::Tabs { tabs, active, .. } => out.leaves.push(Leaf {
                rect,
                tabs: tabs.clone(),
                active: (*active).min(tabs.len().saturating_sub(1)),
                folded,
            }),
            Node::Split { axis, frac, first, second } => {
                let along = |v: Vec2| if *axis == Axis::Row { v.x } else { v.y };
                let total = along(rect.size());
                let space = (total - GAP).max(0.0);
                let (min_a, min_b) = (along(first.min_size()), along(second.min_size()));
                let (fa, fb) = Self::folded(*axis, first, second);
                let a = if fa {
                    HEADER.min(space)
                } else if fb {
                    (space - HEADER).max(0.0)
                } else if min_a + min_b <= space {
                    (total * frac).round().clamp(min_a, space - min_b)
                } else {
                    // Only if asked to lay out in less than min_size().
                    space * min_a / (min_a + min_b)
                };
                let (ra, bar, rb) = match axis {
                    Axis::Row => {
                        let x = rect.min.x + a;
                        (
                            Rect::from_min_max(rect.min, Pos2::new(x, rect.max.y)),
                            Rect::from_min_max(Pos2::new(x, rect.min.y), Pos2::new(x + GAP, rect.max.y)),
                            Rect::from_min_max(Pos2::new(x + GAP, rect.min.y), rect.max),
                        )
                    }
                    Axis::Column => {
                        let y = rect.min.y + a;
                        (
                            Rect::from_min_max(rect.min, Pos2::new(rect.max.x, y)),
                            Rect::from_min_max(Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y + GAP)),
                            Rect::from_min_max(Pos2::new(rect.min.x, y + GAP), rect.max),
                        )
                    }
                };
                out.dividers.push(Divider {
                    path: path.clone(),
                    axis: *axis,
                    bar,
                    span: rect,
                    range: (min_a, (space - min_b).max(min_a)),
                    fixed: fa || fb,
                });
                path.push(false);
                first.layout(ra, path, fa, out);
                path.pop();
                path.push(true);
                second.layout(rb, path, fb, out);
                path.pop();
            }
        }
    }

    /// This node without `gone`; None when nothing is left.
    fn without(self, gone: &[Panel]) -> Option<Node> {
        match self {
            Node::Tabs { tabs, active, collapsed } => {
                let current = tabs.get(active).copied();
                let tabs: Vec<Panel> = tabs.into_iter().filter(|t| !gone.contains(t)).collect();
                if tabs.is_empty() {
                    return None;
                }
                let active = current
                    .and_then(|c| tabs.iter().position(|t| *t == c))
                    .unwrap_or_else(|| active.min(tabs.len() - 1));
                Some(Node::Tabs { tabs, active, collapsed })
            }
            Node::Split { axis, frac, first, second } => {
                match (first.without(gone), second.without(gone)) {
                    (Some(a), Some(b)) => Some(split(axis, frac, a, b)),
                    (a, b) => a.or(b),
                }
            }
        }
    }

    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((second_child, rest)), Node::Split { first, second, .. }) => {
                if *second_child { second.at_mut(rest) } else { first.at_mut(rest) }
            }
            _ => None,
        }
    }

    /// The smallest part of the tree holding all of `panels`.
    fn smallest_with(&mut self, panels: &[Panel]) -> Option<&mut Node> {
        if !panels.iter().all(|p| self.contains(*p)) {
            return None;
        }
        let side = match self {
            Node::Split { first, second, .. } => {
                if panels.iter().all(|p| first.contains(*p)) {
                    Some(false)
                } else if panels.iter().all(|p| second.contains(*p)) {
                    Some(true)
                } else {
                    None
                }
            }
            Node::Tabs { .. } => None,
        };
        match (side, self) {
            (Some(false), Node::Split { first, .. }) => first.smallest_with(panels),
            (Some(true), Node::Split { second, .. }) => second.smallest_with(panels),
            (_, node) => Some(node),
        }
    }

    fn frame_of(&mut self, panel: Panel) -> Option<&mut Node> {
        self.smallest_with(&[panel])
    }

    /// Where `panel` sits relative to everything else, nearest first.
    fn homes_of(&self, panel: Panel, out: &mut Vec<Home>) {
        match self {
            Node::Tabs { tabs, .. } => {
                let others: Vec<Panel> = tabs.iter().copied().filter(|t| *t != panel).collect();
                if !others.is_empty() {
                    out.push(Home { neighbours: others, side: None, share: 0.5 });
                }
            }
            Node::Split { axis, frac, first, second } => {
                let (mine, other, side, share) = match (first.contains(panel), axis) {
                    (true, Axis::Row) => (first, second, Side::Left, *frac),
                    (true, Axis::Column) => (first, second, Side::Top, *frac),
                    (false, Axis::Row) => (second, first, Side::Right, 1.0 - *frac),
                    (false, Axis::Column) => (second, first, Side::Bottom, 1.0 - *frac),
                };
                mine.homes_of(panel, out);
                out.push(Home { neighbours: other.panels(), side: Some(side), share });
            }
        }
    }

    /// Repair anything a damaged or hand-edited file could contain.
    fn tidy(self, seen: &mut Vec<Panel>, depth: usize) -> Option<Node> {
        if depth > 16 {
            return None;
        }
        match self {
            Node::Tabs { tabs, active, collapsed } => {
                let mut keep = Vec::new();
                for t in tabs {
                    if !seen.contains(&t) {
                        seen.push(t);
                        keep.push(t);
                    }
                }
                let active = active.min(keep.len().saturating_sub(1));
                (!keep.is_empty()).then_some(Node::Tabs { tabs: keep, active, collapsed })
            }
            Node::Split { axis, frac, first, second } => {
                let frac = if frac.is_finite() { frac.clamp(0.02, 0.98) } else { 0.5 };
                match (first.tidy(seen, depth + 1), second.tidy(seen, depth + 1)) {
                    (Some(a), Some(b)) => Some(split(axis, frac, a, b)),
                    (a, b) => a.or(b),
                }
            }
        }
    }
}

/// One frame on screen.
#[derive(Clone, Debug)]
pub struct Leaf {
    pub rect: Rect,
    pub tabs: Vec<Panel>,
    pub active: usize,
    pub folded: bool,
}

/// One draggable divider.
#[derive(Clone, Debug)]
pub struct Divider {
    path: Vec<bool>,
    axis: Axis,
    pub bar: Rect,
    span: Rect,
    /// Smallest and largest size allowed for the first child.
    range: (f32, f32),
    fixed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub leaves: Vec<Leaf>,
    pub dividers: Vec<Divider>,
}

/// Colours, taken from the program's palette.
#[derive(Clone, Copy)]
pub struct Style {
    pub panel: Color32,
    pub border: Color32,
    pub focus: Color32,
    pub strip: Color32,
    pub tab: Color32,
    pub tab_back: Color32,
    pub text: Color32,
    pub muted: Color32,
}

#[derive(Clone, Debug)]
enum Command {
    Focus(Panel),
    Activate(Panel),
    Close(Panel),
    Fold(Panel),
    Dock(Vec<Panel>, Target),
    Reset,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Closed {
    panel: Panel,
    homes: Vec<Home>,
}

/// The whole arrangement. Saved as JSON between visits.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dock {
    version: u32,
    root: Option<Node>,
    #[serde(default)]
    closed: Vec<Closed>,
    /// The panel with the highlighted frame.
    #[serde(skip)]
    pub focus: Option<Panel>,
    /// Changed since it was last saved.
    #[serde(skip)]
    changed: bool,
    /// Panels being dragged.
    #[serde(skip)]
    dragging: Option<Vec<Panel>>,
    /// The divider being dragged, and where on it it was grabbed.
    #[serde(skip)]
    grabbed: Option<(Vec<bool>, f32)>,
}

/// The standard arrangement with every panel in it.
fn full_default() -> Node {
    split(
        Axis::Row,
        0.635,
        split(Axis::Column, 0.585, tab(Panel::Queue), tab(Panel::Encoding)),
        split(
            Axis::Column,
            0.812,
            tab(Panel::Presets),
            split(Axis::Column, 0.5, tab(Panel::Watch), tab(Panel::PathMap)),
        ),
    )
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            version: 1,
            // Path Mapping starts closed.
            root: full_default().without(&[Panel::PathMap]),
            closed: Vec::new(),
            focus: Some(Panel::Queue),
            changed: false,
            dragging: None,
            grabbed: None,
        }
    }
}

impl Dock {
    /// Read a saved arrangement; None when it can't be used.
    pub fn from_json(text: &str) -> Option<Self> {
        let mut d: Dock = serde_json::from_str(text).ok()?;
        if d.version != 1 {
            return None;
        }
        d.root = d.root.and_then(|r| r.tidy(&mut Vec::new(), 0));
        d.focus = d.root.as_ref().and_then(|r| r.panels().first().copied());
        Some(d)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// True once after each change, and not in the middle of a drag.
    pub fn take_changed(&mut self) -> bool {
        self.grabbed.is_none() && std::mem::take(&mut self.changed)
    }

    pub fn reset(&mut self) {
        *self = Self { changed: true, ..Self::default() };
    }

    pub fn min_size(&self) -> Vec2 {
        self.root.as_ref().map(|r| r.min_size()).unwrap_or(Vec2::ZERO)
    }

    pub fn layout(&self, rect: Rect) -> Layout {
        let mut out = Layout::default();
        if let Some(r) = &self.root {
            r.layout(rect, &mut Vec::new(), false, &mut out);
        }
        out
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        self.root.as_ref().is_some_and(|r| r.contains(panel))
    }

    /// Open, and the front tab of its frame.
    pub fn is_showing(&self, panel: Panel) -> bool {
        self.layout(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4000.0)))
            .leaves
            .iter()
            .any(|l| !l.folded && l.tabs.get(l.active) == Some(&panel))
    }

    pub fn set_open(&mut self, panel: Panel, open: bool) {
        if open {
            self.open(panel);
        } else {
            self.close(panel);
        }
    }

    pub fn close(&mut self, panel: Panel) {
        let Some(root) = self.root.take() else { return };
        if root.contains(panel) {
            let mut homes = Vec::new();
            root.homes_of(panel, &mut homes);
            self.closed.retain(|c| c.panel != panel);
            self.closed.push(Closed { panel, homes });
            self.root = root.without(&[panel]);
            if self.focus == Some(panel) {
                self.focus = self.root.as_ref().and_then(|r| r.panels().first().copied());
            }
            self.changed = true;
        } else {
            self.root = Some(root);
        }
    }

    /// Show a panel: bring its tab forward, or put it back where it was
    /// (or, failing that, where the standard arrangement has it).
    pub fn open(&mut self, panel: Panel) {
        self.focus = Some(panel);
        self.changed = true;
        if self.is_open(panel) {
            self.activate(panel);
            return;
        }
        let mut homes = self
            .closed
            .iter()
            .find(|c| c.panel == panel)
            .map(|c| c.homes.clone())
            .unwrap_or_default();
        self.closed.retain(|c| c.panel != panel);
        full_default().homes_of(panel, &mut homes);
        let Some(root) = &mut self.root else {
            self.root = Some(tab(panel));
            return;
        };
        for home in homes {
            let near: Vec<Panel> = home.neighbours.iter().copied().filter(|p| root.contains(*p)).collect();
            if near.is_empty() {
                continue;
            }
            match home.side {
                None => {
                    if let Some(Node::Tabs { tabs, active, collapsed }) = root.frame_of(near[0]) {
                        tabs.push(panel);
                        *active = tabs.len() - 1;
                        *collapsed = false;
                    }
                }
                Some(side) => {
                    if let Some(node) = root.smallest_with(&near) {
                        let old = std::mem::replace(node, tab(panel));
                        *node = beside(old, tab(panel), side, home.share.clamp(0.1, 0.9));
                    }
                }
            }
            return;
        }
        if let Some(old) = self.root.take() {
            self.root = Some(beside(old, tab(panel), Side::Right, EDGE_SHARE));
        }
    }

    fn activate(&mut self, panel: Panel) {
        if let Some(Node::Tabs { tabs, active, collapsed }) = self.root.as_mut().and_then(|r| r.frame_of(panel)) {
            if let Some(i) = tabs.iter().position(|t| *t == panel) {
                *active = i;
                *collapsed = false;
                self.changed = true;
            }
        }
    }

    fn fold(&mut self, panel: Panel) {
        if let Some(Node::Tabs { collapsed, .. }) = self.root.as_mut().and_then(|r| r.frame_of(panel)) {
            *collapsed = !*collapsed;
            self.changed = true;
        }
    }

    /// Move panels somewhere else in the workspace.
    pub fn dock(&mut self, moving: Vec<Panel>, target: Target) {
        // Dropping a frame on itself changes nothing.
        if let Target::Beside(p, _) | Target::Tab(p, _) = target {
            if moving.contains(&p) || !self.is_open(p) {
                return;
            }
        }
        let Some(lead) = moving.first().copied() else { return };
        let before = self.root.clone();
        let frame = Node::Tabs { tabs: moving.clone(), active: 0, collapsed: false };
        let rest = self.root.take().and_then(|r| r.without(&moving));
        self.root = Some(match (rest, target) {
            (None, _) => frame,
            (Some(rest), Target::Edge(side)) => beside(rest, frame, side, EDGE_SHARE),
            (Some(mut rest), Target::Beside(panel, side)) => {
                if let Some(node) = rest.frame_of(panel) {
                    let old = std::mem::replace(node, tab(panel));
                    *node = beside(old, frame, side, 0.5);
                }
                rest
            }
            (Some(mut rest), Target::Tab(panel, index)) => {
                if let Some(Node::Tabs { tabs, active, collapsed }) = rest.frame_of(panel) {
                    let at = index.min(tabs.len());
                    for (i, p) in moving.iter().enumerate() {
                        tabs.insert(at + i, *p);
                    }
                    *active = at;
                    *collapsed = false;
                }
                rest
            }
        });
        // A moved panel is open, wherever it came from.
        self.closed.retain(|c| !moving.contains(&c.panel));
        self.focus = Some(lead);
        self.changed |= self.root != before;
    }

    fn run(&mut self, command: Command) {
        match command {
            Command::Focus(p) => self.focus = Some(p),
            Command::Activate(p) => {
                self.focus = Some(p);
                self.activate(p);
            }
            Command::Close(p) => self.close(p),
            Command::Fold(p) => self.fold(p),
            Command::Dock(panels, target) => self.dock(panels, target),
            Command::Reset => self.reset(),
        }
    }

    // ---------- drawing ----------

    /// Where each tab of a frame goes: never past the panel menu, squeezed
    /// (with the name shortened) when there are many.
    fn tab_rects(ui: &Ui, leaf: &Leaf, title: &dyn Fn(Panel) -> String) -> Vec<Rect> {
        let room = (leaf.rect.width() - MENU_W).max(0.0);
        let mut widths: Vec<f32> = leaf
            .tabs
            .iter()
            .map(|p| {
                ui.painter()
                    .layout_no_wrap(title(*p), FontId::proportional(11.0), Color32::WHITE)
                    .size()
                    .x
                    + 33.0
            })
            .collect();
        let total: f32 = widths.iter().sum();
        if total > room && total > 0.0 {
            // Wide tabs give way first; short ones keep their width.
            let mut sorted = widths.clone();
            sorted.sort_by(f32::total_cmp);
            let (mut left, mut count, mut cap) = (room, sorted.len() as f32, room);
            for w in sorted {
                cap = left / count;
                if w > cap {
                    break;
                }
                left -= w;
                count -= 1.0;
            }
            for w in &mut widths {
                *w = w.min(cap);
            }
        }
        let mut x = leaf.rect.min.x;
        widths
            .into_iter()
            .map(|w| {
                let r = Rect::from_min_size(Pos2::new(x, leaf.rect.min.y), Vec2::new(w, HEADER - 1.0));
                x += w;
                r
            })
            .collect()
    }

    /// Draw every frame with its tab strip, and handle clicks and drags on
    /// them. Returns each visible panel with the space inside its frame,
    /// always in the same order.
    pub fn show_frames(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        style: &Style,
        title: &dyn Fn(Panel) -> String,
    ) -> Vec<(Panel, Rect)> {
        let layout = self.layout(area);
        let mut commands: Vec<Command> = Vec::new();
        let open = self.root.as_ref().map(|r| r.panels()).unwrap_or_default();
        let mut visible = Vec::new();
        for leaf in &layout.leaves {
            let front = leaf.tabs[leaf.active];
            let focused = self.focus.is_some_and(|f| leaf.tabs.contains(&f));
            let strip = Rect::from_min_size(leaf.rect.min, Vec2::new(leaf.rect.width(), HEADER - 1.0));
            let stroke = if focused { Stroke::new(1.5, style.focus) } else { Stroke::new(1.0, style.border) };
            let painter = ui.painter().with_clip_rect(leaf.rect.expand(1.0).intersect(ui.clip_rect()));
            painter.rect_filled(leaf.rect, 0.0, style.panel);
            painter.rect_stroke(leaf.rect, 0.0, stroke);
            painter.rect_filled(strip, 0.0, style.strip);
            painter.line_segment([strip.left_bottom(), strip.right_bottom()], Stroke::new(1.0, style.border));
            if focused {
                painter.line_segment([strip.left_top(), strip.right_top()], stroke);
            }

            // Clicking anywhere in a frame highlights it.
            let pressed_here = ui.input(|i| {
                i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| leaf.rect.contains(p))
            });
            if pressed_here {
                let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or_default();
                if ui.ctx().layer_id_at(pos).map_or(true, |l| l == ui.layer_id()) {
                    commands.push(Command::Focus(front));
                }
            }

            // Dragging the strip moves the whole frame.
            let strip_resp = ui.interact(strip, Id::new(("dock_strip", leaf.tabs[0])), Sense::click_and_drag());
            if strip_resp.drag_started() {
                self.dragging = Some(leaf.tabs.clone());
            }
            if strip_resp.double_clicked() {
                commands.push(Command::Fold(front));
            }

            for (i, (panel, r)) in leaf.tabs.iter().copied().zip(Self::tab_rects(ui, leaf, title)).enumerate() {
                let is_front = i == leaf.active;
                let name = title(panel);
                let resp = ui
                    .interact(r, Id::new(("dock_tab", panel)), Sense::click_and_drag())
                    .on_hover_text(format!("{name} - drag to move it anywhere in the window"));
                if resp.drag_started() {
                    self.dragging = Some(vec![panel]);
                }
                if resp.double_clicked() {
                    commands.push(Command::Fold(panel));
                } else if resp.clicked() {
                    commands.push(Command::Activate(panel));
                }
                let others: Vec<Panel> = open.iter().copied().filter(|p| !leaf.tabs.contains(p)).collect();
                resp.context_menu(|ui| panel_menu(ui, panel, leaf, &others, title, &mut commands));

                painter.rect_filled(r, 0.0, if is_front { style.tab } else { style.tab_back });
                if i > 0 {
                    painter.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, style.border));
                }
                if is_front && focused {
                    let y = r.max.y - 1.0;
                    painter.line_segment([Pos2::new(r.min.x, y), Pos2::new(r.max.x, y)], Stroke::new(1.5, style.focus));
                }
                let close = Rect::from_min_size(Pos2::new(r.max.x - 18.0, r.min.y + 3.0), Vec2::splat(15.0));
                let close_resp = ui
                    .interact(close, Id::new(("dock_close", panel)), Sense::click())
                    .on_hover_text("Close this panel (reopen it from the Window menu)");
                if close_resp.clicked() {
                    commands.push(Command::Close(panel));
                }
                let colour = if is_front { style.text } else { style.muted };
                crate::text_in(
                    &painter,
                    Pos2::new(r.min.x + 7.0, r.center().y),
                    close.min.x - r.min.x - 8.0,
                    &name,
                    11.0,
                    colour,
                );
                let x_colour = if close_resp.hovered() { style.text } else { style.muted };
                painter.text(close.center(), Align2::CENTER_CENTER, "x", FontId::proportional(11.0), x_colour);
            }

            // The panel menu (three short lines).
            let menu = Rect::from_min_max(Pos2::new(strip.max.x - MENU_W, strip.min.y), strip.max);
            {
                let others: Vec<Panel> = open.iter().copied().filter(|p| !leaf.tabs.contains(p)).collect();
                let mut m = ui.child_ui_with_id_source(
                    menu,
                    egui::Layout::left_to_right(egui::Align::Center),
                    ("dock_menu", front),
                );
                m.set_clip_rect(menu.intersect(ui.clip_rect()));
                m.visuals_mut().button_frame = false;
                m.spacing_mut().button_padding = Vec2::new(5.0, 1.0);
                m.menu_button("     ", |ui| panel_menu(ui, front, leaf, &others, title, &mut commands));
                for dy in [-3.0f32, 0.0, 3.0] {
                    let y = strip.center().y + dy;
                    painter.line_segment(
                        [Pos2::new(strip.max.x - 18.0, y), Pos2::new(strip.max.x - 8.0, y)],
                        Stroke::new(1.2, style.muted),
                    );
                }
            }

            if !leaf.folded {
                visible.push((front, leaf.rect));
            }
        }

        self.handle_drag(ui, area, &layout, style, title, &mut commands);
        for c in commands {
            self.run(c);
        }
        visible.sort_by_key(|(p, _)| Panel::ALL.iter().position(|a| a == p));
        visible
    }

    /// Where the dragged panels would land, and the space they'd take.
    fn drop_target(&self, moving: &[Panel], pos: Pos2, area: Rect, layout: &Layout) -> Option<(Target, Rect)> {
        if !area.contains(pos) {
            return None;
        }
        let all_moving = self.root.as_ref().map_or(true, |r| r.panels().iter().all(|p| moving.contains(p)));
        if all_moving {
            return None;
        }
        // The very edge of the workspace: a full-height column or
        // full-width row. (Thin at the top, where the tab strips are.)
        let band = |side: Side| {
            let mut r = area;
            match side {
                Side::Left => r.max.x = r.min.x + area.width() * EDGE_SHARE,
                Side::Right => r.min.x = r.max.x - area.width() * EDGE_SHARE,
                Side::Top => r.max.y = r.min.y + area.height() * EDGE_SHARE,
                Side::Bottom => r.min.y = r.max.y - area.height() * EDGE_SHARE,
            }
            r
        };
        let edge = if pos.y - area.min.y < 6.0 {
            Some(Side::Top)
        } else if area.max.y - pos.y < 16.0 {
            Some(Side::Bottom)
        } else if pos.x - area.min.x < 16.0 {
            Some(Side::Left)
        } else if area.max.x - pos.x < 16.0 {
            Some(Side::Right)
        } else {
            None
        };
        if let Some(side) = edge {
            return Some((Target::Edge(side), band(side)));
        }

        let leaf = layout.leaves.iter().find(|l| l.rect.contains(pos))?;
        let anchor = leaf.tabs.iter().copied().find(|t| !moving.contains(t))?;
        let end = leaf.tabs.iter().filter(|t| !moving.contains(t)).count();
        if leaf.folded || pos.y < leaf.rect.min.y + HEADER {
            return Some((Target::Tab(anchor, end), leaf.rect));
        }
        let fx = (pos.x - leaf.rect.min.x) / leaf.rect.width().max(1.0);
        let fy = (pos.y - leaf.rect.min.y) / leaf.rect.height().max(1.0);
        let (dx, dy) = (fx.min(1.0 - fx), fy.min(1.0 - fy));
        if dx > 0.3 && dy > 0.3 {
            return Some((Target::Tab(anchor, end), leaf.rect));
        }
        let mut half = leaf.rect;
        let mid = leaf.rect.center();
        let side = if dx < dy {
            if fx < 0.5 {
                half.max.x = mid.x;
                Side::Left
            } else {
                half.min.x = mid.x;
                Side::Right
            }
        } else if fy < 0.5 {
            half.max.y = mid.y;
            Side::Top
        } else {
            half.min.y = mid.y;
            Side::Bottom
        };
        Some((Target::Beside(anchor, side), half))
    }

    fn handle_drag(
        &mut self,
        ui: &Ui,
        area: Rect,
        layout: &Layout,
        style: &Style,
        title: &dyn Fn(Panel) -> String,
        commands: &mut Vec<Command>,
    ) {
        let Some(moving) = self.dragging.clone() else { return };
        let (pos, down, released, cancel) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let target = pos.and_then(|p| self.drop_target(&moving, p, area, layout));
        if cancel || (!down && !released) {
            self.dragging = None;
            return;
        }
        if released {
            self.dragging = None;
            if let Some((target, _)) = target {
                commands.push(Command::Dock(moving, target));
            }
            return;
        }
        // Show where it will go.
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("dock_drag")));
        if let Some((_, rect)) = &target {
            let c = style.focus;
            painter.rect_filled(*rect, 2.0, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 50));
            painter.rect_stroke(rect.shrink(1.0), 2.0, Stroke::new(2.0, c));
        }
        if let Some(p) = pos {
            let name = moving.iter().map(|m| title(*m)).collect::<Vec<_>>().join(" + ");
            let galley = painter.layout_no_wrap(name, FontId::proportional(12.0), style.text);
            let r = Rect::from_min_size(p + Vec2::new(12.0, 10.0), galley.size() + Vec2::new(14.0, 8.0));
            painter.rect_filled(r, 3.0, style.tab);
            painter.rect_stroke(r, 3.0, Stroke::new(1.0, style.focus));
            painter.galley(r.min + Vec2::new(7.0, 4.0), galley, style.text);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    }

    /// The dividers between frames. Drawn after the panels so their grab
    /// strips win over what is underneath.
    pub fn show_dividers(&mut self, ui: &Ui, area: Rect, style: &Style) {
        for d in self.layout(area).dividers {
            let row = d.axis == Axis::Row;
            let id = Id::new(("dock_divider", d.path.clone()));
            let mut hot = false;
            if !d.fixed {
                let grab = if row { d.bar.expand2(Vec2::new(3.0, 0.0)) } else { d.bar.expand2(Vec2::new(0.0, 3.0)) };
                let resp = ui.interact(grab, id, Sense::drag()).on_hover_cursor(if row {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::ResizeVertical
                });
                let along = |p: Pos2| if row { p.x } else { p.y };
                if resp.drag_started() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        self.grabbed = Some((d.path.clone(), along(p) - along(d.bar.min)));
                    }
                }
                if resp.dragged() {
                    if let (Some(p), Some((path, offset))) = (resp.interact_pointer_pos(), self.grabbed.clone()) {
                        if path == d.path {
                            let total = along(d.span.max) - along(d.span.min);
                            let size = (along(p) - offset - along(d.span.min)).clamp(d.range.0, d.range.1);
                            if let Some(Node::Split { frac, .. }) = self.root.as_mut().and_then(|r| r.at_mut(&path)) {
                                *frac = size / total.max(1.0);
                                self.changed = true;
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                }
                if resp.drag_stopped() {
                    self.grabbed = None;
                }
                hot = resp.hovered() || resp.dragged();
            }
            ui.painter().rect_filled(d.bar, 0.0, if hot { style.muted } else { style.border });
        }
        if self.grabbed.is_some() && !ui.input(|i| i.pointer.any_down()) {
            self.grabbed = None;
        }
    }
}

/// The menu behind a panel's three lines (and a right-click on its tab).
fn panel_menu(
    ui: &mut Ui,
    panel: Panel,
    leaf: &Leaf,
    others: &[Panel],
    title: &dyn Fn(Panel) -> String,
    commands: &mut Vec<Command>,
) {
    let mut pick = |ui: &mut Ui, label: &str, command: Command| {
        if ui.button(label).clicked() {
            commands.push(command);
            ui.close_menu();
        }
    };
    ui.label(egui::RichText::new(title(panel)).strong());
    ui.separator();
    ui.menu_button("Move to", |ui| {
        for (label, side) in [
            ("Left side", Side::Left),
            ("Right side", Side::Right),
            ("Top", Side::Top),
            ("Bottom", Side::Bottom),
        ] {
            pick(ui, label, Command::Dock(vec![panel], Target::Edge(side)));
        }
    });
    if !others.is_empty() {
        ui.menu_button("Group as a tab with", |ui| {
            for o in others {
                pick(ui, &title(*o), Command::Dock(vec![panel], Target::Tab(*o, usize::MAX)));
            }
        });
        ui.menu_button("Put below", |ui| {
            for o in others {
                pick(ui, &title(*o), Command::Dock(vec![panel], Target::Beside(*o, Side::Bottom)));
            }
        });
        ui.menu_button("Put to the right of", |ui| {
            for o in others {
                pick(ui, &title(*o), Command::Dock(vec![panel], Target::Beside(*o, Side::Right)));
            }
        });
    }
    if let Some(mate) = leaf.tabs.iter().copied().find(|t| *t != panel) {
        pick(ui, "Split out of this group", Command::Dock(vec![panel], Target::Beside(mate, Side::Bottom)));
    }
    ui.separator();
    pick(ui, if leaf.folded { "Expand" } else { "Collapse" }, Command::Fold(panel));
    pick(ui, "Close", Command::Close(panel));
    ui.separator();
    pick(ui, "Reset layout", Command::Reset);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small repeatable random-number source.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    /// The promises the layout makes, whatever the arrangement.
    fn check(dock: &Dock, window: Vec2) {
        let size = window.max(dock.min_size());
        let area = Rect::from_min_size(Pos2::new(3.0, 28.0), size);
        let layout = dock.layout(area);
        let mut covered = 0.0;
        for (i, l) in layout.leaves.iter().enumerate() {
            let r = l.rect;
            assert!(area.expand(0.01).contains_rect(r), "{r:?} leaves the workspace {area:?}\n{dock:?}");
            assert!(r.height() >= HEADER - 0.01, "header cut off: {r:?}\n{dock:?}");
            if !l.folded {
                for p in &l.tabs {
                    let m = p.min_size();
                    assert!(r.width() >= m.x - 0.01 && r.height() >= m.y - 0.01, "{p:?} squashed to {r:?}\n{dock:?}");
                }
            }
            for other in &layout.leaves[i + 1..] {
                let o = r.intersect(other.rect);
                assert!(o.width() <= 0.01 || o.height() <= 0.01, "{:?} overlaps {:?}\n{dock:?}", l.tabs, other.tabs);
            }
            covered += r.area();
        }
        for d in &layout.dividers {
            covered += d.bar.area();
        }
        if !layout.leaves.is_empty() {
            assert!((covered - area.area()).abs() < 2.0, "dead zone: {covered} of {}\n{dock:?}", area.area());
        }
        // No panel lost or doubled.
        let mut seen = Vec::new();
        for l in &layout.leaves {
            for p in &l.tabs {
                assert!(!seen.contains(p), "{p:?} twice\n{dock:?}");
                seen.push(*p);
            }
        }
        for p in Panel::ALL {
            assert_eq!(seen.contains(&p), dock.is_open(p));
        }
    }

    #[test]
    fn any_arrangement_at_any_size_keeps_its_promises() {
        let mut dice = Dice(20261210);
        let sides = [Side::Left, Side::Right, Side::Top, Side::Bottom];
        for _ in 0..150 {
            let mut dock = Dock::default();
            for _ in 0..40 {
                let p = Panel::ALL[dice.roll(5)];
                let q = Panel::ALL[dice.roll(5)];
                let side = sides[dice.roll(4)];
                match dice.roll(8) {
                    0 => dock.dock(vec![p], Target::Edge(side)),
                    1 | 2 => dock.dock(vec![p], Target::Beside(q, side)),
                    3 => dock.dock(vec![p], Target::Tab(q, dice.roll(4))),
                    4 => dock.close(p),
                    5 => dock.open(p),
                    6 => dock.fold(p),
                    _ => {
                        // Drag some divider anywhere, even out of range.
                        let l = dock.layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0)));
                        if !l.dividers.is_empty() {
                            let path = l.dividers[dice.roll(l.dividers.len())].path.clone();
                            if let Some(Node::Split { frac, .. }) = dock.root.as_mut().unwrap().at_mut(&path) {
                                *frac = dice.roll(100) as f32 / 99.0;
                            }
                        }
                    }
                }
                // Tiny to 4K, and everything the zoom levels make of them.
                let w = Vec2::new(150.0 + dice.roll(3700) as f32 * 0.943, 90.0 + dice.roll(2000) as f32 * 0.943);
                check(&dock, w);
            }
        }
    }

    #[test]
    fn closing_and_reopening_puts_a_panel_back() {
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(1510.0, 771.0));
        let spots = |d: &Dock| {
            let mut v: Vec<_> = d.layout(area).leaves.iter().map(|l| (format!("{:?}", l.tabs), l.rect)).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        for p in [Panel::Queue, Panel::Encoding, Panel::Presets, Panel::Watch] {
            let mut d = Dock::default();
            let before = spots(&d);
            d.close(p);
            assert!(!d.is_open(p));
            d.open(p);
            assert_eq!(spots(&d), before, "{p:?}");
        }
        // Everything closed, then everything back.
        let mut d = Dock::default();
        for p in Panel::ALL {
            d.close(p);
        }
        assert!(d.root.is_none());
        for p in Panel::ALL {
            d.open(p);
            check(&d, Vec2::new(800.0, 600.0));
        }
        assert!(Panel::ALL.iter().all(|p| d.is_open(*p)));
        // Path Mapping no longer needs Watch Folders.
        let mut d = Dock::default();
        d.close(Panel::Watch);
        d.open(Panel::PathMap);
        assert!(d.is_showing(Panel::PathMap) && !d.is_open(Panel::Watch));
    }

    #[test]
    fn arrangements_are_saved_and_damaged_files_are_survived() {
        let mut d = Dock::default();
        d.dock(vec![Panel::Presets], Target::Edge(Side::Left));
        d.dock(vec![Panel::Encoding], Target::Tab(Panel::Watch, 0));
        d.close(Panel::Queue);
        d.fold(Panel::Watch);
        let back = Dock::from_json(&d.to_json()).unwrap();
        assert_eq!(back.root, d.root);
        let (mut a, mut b) = (d.clone(), back);
        a.open(Panel::Queue);
        b.open(Panel::Queue);
        assert_eq!(a.root, b.root, "the closed panel's place is remembered too");

        assert!(Dock::from_json("not json").is_none());
        assert!(Dock::from_json("{\"version\":9,\"root\":null}").is_none());
        let twice = split(Axis::Row, f32::INFINITY, tab(Panel::Queue), split(Axis::Row, 5.0, tab(Panel::Queue), tab(Panel::Watch)));
        let fixed = twice.tidy(&mut Vec::new(), 0).unwrap();
        assert_eq!(fixed.panels(), vec![Panel::Queue, Panel::Watch]);
    }

    fn style() -> Style {
        let c = Color32::GRAY;
        Style { panel: c, border: c, focus: c, strip: c, tab: c, tab_back: c, text: c, muted: c }
    }

    /// Run one frame of the real mouse handling, without a window.
    fn frame(ctx: &egui::Context, dock: &mut Dock, size: Vec2, t: &mut f64, events: Vec<egui::Event>) {
        *t += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(*t),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                dock.show_frames(ui, area, &style(), &|p| format!("{p:?}"));
                dock.show_dividers(ui, area, &style());
            });
        });
    }

    fn drag(dock: &mut Dock, size: Vec2, from: Pos2, to: Pos2) {
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&ctx, dock, size, &mut t, vec![]);
        frame(&ctx, dock, size, &mut t, vec![egui::Event::PointerMoved(from)]);
        frame(&ctx, dock, size, &mut t, vec![button(from, true)]);
        for i in 1..=8 {
            let p = from + (to - from) * (i as f32 / 8.0);
            frame(&ctx, dock, size, &mut t, vec![egui::Event::PointerMoved(p)]);
        }
        frame(&ctx, dock, size, &mut t, vec![button(to, false)]);
        frame(&ctx, dock, size, &mut t, vec![]);
    }

    fn spot(dock: &Dock, size: Vec2, panel: Panel) -> Rect {
        let l = dock.layout(Rect::from_min_size(Pos2::ZERO, size));
        l.leaves.iter().find(|l| l.tabs.contains(&panel)).unwrap().rect
    }

    #[test]
    fn real_mouse_drags_move_panels() {
        let size = Vec2::new(1400.0, 800.0);
        let grip = |d: &Dock, p| spot(d, size, p).min + Vec2::new(14.0, 11.0);

        // Right-hand panel to the far left.
        let mut d = Dock::default();
        let g = grip(&d, Panel::Presets);
        drag(&mut d, size, g, Pos2::new(5.0, 400.0));
        let r = spot(&d, size, Panel::Presets);
        assert!(r.min.x < 1.0 && r.height() > 790.0, "{r:?}");

        // Onto the middle of another panel: a tab group.
        let mut d = Dock::default();
        let onto = spot(&d, size, Panel::Queue).center();
        let g = grip(&d, Panel::Watch);
        drag(&mut d, size, g, onto);
        assert_eq!(spot(&d, size, Panel::Watch), spot(&d, size, Panel::Queue));
        assert!(d.is_showing(Panel::Watch) && !d.is_showing(Panel::Queue));

        // Back out again, below Presets.
        let strip = spot(&d, size, Panel::Watch);
        let from = strip.min + Vec2::new(120.0, 11.0); // the second tab
        let p = spot(&d, size, Panel::Presets);
        drag(&mut d, size, from, Pos2::new(p.center().x, p.max.y - 40.0));
        assert!(spot(&d, size, Panel::Watch).min.y > spot(&d, size, Panel::Presets).max.y - 1.0);
        assert!(d.is_showing(Panel::Queue));

        // Left panel beside a right one.
        let mut d = Dock::default();
        let p = spot(&d, size, Panel::Presets);
        let g = grip(&d, Panel::Encoding);
        drag(&mut d, size, g, Pos2::new(p.min.x + 40.0, p.center().y));
        let (e, p) = (spot(&d, size, Panel::Encoding), spot(&d, size, Panel::Presets));
        assert!(e.max.x < p.min.x && (e.min.y - p.min.y).abs() < 0.1, "{e:?} {p:?}");

        // Dropped on itself: nothing changes.
        let mut d = Dock::default();
        let before = d.root.clone();
        let q = spot(&d, size, Panel::Queue).center();
        let g = grip(&d, Panel::Queue);
        drag(&mut d, size, g, q);
        assert_eq!(d.root, before);
    }

    #[test]
    fn real_mouse_drags_resize_and_stop_at_the_minimum() {
        for size in [Vec2::new(1400.0, 800.0), Vec2::new(849.0, 540.0)] {
            let mut d = Dock::default();
            let q = spot(&d, size, Panel::Queue);
            let col = Pos2::new(q.max.x + 1.0, 300.0);
            drag(&mut d, size, col, col + Vec2::new(-60.0, 0.0));
            let moved = spot(&d, size, Panel::Queue).max.x;
            assert!((moved - (q.max.x - 60.0)).abs() < 1.5, "followed the mouse: {moved}");

            // Yank dividers far past both ends, sideways and up/down.
            let q = spot(&d, size, Panel::Queue);
            drag(&mut d, size, Pos2::new(q.max.x + 1.0, 300.0), Pos2::new(-500.0, 300.0));
            assert_eq!(spot(&d, size, Panel::Queue).width(), Panel::Queue.min_size().x);
            let q = spot(&d, size, Panel::Queue);
            drag(&mut d, size, Pos2::new(q.max.x + 1.0, 300.0), Pos2::new(5000.0, 300.0));
            assert_eq!(spot(&d, size, Panel::Presets).width(), Panel::Presets.min_size().x);
            let q = spot(&d, size, Panel::Queue);
            drag(&mut d, size, Pos2::new(100.0, q.max.y + 1.0), Pos2::new(100.0, -900.0));
            assert_eq!(spot(&d, size, Panel::Queue).height(), Panel::Queue.min_size().y);
            let q = spot(&d, size, Panel::Queue);
            drag(&mut d, size, Pos2::new(100.0, q.max.y + 1.0), Pos2::new(100.0, 9000.0));
            assert_eq!(spot(&d, size, Panel::Encoding).height(), Panel::Encoding.min_size().y);
            check(&d, size);
        }
    }

    #[test]
    fn tabs_never_run_under_the_panel_menu() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for n in 1..=5 {
                    let tabs = Panel::ALL[..n].to_vec();
                    let node = Node::Tabs { tabs: tabs.clone(), active: 0, collapsed: false };
                    for extra in [0.0, 20.0, 90.0, 900.0] {
                        let rect = Rect::from_min_size(Pos2::ZERO, node.min_size() + Vec2::new(extra, 0.0));
                        let leaf = Leaf { rect, tabs: tabs.clone(), active: 0, folded: false };
                        let rects = Dock::tab_rects(ui, &leaf, &|p| format!("A rather long name for {p:?}"));
                        assert!(rects.last().unwrap().max.x <= rect.max.x - MENU_W + 0.5);
                        assert!(rects.iter().all(|r| r.width() >= TAB_MIN - 0.5), "{rects:?}");
                    }
                }
            });
        });
    }

    #[test]
    fn collapsing_leaves_the_header_and_no_gap() {
        let mut d = Dock::default();
        d.fold(Panel::Watch);
        let size = Vec2::new(1400.0, 800.0);
        assert_eq!(spot(&d, size, Panel::Watch).height(), HEADER);
        assert!(!d.is_showing(Panel::Watch));
        // Both halves of a stack folded: one stays open to fill it.
        d.fold(Panel::Presets);
        check(&d, size);
        d.activate(Panel::Watch);
        check(&d, size);
    }
}
