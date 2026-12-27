//! The first page: one lead app, four picture cards, a row of logos and what was updated
//! lately. Before Flathub's list has arrived, the lead and nine picks stand where they will
//! stay, so that nothing moves when it does.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gdk, gdk_pixbuf, glib};
use libadwaita as adw;

use crate::art::{Kind, Picture, STAND_IN};
use crate::catalog::{self, App, Lead, Pick};
use crate::{app_page, first_sentence, icon_dirs, label, picks_page, Load, S};

/// Window widths the page is drawn for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Size {
    /// Over 1600.
    Big,
    #[default]
    Small,
    /// Under 1000.
    Narrow,
    /// Under 700: the lead loses its picture.
    Tiny,
}

/// The measures of one size, in logical pixels.
struct Measures {
    side: i32,
    margin: i32,
    /// From the header bar to the lead.
    top: i32,
    lead_h: i32,
    pad: i32,
    icon: i32,
    note: i32,
    after_lead: i32,
    before_cards: i32,
    cards: usize,
    shot_h: i32,
    logos: usize,
    logo: i32,
    after_cards: i32,
    after_logos: i32,
    columns: i32,
}

fn measures(size: Size) -> Measures {
    let big = Measures {
        side: 260,
        margin: 40,
        top: 8,
        lead_h: 428,
        pad: 48,
        icon: 96,
        note: 330,
        after_lead: 28,
        before_cards: 14,
        cards: 4,
        shot_h: 200,
        logos: 10,
        logo: 64,
        after_cards: 28,
        after_logos: 35,
        columns: 4,
    };
    let small = Measures {
        side: 228,
        margin: 28,
        top: 0,
        lead_h: 316,
        pad: 32,
        icon: 60,
        note: 270,
        after_lead: 20,
        before_cards: 10,
        cards: 3,
        shot_h: 160,
        logos: 7,
        logo: 56,
        after_cards: 18,
        after_logos: 32,
        columns: 3,
    };
    match size {
        Size::Big => big,
        Size::Small => small,
        Size::Narrow => Measures { cards: 2, logos: 4, columns: 2, ..small },
        Size::Tiny => Measures { margin: 16, lead_h: 220, pad: 16, cards: 2, logos: 4, columns: 2, ..small },
    }
}

/// The widest the page grows to, the sidebar included.
const MOST_WIDTH: i32 = 2200;
const LEAD_PICTURE: i32 = 984;

const CSS: &str = "
headerbar.al-top { min-height: 56px; }
.al-side row { min-height: 38px; margin: 0 12px 4px 12px; padding: 0 12px; border-radius: 8px; }
.al-side row:selected { background-color: @al_open; }
.al-side row:selected label { font-weight: 600; }
/* The stills set this page's plain words in 14 px; the desktop's default is a little larger. */
.al-side row, .al-show-all, entry.al-search, .al-status { font-size: 14px; }
.al-side row:disabled, .al-side row:disabled * { filter: none; }
.al-side row:disabled { opacity: 0.45; }
.al-side { background: transparent; padding: 0; }
.al-side-pane { background-color: @al_side; }
/* The line to the sidebar, on the page's first pixel so that nothing moves. */
.al-main { box-shadow: inset 1px 0 @border_ui; }
.al-side-title { font-size: 15px; font-weight: 600; }
entry.al-search { min-height: 34px; padding: 0 8px 0 13px; border: 1px solid @al_search; border-radius: 8px; background: @bg_base; box-shadow: none; }
entry.al-search:disabled { border-color: @border_ui; }
entry.al-search > image:first-child { -gtk-icon-size: 18px; margin-right: 4px; color: @text_lo; }
entry.al-search > text > placeholder { color: @text_lo; opacity: 1; }
entry.al-search:focus-within { outline: 2px solid @accent; outline-offset: 2px; }
.al-shot { background-color: @al_box; border-radius: 8px; }
.al-plain { padding: 0; min-height: 0; min-width: 0; background: none; box-shadow: none; border-radius: 8px; font-weight: 400; }
.al-plain:hover { background-color: alpha(@text_hi, 0.04); }
.al-plain:focus-visible, .al-lead button:focus-visible { outline: 2px solid @accent; outline-offset: 2px; }
.al-lead { border-radius: 12px; }
.al-lead-name { font-size: 36px; font-weight: 650; line-height: 44px; letter-spacing: -0.72px; }
.al-lead-about { font-size: 15px; line-height: 22px; }
.al-lead-note, .al-lead-credit { line-height: 20px; font-size: 14px; }
.al-lead-credit, .al-lead-credit label { font-size: 12px; line-height: 16px; font-weight: 400; text-decoration: none; }
.al-lead button.al-view { min-height: 36px; min-width: 112px; padding: 0; border-radius: 18px; box-shadow: none; font-size: 14px; font-weight: 600; }
.al-big .al-lead-name { font-size: 48px; line-height: 56px; letter-spacing: -0.96px; margin-top: -2px; margin-bottom: 2px; }
.al-big .al-lead-about { font-size: 18px; line-height: 26px; }
.al-big.al-lead button.al-view { min-height: 40px; border-radius: 20px; }
/* The label ends on the page's margin; the hover pill reaches past it. */
.al-show-all { font-weight: 500; padding-left: 10px; padding-right: 10px; margin-right: -10px; }
.al-section { font-size: 20px; font-weight: 600; line-height: 28px; }
.al-note { font-size: 14px; color: @text_lo; }
.al-item-name { font-size: 16px; font-weight: 600; line-height: 22px; }
.al-item-line { font-size: 14px; line-height: 20px; color: @text_lo; }
.al-logo-name { font-size: 14px; font-weight: 500; }
.al-recent-name { font-size: 14px; font-weight: 600; line-height: 20px; }
.al-recent-sum { font-size: 14px; line-height: 19px; color: @text_lo; }
.al-first-name { font-size: 16px; font-weight: 600; line-height: 24px; }
.al-big .al-first-name, .al-first-name.al-first-big { font-size: 18px; }
.al-wait { color: @accent; animation: al-turn 1s linear infinite; }
@keyframes al-turn { to { -gtk-icon-transform: rotate(1turn); } }
.al-outline { min-height: 30px; padding: 0 14px; background: none; box-shadow: inset 0 0 0 1px @border_emph; border-radius: 16px; }
";

