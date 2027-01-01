//! The whole window on a display of its own, moved through as the keyboard does, with a made-up
//! home folder and a stand-in `flatpak`. Nothing is asked of Flathub.
use super::*;
use gtk4::gdk::{Key, ModifierType};
use gtk4::DirectionType::{TabBackward, TabForward};

const LIST: &str = r##"<?xml version="1.0"?><components version="0.8" origin="flathub">
<component type="desktop-application"><id>org.kde.krita</id><name>Krita</name><summary>Digital painting</summary>
<bundle type="flatpak">app/org.kde.krita/x86_64/stable</bundle>SHOTS-krita<categories><category>Graphics</category></categories></component>
<component type="desktop-application"><id>org.gimp.GIMP</id><name>GIMP</name><summary>Edit pictures</summary>
<bundle type="flatpak">app/org.gimp.GIMP/x86_64/stable</bundle><categories><category>Graphics</category></categories></component>
<component type="desktop-application"><id>org.onlyoffice.desktopeditors</id><name>ONLYOFFICE</name><summary>Letters and tables</summary>
<bundle type="flatpak">app/org.onlyoffice.desktopeditors/x86_64/stable</bundle>SHOTS-office<categories><category>Office</category></categories></component>
</components>"##;

pub(crate) fn settle() {
    let context = glib::MainContext::default();
    for _ in 0..200 {
        while context.iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}

/// Sends a key to a widget's own key handler, as GTK does when it is pressed there.
fn press(on: &impl IsA<gtk4::Widget>, key: Key) -> bool {
    use glib::translate::IntoGlib;
    let all = on.observe_controllers();
    (0..all.n_items())
        .filter_map(|i| all.item(i).and_downcast::<gtk4::EventControllerKey>())
        .filter(|c| c.name().is_none())
        .any(|c| c.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &ModifierType::empty()]))
}

fn focus(st: &S) -> gtk4::Widget {
    gtk4::prelude::GtkWindowExt::focus(&st.window).expect("something has the focus")
}

/// The name of the row that has the ring, if it is on one.
fn ring(st: &S) -> Option<String> {
    let row = focus(st).downcast::<gtk4::ListBoxRow>().ok()?;
    let name = row.child()?.first_child()?.next_sibling().and_downcast::<gtk4::Label>()?;
    Some(name.text().into())
}

/// The names of the rows marked as open.
fn marked(st: &S) -> Vec<String> {
    use gtk4::subclass::prelude::ObjectSubclassIsExt;
    let rows = st.bar.widget().imp().rows.borrow().clone();
    let name = |r: &gtk4::ListBoxRow| r.child().unwrap().first_child().unwrap().next_sibling().and_downcast::<gtk4::Label>().unwrap().text().to_string();
    rows.iter().filter(|r| r.is_selected()).map(name).collect()
}

pub(crate) fn shows(st: &S) -> String {
    st.nav.visible_page().expect("a page").title().into()
}

