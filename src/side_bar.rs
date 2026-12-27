//! The bar of pages on the left, the same one Settings has (nizho-shell-common/src/side_bar.rs in
//! nizho-os/nizho; keep the sizes equal): the title, a row for each section, the pages about this
//! computer at the bottom under a thin line, and a quiet last line. The rows stand closer in a low
//! window, and the last line goes, so that every page stays in view.
//! For the keyboard it is one stop: Tab goes in and out, the arrows, Home and End move the ring,
//! Enter and Space open the row it is on.

use gtk4::prelude::*;
use gtk4::{accessible::Property, gdk, glib, pango, Align, Orientation};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The bar's width at the standard text size.
pub const WIDTH: i32 = 240;
/// From the bar's edge to a row, and from there to its icon.
const SIDE: i32 = 12;
const PAD: i32 = 13;
const RADIUS: i32 = 10;
const ICON: i32 = 18;
/// Between a row's icon and its name.
const GAP: i32 = 12;
/// Type sizes: the names, and the last line.
const TEXT: f64 = 13.8;
const SMALL: f64 = 12.5;
/// Line heights of the two.
const LINE: i32 = 20;
const SMALL_LINE: i32 = 18;
/// The title: its room above, its height and the room under it.
const TOP: i32 = 14;
const TITLE: i32 = 28;
const UNDER_TITLE: i32 = 12;
/// The least room under the last row, and under the last line.
const UNDER: i32 = 6;
const UNDER_FOOT: i32 = 12;

/// How close the rows stand.
struct Rows {
    class: &'static str,
    /// A row, the space between two, and the space above and below the line.
    row: i32,
    gap: i32,
    above: i32,
    below: i32,
}

const ROWS: [Rows; 5] = [
    Rows { class: "rows-full", row: 40, gap: 4, above: 8, below: 7 },
    Rows { class: "rows-close", row: 40, gap: 2, above: 8, below: 7 },
    Rows { class: "rows-tight", row: 40, gap: 0, above: 6, below: 5 },
    Rows { class: "rows-low", row: 36, gap: 0, above: 6, below: 5 },
    Rows { class: "rows-least", row: 32, gap: 0, above: 6, below: 5 },
];

/// `px` at a text size, on whole pixels.
fn at(px: i32, text: f64) -> i32 {
    (f64::from(px) * text).round() as i32
}

/// Larger text gets a wider bar, up to 320 px.
pub fn width(text: f64) -> i32 {
    WIDTH + (160.0 * (text.clamp(1.0, 1.5) - 1.0)).round() as i32
}

/// How much larger than the standard 10 pt a font such as "Inter 15" is; never below 1.
fn font_scale(font: &str) -> f64 {
    let size = font.rsplit(' ').next().and_then(|s| s.trim_end_matches("px").parse::<f64>().ok());
    (size.unwrap_or(10.0) / 10.0).clamp(1.0, 4.0)
}

/// How much larger than standard the desktop's text is: its font size and its text scaling.
fn text_size() -> f64 {
    let Some(settings) = gtk4::Settings::default() else { return 1.0 };
    let dpi = settings.gtk_xft_dpi();
    let scaling = if dpi > 0 { f64::from(dpi) / 1024.0 / 96.0 } else { 1.0 };
    (settings.gtk_font_name().map_or(1.0, |f| font_scale(&f)) * scaling).clamp(1.0, 4.0)
}

impl Rows {
    fn padding(&self) -> i32 {
        (self.row - 32) / 2
    }

    /// The window height at which `rows` pages in two groups all show.
    fn need(&self, rows: i32, text: f64) -> i32 {
        let row = self.row.max(at(LINE, text) + 2 * self.padding());
        let top = TOP + TITLE.max(at(LINE, text)) + UNDER_TITLE;
        top + rows * row + (rows - 2) * self.gap + self.above + 1 + self.below + UNDER
    }
}

/// Which of [`ROWS`] fits a bar `height` px high; the closest one when none does.
fn fit(height: i32, rows: i32, text: f64) -> usize {
    ROWS.iter().position(|r| r.need(rows, text) <= height).unwrap_or(ROWS.len() - 1)
}