thread_local! {
    static PROVIDER: gtk4::CssProvider = gtk4::CssProvider::new();
    /// The lead's colours, for Light and for Dark: background, text, grey text.
    static LEAD_COLOURS: RefCell<Option<[[String; 3]; 2]>> = const { RefCell::new(None) };
    static LEAD_ART: RefCell<Option<(PathBuf, crate::pictures::Art)>> = const { RefCell::new(None) };
}

fn restyle(dark: bool) {
    let (open, side, search, boxed) =
        if dark { ("#2a2d34", "@bg_sunken", "#767b83", "@bg_sunken") } else { ("#e6e9ed", "@bg_raised", "#8c929a", "@bg_raised") };
    let mut css = format!(
        "@define-color al_open {open};\n@define-color al_side {side};\n@define-color al_search {search};\n@define-color al_box {boxed};\n{CSS}"
    );
    LEAD_COLOURS.with(|c| {
        if let Some(both) = c.borrow().as_ref() {
            let [bg, on, lo] = &both[usize::from(dark)];
            css.push_str(&format!(
                ".al-lead {{ background-color: {bg}; color: {on}; }}\n\
                 .al-lead-note, .al-lead-credit, .al-lead-credit label {{ color: {lo}; }}\n\
                 .al-lead button.al-view {{ background-color: {on}; color: {bg}; }}\n\
                 .al-lead button.al-view label {{ color: {bg}; }}\n"
            ));
        }
    });
    PROVIDER.with(|p| p.load_from_data(&css));
}

/// Call once, after the shared look is in place.
pub fn style(display: &gdk::Display) {
    let manager = adw::StyleManager::default();
    restyle(manager.is_dark());
    PROVIDER.with(|p| gtk4::style_context_add_provider_for_display(display, p, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1));
    manager.connect_dark_notify(|m| restyle(m.is_dark()));
}

fn luminance(hex: &str) -> Option<f64> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let channel = |i: usize| {
        let c = f64::from(u8::from_str_radix(&h[i..i + 2], 16).ok()?) / 255.0;
        Some(if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
    };
    Some(0.2126 * channel(0)? + 0.7152 * channel(2)? + 0.0722 * channel(4)?)
}

fn contrast(a: &str, b: &str) -> f64 {
    match (luminance(a), luminance(b)) {
        (Some(a), Some(b)) => (a.max(b) + 0.05) / (a.min(b) + 0.05),
        _ => 0.0,
    }
}

