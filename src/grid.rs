//! The card grid: as many equal columns as the width holds, on whole pixels, filled row by row.
//! It can stop after a number of whole rows; which cards those are follows the width.

use std::cell::{Cell, RefCell};

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{glib, Orientation, SizeRequestMode, Widget};

const GAP: i32 = 16;
const ROW_MOST: i32 = 784;
/// A column and its gap. A card is never narrower than 290 px while two or more fit.
const STEP: i32 = 306;

/// `most` of 0 puts no limit on the columns. A limited grid on a very wide window takes one
/// column fewer still, so that a short list reaches further down the screen.
fn columns(width: i32, most: i32) -> i32 {
    let n = ((width + GAP) / STEP).max(1);
    if most > 0 {
        n.min(if width >= 2000 { most - 1 } else { most })
    } else {
        n
    }
}

fn two_from(width: i32, split: i32) -> i32 {
    if width >= split {
        2
    } else {
        1
    }
}

/// Left edge and width of column `i` of `n` in `width` px.
fn column(i: i32, n: i32, width: i32) -> (i32, i32) {
    let x = i * (width + GAP) / n;
    (x, (i + 1) * (width + GAP) / n - GAP - x)
}

/// How many of `total` cards to show in `n` columns.
fn shown(total: usize, rows: i32, whole: bool, n: i32) -> usize {
    let n = n as usize;
    let total = if whole && total >= n { total - total % n } else { total };
    match rows as usize {
        0 => total,
        rows => total.min(rows * n),
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct CardLayout {
        /// Whole rows to show, 0 for all of them.
        pub rows: Cell<i32>,
        /// For thin rows: one column, two from this width on. 0 for a card grid.
        pub split: Cell<i32>,
        /// Most columns, 0 for as many as fit; a short list then gets wider cards.
        pub most: Cell<i32>,
        pub cols: Cell<i32>,
        /// Hold back a part-filled last row, while more cards are still to come.
        pub whole: Cell<bool>,
        #[allow(clippy::type_complexity)]
        pub on_columns: RefCell<Option<std::rc::Rc<dyn Fn(usize)>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CardLayout {
        const NAME: &'static str = "NizhoCardLayout";
        type Type = super::CardLayout;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for CardLayout {}

    impl LayoutManagerImpl for CardLayout {
        fn request_mode(&self, _widget: &Widget) -> SizeRequestMode {
            SizeRequestMode::HeightForWidth
        }

        fn measure(&self, widget: &Widget, orientation: Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let cards = cards(widget);
            let min_width = cards.iter().map(|c| c.measure(Orientation::Horizontal, -1).0).max().unwrap_or(0);
            if orientation == Orientation::Horizontal {
                return (min_width, min_width, -1, -1);
            }
            let width = for_size.max(min_width);
            let n = self.columns_in(width);
            let shown = self.shown(cards.len(), n);
            let rows = (shown as i32 + n - 1) / n;
            let h = row_height(&cards[..shown], column(0, n, width).1);
            let total = (rows * (h + GAP) - GAP).max(0);
            (total, total, -1, -1)
        }

        fn allocate(&self, widget: &Widget, width: i32, _height: i32, _baseline: i32) {
            let cards = cards(widget);
            let n = self.columns_in(width);
            let shown = self.shown(cards.len(), n);
            let h = row_height(&cards[..shown], column(0, n, width).1);
            for (i, c) in cards.iter().enumerate() {
                c.set_child_visible(i < shown);
                if i >= shown {
                    continue;
                }
                let (col, row) = (i as i32 % n, i as i32 / n);
                let (x, mut w) = column(col, n, width);
                if n == 1 && self.split.get() > 0 {
                    // A single column of rows stays narrow enough to read across.
                    w = w.min(ROW_MOST);
                }
                c.size_allocate(&gtk4::Allocation::new(x, row * (h + GAP), w, h), -1);
            }
            level_names(&cards[..shown], n as usize);
            if self.cols.replace(n) != n {
                if let Some(f) = self.on_columns.borrow().clone() {
                    // Not from inside a layout pass: `f` may show or hide other widgets.
                    glib::idle_add_local_once(move || f(n as usize));
                }
            }
        }
    }

    impl CardLayout {
        fn columns_in(&self, width: i32) -> i32 {
            match self.split.get() {
                0 => columns(width, self.most.get()),
                split => two_from(width, split),
            }
        }

        fn shown(&self, total: usize, n: i32) -> usize {
            shown(total, self.rows.get(), self.whole.get(), n)
        }
    }

    fn cards(widget: &Widget) -> Vec<Widget> {
        std::iter::successors(widget.first_child(), |c| c.next_sibling()).filter(|c| c.is_visible()).collect()
    }

    fn name_of(widget: &Widget) -> Option<gtk4::Label> {
        if widget.has_css_class("al-name") {
            return widget.clone().downcast().ok();
        }
        std::iter::successors(widget.first_child(), |c| c.next_sibling()).find_map(|c| name_of(&c))
    }

    /// Where one name in a row takes two lines, its neighbours get the same height.
    fn level_names(cards: &[Widget], n: usize) {
        let names: Vec<Vec<gtk4::Label>> = cards.chunks(n).map(|row| row.iter().filter_map(name_of).collect()).collect();
        // Not from inside a layout pass.
        glib::idle_add_local_once(move || {
            for row in names {
                let tall = row.iter().filter(|l| l.layout().is_wrapped()).map(|l| l.layout().pixel_size().1).max().unwrap_or(-1);
                for name in row {
                    if name.height_request() != tall {
                        name.set_size_request(-1, tall);
                    }
                }
            }
        });
    }

    /// Every row is as tall as the tallest card, so the grid reads as one.
    fn row_height(cards: &[Widget], width: i32) -> i32 {
        cards.iter().map(|c| c.measure(Orientation::Vertical, width).1).max().unwrap_or(0)
    }
}

glib::wrapper! {
    pub struct CardLayout(ObjectSubclass<imp::CardLayout>) @extends gtk4::LayoutManager;
}

/// A grid for cards: append them to the box it returns. `rows` of 0 shows them all.
/// `on_columns` hears the number of columns whenever it changes.
pub fn card_grid(rows: i32, on_columns: Option<std::rc::Rc<dyn Fn(usize)>>) -> gtk4::Box {
    let layout: CardLayout = glib::Object::new();
    layout.imp().rows.set(rows);
    layout.imp().on_columns.replace(on_columns);
    let b = gtk4::Box::new(Orientation::Horizontal, 0);
    b.set_layout_manager(Some(layout));
    b
}

/// Thin rows in the same grid: one column, or two once the box is `split` px wide.
pub fn row_grid(split: i32) -> gtk4::Box {
    let layout: CardLayout = glib::Object::new();
    layout.imp().split.set(split);
    let b = gtk4::Box::new(Orientation::Horizontal, 0);
    b.set_layout_manager(Some(layout));
    b
}

/// Limits the columns of a grid made by `card_grid`, to `most` or one fewer when very wide.
pub fn max_columns(grid: &gtk4::Box, most: i32) {
    if let Some(layout) = grid.layout_manager().and_downcast::<CardLayout>() {
        layout.imp().most.set(most);
        layout.layout_changed();
    }
}

/// While `on`, a grid made by `card_grid` shows whole rows only.
pub fn whole_rows(grid: &gtk4::Box, on: bool) {
    if let Some(layout) = grid.layout_manager().and_downcast::<CardLayout>() {
        layout.imp().whole.set(on);
        layout.layout_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_follow_the_width() {
        // Window width less the 260 px sidebar and two 40 px margins.
        for (window, n) in [(1096, 2), (1366, 3), (1920, 5), (2560, 7)] {
            assert_eq!(columns(window - 260 - 80, 0), n, "{window}");
        }
        assert_eq!(columns(340, 0), 1);
        assert_eq!(columns(0, 0), 1);
        assert_eq!(columns(2220, 5), 4);
        assert_eq!(columns(1580, 5), 5);
        assert_eq!(columns(764, 5), 2);
    }

    #[test]
    fn rows_split_in_two_from_a_width() {
        // Window widths 1599 and 1600, less the sidebar and margins.
        assert_eq!(two_from(1259, 1260), 1);
        assert_eq!(two_from(1260, 1260), 2);
    }

    #[test]
    fn more_to_come_means_whole_rows_only() {
        for n in 1..=12 {
            for total in (60..=600).step_by(60) {
                let got = shown(total, 0, true, n);
                assert_eq!(got % n as usize, 0, "{total} cards in {n}");
                assert!(total - got < n as usize);
            }
        }
        // The end of the list may leave a part-filled row.
        assert_eq!(shown(61, 0, false, 7), 61);
        assert_eq!(shown(21, 3, false, 5), 15);
    }

    #[test]
    fn columns_are_whole_pixels_and_fill_the_width() {
        for width in 290..2400 {
            let n = columns(width, 0);
            assert_eq!(column(0, n, width).0, 0);
            let (x, w) = column(n - 1, n, width);
            assert_eq!(x + w, width);
            for i in 1..n {
                let (px, pw) = column(i - 1, n, width);
                assert_eq!(column(i, n, width).0 - px - pw, GAP);
            }
        }
    }
}
