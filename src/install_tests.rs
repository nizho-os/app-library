//! Installing, cancelling and removing, pressed in the app's own window on a display of its own. The
//! `nizho` and `flatpak` it runs are small scripts in a made-up home folder. Run each test alone.
use super::*;
use crate::keyboard_tests::{open_window, settle};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const KRITA: &str = "org.kde.krita";

/// `$HOME/do-ID` is what installing ID does; `list` is what Flatpak has installed.
const NIZHO: &str = r#"#!/bin/bash
echo "$*" >> "$HOME/calls.log"
p() { echo "NIZHO-PROGRESS $*"; }
put() { printf '%s\t%s\t1.0\tuser\t%s/x86_64/stable\tflathub\tuser,current\n' "$1" "${1##*.}" "$1" >> "$HOME/list"; }
case $1 in
  size) exit 1 ;;
  install) [ -e "$HOME/do-$2" ] || { put "$2"; exit 0; }
    . "$HOME/do-$2" ;;
  remove) sleep 0.3; [ -e "$HOME/keep" ] && { echo "error: no space left" >&2; exit 1; }
    # As Flatpak does when nobody can choose between two versions.
    [[ $2 != app/* && $(grep -c "^$2	.*	user	" "$HOME/list") -gt 1 ]] && { echo "error: No ref chosen to resolve matches for '$2'" >&2; exit 1; }
    if [[ $2 == app/* ]]; then grep -v "	user	${2#app/}	" "$HOME/list" > "$HOME/new"; else grep -v "^$2	.*	user	" "$HOME/list" > "$HOME/new"; fi
    mv "$HOME/new" "$HOME/list" ;;
esac
"#;
const FLATPAK: &str = r#"#!/bin/bash
case $1 in
  list) [ -e "$HOME/mute" ] && exit 1; cat "$HOME/list" ;;
  remote-ls) ;;
  remote-info) [[ $2 == --show-metadata ]] && { printf '[Application]\nname=x\n[Context]\nshared=network;ipc;\nsockets=wayland;pulseaudio;\nfilesystems=host;\n'; exit 0; }
    printf '  Version: 5.2.9\n  Download Size: 148.2 MB\n  Installed Size: 412.6 MB\n' ;;
esac
"#;

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap().into()
}

fn write(name: &str, text: &str) {
    std::fs::write(home().join(name), text).unwrap();
}

fn read(name: &str) -> String {
    std::fs::read_to_string(home().join(name)).unwrap_or_default()
}

/// The window, with the stand-ins in front of every real command.
fn window(list: &str) -> S {
    let bin = home().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, text) in [("nizho", NIZHO), ("flatpak", FLATPAK), ("curl", "#!/bin/sh\nexit 1\n")] {
        std::fs::write(bin.join(name), text).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    write("list", list);
    std::env::set_var("PATH", format!("{}:/usr/bin", bin.display()));
    std::env::set_var("NIZHO_APPLIB_OFFLINE", "1");
    open_window()
}

fn open_app(st: &S, id: &str) {
    st.nav.replace(&[]);
    show_section_page(st, 0);
    let a = find(&st.apps.borrow().clone(), id).cloned().unwrap();
    app_page(st, &a);
}

fn all(w: &gtk4::Widget, found: &mut Vec<gtk4::Widget>) {
    if w.is_visible() {
        found.push(w.clone());
        let mut child = w.first_child();
        while let Some(c) = child {
            all(&c, found);
            child = c.next_sibling();
        }
    }
}

fn on_page(st: &S) -> Vec<gtk4::Widget> {
    let mut found = Vec::new();
    all(st.nav.visible_page().unwrap().upcast_ref(), &mut found);
    found
}

fn buttons(st: &S, label: &str) -> Vec<gtk4::Button> {
    on_page(st).into_iter().filter_map(|w| w.downcast::<gtk4::Button>().ok()).filter(|b| b.label().as_deref() == Some(label)).collect()
}

fn says(st: &S, text: &str) -> bool {
    on_page(st).iter().filter_map(|w| w.downcast_ref::<gtk4::Label>()).any(|l| l.text().contains(text))
}

fn text(st: &S) -> String {
    on_page(st).iter().filter_map(|w| w.downcast_ref::<gtk4::Label>()).map(|l| format!("{}\n", l.text())).collect()
}

#[track_caller]
fn wait(st: &S, what: &str, until: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(12);
    while !until() {
        assert!(Instant::now() < end, "waited for: {what}\n{}", text(st));
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn pass(time: u64) {
    let end = Instant::now() + Duration::from_millis(time);
    while Instant::now() < end {
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[track_caller]
fn press(st: &S, label: &str) {
    let found = buttons(st, label);
    assert_eq!(found.len(), 1, "one {label} button\n{}", text(st));
    assert!(found[0].is_sensitive(), "{label} can be pressed");
    found[0].emit_clicked();
}

/// Presses Cancel and checks that the page answers before anything else happens.
#[track_caller]
fn cancel(st: &S) {
    let button = buttons(st, "Cancel").pop().unwrap_or_else(|| panic!("no Cancel\n{}", text(st)));
    let pressed = Instant::now();
    button.emit_clicked();
    assert!(says(st, "Cancelling…") && !button.is_sensitive());
    assert!(pressed.elapsed() < Duration::from_millis(400));
    // A second press, as a quick double click gives.
    button.emit_clicked();
}

fn picture(st: &S, name: &str) {
    settle();
    shot(&st.window, name);
}

/// A download that goes on for long, in a process of its own as `flatpak` is.
const LONG: &str = "p 0 900000000 0 3\nfor i in $(seq 1 400); do p $((i*2000000)) 900000000 2 3 org.kde.Platform; date +%s%N > \"$HOME/alive-$2\"; sleep 0.05; done & wait; put $2";

fn goes_on(id: &str) -> bool {
    let name = format!("alive-{id}");
    let was = read(&name);
    pass(300);
    read(&name) != was
}

/// The window's own close button, wherever its bar stands now.
fn close_button(from: &gtk4::Widget) -> Option<gtk4::Widget> {
    if from.has_css_class("close") && from.is_mapped() {
        return Some(from.clone());
    }
    let mut child = from.first_child();
    while let Some(w) = child {
        if let Some(found) = close_button(&w) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn an_install_can_be_cancelled_and_started_again() {
    let st = window("");
    write(&format!("do-{KRITA}"), LONG);
    open_app(&st, KRITA);
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    assert!(goes_on(KRITA));
    picture(&st, "1-installing");
    // Cancel stays where it is while the words beside it change, and is in sight in a small window.
    let place = |st: &S| buttons(st, "Cancel")[0].compute_bounds(&st.nav).unwrap();
    let was = place(&st);
    let long = st.jobs.borrow()[KRITA].clone();
    long.text.set_label("Downloaded 1,012.9 MB of 1,248.1 MB · part 11 of 12\nabout 1 h 24 min left");
    settle();
    assert_eq!((was.x(), was.y()), (place(&st).x(), place(&st).y()));
    for width in [1000, 780, 700, 520] {
        st.window.set_default_size(width, 820);
        settle();
        st.split.set_show_content(true);
        settle();
        let (at, page) = (place(&st), st.nav.width() as f32);
        assert!(st.window.width() <= width && at.x() >= 0.0 && at.x() + at.width() <= page - 20.0, "{width}: {at:?} in {page}, window {}", st.window.width());
        let close = close_button(st.window.upcast_ref()).unwrap();
        let end = close.compute_bounds(&st.window).unwrap();
        assert!(end.x() + end.width() <= width as f32, "{width}: the close button ends at {}", end.x() + end.width());
        let name = on_page(&st).into_iter().find(|w| w.has_css_class("al-h1")).unwrap();
        assert!(name.height() < 50, "{width}: the name keeps to one line");
        shot(&st.window, &format!("8-at-{width}"));
    }
    st.window.set_default_size(1240, 820);
    settle();
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled. Krita is not installed."));
    picture(&st, "3-cancelled");
    assert!(!goes_on(KRITA), "the download itself has stopped");
    assert!(!says(&st, "Shared parts"), "none was finished");
    assert_eq!((buttons(&st, "Install").len(), buttons(&st, "Cancel").len()), (1, 0));

    // In the first tenth of a second, a few times over.
    for after in [0, 5, 20, 60, 100] {
        press(&st, "Install");
        pass(after);
        cancel(&st);
        wait(&st, "the end", || says(&st, "Cancelled. Krita is not installed."));
        assert!(!goes_on(KRITA), "{after}");
    }

    std::fs::remove_file(home().join(format!("do-{KRITA}"))).unwrap();
    press(&st, "Install");
    wait(&st, "installed", || buttons(&st, "Remove").len() == 1);
    assert!(!says(&st, "Cancelled"));
    st.window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn a_late_cancel_leaves_the_app_in_or_out() {
    let st = window("");
    open_app(&st, KRITA);
    // The app is there and only its translations are missing when the stop comes.
    let late = "p 10 100 1 3 org.kde.Platform; p 60 100 2 3 $2; put $2; p 99 100 3 3 $2.Locale; sleep 20 & wait";
    write(&format!("do-{KRITA}"), late);
    press(&st, "Install");
    wait(&st, "99 %", || says(&st, "part 3 of 3"));
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled. Krita is not installed. Shared parts that were already installed stay on this computer."));
    picture(&st, "4-cancelled-late");
    assert_eq!(read("list"), "");
    assert!(read("calls.log").contains("remove org.kde.krita --yes"));
    assert_eq!(buttons(&st, "Install").len(), 1);

    // It can't be taken off again: the page doesn't call it gone.
    write("keep", "");
    press(&st, "Install");
    wait(&st, "99 %", || says(&st, "part 3 of 3"));
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled, but Krita is still installed."));
    assert_eq!(buttons(&st, "Remove").len(), 1);
    std::fs::remove_file(home().join("keep")).unwrap();
    write("list", "");

    // The command was through when the stop came.
    for end in ["trap 'exit 0' TERM; p 60 100 1 1 $2; put $2; sleep 20 & wait", "trap '' TERM; p 60 100 1 1 $2; sleep 0.8; put $2; exit 0"] {
        write("list", "");
        glib::MainContext::default().block_on(refresh_installed(&st));
        open_app(&st, KRITA);
        write(&format!("do-{KRITA}"), end);
        press(&st, "Install");
        wait(&st, "60 %", || says(&st, "Downloaded "));
        pass(100);
        cancel(&st);
        wait(&st, "the end", || says(&st, "Krita was installed before it could be cancelled."));
        assert_eq!((buttons(&st, "Remove").len(), read("list").lines().count()), (1, 1));
    }
    st.window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn a_command_that_does_not_listen_is_ended() {
    let st = window("");
    open_app(&st, KRITA);
    write(&format!("do-{KRITA}"), &format!("trap '' TERM\n{LONG}"));
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    cancel(&st);
    picture(&st, "2-cancelling");
    assert!(says(&st, "Cancelling…"), "it says so until it is true");
    wait(&st, "the end", || says(&st, "Cancelled. Krita is not installed."));
    assert!(!goes_on(KRITA));
    // Flatpak does not say what is installed: nothing is claimed.
    write(&format!("do-{KRITA}"), LONG);
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    write("mute", "");
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled. Flatpak didn't say whether Krita is installed."));
    st.window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn one_of_two_installs_is_cancelled_and_both_outlive_their_page() {
    let st = window("");
    let gimp = "org.gimp.GIMP";
    for id in [KRITA, gimp] {
        write(&format!("do-{id}"), LONG);
        open_app(&st, id);
        press(&st, "Install");
        wait(&st, "progress", || says(&st, "Downloaded "));
    }
    // Back on the first one's page: still under way, not offered a second time.
    open_app(&st, KRITA);
    settle();
    assert_eq!((buttons(&st, "Install").len(), says(&st, "Downloaded ")), (0, true), "{}", text(&st));
    cancel(&st);
    // The page is left while it cancels; what came of it is there on the next visit.
    show(&st, 5);
    wait(&st, "its end", || !goes_on(KRITA));
    pass(500);
    assert!(goes_on(gimp), "the other one goes on");
    open_app(&st, KRITA);
    settle();
    assert!(says(&st, "Cancelled. Krita is not installed."), "{}", text(&st));
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled. Krita is not installed."));
    open_app(&st, gimp);
    settle();
    cancel(&st);
    wait(&st, "the end", || says(&st, "Cancelled. GIMP is not installed."));
    st.window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn a_failed_install_says_why() {
    let st = window("");
    open_app(&st, KRITA);
    for why in ["no space left on device", "While fetching https://dl.flathub.org: [6] Could not resolve hostname"] {
        write(&format!("do-{KRITA}"), &format!("p 1 9 1 1 $2; echo 'error: {why}' >&2; exit 1"));
        press(&st, "Install");
        wait(&st, "why", || says(&st, &format!("Not installed: {why}")));
    }
    // What Flatpak lists is not called "not installed".
    write(&format!("do-{KRITA}"), "put $2; echo 'error: no space left' >&2; exit 1");
    press(&st, "Install");
    wait(&st, "why", || says(&st, "Krita is installed, but the install ended with an error: no space left"));
    assert_eq!(buttons(&st, "Remove").len(), 1);
    write("list", "");
    glib::MainContext::default().block_on(refresh_installed(&st));
    open_app(&st, KRITA);
    std::fs::remove_file(home().join("bin/nizho")).unwrap();
    std::env::set_var("PATH", home().join("bin"));
    press(&st, "Install");
    wait(&st, "why", || says(&st, "Not installed: ") && says(&st, "nizho"));
    assert_eq!(buttons(&st, "Install").len(), 1);
    st.window.destroy();
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn a_window_closed_during_an_install_waits_for_its_end() {
    let st = window("");
    write(&format!("do-{KRITA}"), "for i in $(seq 1 30); do p $i 30 1 1 $2 || exit 1; sleep 0.05; done; put $2");
    open_app(&st, KRITA);
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    let app = st.window.application().unwrap();
    st.window.close();
    pass(200);
    assert!(!st.window.is_visible() && app.windows().len() == 1, "out of sight, still there");
    // Opened again in the meantime, it shows the same install.
    st.window.present();
    assert!(says(&st, "Downloaded "));
    st.window.close();
    let end = Instant::now() + Duration::from_secs(8);
    while !app.windows().is_empty() {
        assert!(Instant::now() < end, "the window goes when the install is over");
        pass(20);
    }
    assert!(read("list").starts_with(KRITA), "and the app is installed");
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn a_window_closed_while_it_cancels_goes_after_the_cancel() {
    let st = window("");
    // The app is in place already, so there is also something to take off again.
    write(&format!("do-{KRITA}"), "p 9 9 1 1 $2; put $2; trap 'sleep 0.5; exit 143' TERM; sleep 20 & wait");
    open_app(&st, KRITA);
    press(&st, "Install");
    wait(&st, "progress", || says(&st, "Downloaded "));
    pass(100);
    let app = st.window.application().unwrap();
    cancel(&st);
    st.window.close();
    pass(200);
    assert_eq!((st.window.is_visible(), app.windows().len()), (false, 1));
    let end = Instant::now() + Duration::from_secs(8);
    while !app.windows().is_empty() {
        assert!(Instant::now() < end, "the window goes when the cancel is over");
        pass(20);
    }
    assert_eq!(read("list"), "");
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn the_installed_page_stays_where_it_was_scrolled_to() {
    let many: String = (10..60).map(|n| format!("org.many.App{n}\tApp {n}\t1\tuser\torg.many.App{n}/x86_64/stable\tflathub\tuser\n")).collect();
    let st = window(&many);
    show(&st, INSTALLED);
    settle();
    let scroll = |st: &S| st.nav.visible_page().unwrap().child().and_downcast::<gtk4::ScrolledWindow>().unwrap().vadjustment();
    scroll(&st).set_value(1400.0);
    settle();
    row(&st, "App 40").0.unwrap().emit_clicked();
    answer(&st, "remove");
    wait(&st, "gone", || st.removing.borrow().is_empty());
    settle();
    assert!(!says(&st, "App 40") && says(&st, "App 41"));
    assert_eq!(scroll(&st).value(), 1400.0);
    st.window.destroy();
}

const MIXED: &str = "org.kde.krita\tKrita\t5.2\tuser\torg.kde.krita/x86_64/stable\tflathub\tuser,current\n\
    org.old.Notes\tNotes\t0.9\tuser\torg.old.Notes/x86_64/stable\tlab\tuser,current\n\
    org.two.Paint\tPaint\t1.0\tuser\torg.two.Paint/x86_64/stable\tflathub\tuser,current\n\
    org.two.Paint\tPaint\t1.1\tuser\torg.two.Paint/x86_64/beta\tflathub-beta\tuser\n\
    org.both.Chat\tChat\t2.0\tuser\torg.both.Chat/x86_64/stable\tflathub\tuser,current\n\
    org.both.Chat\tChat\t2.0\tsystem\torg.both.Chat/x86_64/stable\tflathub\tsystem,current\n\
    org.gimp.GIMP\tGIMP\t3.0\tsystem\torg.gimp.GIMP/x86_64/stable\tflathub\tsystem,current\n\
    org.extra.Tool\tTool\t4\textra\torg.extra.Tool/x86_64/stable\tflathub\tcurrent\n";

/// The Remove button, or else the words, in the row of an installed app.
fn row(st: &S, name: &str) -> (Option<gtk4::Button>, String) {
    let row = on_page(st).into_iter().filter_map(|w| w.downcast::<adw::ActionRow>().ok()).find(|r| r.title() == name).unwrap_or_else(|| panic!("no row {name}"));
    let mut inside = Vec::new();
    all(row.upcast_ref(), &mut inside);
    let remove = inside.into_iter().filter_map(|w| w.downcast::<gtk4::Button>().ok()).find(|b| b.label().is_some_and(|l| l.starts_with("Remov")));
    (remove, row.subtitle().unwrap_or_default().into())
}

fn answer(st: &S, response: &str) -> String {
    settle();
    let d = st.window.visible_dialog().and_downcast::<adw::AlertDialog>().expect("a question");
    let body = d.body().to_string();
    d.emit_by_name::<()>("response", &[&response]);
    d.force_close();
    body
}

#[test]
#[ignore = "requires a display, a private session bus and an empty HOME; run alone"]
fn every_installed_app_can_be_removed_or_says_where() {
    let st = window(MIXED);
    show(&st, INSTALLED);
    mark_current(&st);
    settle();
    picture(&st, "5-installed");
    for name in ["Krita", "Notes", "Paint", "Chat", "GIMP", "Tool"] {
        let (remove, words) = row(&st, name);
        assert!(remove.is_some() || words.contains("App Library only removes apps") || words.contains("Remove it in System apps"), "{name}: {words}");
        assert_eq!(remove.is_some(), !["GIMP", "Tool"].contains(&name), "{name}");
    }
    // Not in the store any more, two versions, and one that is also there for every account.
    for (name, says_first) in [("Notes", "Its saved data"), ("Paint", "All 2 versions of it in your account are removed."), ("Chat", "Its saved data")] {
        row(&st, name).0.unwrap().emit_clicked();
        let body = answer(&st, "cancel");
        assert!(body.starts_with(says_first), "{body}");
        assert_eq!(body.contains("The copy for every account stays."), name == "Chat");
        row(&st, name).0.unwrap().emit_clicked();
        answer(&st, "remove");
        pass(50);
        wait(&st, "gone", || st.removing.borrow().is_empty());
        settle();
        assert!(!read("list").lines().any(|l| l.contains(&format!("\t{name}\t")) && l.contains("\tuser\t")), "{name}\n{}", read("list"));
    }
    let (remove, words) = row(&st, "Chat");
    assert!(remove.is_none() && words.contains("Installed for every account."), "{words}");
    assert!(row(&st, "GIMP").0.is_none());

    // One that does not go says why, and keeps its button.
    write("keep", "");
    row(&st, "Krita").0.unwrap().emit_clicked();
    answer(&st, "remove");
    assert_eq!(row(&st, "Krita").0.unwrap().label().as_deref(), Some("Removing…"));
    wait(&st, "why", || says(&st, "Krita was not removed: no space left"));
    assert_eq!(row(&st, "Krita").0.unwrap().label().as_deref(), Some("Remove"));
    picture(&st, "6-not-removed");
    // The same from its own page.
    open_app(&st, KRITA);
    press(&st, "Remove");
    answer(&st, "remove");
    wait(&st, "why", || says(&st, "Not removed: no space left"));
    std::fs::remove_file(home().join("keep")).unwrap();
    press(&st, "Remove");
    answer(&st, "remove");
    wait(&st, "gone", || buttons(&st, "Install").len() == 1);
    assert!(!says(&st, "Not removed"));

    // Removed on its page, it is not on the Installed page under it any more.
    write("list", MIXED);
    glib::MainContext::default().block_on(refresh_installed(&st));
    show(&st, INSTALLED);
    app_page(&st, &find(&st.apps.borrow().clone(), KRITA).cloned().unwrap());
    settle();
    press(&st, "Remove");
    answer(&st, "remove");
    wait(&st, "gone", || buttons(&st, "Install").len() == 1);
    go_back(&st);
    settle();
    assert!(says(&st, "Notes") && !says(&st, "Krita"), "{}", text(&st));

    open_app(&st, "org.gimp.GIMP");
    picture(&st, "7-for-every-account");
    assert!(says(&st, "Installed for every account.") && buttons(&st, "Remove").is_empty());
    assert!(says(&st, "Source: Flathub, org.gimp.GIMP.") && !says(&st, "for your account only"));
    #[cfg(feature = "archon")]
    {
        press(&st, "System apps");
        settle();
        assert_eq!(crate::keyboard_tests::shows(&st), "System apps");
    }
    st.window.destroy();
}

#[test]
fn a_copy_of_your_own_stands_for_the_app() {
    let m = read_installed(MIXED);
    assert_eq!(m.len(), 6);
    assert_eq!(m["org.two.Paint"].copies, ["app/org.two.Paint/x86_64/stable", "app/org.two.Paint/x86_64/beta"]);
    let other_order: String = MIXED.lines().rev().map(|l| format!("{l}\n")).collect();
    for m in [m, read_installed(&other_order)] {
        assert!(m["org.both.Chat"].user && m["org.both.Chat"].system && m["org.both.Chat"].copies.len() == 1);
        assert!(!m["org.gimp.GIMP"].user && m["org.gimp.GIMP"].system && !m["org.extra.Tool"].system);
    }
    assert!(read_installed("words\n\n").is_empty());
}