/// The lead's colours in one look: the publisher's from Flathub's list where the text stays
/// readable on them (4.5:1), else the ones apps.json names. Nothing if neither does.
fn lead_colours(app: Option<&App>, lead: &Lead, dark: bool) -> Option<[String; 3]> {
    let scheme = if dark { "dark" } else { "light" };
    let on = if dark { "#ffffff" } else { "#111111" };
    let grey = &lead.text[usize::from(dark)];
    let listed = app.and_then(|a| a.brand.iter().find(|b| b.0 == scheme)).map(|b| b.1.as_str());
    [listed, Some(lead.colour[usize::from(dark)].as_str())]
        .into_iter()
        .flatten()
        .find(|bg| contrast(bg, on) >= 4.5 && contrast(bg, grey) >= 4.5)
        .map(|bg| [bg.to_string(), on.to_string(), grey.clone()])
}

/// A file that comes with App Library, under one of its icon directories.
fn shipped(dir: &str, id: &str) -> Option<PathBuf> {
    icon_dirs()
        .into_iter()
        .rev()
        .flat_map(|d| ["svg", "png", "jpg"].map(|e| d.join(dir).join(format!("{id}.{e}"))))
        .find(|p| p.is_file())
}

/// An app's icon: from Flathub's list, else the publisher's file that comes with App Library.
fn icon_file(app: Option<&App>, id: &str) -> Option<PathBuf> {
    app.and_then(|a| a.icon.clone()).or_else(|| shipped("apps", id))
}

/// The icon drawn at `size`, or the stand-in symbol.
fn icon_texture(file: Option<&PathBuf>, size: i32, scale: i32) -> Option<gdk::Texture> {
    let px = size * scale;
    let pixbuf = match file {
        Some(f) => gdk_pixbuf::Pixbuf::from_file_at_scale(f, px, px, true).ok(),
        None => shipped_symbol("package").and_then(|f| gdk_pixbuf::Pixbuf::from_file_at_scale(f, px, px, true).ok()),
    };
    pixbuf.map(|p| gdk::Texture::for_pixbuf(&p))
}

fn shipped_symbol(name: &str) -> Option<PathBuf> {
    icon_dirs().into_iter().rev().map(|d| d.join(format!("applib-{name}-symbolic.svg"))).find(|p| p.is_file())
}

fn icon(file: Option<&PathBuf>, size: i32, scale: i32) -> gtk4::Image {
    let i = match icon_texture(file, size, scale) {
        Some(t) => gtk4::Image::from_paintable(Some(&t)),
        None => gtk4::Image::from_icon_name("applib-package-symbolic"),
    };
    i.set_pixel_size(size);
    i.set_valign(gtk4::Align::Start);
    i.set_halign(gtk4::Align::Start);
    i.set_accessible_role(gtk4::AccessibleRole::Presentation);
    i
}

/// A label on one line, cut with an ellipsis, that never widens its column.
fn line(text: &str, class: &str) -> gtk4::Label {
    let l = label(text, &[class]);
    l.set_wrap(false);
    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    l.set_width_chars(1);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l
}

/// Text of at most `lines` lines that takes its width from the column.
fn lines(text: &str, class: &str, lines: i32) -> gtk4::Label {
    let l = label(text, &[class]);
    l.set_lines(lines);
    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    l.set_width_chars(1);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l.set_valign(gtk4::Align::Start);
    l
}

fn heading(text: &str) -> gtk4::Label {
    let l: gtk4::Label = glib::Object::builder().property("accessible-role", gtk4::AccessibleRole::Heading).build();
    l.set_text(text);
    l.set_xalign(0.0);
    l.add_css_class("al-section");
    l
}

fn plain(child: &impl IsA<gtk4::Widget>, said: &str) -> gtk4::Button {
    let b = gtk4::Button::new();
    b.add_css_class("al-plain");
    b.set_child(Some(child));
    b.update_property(&[gtk4::accessible::Property::Label(said)]);
    b
}

/// Opens the app's page, if the list holds it.
fn open_on_click(st: &S, button: &gtk4::Button, id: &str) {
    let weak = Rc::downgrade(st);
    let id = id.to_string();
    button.connect_clicked(move |_| {
        let Some(st) = weak.upgrade() else { return };
        let found = st.apps.borrow().iter().find(|a| a.id.eq_ignore_ascii_case(&id)).cloned();
        if let Some(a) = found {
            app_page(&st, &a);
        }
    });
}

/// The slots of one kind, in order.
fn placed(picks: &[Pick], slot: impl Fn(&Pick) -> Option<u32>) -> Vec<&Pick> {
    let mut v: Vec<&Pick> = picks.iter().filter(|p| slot(p).is_some()).collect();
    v.sort_by_key(|p| slot(p));
    v
}

