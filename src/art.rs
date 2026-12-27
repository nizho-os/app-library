//! A picture drawn on whole device pixels: a screenshot in its box, the lead's picture, or a
//! logo with its empty margin taken off the left.

use std::cell::{Cell, RefCell};

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gdk, glib, graphene, gsk};

use crate::pictures::Art;

const FADE_MS: f64 = 150.0;
const RADIUS: f32 = 8.0;
/// The icon that stands in for a picture that did not arrive.
pub const STAND_IN: i32 = 96;

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Kind {
    /// A picture card: rounded, with a 1 px edge, cut from the top.
    #[default]
    Shot,
    /// The lead's picture: its two upper corners rounded, no edge.
    Lead,
    /// The drawing's left edge on the widget's left edge.
    Logo,
}

/// Pictures are drawn smaller than they are; without the smaller copies of trilinear
/// filtering, their thin lines break up.
fn shrunk(snapshot: &gtk4::Snapshot, texture: &gdk::Texture, to: &graphene::Rect) {
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Trilinear, to);
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Picture {
        pub kind: Cell<Kind>,
        pub art: RefCell<Option<Art>>,
        pub stand_in: RefCell<Option<gdk::Texture>>,
        pub alpha: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "NizhoPicture";
        type Type = super::Picture;
        type ParentType = gtk4::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk4::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Picture {}

    impl WidgetImpl for Picture {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            // The real scale, 1.5 included; scale_factor() would round it up to 2.
            // Read as a property: the method needs a newer GTK than this app asks for.
            let surface = widget.native().and_then(|n| n.surface());
            let scale = surface.filter(|s| s.find_property("scale").is_some()).map_or(widget.scale_factor() as f64, |s| s.property::<f64>("scale")) as f32;
            let snap = |v: f32| (v * scale).round() / scale;
            let kind = self.kind.get();
            if kind == Kind::Logo {
                if let Some(art) = self.art.borrow().as_ref() {
                    // The texture is square, `h` on a side once drawn.
                    let z = h / art.texture.height() as f32;
                    shrunk(snapshot, &art.texture, &graphene::Rect::new(-snap(art.ink.0 * z), 0.0, art.texture.width() as f32 * z, h));
                }
                return;
            }
            let bounds = graphene::Rect::new(0.0, 0.0, w, h);
            let corner = graphene::Size::new(RADIUS, RADIUS);
            let low = if kind == Kind::Lead { graphene::Size::zero() } else { corner };
            let round = gsk::RoundedRect::new(bounds, corner, corner, low, low);
            snapshot.push_rounded_clip(&round);
            if let Some(art) = self.art.borrow().as_ref() {
                let (x, y, iw, ih) = art.ink;
                let z = (w / iw).max(h / ih);
                let to = graphene::Rect::new(
                    snap((w - iw * z) / 2.0 - x * z),
                    snap(-y * z),
                    art.texture.width() as f32 * z,
                    art.texture.height() as f32 * z,
                );
                snapshot.push_opacity(self.alpha.get());
                shrunk(snapshot, &art.texture, &to);
                snapshot.pop();
            } else if let Some(icon) = self.stand_in.borrow().as_ref() {
                let s = (STAND_IN as f32).min(h);
                shrunk(snapshot, icon, &graphene::Rect::new(snap((w - s) / 2.0), snap((h - s) / 2.0), s, s));
            }
            snapshot.pop();
            if kind == Kind::Shot {
                let ink = if libadwaita::StyleManager::default().is_dark() { 1.0 } else { 0.0 };
                let edge = gdk::RGBA::new(ink, ink, ink, 0.16);
                snapshot.append_border(&round, &[1.0; 4], &[edge; 4]);
            }
        }
    }
}

glib::wrapper! {
    pub struct Picture(ObjectSubclass<imp::Picture>) @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Picture {
    pub fn new(kind: Kind) -> Picture {
        // The lead's picture is read out; a card's and a logo's stand beside their app's name.
        let role = if kind == Kind::Lead { gtk4::AccessibleRole::Img } else { gtk4::AccessibleRole::Presentation };
        let p: Picture = glib::Object::builder().property("accessible-role", role).build();
        p.imp().kind.set(kind);
        p.imp().alpha.set(1.0);
        if kind == Kind::Shot {
            p.add_css_class("al-shot");
        }
        p
    }

    /// Shows the picture, fading it in when it arrives after the box was already on screen.
    /// The box never changes size.
    pub fn set_art(&self, art: Art, fade: bool) {
        let imp = self.imp();
        imp.art.replace(Some(art));
        let animate = fade && self.is_mapped() && self.settings().is_gtk_enable_animations();
        imp.alpha.set(if animate { 0.0 } else { 1.0 });
        if animate {
            let start = Cell::new(None);
            self.add_tick_callback(move |p, clock| {
                let from = start.get().unwrap_or_else(|| clock.frame_time());
                start.set(Some(from));
                let at = ((clock.frame_time() - from) as f64 / 1000.0 / FADE_MS).min(1.0);
                p.imp().alpha.set(at);
                p.queue_draw();
                if at < 1.0 {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
        self.queue_draw();
    }

    pub fn set_stand_in(&self, icon: Option<gdk::Texture>) {
        self.imp().stand_in.replace(icon);
        self.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a display; run alone"]
    fn a_picture_fades_in_and_does_not_where_animations_are_off() {
        libadwaita::init().expect("a display");
        let texture = gdk::MemoryTexture::new(2, 2, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_static(&[200; 16]), 8);
        let art = crate::pictures::art(texture.upcast());
        let picture = Picture::new(Kind::Shot);
        picture.set_size_request(200, 100);
        let window = gtk4::Window::builder().child(&picture).build();
        window.present();
        let run = |ms: u64| {
            let mut seen = Vec::new();
            let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < until {
                glib::MainContext::default().iteration(false);
                let now = picture.imp().alpha.get();
                if seen.last() != Some(&now) {
                    seen.push(now);
                }
            }
            seen
        };
        run(500);
        picture.settings().set_gtk_enable_animations(true);
        picture.set_art(art.clone(), true);
        let seen = run(600);
        assert!(seen.len() > 3 && seen[0] == 0.0 && seen.last() == Some(&1.0) && seen.is_sorted(), "{seen:?}");
        // Already known when the page is drawn: at once.
        picture.set_art(art.clone(), false);
        assert_eq!(run(300), [1.0]);
        picture.settings().set_gtk_enable_animations(false);
        picture.set_art(art, true);
        assert_eq!(run(300), [1.0]);
        window.destroy();
    }
}