/// The app's own window on a made-up home folder; the list is read when this returns.
pub(crate) fn open_window() -> S {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let list = home.join(".local/share/flatpak/appstream/flathub/x86_64/active");
    assert!(home.starts_with("/tmp") && !list.exists(), "a made-up home folder");
    std::fs::create_dir_all(&list).unwrap();
    let mut text = LIST.to_string();
    for app in ["krita", "office"] {
        let shot = |n| format!("<screenshot><image type=\"thumbnail\" width=\"752\" height=\"423\">https://dl.flathub.org/media/{app}-{n}.png</image></screenshot>");
        let shots: String = (1..5).map(shot).collect();
        text = text.replace(&format!("SHOTS-{app}"), &format!("<screenshots>{shots}</screenshots>"));
    }
    std::fs::write(list.join("appstream.xml"), text).unwrap();
    std::env::set_var("NIZHO_APPS_CATALOG", concat!(env!("CARGO_MANIFEST_DIR"), "/data/apps.json.example"));
    let app = adw::Application::builder().application_id("org.nizho.capsule.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.register(gio::Cancellable::NONE).unwrap();
    build_ui(&app);
    settle();
    let st = STATE.with(|s| s.borrow().clone()).unwrap();
    assert!(matches!(*st.load.borrow(), Load::Ready));
    st
}

#[cfg(feature = "archon")]
fn find_in(from: gtk4::Widget, wanted: &dyn Fn(&gtk4::Widget) -> bool) -> Option<gtk4::Widget> {
    if wanted(&from) {
        return Some(from);
    }
    let mut child = from.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if let Some(found) = find_in(c, wanted) {
            return Some(found);
        }
    }
    None
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn the_window_is_one_order_for_tab_and_escape_goes_back() {
    std::env::set_var("NIZHO_APPLIB_OFFLINE", "1");
    let st = open_window();
    let window = &st.window;
    let bar = st.bar.widget().clone();
    let tab = || window.child_focus(TabForward);

    // Nothing has the ring on opening. Then left to right, top to bottom.
    assert!(gtk4::prelude::GtkWindowExt::focus(window).is_none());
    tab();
    assert_eq!(ring(&st).as_deref(), Some("Explore"));
    tab();
    assert!(focus(&st).is_ancestor(&st.search), "then the search field");
    tab();
    assert!(focus(&st).is_ancestor(&st.nav), "then the page");
    let first = focus(&st);
    assert_eq!(first.downcast_ref::<gtk4::Button>().and_then(|b| b.label()).as_deref(), Some("View app"));
    // Down the page: no stop is above or, on its line, left of the one before it.
    let mut before = first.compute_bounds(&st.nav).unwrap();
    let mut stops = 1;
    loop {
        tab();
        let now = focus(&st);
        if !now.is_ancestor(&st.nav) {
            break;
        }
        let at = now.compute_bounds(&st.nav).unwrap();
        let below = at.y() >= before.y() + before.height() - 1.0;
        assert!(below || at.x() >= before.x() + before.width() - 1.0, "{now:?} at {at:?} after {before:?}");
        (before, stops) = (at, stops + 1);
    }
    assert!(stops > 8, "{stops}");
    assert_eq!(ring(&st).as_deref(), Some("Explore"), "and round to the side bar");
    window.child_focus(TabBackward);
    assert!(focus(&st).is_ancestor(&st.nav));

    // In the bar the arrows move the ring; the open page stays marked until Enter or Space.
    tab();
    for want in ["Work & office", "Internet"] {
        assert!(press(&bar, Key::Down));
        assert_eq!((ring(&st).as_deref(), marked(&st)), (Some(want), vec!["Explore".to_string()]));
    }
    press(&bar, Key::End);
    assert_eq!(ring(&st).as_deref(), Some("About"));
    press(&bar, Key::Up);
    press(&bar, Key::Up);
    press(&bar, Key::Up);
    assert_eq!(ring(&st).as_deref(), Some(if cfg!(feature = "archon") { "Games" } else { "Development" }));
    while ring(&st).as_deref() != Some("Graphics") {
        press(&bar, Key::Up);
    }
    press(&bar, Key::space);
    settle();
    assert_eq!((shows(&st), marked(&st), ring(&st)), ("Graphics".into(), vec!["Graphics".to_string()], Some("Graphics".into())));

    // One Tab leaves the bar from any row, and comes back to the open page's.
    press(&bar, Key::Home);
    tab();
    assert!(focus(&st).is_ancestor(&st.search));
    window.child_focus(TabBackward);
    assert_eq!(ring(&st).as_deref(), Some("Graphics"));

    // Escape goes back from wherever the focus is: here from an app's page with the ring in the bar.
    let krita = st.apps.borrow().iter().find(|a| a.id == "org.kde.krita").cloned().unwrap();
    app_page(&st, &krita);
    settle();
    st.bar.widget().child_focus(TabForward);
    assert_eq!((shows(&st), ring(&st)), ("Krita".into(), Some("Graphics".into())));
    assert!(press(window, Key::Escape));
    settle();
    assert_eq!(shows(&st), "Graphics");

    // In the search field it empties the field, and the page from before is there again.
    st.search.grab_focus();
    st.search.set_text("krita");
    settle();
    assert_eq!(shows(&st), "Results for “krita”");
    st.search.emit_by_name::<()>("stop-search", &[]);
    settle();
    assert_eq!((st.search.text().as_str(), shows(&st), marked(&st)), ("", "Graphics".into(), vec!["Graphics".to_string()]));

    #[cfg(feature = "archon")]
    {
        show(&st, SYSTEM);
        mark_current(&st);
        settle();
        // Its lists run to the window's edge: no empty strip under a row that is cut off.
        let lists = find_in(st.nav.visible_page().unwrap().upcast(), &|w| w.is::<gtk4::Stack>()).unwrap();
        let bottom = lists.compute_bounds(&st.nav).unwrap();
        assert_eq!((bottom.y() + bottom.height()) as i32, st.nav.height());
        st.search.set_text("krita");
        settle();
        st.search.emit_by_name::<()>("stop-search", &[]);
        settle();
        assert_eq!((shows(&st), marked(&st)), ("System apps".into(), vec!["System apps".to_string()]));
        press(window, Key::Escape);
        settle();
        assert_eq!((shows(&st), marked(&st)), ("Explore".into(), vec!["Explore".to_string()]));
    }

    // A narrow window shows the bar or the page. Escape goes from the page to the bar.
    st.split.set_collapsed(true);
    show(&st, 5);
    settle();
    assert!(st.split.shows_content());
    press(window, Key::Escape);
    assert!(!st.split.shows_content());
    window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus, an empty HOME and a stand-in curl that writes to HOME/curl.log; run alone"]
fn pictures_are_asked_for_only_by_a_page_on_screen() {
    PENDING.with(|p| p.replace(Some(Request::App("org.kde.krita".into()))));
    let st = open_window();
    let calls = || std::fs::read_to_string(PathBuf::from(std::env::var_os("HOME").unwrap()).join("curl.log")).unwrap_or_default();
    // The app's page lies on Explore, which nobody has seen yet.
    assert_eq!((shows(&st), st.nav.navigation_stack().n_items()), ("Krita".into(), 2));
    assert_eq!(calls(), "");
    go_back(&st);
    // Drawn again at once, as when the window's width changes: the new page asks.
    resize_explore(&st);
    settle();
    assert_eq!(shows(&st), "Explore");
    let asked = calls();
    // ONLYOFFICE's is the fourth card, which this width has no room for.
    assert_eq!(asked.lines().count(), 1, "{asked}");
    assert!(asked.contains("https://dl.flathub.org/media/krita-4.png"), "{asked}");
    // Seen again, it is not asked for again.
    show(&st, 5);
    settle();
    show(&st, 0);
    settle();
    assert_eq!(calls(), asked);
    st.window.destroy();
}