struct LeadParts {
    widget: gtk4::Overlay,
    /// Hidden, its space kept, until the app's page can be opened.
    view: gtk4::Button,
}

fn lead(st: &S, size: Size, pick: &Pick, app: Option<&App>) -> Option<LeadParts> {
    let lead = pick.place.lead.as_ref()?;
    let both = [lead_colours(app, lead, false)?, lead_colours(app, lead, true)?];
    LEAD_COLOURS.with(|c| c.replace(Some(both)));
    restyle(adw::StyleManager::default().is_dark());

    let m = measures(size);
    let big = size == Size::Big;
    let scale = st.window.scale_factor();
    let base = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    base.set_size_request(-1, m.lead_h);
    base.add_css_class("al-lead");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    text.set_halign(gtk4::Align::Start);
    text.set_margin_start(m.pad);
    text.set_margin_end(m.pad);
    text.set_margin_top(if size == Size::Tiny { 12 } else { m.pad });
    base.append(&text);
    text.append(&icon(icon_file(app, &pick.id).as_ref(), m.icon, scale));
    let name = label(&pick.name, &["al-lead-name"]);
    name.set_margin_top(if big { 16 } else { 12 });
    text.append(&name);
    let about = label(&first_sentence(&pick.about), &["al-lead-about"]);
    about.set_margin_top(if big { 10 } else { 6 });
    text.append(&about);
    if size != Size::Tiny {
        let note = label(&lead.note, &["al-lead-note"]);
        // A label alone takes a whole line when there is room; the clamp holds the measure.
        let held = adw::Clamp::builder().maximum_size(m.note).tightening_threshold(m.note).child(&note).build();
        held.set_size_request(m.note, -1);
        held.set_halign(gtk4::Align::Start);
        held.set_margin_top(if big { 8 } else { 4 });
        text.append(&held);
    }
    let view = gtk4::Button::with_label("View app");
    view.add_css_class("al-view");
    view.set_halign(gtk4::Align::Start);
    view.set_margin_top(if size == Size::Tiny { 8 } else if big { 20 } else { 12 });
    open_on_click(st, &view, &pick.id);
    text.append(&view);

    let widget = gtk4::Overlay::new();
    widget.set_child(Some(&base));
    widget.add_css_class("al-lead");
    if big {
        widget.add_css_class("al-big");
    }
    let file = shipped("lead", &pick.id);
    if let (Some(file), false) = (file, size == Size::Tiny) {
        let known = LEAD_ART.with(|a| a.borrow().as_ref().filter(|a| a.0 == file).map(|a| a.1.clone()));
        let art = known.or_else(|| {
            let art = crate::pictures::art(gdk::Texture::from_file(&gtk4::gio::File::for_path(&file)).ok()?);
            LEAD_ART.with(|a| a.replace(Some((file.clone(), art.clone()))));
            Some(art)
        });
        if let Some(art) = art {
            let picture = Picture::new(Kind::Lead);
            picture.update_property(&[gtk4::accessible::Property::Label(&lead.alt)]);
            let (tw, th) = (art.texture.width(), art.texture.height());
            picture.set_art(art, false);
            widget.add_overlay(&picture);
            let (pad, note, height) = (m.pad, m.note, m.lead_h);
            widget.connect_get_child_position(move |o, child| {
                child.downcast_ref::<Picture>()?;
                let w = o.width();
                // Big: 984 wide, narrower just above 1600 so that the words stay clear of it.
                let wide = if big { LEAD_PICTURE.min(w - 2 * pad - note - 24) } else { w - 360 - pad };
                let wide = wide.max(0);
                let tall = lead_picture_height(wide, height - pad, tw, th);
                Some(gdk::Rectangle::new(w - pad - wide, height - tall, wide, tall))
            });
            let credit = gtk4::LinkButton::with_label(&lead.licence, &lead.credit);
            credit.add_css_class("al-plain");
            credit.add_css_class("al-lead-credit");
            credit.set_halign(gtk4::Align::Start);
            credit.set_valign(gtk4::Align::End);
            credit.set_margin_start(m.pad);
            credit.set_margin_bottom(if big { 10 } else { 8 });
            widget.add_overlay(&credit);
        }
    }
    Some(LeadParts { widget, view })
}

/// Under this width the whole window would be too small to make out, and it is cut instead.
const WHOLE_FROM: i32 = 400;