/// Whether the last line has its room under rows that stand like that.
fn foot_fits(which: usize, height: i32, rows: i32, text: f64) -> bool {
    ROWS[which].need(rows, text) - UNDER + 8 + at(SMALL_LINE, text) + UNDER_FOOT <= height
}

fn icon_size(text: f64) -> i32 {
    (f64::from(ICON) * text / 2.0).round() as i32 * 2
}

fn css(text: f64) -> String {
    // 1rem is the desktop's font, 13.33 px at its standard size.
    let rem = |px: f64| px * 0.075;
    let mut css = format!("
.nizho-sidebar {{ background-color: @bg_side; box-shadow: inset -1px 0 0 @border_sub; }}
.nizho-sidebar:dir(rtl) {{ box-shadow: inset 1px 0 0 @border_sub; }}
.nizho-sidebar.folded {{ box-shadow: none; }}
.nizho-sidebar label {{ font-size: {names:.4}rem; line-height: {line}px; color: @text_lo; }}
.nizho-sidebar label.side-title {{ font-weight: 600; color: @text_hi; margin: 0 {SIDE}px 0 {inset}px; }}
.nizho-sidebar label.side-foot {{ font-size: {small:.4}rem; line-height: {small_line}px; }}
.nizho-sidebar windowcontrols {{ border-spacing: 0; margin-top: -3px; margin-bottom: -3px; }}
.nizho-sidebar list {{ background: transparent; }}
.nizho-sidebar row {{ min-height: 32px; margin: 0; border-radius: {RADIUS}px; background: transparent; }}
.nizho-sidebar row image {{ color: @text_lo; }}
.nizho-sidebar row:hover {{ background-color: @row_hover; }}
.nizho-sidebar row:selected {{ background-color: @row_sel; }}
.nizho-sidebar row:hover label, .nizho-sidebar row:selected label, .nizho-sidebar row:hover image, .nizho-sidebar row:selected image {{ color: @text_hi; }}
.nizho-sidebar row:selected label {{ font-weight: 500; }}
.nizho-sidebar row:focus-visible {{ outline: 2px solid @accent; outline-offset: -2px; }}
.nizho-sidebar row:disabled, .nizho-sidebar row:disabled * {{ filter: none; }}
.nizho-sidebar row:disabled {{ opacity: 0.45; }}
.nizho-sidebar row label.side-number {{ font-weight: 500; font-variant-numeric: tabular-nums; color: @text_hi; }}
.nizho-sidebar .side-line {{ min-height: 1px; background: @border_ui; }}
", names = rem(TEXT), small = rem(SMALL), line = at(LINE, text), small_line = at(SMALL_LINE, text), inset = SIDE + PAD);
    for r in &ROWS {
        // A row's own space is there above the line too.
        css.push_str(&format!(".{c} row {{ padding: {p}px {PAD}px; margin-bottom: {g}px; }}\n.{c} .side-line {{ margin: {a}px {side}px {b}px; }}\n.{c} .side-foot {{ margin-top: {f}px; }}\n",
            f = 8 - r.gap, c = r.class, p = r.padding(), g = r.gap, a = r.above - r.gap, side = SIDE + PAD, b = r.below));
    }
    css
}

/// The row the ring goes to from row `from` of `can_open`, passing by those that open nothing.
/// It stops at both ends.
fn next_row(key: gdk::Key, from: usize, can_open: &[bool]) -> Option<usize> {
    let after = |i: usize| can_open.iter().skip(i).position(|c| *c).map(|n| n + i);
    let before = |i: usize| can_open.iter().take(i).rposition(|c| *c);
    match key {
        gdk::Key::Down | gdk::Key::KP_Down => after(from + 1).or(Some(from)),
        gdk::Key::Up | gdk::Key::KP_Up => before(from).or(Some(from)),
        gdk::Key::Home | gdk::Key::KP_Home => after(0),
        gdk::Key::End | gdk::Key::KP_End => before(can_open.len()),
        _ => None,
    }
}

/// What a screen reader says for a row with a number at its end.
fn spoken(name: &str, updates: usize) -> String {
    match updates {
        0 => name.into(),
        1 => format!("{name}, 1 update"),
        n => format!("{name}, {n} updates"),
    }
}

mod imp {
    use super::*;
    use gtk4::subclass::prelude::*;

    /// The bar's column with the last line under it. It knows its height, so it says how close the
    /// rows stand and whether the last line shows.
    #[derive(Default)]
    pub struct Fit {
        pub column: RefCell<Option<gtk4::Widget>>,
        pub foot: RefCell<Option<gtk4::Label>>,
        pub rows: RefCell<Vec<gtk4::ListBoxRow>>,
        pub text: Cell<f64>,
        pub which: Cell<Option<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fit {
        const NAME: &'static str = "AppLibrarySideBar";
        type Type = super::Fit;
        type ParentType = gtk4::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk4::AccessibleRole::Generic);
        }
    }

    impl ObjectImpl for Fit {
        fn dispose(&self) {
            self.column.take().inspect(|w| w.unparent());
            self.foot.take().inspect(|w| w.unparent());
        }
    }

    impl WidgetImpl for Fit {
        fn measure(&self, orientation: Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            // The last line never asks for room: it shows where there is some.
            self.column.borrow().as_ref().map_or((0, 0, -1, -1), |c| {
                let (min, natural, _, _) = c.measure(orientation, for_size);
                (min, natural, -1, -1)
            })
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let (rows, text) = (self.rows.borrow().len() as i32, self.text.get());
            let which = fit(height, rows, text);
            if self.which.replace(Some(which)) != Some(which) {
                let bar = self.obj();
                for (i, r) in ROWS.iter().enumerate() {
                    if i == which { bar.add_css_class(r.class) } else { bar.remove_css_class(r.class) }
                }
            }
            let mut left = height;
            if let Some(foot) = self.foot.borrow().as_ref() {
                // Its room is kept before it says anything, so the rows do not move when it does.
                let shown = foot_fits(which, height, rows, text);
                foot.set_child_visible(shown);
                // Measured also when it stays away, as GTK asks of every child.
                let tall = foot.measure(Orientation::Vertical, width.max(foot.measure(Orientation::Horizontal, -1).0)).1;
                if shown {
                    left -= tall;
                    foot.size_allocate(&gtk4::Allocation::new(0, left, width, tall), -1);
                } else {
                    left -= UNDER - ROWS[which].gap;
                }
            }
            if let Some(column) = self.column.borrow().as_ref() {
                column.size_allocate(&gtk4::Allocation::new(0, 0, width, left), -1);
            }
        }

        /// One stop: Tab lands on the open page's row, and leaves from whichever row has the ring.
        fn focus(&self, _direction: gtk4::DirectionType) -> bool {
            if self.obj().focus_child().is_some() {
                return false;
            }
            let rows = self.rows.borrow();
            let can_open = |r: &&gtk4::ListBoxRow| r.is_sensitive();
            let row = rows.iter().filter(|r| r.is_selected()).find(can_open).or_else(|| rows.iter().find(can_open));
            row.is_some_and(|r| r.grab_focus())
        }
    }
}

