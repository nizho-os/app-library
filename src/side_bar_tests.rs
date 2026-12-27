use super::*;

/// App Library's own rows: eight sections, then three.
const ROWS_HERE: i32 = 11;

#[test]
fn the_rows_close_up_in_a_low_window() {
    let need: Vec<i32> = ROWS.iter().map(|r| r.need(ROWS_HERE, 1.0)).collect();
    assert_eq!(need, [552, 534, 512, 468, 424]);
    let class = |height| ROWS[fit(height, ROWS_HERE, 1.0)].class;
    for (height, want) in [(1040, "rows-full"), (820, "rows-full"), (551, "rows-close"), (520, "rows-tight"), (500, "rows-low"), (430, "rows-least"), (300, "rows-least")] {
        assert_eq!(class(height), want, "{height}");
    }
}

#[test]
fn the_last_line_shows_only_where_it_has_room() {
    let shown = |height| foot_fits(fit(height, ROWS_HERE, 1.0), height, ROWS_HERE, 1.0);
    for (height, want) in [(820, true), (584, true), (583, false), (552, false), (430, false)] {
        assert_eq!(shown(height), want, "{height}");
    }
}

#[test]
fn the_bar_is_240_px_and_grows_with_the_text() {
    for (text, want) in [(1.0, 240), (1.25, 280), (1.5, 320), (2.0, 320), (0.8, 240)] {
        assert_eq!(width(text), want, "{text}");
    }
    for text in [1.0, 1.25, 1.5, 2.0] {
        assert_eq!(icon_size(text) % 2, 0, "{text}");
    }
    for (font, want) in [("Inter 10", 1.0), ("Inter 12.5", 1.25), ("Inter Semi Bold 15", 1.5), ("Inter 8", 1.0), ("Inter", 1.0)] {
        assert_eq!(font_scale(font), want, "{font}");
    }
}

#[test]
fn every_size_in_the_stylesheet_is_a_whole_pixel_but_the_text() {
    for text in [1.0, 1.1, 1.25, 1.5, 2.0] {
        let css = css(text);
        for part in css.split([' ', ';', '\n']).filter_map(|w| w.strip_suffix("px")) {
            assert!(part.parse::<i32>().is_ok(), "{part}px at {text}");
        }
        assert_eq!(css.matches("rem;").count(), 2, "the text sizes follow the desktop's");
        assert!(css.contains("1.0350rem") && css.contains("0.9375rem"), "13.8 and 12.5 px at the standard size");
    }
}

#[test]
fn the_arrows_pass_both_groups_and_the_rows_that_open_nothing() {
    use gdk::Key;
    let all = [true; 11];
    assert_eq!(next_row(Key::Down, 0, &all), Some(1));
    assert_eq!(next_row(Key::Down, 7, &all), Some(8), "from Games into the lower group");
    assert_eq!(next_row(Key::Up, 8, &all), Some(7));
    assert_eq!((next_row(Key::Up, 0, &all), next_row(Key::Down, 10, &all)), (Some(0), Some(10)));
    assert_eq!((next_row(Key::Home, 9, &all), next_row(Key::End, 0, &all)), (Some(0), Some(10)));
    // While Flathub's list is awaited, only Explore and the lower group open.
    let mut waiting = [false; 11];
    for i in [0, 8, 9, 10] {
        waiting[i] = true;
    }
    assert_eq!((next_row(Key::Down, 0, &waiting), next_row(Key::Up, 8, &waiting)), (Some(8), Some(0)));
    assert_eq!(next_row(Key::Return, 3, &all), None);
}

#[test]
fn a_screen_reader_hears_what_the_number_is() {
    assert_eq!(spoken("Installed & updates", 0), "Installed & updates");
    assert_eq!(spoken("Installed & updates", 1), "Installed & updates, 1 update");
    assert_eq!(spoken("Installed & updates", 3), "Installed & updates, 3 updates");
}

/// GTK leaves out the top row of Inter's capitals and numbers between 13.34 and 13.74 screen pixels.
#[test]
fn no_letter_loses_its_top() {
    let mut sizes = vec![TEXT, SMALL];
    for css in [crate::CSS, crate::explore::CSS, crate::theme::TOKENS] {
        sizes.extend(css.split("font-size:").skip(1).filter_map(|s| s.split("px").next()?.trim().parse::<f64>().ok()));
    }
    assert!(sizes.len() > 25, "{}", sizes.len());
    for size in sizes {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            assert!(!(13.34..13.78).contains(&(size * scale)), "{size}px at {scale}");
        }
    }
}

#[test]
fn every_row_has_its_icon() {
    let below = ["download-simple", "cpu", "info"];
    for icon in crate::SECTIONS.iter().map(|s| s.1).chain(below) {
        let file = format!("{}/icons/applib-side-{icon}-symbolic.svg", env!("CARGO_MANIFEST_DIR"));
        assert!(std::path::Path::new(&file).is_file(), "{file}");
    }
}