/// The picture runs to the lead's lower edge. Where its box is taller than the picture is
/// wide for, the box is lowered, so that the whole window shows and no side is cut off.
fn lead_picture_height(wide: i32, room: i32, texture_w: i32, texture_h: i32) -> i32 {
    let whole = (i64::from(wide) * i64::from(texture_h) / i64::from(texture_w.max(1))) as i32;
    if wide >= WHOLE_FROM {
        whole.min(room)
    } else {
        room
    }
}

/// "Picked by Nizho" and the grey words after it; the caller adds what stands at the right.
fn picked_heading() -> gtk4::Box {
    let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    h.append(&heading("Picked by Nizho"));
    let note = line("A selection, not an audit", "al-note");
    note.set_valign(gtk4::Align::Center);
    note.set_widget_name("selection");
    note.set_margin_top(2);
    h.append(&note);
    h
}

fn show_all(st: &S) -> gtk4::Button {
    let text = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    text.append(&gtk4::Label::new(Some(&format!("Show all {}", st.picks.len()))));
    text.append(&crate::ic("caret-right"));
    let b = gtk4::Button::new();
    b.set_child(Some(&text));
    b.add_css_class("flat");
    b.add_css_class("al-all");
    b.add_css_class("al-show-all");
    b.set_valign(gtk4::Align::Center);
    let weak = Rc::downgrade(st);
    b.connect_clicked(move |_| {
        if let Some(st) = weak.upgrade() {
            picks_page(&st);
        }
    });
    b
}

/// Equal columns on whole pixels; what the division leaves over stays at the end of the row.
fn row(spacing: i32) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    b.set_layout_manager(Some(crate::columns::Even::new(spacing)));
    b
}

/// The picture cards, up to four, and what asks for their pictures; nothing else does.
fn cards(st: &S, size: Size, apps: &[App]) -> (gtk4::Box, impl Fn() + 'static) {
    let m = measures(size);
    let scale = st.window.scale_factor();
    let all = placed(&st.picks, |p| p.place.card);
    let shots: Vec<Option<String>> = all
        .iter()
        .map(|p| {
            let app = crate::find(apps, &p.id)?;
            app.shots.get(p.place.shot as usize - 1)?.clone()
        })
        .collect();
    // Nothing else stays in the cache.
    st.pictures.prune(&shots.iter().flatten().map(String::as_str).collect::<Vec<_>>());
    let grid = row(24);
    let mut asked: Vec<(String, glib::WeakRef<Picture>, Option<gdk::Texture>)> = Vec::new();
    // A card this width has no room for is not drawn, and its picture is not asked for.
    for (pick, shot) in all.iter().zip(&shots).take(m.cards) {
        let app = crate::find(apps, &pick.id);
        let file = icon_file(app, &pick.id);
        let stand_in = icon_texture(file.as_ref(), STAND_IN, scale);
        let picture = Picture::new(Kind::Shot);
        picture.set_size_request(-1, m.shot_h);
        match shot {
            Some(url) => match st.pictures.known(url) {
                Some(Some(art)) => picture.set_art(art, false),
                Some(None) => picture.set_stand_in(stand_in),
                None => asked.push((url.clone(), picture.downgrade(), stand_in)),
            },
            None => picture.set_stand_in(stand_in),
        }
        let about = first_sentence(&pick.about);
        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        column.append(&picture);
        let under = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        under.append(&icon(file.as_ref(), 44, scale));
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        words.set_margin_top(2);
        words.set_spacing(1);
        words.append(&line(&pick.name, "al-item-name"));
        words.append(&lines(&about, "al-item-line", 2));
        under.append(&words);
        column.append(&under);
        let b = plain(&column, &format!("{}. {about}", pick.name));
        b.set_valign(gtk4::Align::Start);
        open_on_click(st, &b, &pick.id);
        grid.append(&b);
    }
    let (loader, asked) = (st.pictures.clone(), RefCell::new(asked));
    let ask = move || {
        for (url, weak, stand_in) in asked.take() {
            loader.get(&url, move |art| {
                let Some(picture) = weak.upgrade() else { return };
                match art {
                    Some(art) => picture.set_art(art.clone(), true),
                    None => picture.set_stand_in(stand_in.clone()),
                }
            });
        }
    };
    (grid, ask)
}