glib::wrapper! {
    pub struct Fit(ObjectSubclass<imp::Fit>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

/// One page in the bar. `id` is what the rest of the app calls it; `icon` is a file
/// icons/applib-side-<icon>-symbolic.svg, in the thinner strokes of Settings' bar.
pub struct Item {
    pub id: usize,
    pub name: &'static str,
    pub icon: &'static str,
}

type WidthChanged = Box<dyn Fn(i32)>;

struct Row {
    id: usize,
    name: &'static str,
    row: gtk4::ListBoxRow,
    line: gtk4::Box,
    icon: gtk4::Image,
    number: RefCell<Option<gtk4::Label>>,
}

struct Inner {
    root: Fit,
    controls: gtk4::WindowControls,
    lists: [gtk4::ListBox; 2],
    space: gtk4::Box,
    rows: Vec<Row>,
    foot: gtk4::Label,
    provider: gtk4::CssProvider,
    width_changed: RefCell<Option<WidthChanged>>,
}

#[derive(Clone)]
pub struct SideBar {
    inner: Rc<Inner>,
}

impl SideBar {
    /// `below` stands at the bar's lower end, under a line.
    pub fn new(title: &str, above: &[Item], below: &[Item]) -> SideBar {
        let provider = gtk4::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }

        let name = gtk4::Label::builder().label(title).xalign(0.0).hexpand(true).build();
        name.add_css_class("side-title");
        // Folded, the bar is the whole window, so it carries the window buttons then.
        let controls = gtk4::WindowControls::new(gtk4::PackType::End);
        controls.set_margin_end(11);
        controls.set_valign(Align::Center);
        controls.set_visible(false);
        let strip = gtk4::Box::new(Orientation::Horizontal, 0);
        strip.set_height_request(TITLE);
        strip.append(&name);
        strip.append(&controls);
        // The bar has no header bar to drag the window by.
        let handle = gtk4::WindowHandle::builder().child(&strip).margin_top(TOP).build();

        let mut rows = Vec::new();
        let mut list = |items: &[Item]| {
            let list = gtk4::ListBox::builder().margin_start(SIDE).margin_end(SIDE).build();
            list.update_property(&[Property::Label(title)]);
            for item in items {
                let line = gtk4::Box::new(Orientation::Horizontal, GAP);
                let icon = crate::ic(&format!("side-{}", item.icon));
                icon.set_accessible_role(gtk4::AccessibleRole::Presentation);
                let label = gtk4::Label::builder().label(item.name).xalign(0.0).hexpand(true).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
                line.append(&icon);
                line.append(&label);
                let row = gtk4::ListBoxRow::builder().child(&line).build();
                row.update_property(&[Property::Label(item.name)]);
                list.append(&row);
                rows.push(Row { id: item.id, name: item.name, row, line, icon, number: RefCell::new(None) });
            }
            list
        };
        let lists = [list(above), list(below)];
        let space = gtk4::Box::builder().vexpand(true).accessible_role(gtk4::AccessibleRole::Presentation).build();
        let line = gtk4::Box::builder().css_classes(["side-line"]).accessible_role(gtk4::AccessibleRole::Presentation).build();
        let pages = gtk4::Box::new(Orientation::Vertical, 0);
        pages.append(&lists[0]);
        pages.append(&space);
        pages.append(&line);
        pages.append(&lists[1]);
        let scroll = gtk4::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk4::PolicyType::Never).margin_top(UNDER_TITLE).child(&pages).build();

        let column = gtk4::Box::new(Orientation::Vertical, 0);
        column.append(&handle);
        column.append(&scroll);
        let foot = gtk4::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End)
            .margin_start(SIDE + PAD).margin_end(SIDE + PAD).margin_bottom(UNDER_FOOT).build();
        foot.add_css_class("side-foot");

        let root: Fit = glib::Object::new();
        root.add_css_class("nizho-sidebar");
        {
            use gtk4::subclass::prelude::ObjectSubclassIsExt;
            let imp = root.imp();
            column.set_parent(&root);
            foot.set_parent(&root);
            imp.column.replace(Some(column.upcast()));
            imp.foot.replace(Some(foot.clone()));
            imp.rows.replace(rows.iter().map(|r| r.row.clone()).collect());
        }

        let bar = SideBar { inner: Rc::new(Inner { root, controls, lists, space, rows, foot, provider, width_changed: RefCell::new(None) }) };
        bar.follow_text();
        if let Some(settings) = gtk4::Settings::default() {
            for what in ["gtk-font-name", "gtk-xft-dpi"] {
                let weak = Rc::downgrade(&bar.inner);
                settings.connect_notify_local(Some(what), move |_, _| {
                    if let Some(inner) = weak.upgrade() {
                        SideBar { inner }.follow_text();
                    }
                });
            }
        }
        bar.move_by_keys();
        bar
    }

    /// GTK's own arrow keys choose the row they land on and stop at the end of a list. Here they
    /// move the ring only, through both groups, and the open page stays marked.
    fn move_by_keys(&self) {
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(&self.inner);
        keys.connect_key_pressed(move |_, key, _, held| {
            let Some(inner) = weak.upgrade() else { return glib::Propagation::Proceed };
            if !(held & gtk4::accelerator_get_default_mod_mask()).is_empty() {
                return glib::Propagation::Proceed;
            }
            let Some(from) = inner.rows.iter().position(|r| r.row.has_focus()) else { return glib::Propagation::Proceed };
            if matches!(key, gdk::Key::space | gdk::Key::KP_Space) {
                inner.rows[from].row.activate();
                return glib::Propagation::Stop;
            }
            let can_open: Vec<bool> = inner.rows.iter().map(|r| r.row.is_sensitive()).collect();
            let Some(to) = next_row(key, from, &can_open) else { return glib::Propagation::Proceed };
            inner.rows[to].row.grab_focus();
            glib::Propagation::Stop
        });
        self.inner.root.add_controller(keys);
    }

    pub fn widget(&self) -> &Fit {
        &self.inner.root
    }

    /// Marks the row of the page that is open.
    pub fn select(&self, id: usize) {
        for list in &self.inner.lists {
            let row = self.inner.rows.iter().find(|r| r.id == id).map(|r| &r.row).filter(|r| r.is_ancestor(list));
            list.select_row(row);
        }
    }

    /// Called with the row's id on a click, Enter or Space.
    pub fn on_open(&self, open: impl Fn(usize) + 'static) {
        let open = Rc::new(open);
        for list in &self.inner.lists {
            let (weak, open) = (Rc::downgrade(&self.inner), open.clone());
            list.connect_row_activated(move |_, row| {
                let id = weak.upgrade().and_then(|i| i.rows.iter().find(|r| r.row == *row).map(|r| r.id));
                if let Some(id) = id {
                    open(id);
                }
            });
        }
    }

    pub fn set_can_open(&self, id: usize, can: bool) {
        if let Some(row) = self.inner.rows.iter().find(|r| r.id == id) {
            row.row.set_sensitive(can);
        }
    }

    /// How many updates wait, at the end of a row; none is not shown.
    pub fn set_updates(&self, id: usize, updates: usize) {
        let Some(row) = self.inner.rows.iter().find(|r| r.id == id) else { return };
        if let Some(old) = row.number.take() {
            row.line.remove(&old);
        }
        if updates > 0 {
            let number = gtk4::Label::builder().label(updates.to_string()).css_classes(["side-number"]).build();
            row.line.append(&number);
            row.number.replace(Some(number));
        }
        row.row.update_property(&[Property::Label(&spoken(row.name, updates))]);
    }

    /// The quiet last line; it shows only in a window high enough for it.
    pub fn set_foot(&self, text: &str) {
        self.inner.foot.set_text(text);
    }

    /// The bar is the whole window, or stands beside a page.
    pub fn set_folded(&self, folded: bool) {
        self.inner.controls.set_visible(folded);
        // Alone in the window, the rows are one list.
        self.inner.space.set_vexpand(!folded);
        if folded { self.inner.root.add_css_class("folded") } else { self.inner.root.remove_css_class("folded") }
    }

    /// Called with the bar's width now, and again when the desktop's text size changes.
    pub fn on_width(&self, call: impl Fn(i32) + 'static) {
        call(width(text_size()));
        self.inner.width_changed.replace(Some(Box::new(call)));
    }

    fn follow_text(&self) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let inner = &self.inner;
        let text = text_size();
        if inner.root.imp().text.replace(text) == text {
            return;
        }
        inner.provider.load_from_data(&css(text));
        for row in &inner.rows {
            row.icon.set_pixel_size(icon_size(text));
        }
        if let Some(call) = inner.width_changed.borrow().as_ref() {
            call(width(text));
        }
        inner.root.queue_resize();
    }
}

#[cfg(test)]
#[path = "side_bar_tests.rs"]
mod tests;
