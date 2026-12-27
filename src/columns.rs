//! The two columns of an app's page. Its four blocks are, in order: the facts, what it can
//! reach, About, and the source line. A narrow page stacks them in that order; a wide one puts
//! "what it can reach" on the left and the other three beside it.

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{glib, Orientation, SizeRequestMode, Widget};

const GAP: i32 = 40;
/// Two columns from this width: a 1400 px window less the sidebar and margins.
const WIDE: i32 = 1060;

/// Where each block goes: x, y and width, and the height of the whole.
fn place(width: i32, height_of: impl Fn(usize, i32) -> i32) -> ([(i32, i32, i32); 4], i32) {
    let mut at = [(0, 0, width); 4];
    if width < WIDE {
        let mut y = 0;
        for (i, a) in at.iter_mut().enumerate() {
            a.1 = y;
            y += height_of(i, width);
        }
        return (at, y);
    }
    let main = (width - GAP) * 3 / 5;
    let side = width - GAP - main;
    at[1] = (0, 0, main);
    let mut y = 0;
    for i in [2, 0, 3] {
        at[i] = (main + GAP, y, side);
        y += height_of(i, side);
    }
    (at, y.max(height_of(1, main)))
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PageLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for PageLayout {
        const NAME: &'static str = "NizhoAppPageLayout";
        type Type = super::PageLayout;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for PageLayout {}

    impl LayoutManagerImpl for PageLayout {
        fn request_mode(&self, _widget: &Widget) -> SizeRequestMode {
            SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &Widget, orientation: Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let blocks = blocks(widget);
            let min = blocks.iter().map(|b| b.measure(Orientation::Horizontal, -1).0).max().unwrap_or(0);
            if orientation == Orientation::Horizontal {
                return (min, min, -1, -1);
            }
            let (_, height) = place(for_size.max(min), |i, w| height(&blocks, i, w));
            (height, height, -1, -1)
        }

        fn allocate(&self, widget: &Widget, width: i32, _height: i32, _baseline: i32) {
            let blocks = blocks(widget);
            let (at, _) = place(width, |i, w| height(&blocks, i, w));
            for (i, b) in blocks.iter().enumerate().take(4) {
                let (x, y, w) = at[i];
                b.size_allocate(&gtk4::Allocation::new(x, y, w, height(&blocks, i, w)), -1);
            }
        }
    }

    fn blocks(widget: &Widget) -> Vec<Widget> {
        std::iter::successors(widget.first_child(), |c| c.next_sibling()).collect()
    }

    fn height(blocks: &[Widget], i: usize, width: i32) -> i32 {
        blocks.get(i).map_or(0, |b| b.measure(Orientation::Vertical, width).1)
    }
}

glib::wrapper! {
    pub struct PageLayout(ObjectSubclass<imp::PageLayout>) @extends gtk4::LayoutManager;
}

pub fn app_columns(facts: &gtk4::Box, reach: &gtk4::Box, about: &gtk4::Box, source: &gtk4::Box) -> gtk4::Box {
    let b = gtk4::Box::new(Orientation::Vertical, 0);
    b.set_layout_manager(Some(glib::Object::new::<PageLayout>()));
    for block in [facts, reach, about, source] {
        b.append(block);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_column_under_1400_and_two_above() {
        let tall = |i: usize, _| [50, 400, 200, 30][i];
        let (at, h) = place(1366 - 340, tall);
        assert_eq!(at.map(|a| (a.0, a.1)), [(0, 0), (0, 50), (0, 450), (0, 650)]);
        assert_eq!(h, 680);
        let (at, h) = place(1920 - 340, tall);
        assert_eq!(at, [(964, 200, 616), (0, 0, 924), (964, 0, 616), (964, 250, 616)]);
        assert_eq!(h, 400);
    }
}

/// Width and left edge of column `i` of `n` in a row `width` wide.
fn even(width: i32, n: i32, gap: i32, i: i32) -> (i32, i32) {
    let w = (width - gap * (n - 1)).max(0) / n.max(1);
    (i * (w + gap), w)
}

mod row {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    pub struct Even {
        pub gap: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Even {
        const NAME: &'static str = "NizhoEvenRowLayout";
        type Type = super::Even;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for Even {}

    impl LayoutManagerImpl for Even {
        fn request_mode(&self, _widget: &Widget) -> SizeRequestMode {
            SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &Widget, orientation: Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let all = children(widget);
            let (n, gap) = (all.len() as i32, self.gap.get());
            if n == 0 {
                return (0, 0, -1, -1);
            }
            if orientation == Orientation::Horizontal {
                let (min, natural) = all
                    .iter()
                    .map(|c| c.measure(orientation, -1))
                    .fold((0, 0), |a, m| (a.0.max(m.0), a.1.max(m.1)));
                return (min * n + gap * (n - 1), natural * n + gap * (n - 1), -1, -1);
            }
            let wide = if for_size < 0 { -1 } else { even(for_size, n, gap, 0).1 };
            let (min, natural) =
                all.iter().map(|c| c.measure(orientation, wide)).fold((0, 0), |a, m| (a.0.max(m.0), a.1.max(m.1)));
            (min, natural, -1, -1)
        }

        fn allocate(&self, widget: &Widget, width: i32, height: i32, _baseline: i32) {
            let all = children(widget);
            let mirrored = widget.direction() == gtk4::TextDirection::Rtl;
            for (i, c) in all.iter().enumerate() {
                let (x, w) = even(width, all.len() as i32, self.gap.get(), i as i32);
                let x = if mirrored { width - x - w } else { x };
                c.size_allocate(&gtk4::Allocation::new(x, 0, w, height), -1);
            }
        }
    }

    fn children(widget: &Widget) -> Vec<Widget> {
        std::iter::successors(widget.first_child(), |c| c.next_sibling()).filter(|c| c.should_layout()).collect()
    }
}

glib::wrapper! {
    /// The layout of a row of equal columns, each a whole number of pixels wide.
    pub struct Even(ObjectSubclass<row::Even>) @extends gtk4::LayoutManager;
}

impl Even {
    pub fn new(gap: i32) -> Even {
        let layout: Even = glib::Object::new();
        layout.imp().gap.set(gap);
        layout
    }
}

#[cfg(test)]
mod even_tests {
    #[test]
    fn columns_are_equal_whole_pixels() {
        // 956 wide: three cards with 24 between, and seven logos with none.
        assert_eq!([0, 1, 2].map(|i| super::even(956, 3, 24, i)), [(0, 302), (326, 302), (652, 302)]);
        assert_eq!(super::even(956, 7, 0, 6), (816, 136));
    }
}