fn logos(st: &S, size: Size, apps: &[App]) -> gtk4::Box {
    let m = measures(size);
    let scale = st.window.scale_factor();
    let grid = row(0);
    for pick in placed(&st.picks, |p| p.place.row).into_iter().take(m.logos) {
        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 9);
        let file = icon_file(crate::find(apps, &pick.id), &pick.id);
        let logo = Picture::new(Kind::Logo);
        logo.set_size_request(m.logo, m.logo);
        logo.set_halign(gtk4::Align::Start);
        if let Some(t) = icon_texture(file.as_ref(), m.logo, scale) {
            logo.set_art(crate::pictures::art(t), false);
        }
        column.append(&logo);
        column.append(&line(&pick.name, "al-logo-name"));
        let b = plain(&column, &pick.name);
        open_on_click(st, &b, &pick.id);
        grid.append(&b);
    }
    grid
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Said beside "Recently updated" when the list on screen is more than two days old.
fn list_age(written: i64, now: i64) -> Option<String> {
    if now - written <= 2 * 86400 {
        return None;
    }
    let day = glib::DateTime::from_unix_local(written).ok()?;
    let month = MONTHS.get(usize::try_from(day.month() - 1).ok()?)?;
    Some(format!("From Flathub's list of {} {month}", day.day_of_month()))
}

/// Verified publishers' apps, newest release first; no picks, nothing without an icon and
/// nothing dated in the future.
fn recent<'a>(apps: &'a [App], picks: &[Pick], now: i64, most: usize) -> Vec<&'a App> {
    let mut v: Vec<&App> = apps
        .iter()
        .filter(|a| a.verified && a.icon.is_some() && a.released > 0 && a.released <= now)
        .filter(|a| !picks.iter().any(|p| p.id.eq_ignore_ascii_case(&a.id)))
        .collect();
    v.sort_by_key(|a| -a.released);
    v.truncate(most);
    v
}

fn recently(st: &S, size: Size, apps: &[App], body: &gtk4::Box) {
    let m = measures(size);
    let scale = st.window.scale_factor();
    let now = glib::DateTime::now_utc().map(|t| t.to_unix()).unwrap_or(0);
    let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    h.set_margin_top(m.after_logos);
    h.set_margin_bottom(16);
    h.append(&heading("Recently updated"));
    let note = line("Publisher verified by Flathub, newest first", "al-note");
    note.set_valign(gtk4::Align::Center);
    h.append(&note);
    if let Some(age) = st.list_written.get().and_then(|w| list_age(w, now)) {
        let l = gtk4::Label::new(Some(&age));
        l.add_css_class("al-note");
        h.append(&l);
    }
    body.append(&h);
    let grid = gtk4::Grid::new();
    grid.set_column_homogeneous(true);
    grid.set_column_spacing(24);
    for (i, a) in recent(apps, &st.picks, now, m.columns as usize * 3).into_iter().enumerate() {
        let item = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        item.append(&icon(a.icon.as_ref(), 44, scale));
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        words.set_margin_top(1);
        words.append(&line(&a.name, "al-recent-name"));
        words.append(&lines(&a.summary, "al-recent-sum", 3));
        item.append(&words);
        let b = plain(&item, &format!("{}. {}", a.name, a.summary));
        b.set_size_request(-1, 86);
        open_on_click(st, &b, &a.id);
        grid.attach(&b, i as i32 % m.columns, i as i32 / m.columns, 1, 1);
    }
    body.append(&grid);
}

/// What stands at the right of "Picked by Nizho" until the list is here.
fn waiting(st: &S, at: &gtk4::Box) {
    while let Some(c) = at.first_child() {
        at.remove(&c);
    }
    match &*st.load.borrow() {
        Load::Ready => at.append(&show_all(st)),
        Load::Loading => {
            let status: gtk4::Box = glib::Object::builder()
                .property("accessible-role", gtk4::AccessibleRole::Status)
                .property("spacing", 8)
                .build();
            let turn = gtk4::Image::from_icon_name("applib-circle-notch-symbolic");
            turn.set_pixel_size(18);
            turn.add_css_class("al-wait");
            status.append(&turn);
            status.append(&gtk4::Label::new(Some("Getting the list of apps from Flathub…")));
            let then = gtk4::Label::new(Some("Search and app pages open when it arrives."));
            then.add_css_class("al-note");
            status.append(&then);
            status.add_css_class("al-status");
            at.append(&status);
        }
        Load::Failed(why) => {
            let said = label("Couldn't get the list of apps from Flathub. Check the internet connection and try again.", &[]);
            said.set_accessible_role(gtk4::AccessibleRole::Status);
            said.set_tooltip_text(Some(why));
            said.set_xalign(1.0);
            at.append(&said);
            let retry = gtk4::Button::with_label("Try again");
            retry.add_css_class("al-outline");
            retry.set_valign(gtk4::Align::Center);
            let weak = Rc::downgrade(st);
            retry.connect_clicked(move |_| {
                let Some(st) = weak.upgrade() else { return };
                // Not from inside the button's own handler: the button goes away.
                glib::idle_add_local_once(move || crate::try_again(&st));
            });
            at.append(&retry);
        }
    }
}

/// The first opening: nine picks that open nothing yet.
fn first_opening(st: &S, size: Size, body: &gtk4::Box, view: Option<gtk4::Button>) {
    let big = size == Size::Big;
    let m = measures(size);
    let scale = st.window.scale_factor();
    let h = picked_heading();
    h.set_margin_top(m.after_lead);
    let note = h.last_child();
    let right = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    right.set_halign(gtk4::Align::End);
    h.append(&right);
    body.append(&h);

    let grid = gtk4::Grid::new();
    grid.set_column_homogeneous(true);
    grid.set_row_homogeneous(true);
    grid.set_column_spacing(24);
    grid.set_margin_top(m.before_cards);
    grid.set_vexpand(true);
    // The three rows share the window down to 12 px from its edge.
    body.set_margin_bottom(12);
    let across = if matches!(size, Size::Narrow | Size::Tiny) { m.columns } else { 3 };
    let z = if big { 104 } else { 72 };
    let mut buttons = Vec::new();
    for (i, pick) in placed(&st.picks, |p| p.place.first).into_iter().enumerate() {
        let item = gtk4::Box::new(gtk4::Orientation::Horizontal, if big { 24 } else { 16 });
        item.set_valign(gtk4::Align::Center);
        item.append(&icon(shipped("apps", &pick.id).as_ref(), z, scale));
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, if big { 3 } else { 4 });
        words.set_margin_top(if big { 20 } else { 14 });
        words.set_valign(gtk4::Align::Start);
        let name = line(&pick.name, "al-first-name");
        if big {
            name.add_css_class("al-first-big");
        }
        words.append(&name);
        let about = if big { first_sentence(&pick.about) } else { pick.place.short.clone() };
        words.append(&lines(&about, "al-item-line", 2));
        item.append(&words);
        let b = plain(&item, &format!("{}. {about}", pick.name));
        b.set_can_target(false);
        b.set_focusable(false);
        open_on_click(st, &b, &pick.id);
        grid.attach(&b, i as i32 % across, i as i32 / across, 1, 1);
        buttons.push(b);
    }
    body.append(&grid);

    if let Some(v) = &view {
        v.set_opacity(0.0);
        v.set_sensitive(false);
    }
    let weak = Rc::downgrade(st);
    let update = move || {
        let Some(st) = weak.upgrade() else { return };
        waiting(&st, &right);
        // The failure's sentence takes the line in a small window.
        let failed = matches!(*st.load.borrow(), Load::Failed(_));
        if let Some(note) = &note {
            note.set_visible(!(failed && size != Size::Big));
        }
        right.set_hexpand(failed && size != Size::Big);
        if matches!(*st.load.borrow(), Load::Ready) {
            for b in &buttons {
                b.set_can_target(true);
                b.set_focusable(true);
            }
            if let Some(v) = &view {
                v.set_opacity(1.0);
                v.set_sensitive(true);
            }
        }
    };
    update();
    st.on_list.replace(Some(Rc::new(update)));
}

pub fn page(st: &S) -> adw::NavigationPage {
    let size = st.size.get();
    let m = measures(size);
    let ready = matches!(*st.load.borrow(), Load::Ready);
    st.on_list.replace(None);
    let apps = st.apps.borrow().clone();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.set_margin_top(m.top);
    body.set_margin_bottom(32);
    body.set_margin_start(m.margin);
    body.set_margin_end(m.margin);
    body.set_vexpand(true);
    if size == Size::Big {
        body.add_css_class("al-big");
    }

    let lead_pick = st.picks.iter().find(|p| p.place.lead.is_some());
    let parts = lead_pick.and_then(|p| lead(st, size, p, crate::find(&apps, &p.id)));
    let view = parts.map(|p| {
        body.append(&p.widget);
        p.view
    });

    let mut ask = None;
    if ready {
        if !st.picks.is_empty() {
            let h = picked_heading();
            h.set_margin_top(m.after_lead);
            h.set_margin_bottom(m.before_cards);
            h.append(&show_all(st));
            body.append(&h);
            let (row, asks) = cards(st, size, &apps);
            body.append(&row);
            ask = Some(asks);
            let l = logos(st, size, &apps);
            l.set_margin_top(m.after_cards);
            body.append(&l);
        }
        recently(st, size, &apps, &body);
    } else if catalog::locate().is_some() && matches!(*st.load.borrow(), Load::Loading) {
        // The list is on this computer and is being read: a moment, then the whole page.
        if let Some(v) = &view {
            v.set_opacity(0.0);
            v.set_sensitive(false);
        }
        let h = picked_heading();
        h.set_margin_top(m.after_lead);
        body.append(&h);
    } else if !st.picks.is_empty() {
        first_opening(st, size, &body, view);
    }

    let sc = gtk4::ScrolledWindow::new();
    sc.set_hscrollbar_policy(gtk4::PolicyType::Never);
    sc.set_child(Some(&body));
    sc.update_property(&[gtk4::accessible::Property::Label("Explore")]);
    // A very wide window: the page stops growing and stays left.
    let weak = body.downgrade();
    sc.hadjustment().connect_page_size_notify(move |a| {
        let spare = (a.page_size() as i32 - (MOST_WIDTH - m.side)).max(0);
        let weak = weak.clone();
        glib::idle_add_local_once(move || {
            if let Some(body) = weak.upgrade() {
                body.set_margin_end(m.margin + spare);
            }
        });
    });
    let page = adw::NavigationPage::new(&sc, "Explore");
    page.set_tag(Some("explore"));
    if let Some(ask) = ask {
        // Only once this page is the one on screen: it is also put under an app's page that
        // was opened by name, and then nobody has seen it.
        let (nav, ask) = (st.nav.downgrade(), Rc::new(ask));
        page.connect_showing(move |page| {
            let (nav, page, ask) = (nav.clone(), page.downgrade(), ask.clone());
            glib::idle_add_local_once(move || {
                if nav.upgrade().and_then(|n| n.visible_page()).is_some_and(|p| Some(p) == page.upgrade()) {
                    ask();
                }
            });
        });
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead() -> Lead {
        catalog::parse_picks(include_str!("../data/apps.json.example"))
            .into_iter()
            .find_map(|p| p.place.lead)
            .unwrap()
    }

    #[test]
    fn the_lead_text_is_readable_on_its_colours() {
        for dark in [false, true] {
            let [bg, on, lo] = lead_colours(None, &lead(), dark).unwrap();
            assert!(contrast(&bg, &on) >= 4.5 && contrast(&bg, &lo) >= 4.5, "{bg}");
        }
    }

    #[test]
    fn a_publishers_colour_that_hides_the_text_is_not_used() {
        let mut app = App { brand: vec![("light".into(), "#101010".into())], ..App::default() };
        assert_eq!(lead_colours(Some(&app), &lead(), false).unwrap()[0], "#f4e4cb");
        app.brand = vec![("light".into(), "#eeeeee".into())];
        assert_eq!(lead_colours(Some(&app), &lead(), false).unwrap()[0], "#eeeeee");
        app.brand = vec![("light".into(), "red; } * { color: red".into())];
        assert_eq!(lead_colours(Some(&app), &lead(), false).unwrap()[0], "#f4e4cb");
    }

    #[test]
    fn the_leads_picture_keeps_its_sides() {
        // Window widths 1920, 1366, 1240 and 1096, then one too narrow for the whole window.
        for (wide, room, tall) in [(984, 380, 380), (690, 284, 284), (564, 284, 284), (420, 284, 236), (323, 284, 284)] {
            assert_eq!(lead_picture_height(wide, room, 1920, 1080), tall, "{wide}");
        }
    }

    #[test]
    fn an_old_list_is_dated() {
        let day = 86400;
        // 21 December 2026, noon UTC.
        let written = 1_797_854_400;
        assert_eq!(list_age(written, written + 2 * day), None);
        assert_eq!(list_age(written, written + 3 * day).unwrap(), "From Flathub's list of 21 December");
    }

    #[test]
    fn recently_updated_leaves_out_picks_and_future_dates() {
        let app = |id: &str, released: i64| App {
            id: id.into(),
            released,
            verified: true,
            icon: Some("x".into()),
            ..App::default()
        };
        let apps = [app("a.old", 10), app("a.new", 20), app("a.future", 99), app("a.pick", 30)];
        let picks = [Pick { id: "a.Pick".into(), ..Pick::default() }];
        let ids: Vec<&str> = recent(&apps, &picks, 50, 9).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["a.new", "a.old"]);
    }
}
