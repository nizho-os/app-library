//! App Library: find and install apps from Flathub, after seeing what each one can reach.
//! What is shown about apps comes from Flathub's own catalogue and from `flatpak` itself,
//! apart from the pictures the first page brings with it; installs go through `nizho install`,
//! for the user's account only.

mod app;
mod art;
#[cfg(feature = "archon")]
mod archon;
mod catalog;
mod columns;
mod explore;
mod grid;
#[cfg(feature = "archon")]
mod packages;
#[cfg(all(test, feature = "archon"))]
mod packages_tests;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod keyboard_tests;
mod perms;
mod pictures;
mod request;
mod side_bar;
mod stop;
mod theme;
mod updates;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gio, glib};
use libadwaita as adw;

use catalog::{App, Para, Pick};
use request::Request;
use side_bar::SideBar;
use updates::Upd;

// The id keeps an earlier name, so docks and menus that pinned it keep working.
const APP_ID: &str = "org.nizho.capsule";
const PAGE: usize = 60;
const REMOTE_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";
/// Flathub's description as Nizho ships it, signing key included. Adding the remote from this file
/// needs no download, so it still works when that one web address misbehaves.
const REMOTE_FILE: &str = "/usr/share/nizho/flathub.flatpakrepo";

/// Sidebar sections: title, icon, freedesktop categories it shows.
const SECTIONS: &[(&str, &str, &[&str])] = &[
    ("Explore", "compass", &[]),
    ("Work & office", "briefcase", &["Office"]),
    ("Internet", "globe", &["Network", "WebBrowser", "Email"]),
    ("Messaging", "chat-circle", &["InstantMessaging", "Chat"]),
    ("Audio & video", "film-strip", &["AudioVideo", "Audio", "Video"]),
    ("Graphics", "palette", &["Graphics"]),
    ("Development", "code", &["Development"]),
    ("Games", "game-controller", &["Game"]),
];
const INSTALLED: usize = 100;
/// Archon's page for apps installed for every account (feature "archon").
#[cfg(feature = "archon")]
const SYSTEM: usize = 101;
/// Opens a window and no page.
const ABOUT: usize = 102;

const CSS: &str = "
/* One corner shape for the buttons of a window; the pill stays for pages. */
window.messagedialog .response-area button, window.messagedialog .response-area button.suggested-action { border-radius: 12px; }
.al-row { padding: 10px 14px; }
.al-tile.al-tile-small { font-size: 15px; border-radius: 8px; }
.al-card { padding: 16px; border-radius: 12px; }
.al-card:hover { background-color: alpha(@card_fg_color, 0.04); }
/* A card that only holds a button does not light up itself. */
.al-card.al-still:hover { background-color: @bg_overlay; }
/* Stands in for an app without an icon. */
.al-tile { background-color: @border_ui; color: @text_hi; border-radius: 10px; font-size: 24px; font-weight: 600; }
.al-card label { color: @card_fg_color; }
/* libadwaita fades dim text; a solid grey keeps it at 4.5:1 or more in both looks. */
label.dim-label, .al-card label.dim-label { color: @text_lo; opacity: 1; }
.al-name { font-weight: 600; font-size: 15px; }
.al-dev { font-size: 13px; }
.al-sum { font-size: 13.8px; }
.al-verified { color: @accent; }
.al-h1 { font-size: 26px; font-weight: 600; }
.al-h2 { font-size: 15px; font-weight: 600; }
.al-all { min-height: 0; padding: 2px 8px; }
.al-back { margin-left: -8px; }
.al-link { min-height: 0; padding: 0; }
.al-fact { padding: 0; }
.al-sub { font-size: 14px; }
.al-fact-k { font-size: 12px; }
.al-fact-v { font-size: 15px; font-weight: 600; }
.al-wide { color: @warn; font-weight: 600; font-size: 12px; }
.al-err { color: @danger; }
.al-reach-row { padding: 10px 0; border-top: 1px solid @border_ui; }
";

#[derive(Clone)]
struct Inst {
    name: String,
    version: String,
    user: bool,
    /// The copies in the user's account, as `nizho remove` is given them; more than one when two
    /// versions are installed side by side.
    copies: Vec<String>,
    /// There is a copy for every account, which System apps lists.
    system: bool,
    /// Its source says it gets no more updates.
    ended: bool,
    /// The app that takes its place, when it has one; there is nothing newer of the app itself then.
    replaced: Option<Upd>,
}

enum Load {
    Loading,
    Ready,
    Failed(String),
}

struct St {
    window: adw::ApplicationWindow,
    split: adw::NavigationSplitView,
    nav: adw::NavigationView,
    bar: SideBar,
    search: gtk4::SearchEntry,
    apps: RefCell<Rc<Vec<App>>>,
    picks: Vec<Pick>,
    scope: Cell<&'static str>,
    installed: RefCell<HashMap<String, Inst>>,
    updates: RefCell<Vec<Upd>>,
    /// Parts that apps share and that wait too. "Update all" takes them along.
    parts: RefCell<Vec<String>>,
    checked: RefCell<String>,
    /// Whether the last check for updates got an answer; None until the first one is over.
    answered: Cell<Option<bool>>,
    /// Flatpak could not say which apps are installed.
    unlisted: Cell<bool>,
    /// The installs under way, by app. They go on when their page is left.
    jobs: RefCell<HashMap<String, Rc<Job>>>,
    /// The apps being removed.
    removing: RefCell<HashSet<String>>,
    /// The app page opened last: its app, its buttons and the line under them.
    page: RefCell<Option<(App, gtk4::Box, gtk4::Label)>>,
    /// How an install or a removal ended, for an app whose page was not open then.
    said: RefCell<HashMap<String, (String, bool)>>,
    /// The Installed page lies under an app's page and shows what was there before a change.
    installed_old: Cell<bool>,
    /// Why the last removal from the Installed page failed; shown there until the next try.
    remove_error: RefCell<Option<String>>,
    /// Why the last "Update all" failed; shown on the Installed page until the next try.
    update_error: RefCell<Option<String>>,
    load: RefCell<Load>,
    current: Cell<usize>,
    /// What was chosen in the sidebar before "System apps", to choose again on the way back.
    before_system: Cell<usize>,
    pictures: pictures::Loader,
    /// The window's width class, for Explore.
    size: Cell<explore::Size>,
    /// Set by a first-opening Explore: brings that page up to date without moving anything.
    on_list: RefCell<Option<Rc<dyn Fn()>>>,
    /// When the list on screen was last found to be Flathub's newest, in Unix seconds.
    list_written: Cell<Option<i64>>,
}

type S = Rc<St>;

thread_local! {
    /// The window's state, once it exists (the command-line handler needs it on a second launch).
    static STATE: RefCell<Option<S>> = const { RefCell::new(None) };
    /// A request that has not been shown yet.
    static PENDING: RefCell<Option<Request>> = const { RefCell::new(None) };
    /// NIZHO_APPLIB_PAGE is read once, on the first load.
    static ENV_READ: Cell<bool> = const { Cell::new(false) };
}

fn main() {
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    crate::app::activate_once(&app, build_ui);
    // Runs in the running copy, also when a second launch hands its arguments over.
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        match request::parse_args(&args) {
            Ok(Some(r)) => PENDING.with(|p| *p.borrow_mut() = Some(r)),
            Ok(None) => {}
            Err(e) => eprintln!("nizho-capsule: {e}\n{}", request::USAGE),
        }
        app.activate();
        let has_pending = PENDING.with(|p| p.borrow().is_some());
        let st = STATE.with(|s| s.borrow().clone());
        if let (true, Some(st)) = (has_pending, st) {
            // Still loading: start() picks the request up when the list is ready.
            if !matches!(*st.load.borrow(), Load::Loading) {
                open_pending(&st);
                refresh_page(&st);
            }
        }
        0.into()
    });
    std::process::exit(app.run().value());
}

fn icon_dirs() -> Vec<PathBuf> {
    let mut d = vec![PathBuf::from("/usr/share/nizho-capsule/icons")];
    if let Some(dev) = std::env::var_os("NIZHO_APPLIB_ICONS") {
        d.push(PathBuf::from(dev));
    }
    if cfg!(debug_assertions) {
        d.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/icons")));
    }
    d
}

fn ic(name: &str) -> gtk4::Image {
    let i = gtk4::Image::from_icon_name(&format!("applib-{name}-symbolic"));
    i.set_pixel_size(16);
    i
}

fn label(text: &str, classes: &[&str]) -> gtk4::Label {
    let l = gtk4::Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

fn build_ui(app: &adw::Application) {
    crate::theme::follow_look();
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        for d in icon_dirs() {
            theme.add_search_path(d);
        }
        let p = gtk4::CssProvider::new();
        p.load_from_data(CSS);
        gtk4::style_context_add_provider_for_display(&display, &p, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
        explore::style(&display);
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("App Library")
        .default_width(1240)
        .default_height(820)
        .build();

    let sections: Vec<_> = SECTIONS.iter().enumerate().map(|(id, (name, icon, _))| side_bar::Item { id, name, icon }).collect();
    let bar = SideBar::new(
        "App Library",
        &sections,
        &[
            side_bar::Item { id: INSTALLED, name: "Installed & updates", icon: "download-simple" },
            #[cfg(feature = "archon")]
            side_bar::Item { id: SYSTEM, name: "System apps", icon: "cpu" },
            side_bar::Item { id: ABOUT, name: "About", icon: "info" },
        ],
    );
    let side_page = adw::NavigationPage::new(bar.widget(), "App Library");

    // Content
    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search Flathub"));
    search.set_width_request(420);
    search.set_height_request(36);
    search.set_valign(gtk4::Align::Center);
    search.add_css_class("al-search");
    let nav = adw::NavigationView::new();
    let content_tb = adw::ToolbarView::new();
    let top_bar = adw::HeaderBar::builder().title_widget(&search).show_back_button(true).build();
    top_bar.add_css_class("al-top");
    content_tb.add_top_bar(&top_bar);
    content_tb.set_content(Some(&nav));
    let content_page = adw::NavigationPage::new(&content_tb, "Apps");

    let split = adw::NavigationSplitView::new();
    split.set_sidebar(Some(&side_page));
    split.set_content(Some(&content_page));
    split.set_sidebar_width_unit(adw::LengthUnit::Px);
    {
        let weak = split.downgrade();
        bar.on_width(move |width| {
            let Some(split) = weak.upgrade() else { return };
            // The least may never be over the most, also in between.
            split.set_min_sidebar_width(0.0);
            split.set_max_sidebar_width(f64::from(width));
            split.set_min_sidebar_width(f64::from(width));
        });
        let bar = bar.clone();
        split.connect_collapsed_notify(move |split| bar.set_folded(split.is_collapsed()));
    }
    window.set_content(Some(&split));
    // Only the last matching breakpoint applies, so each one sets all it needs.
    let breakpoint = |condition: &str| {
        let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse(condition).unwrap());
        window.add_breakpoint(bp.clone());
        bp
    };
    let big = breakpoint("min-width: 1601px");
    let narrow = breakpoint("max-width: 999px");
    let collapsed = breakpoint("max-width: 760sp");
    let tiny = breakpoint("max-width: 699px");
    // Beside the side bar the full search would push the close button out of the window.
    narrow.add_setter(&search, "width-request", Some(&300.to_value()));
    for bp in [&collapsed, &tiny] {
        bp.add_setter(&split, "collapsed", Some(&true.to_value()));
        // A fixed search width would stop the window, and clip the page, below about 520 px.
        bp.add_setter(&search, "width-request", Some(&(-1).to_value()));
    }

    let st: S = Rc::new(St {
        window: window.clone(),
        split,
        nav,
        bar: bar.clone(),
        search: search.clone(),
        apps: RefCell::new(Rc::new(Vec::new())),
        picks: catalog::load_picks(),
        scope: Cell::new("--user"),
        installed: RefCell::new(HashMap::new()),
        updates: RefCell::new(Vec::new()),
        parts: RefCell::new(Vec::new()),
        checked: RefCell::new(String::new()),
        answered: Cell::new(None),
        unlisted: Cell::new(false),
        jobs: RefCell::default(),
        removing: RefCell::default(),
        page: RefCell::new(None),
        said: RefCell::default(),
        installed_old: Cell::new(false),
        remove_error: RefCell::new(None),
        update_error: RefCell::new(None),
        load: RefCell::new(Load::Loading),
        current: Cell::new(0),
        before_system: Cell::new(0),
        pictures: pictures::Loader::default(),
        size: Cell::new(explore::Size::default()),
        on_list: RefCell::new(None),
        list_written: Cell::new(None),
    });
    {
        let weak = Rc::downgrade(&st);
        window.connect_current_breakpoint_notify(move |w| {
            let Some(st) = weak.upgrade() else { return };
            let at = w.current_breakpoint();
            let size = match at {
                Some(b) if b == big => explore::Size::Big,
                Some(b) if b == narrow || b == collapsed => explore::Size::Narrow,
                Some(b) if b == tiny => explore::Size::Tiny,
                _ => explore::Size::Small,
            };
            if st.size.replace(size) != size {
                st.jobs.borrow().values().for_each(|job| job.fit(size));
                glib::idle_add_local_once(move || resize_explore(&st));
            }
        });
    }
    {
        let weak = Rc::downgrade(&st);
        st.nav.connect_popped(move |_, _| {
            let Some(st) = weak.upgrade() else { return };
            if st.installed_old.replace(false) {
                glib::idle_add_local_once(move || redraw_installed(&st));
            }
        });
    }
    #[cfg(feature = "archon")]
    {
        let weak = Rc::downgrade(&st);
        st.nav.connect_popped(move |_, page| {
            if page.tag().as_deref() != Some("system") {
                return;
            }
            let Some(st) = weak.upgrade() else { return };
            st.current.set(st.before_system.get());
            mark_current(&st);
        });
    }

    {
        let st = st.clone();
        bar.on_open(move |id| {
            if id == ABOUT {
                about(&st);
            } else {
                st.search.set_text("");
                show(&st, id);
            }
            mark_current(&st);
        });
    }
    {
        let st = st.clone();
        search.connect_search_changed(move |e| {
            let q = e.text().trim().to_string();
            if q.is_empty() {
                // System apps opens over another page, and that must not be the results.
                #[cfg(feature = "archon")]
                if st.current.get() == SYSTEM {
                    st.nav.replace(&[]);
                }
                show(&st, st.current.get());
            } else {
                results(&st, &q);
            }
        });
    }
    // Escape in the search field empties it, which shows the page from before the search.
    {
        let st = st.clone();
        search.connect_stop_search(move |search| {
            if search.text().is_empty() { go_back(&st) } else { search.set_text("") }
        });
    }
    let keys = gtk4::EventControllerKey::new();
    {
        let st = st.clone();
        keys.connect_key_pressed(move |_, k, _, m| {
            if k == gtk4::gdk::Key::f && m.contains(gtk4::gdk::ModifierType::CONTROL_MASK) {
                st.search.grab_focus();
                return glib::Propagation::Stop;
            }
            // From the side bar and the search field too, where the page's own Escape does not reach.
            if k == gtk4::gdk::Key::Escape {
                go_back(&st);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    window.add_controller(keys);
    // Closed while an app is being installed or removed, the window only goes out of sight, and the
    // program ends when that is done. Without it, nothing reads what the command says, and the
    // command stops or goes on depending on how far it is.
    {
        let weak = Rc::downgrade(&st);
        window.connect_close_request(move |window| match weak.upgrade() {
            Some(st) if working(&st) => {
                window.set_visible(false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
    }

    mark_current(&st);
    show(&st, 0);
    window.present();
    crate::theme::preview_shot(&window);
    // Nothing is picked out on opening. Ctrl+F goes to the search field.
    gtk4::prelude::GtkWindowExt::set_focus(&window, gtk4::Widget::NONE);
    if catalog::locate().is_none() {
        list_waiting(&st, true);
    }

    STATE.with(|s| *s.borrow_mut() = Some(st.clone()));
    let st2 = st.clone();
    glib::spawn_future_local(async move { start(&st2).await });
}

/// Explore again, for a new window width; whatever is open over it stays.
fn resize_explore(st: &S) {
    let stack = st.nav.navigation_stack();
    let pages: Vec<adw::NavigationPage> = (0..stack.n_items()).filter_map(|i| stack.item(i).and_downcast()).collect();
    if pages.first().and_then(|p| p.tag()).as_deref() != Some("explore") {
        return;
    }
    let mut pages = pages;
    pages[0] = explore::page(st);
    st.nav.replace(&pages);
}

/// Without Flathub's list, search and the categories have nothing to show.
fn list_waiting(st: &S, waiting: bool) {
    st.search.set_sensitive(!waiting);
    for i in 1..SECTIONS.len() {
        st.bar.set_can_open(i, !waiting);
    }
}

/// The list arrived, or could not be had. A first-opening Explore is changed where it stands.
fn list_changed(st: &S) {
    if matches!(*st.load.borrow(), Load::Ready) {
        list_waiting(st, false);
    }
    let first = st.on_list.borrow().clone();
    match first {
        Some(update) if st.current.get() == 0 && st.search.text().is_empty() => update(),
        _ => refresh_page(st),
    }
}

fn try_again(st: &S) {
    *st.load.borrow_mut() = Load::Loading;
    list_changed(st);
    let st = st.clone();
    glib::spawn_future_local(async move { start(&st).await });
}

/// Marks the page that shows in the side bar. An app opened by its name stands on Explore.
fn mark_current(st: &S) {
    st.bar.select(bar_row(st.current.get()));
}

fn bar_row(current: usize) -> usize {
    #[cfg(feature = "archon")]
    if current == SYSTEM {
        return SYSTEM;
    }
    if current < SECTIONS.len() || current == INSTALLED { current } else { 0 }
}

/// One step back: from an app or System apps to the page under it, from the results to the page
/// before the search, and in a narrow window from the page to the side bar.
fn go_back(st: &S) {
    if st.nav.navigation_stack().n_items() > 1 {
        st.nav.pop();
    } else if !st.search.text().is_empty() {
        st.search.set_text("");
    } else if st.split.is_collapsed() {
        st.split.set_show_content(false);
    }
}

// ── Loading ──────────────────────────────────────────────────────────────────

/// How long Flatpak may take to answer a question. What it downloads has no limit.
const ANSWER: std::time::Duration = std::time::Duration::from_secs(60);
/// How long the window waits for the installed apps before it shows Flathub's list without them.
const INSTALLED_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
const TOO_LONG: &str = "Flatpak took more than a minute to answer.";

/// A command that changes nothing and only tells: stopped after `ANSWER`.
async fn ask(args: &[&str]) -> (bool, String, String) {
    run_for(args, Some(ANSWER)).await
}

async fn run(args: &[&str]) -> (bool, String, String) {
    run_for(args, None).await
}

async fn run_for(args: &[&str], limit: Option<std::time::Duration>) -> (bool, String, String) {
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE);
    launcher.setenv("LC_ALL", "C", true);
    let argv: Vec<&std::ffi::OsStr> = args.iter().map(|s| std::ffi::OsStr::new(*s)).collect();
    match launcher.spawn(&argv) {
        Ok(p) => match match limit {
            Some(limit) => match glib::future_with_timeout(limit, p.communicate_utf8_future(None)).await {
                Ok(said) => said,
                Err(_) => {
                    p.force_exit();
                    return (false, String::new(), TOO_LONG.into());
                }
            },
            None => p.communicate_utf8_future(None).await,
        } {
            Ok((o, e)) => (
                p.is_successful(),
                o.map(|s| s.to_string()).unwrap_or_default(),
                e.map(|s| s.to_string()).unwrap_or_default(),
            ),
            Err(e) => (false, String::new(), e.to_string()),
        },
        Err(e) => (false, String::new(), e.to_string()),
    }
}

fn last_line(s: &str) -> String {
    let l = s.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("unknown error");
    // flatpak starts its messages with "error: "; the label already says what failed.
    l.strip_prefix("error: ").or_else(|| l.strip_prefix("Error: ")).unwrap_or(l).to_string()
}

fn offline() -> bool {
    std::env::var_os("NIZHO_APPLIB_OFFLINE").is_some()
}

/// Fetches the user's copy of Flathub's list with `flatpak`; on failure, its last line.
async fn update_list() -> Result<(), String> {
    let source = if std::path::Path::new(REMOTE_FILE).is_file() { REMOTE_FILE } else { REMOTE_URL };
    let (ok, _, err) = run(&["flatpak", "remote-add", "--user", "--if-not-exists", "flathub", source]).await;
    if !ok {
        return Err(last_line(&err));
    }
    let (ok, _, err) = run(&["flatpak", "update", "--user", "--appstream", "flathub"]).await;
    if ok { Ok(()) } else { Err(last_line(&err)) }
}

/// Reads the list on this computer. A list that cannot be read leaves the one in use.
async fn read_list(st: &S) {
    let Some((dir, scope)) = catalog::locate() else {
        *st.load.borrow_mut() = Load::Failed("Flathub's list isn't on this computer yet.".into());
        return;
    };
    st.scope.set(scope);
    let written = catalog::dated(&dir);
    let failed = match gio::spawn_blocking(move || catalog::load(&dir)).await {
        Ok(Ok(apps)) => {
            *st.apps.borrow_mut() = Rc::new(apps);
            st.list_written.set(written);
            *st.load.borrow_mut() = Load::Ready;
            #[cfg(feature = "archon")]
            packages::set_catalog(st.apps.borrow().clone());
            return;
        }
        Ok(Err(e)) => e,
        Err(_) => "Reading Flathub's list failed.".into(),
    };
    if st.apps.borrow().is_empty() {
        *st.load.borrow_mut() = Load::Failed(failed);
    }
}

/// A list without a date, or with one in the future, counts as old.
fn a_day_old(dated: Option<i64>, now: i64) -> bool {
    dated.map_or(true, |then| !(0..=86400).contains(&(now - then)))
}

/// Shows the list this computer has at once, then fetches a newer one behind it (at most once
/// a day). Without one, fetches it first.
async fn start(st: &S) {
    let stale = !offline() && a_day_old(catalog::dated(&catalog::user_dir()), glib::real_time() / 1_000_000);
    let had = catalog::locate().is_some();
    if !had && stale {
        if let Err(why) = update_list().await {
            if catalog::locate().is_none() {
                *st.load.borrow_mut() = Load::Failed(why);
                list_changed(st);
                return;
            }
        }
    }
    read_list(st).await;
    let mut installed = glib::spawn_future_local({
        let st = st.clone();
        async move { refresh_installed(&st).await }
    });
    let late = glib::future_with_timeout(INSTALLED_WAIT, &mut installed).await.is_err();
    open_pending(st);
    list_changed(st);
    if late {
        let _ = installed.await;
        refresh_page(st);
    }
    // The page on screen keeps what it shows; the next one opened has the newer list.
    if had && stale && update_list().await.is_ok() {
        read_list(st).await;
    }
    check_updates(st).await;
}

/// Show the pending request, if any: one from the command line, else (first load only) the
/// NIZHO_APPLIB_PAGE environment variable (previews, tests).
fn open_pending(st: &S) {
    let mut req = PENDING.with(|p| p.borrow_mut().take());
    if req.is_none() && !ENV_READ.with(|e| e.replace(true)) {
        req = std::env::var("NIZHO_APPLIB_PAGE").ok().and_then(|p| request::parse_page(&p));
    }
    if let Some(r) = req {
        open(st, r);
    }
}

fn open(st: &S, req: Request) {
    st.nav.replace(&[]);
    if !matches!(req, Request::Search(_)) {
        st.search.set_text("");
    }
    match req {
        Request::App(id) => {
            let found = st.apps.borrow().iter().find(|a| a.id == id).cloned();
            match found {
                Some(a) => {
                    st.current.set(usize::MAX);
                    show_section_page(st, 0);
                    app_page(st, &a);
                }
                // Not in the list (or the list is missing): search for the id instead.
                None => open(st, Request::Search(id)),
            }
        }
        Request::Section(n) => {
            st.current.set(n);
            mark_current(st);
        }
        Request::Installed => {
            st.current.set(INSTALLED);
            mark_current(st);
        }
        Request::System => {
            #[cfg(feature = "archon")]
            {
                st.current.set(SYSTEM);
                mark_current(st);
            }
        }
        Request::Search(q) => st.search.set_text(&q),
    }
}

async fn refresh_installed(st: &S) {
    let (ok, out, _) = ask(&["flatpak", "list", "--app", updates::INSTALLED]).await;
    st.unlisted.set(!ok);
    if !ok {
        return;
    }
    *st.installed.borrow_mut() = read_installed(&out);
}

/// The apps in what `flatpak list` printed. The user's own copy of an app stands for it when it is
/// also there for every account.
fn read_installed(out: &str) -> HashMap<String, Inst> {
    let mut m: HashMap<String, Inst> = HashMap::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        let at = |i: usize| f.get(i).copied().unwrap_or("");
        let refname = format!("app/{}", at(4));
        let (ended, to) = updates::end_of_life(at(6)).unwrap_or_default();
        let (user, known) = (f[3] == "user", updates::id_of(&refname, "app") == Some(f[0]));
        let copies = if !user { Vec::new() } else { vec![if known { refname.clone() } else { f[0].to_string() }] };
        let replaced = to.filter(|_| user && known).map(|to| Upd {
            id: f[0].into(),
            refname,
            origin: at(5).into(),
            version: String::new(),
            size: String::new(),
            moves_to: Some(to),
            ended,
        });
        let new = Inst { name: f[1].into(), version: f[2].into(), user, copies, system: f[3] == "system", ended, replaced };
        match m.get_mut(f[0]) {
            None => {
                m.insert(f[0].to_string(), new);
            }
            Some(had) if user && !had.user => *had = Inst { system: had.system, ..new },
            Some(had) => {
                had.system |= new.system;
                had.copies.extend(new.copies);
            }
        }
    }
    m
}

async fn check_updates(st: &S) {
    // --all: without it Flatpak keeps quiet about apps that their source has ended or replaced.
    let (ok, out, err) = ask(&["flatpak", "remote-ls", "--user", "--updates", "--all", updates::WAITING]).await;
    let (mut v, parts) = if ok {
        let inst = st.installed.borrow();
        updates::waiting(&out, |id| inst.is_empty() || inst.contains_key(id))
    } else {
        Default::default()
    };
    *st.parts.borrow_mut() = parts;
    st.answered.set(Some(ok));
    // The last build of a replaced app is no update, but there is an app to move to.
    let mut replaced: Vec<Upd> = st.installed.borrow().values().filter_map(|i| i.replaced.clone()).collect();
    replaced.retain(|r| !v.iter().any(|u| u.id == r.id));
    replaced.sort_by(|a, b| a.id.cmp(&b.id));
    v.append(&mut replaced);
    let n = v.len();
    *st.updates.borrow_mut() = v;
    let now = glib::DateTime::now_local().ok().and_then(|t| t.format("%H:%M").ok());
    // After a check that failed, the last line keeps the time of the one that did not.
    if let (true, Some(t)) = (ok, &now) {
        st.bar.set_foot(&format!("Updates checked at {t}"));
    }
    *st.checked.borrow_mut() = if ok {
        now.map(|t| format!("Checked at {t}.")).unwrap_or_default()
    } else if err == TOO_LONG {
        format!("Couldn't check for updates: {TOO_LONG} Try again.")
    } else {
        "Couldn't check for updates. Check the internet connection and try again.".into()
    };
    st.bar.set_updates(INSTALLED, n);
    if st.current.get() == INSTALLED && st.search.text().is_empty() && st.nav.navigation_stack().n_items() <= 1 {
        show(st, INSTALLED);
    }
}

fn refresh_page(st: &S) {
    if !st.search.text().is_empty() {
        results(st, st.search.text().trim());
    } else {
        // Keep an open app page; rebuild the list under it.
        let depth = st.nav.navigation_stack().n_items();
        if depth <= 1 {
            show(st, st.current.get());
        }
    }
}

// ── Pages ────────────────────────────────────────────────────────────────────

/// A page with a title. Card grids are `wide` and use the whole window; pages of rows keep a
/// limit, so a row's button stays near its name.
fn scaffold(title: &str, sub: &str, wide: bool) -> (gtk4::ScrolledWindow, gtk4::Box) {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.set_margin_top(28);
    body.set_margin_bottom(40);
    body.set_margin_start(40);
    body.set_margin_end(40);
    body.append(&label(title, &["al-h1"]));
    if !sub.is_empty() {
        let s = label(sub, &["al-sub", "dim-label"]);
        s.set_margin_top(6);
        body.append(&s);
    }
    let sc = gtk4::ScrolledWindow::new();
    sc.set_hscrollbar_policy(gtk4::PolicyType::Never);
    if wide {
        sc.set_child(Some(&body));
    } else {
        let clamp = adw::Clamp::builder().maximum_size(1120).tightening_threshold(900).child(&body).build();
        sc.set_child(Some(&clamp));
    }
    (sc, body)
}

fn heading(body: &gtk4::Box, title: &str, note: &str) {
    let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    h.set_margin_top(30);
    h.set_margin_bottom(14);
    let t = label(title, &["al-h2"]);
    t.set_hexpand(true);
    h.append(&t);
    if !note.is_empty() {
        let n = label(note, &["caption", "dim-label"]);
        n.set_valign(gtk4::Align::End);
        h.append(&n);
    }
    body.append(&h);
}

/// A heading over a card grid: the note and anything added later stay beside the title,
/// however wide the window is.
fn shelf_heading(body: &gtk4::Box, title: &str, note: &str) -> gtk4::Box {
    let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    h.set_margin_top(30);
    h.set_margin_bottom(14);
    let t = label(title, &["al-h2"]);
    t.set_wrap_mode(gtk4::pango::WrapMode::Word);
    h.append(&t);
    let n = label(note, &["caption", "dim-label"]);
    n.set_valign(gtk4::Align::Center);
    h.append(&n);
    body.append(&h);
    h
}

fn app_icon(a: Option<&App>, size: i32) -> gtk4::Image {
    let i = match a.and_then(|a| a.icon.as_ref()) {
        Some(p) => gtk4::Image::from_file(p),
        None => gtk4::Image::from_icon_name("applib-package-symbolic"),
    };
    i.set_pixel_size(size);
    i.set_valign(gtk4::Align::Start);
    i
}

fn verified_mark() -> gtk4::Image {
    let v = gtk4::Image::from_icon_name("applib-seal-check-symbolic");
    v.set_pixel_size(14);
    v.add_css_class("al-verified");
    v.set_tooltip_text(Some("Flathub checked that this publisher controls the website or code account the app is named after."));
    v
}

fn publisher(a: &App) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let name = if a.developer.is_empty() { "Unknown publisher" } else { a.developer.as_str() };
    let l = label(name, &["al-dev", "dim-label"]);
    l.set_max_width_chars(40);
    l.set_wrap(false);
    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    b.append(&l);
    if a.verified {
        b.append(&verified_mark());
    }
    b
}

/// One app card. `about` replaces Flathub's summary (Nizho's own line for its picks).
fn card(st: &S, a: Option<&App>, name: &str, about: &str, id: &str, lines: i32) -> gtk4::Button {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    row.append(&app_icon(a, 52));
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    col.set_hexpand(true);
    let n = label(name, &["al-name"]);
    n.set_max_width_chars(32);
    n.set_wrap(false);
    n.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    col.append(&n);
    if let Some(a) = a {
        col.append(&publisher(a));
    }
    let s = label(about, &["al-sum"]);
    // Keeps the card's minimum small; the grid decides the width.
    s.set_max_width_chars(22);
    s.set_width_chars(16);
    s.set_margin_top(5);
    s.set_lines(lines);
    s.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    col.append(&s);
    row.append(&col);
    let b = gtk4::Button::new();
    b.add_css_class("card");
    b.add_css_class("al-card");
    b.set_child(Some(&row));
    let st = st.clone();
    let id = id.to_string();
    b.connect_clicked(move |_| {
        let found = st.apps.borrow().iter().find(|a| a.id.eq_ignore_ascii_case(&id)).cloned();
        if let Some(a) = found {
            app_page(&st, &a);
        }
    });
    b
}

fn find<'a>(apps: &'a [App], id: &str) -> Option<&'a App> {
    apps.iter().find(|a| a.id.eq_ignore_ascii_case(id))
}

fn show(st: &S, idx: usize) {
    #[cfg(feature = "archon")]
    if idx == SYSTEM {
        show_system(st);
        return;
    }
    st.current.set(idx);
    st.nav.replace(&[]);
    show_section_page(st, idx);
    st.split.set_show_content(true);
}

/// "System apps" goes on top of the page it was opened from, so that going back finds that
/// page as it was left.
#[cfg(feature = "archon")]
fn show_system(st: &S) {
    st.split.set_show_content(true);
    if st.nav.visible_page().is_some_and(|p| p.tag().as_deref() == Some("system")) {
        st.current.set(SYSTEM);
        return;
    }
    if st.nav.visible_page().is_none() {
        show_section_page(st, 0);
        st.current.set(0);
    }
    let before = st.current.get();
    st.before_system.set(if before == SYSTEM { 0 } else { before });
    st.current.set(SYSTEM);
    let (sc, body) = scaffold("System apps", "Apps installed for every account. Archon, Nizho's system package service, makes every change.", true);
    body.set_vexpand(true);
    // The lists on it end at the window's edge, not above an empty strip.
    body.set_margin_bottom(0);
    body.append(&packages::page());
    let back = add_back(st, &sc, &body);
    let page = adw::NavigationPage::new(&sc, "System apps");
    page.set_tag(Some("system"));
    // The sidebar row holds the focus, where Escape and Alt+Left don't reach the page.
    if let Some(back) = back {
        page.connect_shown(move |_| {
            back.grab_focus();
        });
    }
    st.nav.push(&page);
}

/// A way back to the page under this one, at the top left of the window's content: the header
/// bar is outside the page stack and has none. Call before the new page is pushed. Escape and
/// Alt+Left do the same, from libadwaita.
fn add_back(st: &S, sc: &gtk4::ScrolledWindow, body: &gtk4::Box) -> Option<gtk4::Button> {
    let under = st.nav.visible_page()?;
    let view = sc.child().and_downcast::<gtk4::Viewport>()?;
    let content = view.child()?;
    keep_scroll(&under);
    let back = gtk4::Button::new();
    let text = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    text.append(&ic("caret-left"));
    let name = gtk4::Label::new(Some(&under.title()));
    name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    name.set_max_width_chars(40);
    text.append(&name);
    back.set_child(Some(&text));
    back.set_halign(gtk4::Align::Start);
    back.set_margin_top(28);
    back.set_margin_start(40);
    back.set_margin_bottom(16);
    for c in ["flat", "al-all", "al-back"] {
        back.add_css_class(c);
    }
    let nav = st.nav.clone();
    back.connect_clicked(move |_| {
        nav.pop();
    });
    body.set_margin_top(0);
    view.set_child(None::<&gtk4::Widget>);
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    page.append(&back);
    page.append(&content);
    sc.set_child(Some(&page));
    Some(back)
}

/// Puts `page` back where it was scrolled to when it is next shown. Without this, coming back
/// moves to whichever card libadwaita gives the focus to.
fn keep_scroll(page: &adw::NavigationPage) {
    let Some(sc) = page.child().and_downcast::<gtk4::ScrolledWindow>() else { return };
    let adjustment = sc.vadjustment();
    let value = adjustment.value();
    let once = Rc::new(RefCell::new(None));
    let handler = {
        let once = once.clone();
        page.connect_shown(move |page| {
            if let Some(id) = once.take() {
                page.disconnect(id);
            }
            let adjustment = adjustment.clone();
            glib::idle_add_local_once(move || adjustment.set_value(value));
        })
    };
    once.replace(Some(handler));
}

fn show_section_page(st: &S, idx: usize) {
    let page = if idx == INSTALLED {
        installed_page(st)
    } else if idx == 0 || idx >= SECTIONS.len() {
        explore::page(st)
    } else {
        category_page(st, idx)
    };
    st.nav.push(&page);
}

fn status_block(st: &S, body: &gtk4::Box) -> bool {
    match &*st.load.borrow() {
        Load::Ready => true,
        Load::Loading => {
            let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            b.set_margin_top(24);
            let sp = gtk4::Spinner::new();
            sp.start();
            b.append(&sp);
            b.append(&label("Getting the list of apps from Flathub…", &["dim-label"]));
            body.append(&b);
            false
        }
        Load::Failed(why) => {
            let b = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            b.set_margin_top(24);
            b.append(&label("Couldn't get the list of apps from Flathub. Check the internet connection and try again.", &[]));
            b.append(&label(why, &["caption", "dim-label"]));
            let retry = gtk4::Button::with_label("Try again");
            retry.set_halign(gtk4::Align::Start);
            let s = st.clone();
            retry.connect_clicked(move |_| {
                *s.load.borrow_mut() = Load::Loading;
                refresh_page(&s);
                let s2 = s.clone();
                glib::spawn_future_local(async move { start(&s2).await });
            });
            b.append(&retry);
            body.append(&b);
            false
        }
    }
}

fn picks_grid(st: &S) -> gtk4::Box {
    let apps = st.apps.borrow().clone();
    let g = grid::card_grid(0, None);
    for p in &st.picks {
        g.append(&card(st, find(&apps, &p.id), &p.name, &p.about, &p.id, 5));
    }
    g
}

fn first_sentence(text: &str) -> String {
    text.split_once(". ").map_or_else(|| text.to_string(), |(first, _)| format!("{first}."))
}

/// Every one of Nizho's picks, reached from Explore.
fn picks_page(st: &S) {
    let (sc, body) = scaffold("Picked by Nizho", "A selection, not an audit.", true);
    let what = label("Apps from Flathub. Before you install one, its page shows what it can reach.", &["al-sub", "dim-label"]);
    what.set_margin_top(6);
    body.append(&what);
    let g = picks_grid(st);
    g.set_margin_top(22);
    // Seven columns would make the cards narrow and leave the last row nearly empty.
    grid::max_columns(&g, 5);
    body.append(&g);
    add_back(st, &sc, &body);
    st.nav.push(&adw::NavigationPage::new(&sc, "Picked by Nizho"));
}

fn in_section(a: &App, idx: usize) -> bool {
    let cats = SECTIONS[idx].2;
    let chat = a.categories.iter().any(|c| c == "InstantMessaging" || c == "Chat");
    // Messaging apps are Network apps too; keep them out of Internet.
    if idx == 2 && chat {
        return false;
    }
    a.categories.iter().any(|c| cats.contains(&c.as_str()))
}

fn paged_grid(st: &S, body: &gtk4::Box, list: Rc<Vec<usize>>) {
    let g = grid::card_grid(0, None);
    body.append(&g);
    let more = gtk4::Button::with_label("Show more");
    more.set_halign(gtk4::Align::Center);
    more.set_margin_top(20);
    more.add_css_class("pill");
    body.append(&more);
    let shown = Rc::new(Cell::new(0usize));
    let fill = {
        let st = st.clone();
        let g = g.clone();
        let more = more.clone();
        let shown = shown.clone();
        move || {
            let apps = st.apps.borrow().clone();
            let from = shown.get();
            for &i in list.iter().skip(from).take(PAGE) {
                let a = &apps[i];
                g.append(&card(&st, Some(a), &a.name, &a.summary, &a.id, 2));
            }
            shown.set((from + PAGE).min(list.len()));
            more.set_visible(shown.get() < list.len());
            grid::whole_rows(&g, shown.get() < list.len());
        }
    };
    fill();
    more.connect_clicked(move |_| fill());
}

fn category_page(st: &S, idx: usize) -> adw::NavigationPage {
    let title = SECTIONS[idx].0;
    let apps = st.apps.borrow().clone();
    let list: Vec<usize> = (0..apps.len()).filter(|&i| in_section(&apps[i], idx)).collect();
    let sub = if matches!(*st.load.borrow(), Load::Ready) {
        format!("{} apps on Flathub, A to Z.", list.len())
    } else {
        String::new()
    };
    let (sc, body) = scaffold(title, &sub, true);
    if status_block(st, &body) {
        let spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        spacer.set_margin_top(22);
        body.append(&spacer);
        paged_grid(st, &body, Rc::new(list));
    }
    adw::NavigationPage::new(&sc, title)
}

fn results(st: &S, q: &str) {
    let apps = st.apps.borrow().clone();
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
    let mut hits: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let name = a.name.to_lowercase();
            let hay = format!("{name} {} {} {}", a.summary.to_lowercase(), a.keywords.join(" "), a.id.to_lowercase());
            if !words.iter().all(|w| hay.contains(w.as_str())) {
                return None;
            }
            let q = words.join(" ");
            let rank = if name == q { 0 } else if name.starts_with(&q) { 1 } else if name.contains(&q) { 2 } else { 3 };
            Some((rank, i))
        })
        .collect();
    hits.sort();
    let title = format!("Results for “{q}”");
    let sub = match hits.len() {
        0 => String::new(),
        1 => "1 app".into(),
        n => format!("{n} apps"),
    };
    let (sc, body) = scaffold(&title, &sub, true);
    if status_block(st, &body) {
        if hits.is_empty() {
            let l = label(&format!("No app on Flathub matches “{q}”."), &["dim-label"]);
            l.set_margin_top(24);
            body.append(&l);
        } else {
            let spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            spacer.set_margin_top(22);
            body.append(&spacer);
            paged_grid(st, &body, Rc::new(hits.into_iter().map(|(_, i)| i).collect()));
        }
    }
    st.nav.replace(&[adw::NavigationPage::new(&sc, &title)]);
    st.split.set_show_content(true);
}

// ── App page ─────────────────────────────────────────────────────────────────

fn fact(k: &str, v: &str) -> (gtk4::Box, gtk4::Label) {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    b.append(&label(k, &["al-fact-k", "dim-label"]));
    let val = label(v, &["al-fact-v"]);
    b.append(&val);
    (b, val)
}

fn licence_text(spdx: &str) -> String {
    if spdx.is_empty() {
        "Not stated".into()
    } else if spdx.contains("LicenseRef-proprietary") {
        "Proprietary".into()
    } else {
        spdx.to_string()
    }
}

/// The text for a homepage link. Catalogue addresses that are not web pages get no link.
fn web_host(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    (web && !rest.is_empty()).then(|| rest.trim_end_matches('/'))
}

fn app_page(st: &S, a: &App) {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.set_margin_top(28);
    body.set_margin_bottom(40);
    body.set_margin_start(40);
    body.set_margin_end(40);

    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 22);
    top.append(&app_icon(Some(a), 96));
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    col.set_valign(gtk4::Align::Center);
    col.append(&label(&a.name, &["al-h1"]));
    col.append(&publisher(a));
    col.append(&label(&a.summary, &["al-sub"]));
    top.append(&col);
    let actions = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    actions.set_valign(gtk4::Align::Center);
    actions.set_margin_start(10);
    top.append(&actions);
    body.append(&top);
    let note = label("", &["caption"]);
    note.set_xalign(0.0);
    note.set_visible(false);
    note.set_margin_top(8);
    body.append(&note);
    *st.page.borrow_mut() = Some((a.clone(), actions.clone(), note.clone()));
    fill_actions(st, a, &actions, &note);

    // Wraps to two or three a line on a narrow window instead of breaking words.
    let facts = gtk4::FlowBox::new();
    facts.set_selection_mode(gtk4::SelectionMode::None);
    facts.set_column_spacing(40);
    facts.set_row_spacing(14);
    facts.set_max_children_per_line(4);
    facts.set_min_children_per_line(2);
    facts.set_halign(gtk4::Align::Start);
    facts.set_margin_top(26);
    let (f1, version) = fact("Version", if a.version.is_empty() { "Not stated" } else { &a.version });
    let (f2, dl) = fact("Download", "…");
    let (f3, disk) = fact("On disk", "…");
    let (f4, _) = fact("Licence", &licence_text(&a.license));
    for f in [&f1, &f2, &f3, &f4] {
        facts.insert(f, -1);
        // Nothing to press here, so the keyboard passes them by.
        if let Some(cell) = f.parent() {
            cell.set_focusable(false);
            cell.add_css_class("al-fact");
        }
    }
    let fact_block = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    fact_block.append(&facts);
    let dl_note = label("", &["caption", "dim-label"]);
    dl_note.set_xalign(0.0);
    dl_note.set_wrap(true);
    dl_note.set_margin_top(8);
    dl_note.set_visible(false);
    fact_block.append(&dl_note);

    let reach = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    shelf_heading(&reach, "What it can reach", "From the app's Flatpak permissions");
    let reach_list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let wait = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let sp = gtk4::Spinner::new();
    sp.start();
    wait.append(&sp);
    wait.append(&label("Asking Flathub…", &["dim-label"]));
    reach_list.append(&wait);
    reach.append(&reach_list);

    let about = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    shelf_heading(&about, "About", "");
    for p in a.description.iter().take(12) {
        match p {
            Para::P(t) => about.append(&label(t, &[])),
            Para::Li(t) => about.append(&label(&format!("•  {t}"), &[])),
        }
    }
    if a.description.is_empty() {
        about.append(&label(&a.summary, &[]));
    }
    let source = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    source.set_margin_top(10);
    let for_all = st.installed.borrow().get(&a.id).is_some_and(|i| !i.user);
    let whose = if for_all { "" } else { " Installs for your account only." };
    let src = label(&format!("Source: Flathub, {}.{whose}", a.id), &["caption", "dim-label"]);
    source.append(&src);
    if let Some(host) = web_host(&a.homepage) {
        let link = gtk4::LinkButton::with_label(&a.homepage, host);
        link.set_halign(gtk4::Align::Start);
        link.add_css_class("al-link");
        source.append(&link);
    }
    body.append(&columns::app_columns(&fact_block, &reach, &about, &source));

    let sc = gtk4::ScrolledWindow::new();
    sc.set_hscrollbar_policy(gtk4::PolicyType::Never);
    sc.set_child(Some(&body));
    add_back(st, &sc, &body);
    st.nav.push(&adw::NavigationPage::new(&sc, &a.name));
    st.split.set_show_content(true);

    let id = a.id.clone();
    let scope = st.scope.get();
    let not_installed = !st.installed.borrow().contains_key(&a.id);
    glib::spawn_future_local(async move {
        let (ok, out, err) = ask(&["flatpak", "remote-info", scope, "flathub", &id]).await;
        let pick = |key: &str| {
            out.lines().find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_string()))
        };
        if ok {
            dl.set_label(&pick("Download Size:").unwrap_or_else(|| "Not stated".into()));
            disk.set_label(&pick("Installed Size:").unwrap_or_else(|| "Not stated".into()));
            if let Some(v) = pick("Version:") {
                version.set_label(&v);
            }
        } else {
            dl.set_label("Unavailable");
            disk.set_label("Unavailable");
        }
        // What installing it downloads and takes on this computer now: the app plus the shared parts
        // (runtimes) it needs that aren't here yet. Flathub's own two sizes are the app alone.
        if ok && not_installed && scope == "--user" {
            let (sok, sout, _) = ask(&["nizho", "size", &id, "--any"]).await;
            if let Some((total, app)) = sok.then(|| parse_size(&sout)).flatten() {
                if total > 0 {
                    dl.set_label(&glib::format_size(total));
                    let needed = parse_disk(&sout);
                    if let Some(needed) = needed {
                        disk.set_label(&glib::format_size(needed));
                    }
                    if let Some(text) = size_note(total, app, needed.is_some()) {
                        dl_note.set_label(&text);
                        dl_note.set_visible(true);
                    }
                }
            }
        }
        let (ok, meta, err2) = if err == TOO_LONG {
            (false, String::new(), err.clone())
        } else {
            ask(&["flatpak", "remote-info", "--show-metadata", scope, "flathub", &id]).await
        };
        while let Some(c) = reach_list.first_child() {
            reach_list.remove(&c);
        }
        if !ok {
            let why = if err2.is_empty() { err } else { err2 };
            reach_list.append(&label(&format!("Couldn't ask Flathub: {}", last_line(&why)), &["al-err"]));
            reach_list.append(&label("Nothing is installed without this list. Check the internet connection and open the app again.", &["caption", "dim-label"]));
            return;
        }
        for r in perms::parse(&meta) {
            reach_list.append(&reach_row(&r));
        }
        let c = label(perms::CAVEAT, &["caption", "dim-label"]);
        c.set_margin_top(12);
        reach_list.append(&c);
    });
}

/// One thing an app can reach.
fn reach_row(r: &perms::Reach) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    row.add_css_class("al-reach-row");
    let i = ic(r.icon);
    i.set_pixel_size(18);
    i.set_valign(gtk4::Align::Start);
    i.add_css_class("dim-label");
    row.append(&i);
    let t = label(&r.text, &[]);
    row.append(&t);
    if r.wide {
        let w = label("Broad access", &["al-wide"]);
        w.set_wrap(false);
        w.set_valign(gtk4::Align::Start);
        row.append(&w);
    }
    row
}

fn clear(b: &gtk4::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// Puts a line under the buttons of an app's page, or takes it away.
fn say(note: &gtk4::Label, said: Option<(String, bool)>) {
    note.set_visible(said.is_some());
    note.remove_css_class("al-err");
    if let Some((text, wrong)) = said {
        note.set_label(&text);
        if wrong {
            note.add_css_class("al-err");
        }
    }
}

fn working(st: &S) -> bool {
    !st.jobs.borrow().is_empty() || !st.removing.borrow().is_empty()
}

/// After an install or a removal: the app's page and the Installed page show how it is now. What is
/// to be said about it waits for the app's page if that isn't open.
fn app_changed(st: &S, id: &str, said: Option<(String, bool)>) {
    match said {
        Some(said) => st.said.borrow_mut().insert(id.to_string(), said),
        None => st.said.borrow_mut().remove(id),
    };
    let page = st.page.borrow().clone().filter(|(a, actions, _)| a.id == id && actions.root().is_some());
    if let Some((a, actions, note)) = page {
        fill_actions(st, &a, &actions, &note);
    }
    redraw_installed(st);
    if !working(st) && !st.window.is_visible() {
        st.window.destroy();
    }
}

/// Draws the Installed page again if it is on screen, and keeps it where it was scrolled to.
fn redraw_installed(st: &S) {
    if st.current.get() != INSTALLED || !st.search.text().is_empty() {
        return;
    }
    if st.nav.navigation_stack().n_items() > 1 {
        st.installed_old.set(true);
        return;
    }
    let at = |st: &S| st.nav.visible_page().and_then(|p| p.child()).and_downcast::<gtk4::ScrolledWindow>().map(|sc| sc.vadjustment());
    let was = at(st).map_or(0.0, |a| a.value());
    show(st, INSTALLED);
    if let (true, Some(now)) = (was > 0.0, at(st)) {
        let once = Cell::new(false);
        now.connect_changed(move |a| {
            if a.upper() > a.page_size() && !once.replace(true) {
                a.set_value(was);
            }
        });
    }
}

/// Installs an app. Cancel stops the download itself; what had been put in place of the app by then
/// is taken off again, so that it is either installed or not.
fn install(st: &S, a: &App) {
    let job = Job::new(&a.id);
    st.jobs.borrow_mut().insert(a.id.clone(), job.clone());
    app_changed(st, &a.id, None);
    if std::env::var_os("NIZHO_APPLIB_SHOTS").is_some() {
        // Previews and tests: the screen while the download is under way.
        let w = st.window.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || shot(&w, "installing"));
    }
    let (st, a) = (st.clone(), a.clone());
    glib::spawn_future_local(async move {
        let command = ["nizho", "install", &a.id, "--yes", "--any", "--progress"];
        let (end, out) = stop::run(&command, &job.stop, |l| job.update(l)).await;
        job.ended();
        let listed = || (!st.unlisted.get()).then(|| st.installed.borrow().get(&a.id).is_some_and(|i| i.user));
        refresh_installed(&st).await;
        let cancelled = job.stop.asked();
        // Only what this install put there: the app can also have come from somewhere else.
        if cancelled && end == stop::End::Failed && listed() == Some(true) && job.own.get() {
            let _ = remove(&st, &a.id).await;
            refresh_installed(&st).await;
        }
        let why = last_line(&out);
        let said = stop::Ended { name: &a.name, end, cancelled, listed: listed(), shared: job.shared.get(), why: &why }.words();
        st.jobs.borrow_mut().remove(&a.id);
        app_changed(&st, &a.id, said);
    });
}

fn fill_actions(st: &S, a: &App, actions: &gtk4::Box, note: &gtk4::Label) {
    clear(actions);
    let job = st.jobs.borrow().get(&a.id).cloned();
    if let Some(job) = job {
        job.fit(st.size.get());
        job.show_in(actions);
        say(note, Some(("The first app of a kind also downloads the parts it shares with others, so it can take longer.".into(), false)));
        if next_step().as_deref() == Some("cancel") {
            test_step(st, &job.view);
        }
        return;
    }
    if st.removing.borrow().contains(&a.id) {
        say(note, None);
        busy(actions, "Removing…");
        return;
    }
    let said = st.said.borrow_mut().remove(&a.id);
    say(note, said);
    let inst = st.installed.borrow().get(&a.id).cloned();
    match inst {
        None => {
            let b = gtk4::Button::with_label("Install");
            b.add_css_class("suggested-action");
            b.add_css_class("pill");
            actions.append(&b);
            let (st, a) = (st.clone(), a.clone());
            b.connect_clicked(move |_| install(&st, &a));
        }
        Some(i) => {
            let open = gtk4::Button::with_label("Open");
            open.add_css_class("suggested-action");
            open.add_css_class("pill");
            let id = a.id.clone();
            open.connect_clicked(move |_| launch(&id));
            actions.append(&open);
            if i.user {
                let rm = gtk4::Button::with_label("Remove");
                rm.add_css_class("flat");
                let (st, a) = (st.clone(), a.clone());
                rm.connect_clicked(move |_| confirm_remove(&st, &a.id, &a.name));
                actions.append(&rm);
            } else {
                #[cfg(feature = "archon")]
                if i.system {
                    let there = gtk4::Button::with_label("System apps");
                    there.add_css_class("flat");
                    let st = st.clone();
                    there.connect_clicked(move |_| {
                        show(&st, SYSTEM);
                        mark_current(&st);
                    });
                    actions.append(&there);
                }
                let why = label(why_not_here(&i), &["caption", "dim-label"]);
                why.set_max_width_chars(24);
                actions.append(&why);
            }
        }
    }
    test_step(st, actions);
}

/// Why an app that isn't the user's own has no Remove here.
fn why_not_here(i: &Inst) -> &'static str {
    if cfg!(feature = "archon") && i.system {
        "Installed for every account. Remove it in System apps."
    } else if i.system {
        "Installed for every account. App Library only removes apps from yours."
    } else {
        "Installed in another Flatpak folder. App Library only removes apps from your account."
    }
}

// ── Test hook ────────────────────────────────────────────────────────────────
// NIZHO_APPLIB_ACT=install,remove presses those buttons on the open app page, one per state,
// with the same click handlers a mouse uses; NIZHO_APPLIB_SHOTS=<dir> saves a PNG of every
// state, and the app quits after the last one. Does nothing when NIZHO_APPLIB_ACT is unset.
thread_local! {
    static STEP: Cell<usize> = const { Cell::new(0) };
}

fn shot(window: &adw::ApplicationWindow, name: &str) {
    let Some(dir) = std::env::var_os("NIZHO_APPLIB_SHOTS") else { return };
    let paintable = gtk4::WidgetPaintable::new(Some(window));
    let snap = gtk4::Snapshot::new();
    paintable.snapshot(&snap, window.width() as f64, window.height() as f64);
    if let (Some(node), Some(r)) = (snap.to_node(), window.native().and_then(|n| n.renderer())) {
        let _ = r.render_texture(&node, None).save_to_png(PathBuf::from(dir).join(format!("{name}.png")));
    }
}

/// The button that the test presses next.
fn next_step() -> Option<String> {
    let plan = std::env::var("NIZHO_APPLIB_ACT").ok()?;
    plan.split(',').nth(STEP.with(|c| c.get())).map(String::from)
}

fn test_step(st: &S, actions: &gtk4::Box) {
    let Ok(plan) = std::env::var("NIZHO_APPLIB_ACT") else { return };
    let steps: Vec<String> = plan.split(',').map(String::from).collect();
    let n = STEP.with(|c| c.get());
    let (st, actions) = (st.clone(), actions.clone());
    glib::timeout_add_local_once(std::time::Duration::from_millis(3000), move || {
        shot(&st.window, &format!("step{n}"));
        let Some(want) = steps.get(n) else {
            st.window.close();
            return;
        };
        STEP.with(|c| c.set(n + 1));
        let mut w = actions.first_child();
        while let Some(x) = w {
            if let Ok(b) = x.clone().downcast::<gtk4::Button>() {
                if b.label().is_some_and(|l| l.eq_ignore_ascii_case(want)) {
                    b.emit_clicked();
                    return;
                }
            }
            w = x.next_sibling();
        }
        eprintln!("test: no {want} button");
        st.window.close();
    });
}

/// An install under way: a bar, how much has arrived, and Cancel. Until the first numbers come (or
/// with an older `nizho` that sends none) the bar pulses.
struct Job {
    id: String,
    view: gtk4::Box,
    side: gtk4::Box,
    bar: gtk4::ProgressBar,
    text: gtk4::Label,
    cancel: gtk4::Button,
    stop: Rc<stop::Stop>,
    pulse: RefCell<Option<glib::SourceId>>,
    /// (when, bytes done) over the last SPEED_WINDOW, for the time left.
    samples: RefCell<std::collections::VecDeque<(std::time::Instant, u64)>>,
    /// The part being installed now.
    part: RefCell<String>,
    /// The app itself, or a part of its own, has had its turn.
    own: Cell<bool>,
    /// A part that other apps can use too is installed.
    shared: Cell<bool>,
}

/// The time left is worked out from the speed over this long, and shown once this much is known.
const SPEED_WINDOW: std::time::Duration = std::time::Duration::from_secs(20);
const SPEED_MIN: std::time::Duration = std::time::Duration::from_secs(5);

impl Job {
    fn new(id: &str) -> Rc<Self> {
        let view = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
        let side = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        side.set_valign(gtk4::Align::Center);
        let bar = gtk4::ProgressBar::new();
        bar.set_pulse_step(0.08);
        let text = label("Getting ready to install…", &["caption", "dim-label"]);
        // As wide as the bar whatever it says, so that Cancel stays where it is.
        text.set_max_width_chars(1);
        side.append(&bar);
        side.append(&text);
        view.append(&side);
        let cancel = gtk4::Button::with_label("Cancel");
        cancel.set_valign(gtk4::Align::Center);
        view.append(&cancel);
        let weak = bar.downgrade();
        let pulse = glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            let Some(bar) = weak.upgrade() else { return glib::ControlFlow::Break };
            bar.pulse();
            glib::ControlFlow::Continue
        });
        let job = Rc::new(Job {
            id: id.to_string(),
            view,
            side,
            bar,
            text,
            cancel,
            stop: stop::Stop::new(),
            pulse: RefCell::new(Some(pulse)),
            samples: RefCell::default(),
            part: RefCell::default(),
            own: Cell::new(false),
            shared: Cell::new(false),
        });
        let weak = Rc::downgrade(&job);
        job.cancel.connect_clicked(move |cancel| {
            let Some(job) = weak.upgrade() else { return };
            cancel.set_sensitive(false);
            job.text.set_label("Cancelling…");
            job.stop.ask();
        });
        job
    }

    /// Cancel stands beside the progress, or under it where the window is narrow.
    fn fit(&self, size: explore::Size) {
        let beside = matches!(size, explore::Size::Big | explore::Size::Small);
        self.view.set_orientation(if beside { gtk4::Orientation::Horizontal } else { gtk4::Orientation::Vertical });
        self.cancel.set_halign(if beside { gtk4::Align::Fill } else { gtk4::Align::Start });
        // Less of it there, so that the app's name keeps its room.
        self.side.set_width_request(if beside { 280 } else { 200 });
    }

    /// Moves the progress to the page on screen; the page it was on before may be gone.
    fn show_in(&self, actions: &gtk4::Box) {
        if let Some(old) = self.view.parent().and_downcast::<gtk4::Box>() {
            old.remove(&self.view);
        }
        actions.append(&self.view);
    }

    /// The command has ended, so there is nothing left to stop.
    fn ended(&self) {
        if let Some(id) = self.pulse.take() {
            id.remove();
        }
        self.cancel.set_sensitive(false);
        if !self.stop.asked() {
            self.text.set_label("Finishing…");
        }
    }

    fn note_part(&self, name: &str) {
        let own = |name: &str| name.strip_prefix(&self.id).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
        let before = self.part.replace(name.to_string());
        if before != name && !before.is_empty() && !own(&before) {
            self.shared.set(true);
        }
        self.own.set(self.own.get() || own(name));
    }

    /// `fields`: bytes done, bytes expected, step, steps, name.
    fn update(&self, fields: &str) {
        self.note_part(fields.split_whitespace().nth(4).unwrap_or(""));
        let Some((done, total, step, steps)) = parse_progress(fields) else { return };
        if total == 0 {
            return;
        }
        if let Some(id) = self.pulse.take() {
            id.remove();
        }
        self.bar.set_fraction((done as f64 / total as f64).clamp(0.0, 1.0));
        let now = std::time::Instant::now();
        let left = {
            let mut s = self.samples.borrow_mut();
            s.push_back((now, done));
            while s.len() > 2 && s.front().is_some_and(|(t, _)| now.duration_since(*t) > SPEED_WINDOW) {
                s.pop_front();
            }
            let (t0, d0) = *s.front().unwrap_or(&(now, done));
            let span = now.duration_since(t0);
            (span >= SPEED_MIN)
                .then(|| time_left(total.saturating_sub(done), done.saturating_sub(d0) as f64 / span.as_secs_f64()))
                .flatten()
        };
        if !self.stop.asked() {
            self.text.set_label(&progress_text(done, total, step, steps, left.as_deref()));
        }
    }
}

/// "NIZHO-SIZE <total> <app>" from `nizho size`.
fn parse_size(out: &str) -> Option<(u64, u64)> {
    let l = out.lines().find_map(|l| l.strip_prefix("NIZHO-SIZE "))?;
    let mut f = l.split_whitespace();
    Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?))
}

/// "NIZHO-DISK <needed> <free>": what the same parts take on disk. An older `nizho` doesn't say it.
fn parse_disk(out: &str) -> Option<u64> {
    let l = out.lines().find_map(|l| l.strip_prefix("NIZHO-DISK "))?;
    l.split_whitespace().next()?.parse().ok().filter(|needed| *needed > 0)
}

/// Says how much of a first install is shared parts, when that is much of it, and which of the two
/// sizes count them. `disk` = the size on disk does too.
fn size_note(total: u64, app: u64, disk: bool) -> Option<String> {
    let shared = total.saturating_sub(app);
    (shared > app / 4 && shared > 20_000_000).then(|| {
        let (app, shared) = (glib::format_size(app), glib::format_size(shared));
        let which = if disk {
            format!("Both sizes count the app and the shared parts that aren't on this computer yet. Of the download, {app} is the app and {shared} is shared parts.")
        } else {
            format!("The download is {app} for the app and {shared} for shared parts that aren't on this computer yet. The size on disk is the app alone.")
        };
        format!("{which} Other apps that need the same parts don't download them again.")
    })
}

/// Time left at the speed of the last few seconds, in words; None until there is enough to go on.
fn time_left(left: u64, bytes_per_sec: f64) -> Option<String> {
    if bytes_per_sec < 1.0 {
        return None;
    }
    let secs = (left as f64 / bytes_per_sec).ceil() as u64;
    Some(if secs < 45 {
        "less than a minute left".into()
    } else if secs < 3600 {
        format!("about {} min left", secs.div_ceil(60))
    } else {
        format!("about {} h {} min left", secs / 3600, (secs % 3600).div_ceil(60).min(59))
    })
}

fn parse_progress(fields: &str) -> Option<(u64, u64, u32, u32)> {
    let mut f = fields.split_whitespace();
    Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?))
}

fn progress_text(done: u64, total: u64, step: u32, steps: u32, left: Option<&str>) -> String {
    let mut text = format!("Downloaded {} of {}", glib::format_size(done), glib::format_size(total));
    if steps > 1 && step > 0 {
        text.push_str(&format!(" · part {step} of {steps}"));
    }
    if let Some(left) = left {
        text.push_str(&format!("\n{left}"));
    }
    text
}

fn busy(actions: &gtk4::Box, what: &str) {
    clear(actions);
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let sp = gtk4::Spinner::new();
    sp.start();
    b.append(&sp);
    b.append(&gtk4::Label::new(Some(what)));
    actions.append(&b);
}

/// Removes the user's copies of an app; on failure, what the command said last.
async fn remove(st: &S, id: &str) -> Result<(), String> {
    let copies = st.installed.borrow().get(id).map(|i| i.copies.clone()).unwrap_or_default();
    // Asked for an app that is there twice, Flatpak wants to know which, and nobody can answer it.
    let which = if copies.len() > 1 { copies } else { vec![id.to_string()] };
    let mut failed = None;
    for one in which {
        let (ok, out, err) = run(&["nizho", "remove", &one, "--yes"]).await;
        if !ok {
            failed = Some(last_line(if err.trim().is_empty() { &out } else { &err }));
        }
    }
    failed.map_or(Ok(()), Err)
}

/// What is said before an app goes.
fn remove_question(i: Option<&Inst>) -> String {
    let mut text = String::new();
    if let Some(n) = i.map(|i| i.copies.len()).filter(|n| *n > 1) {
        text.push_str(&format!("All {n} versions of it in your account are removed. "));
    }
    text.push_str("Its saved data and settings stay in your home folder, so installing it again picks up where you left off.");
    if i.is_some_and(|i| i.system) {
        text.push_str(" The copy for every account stays.");
    }
    text
}

fn confirm_remove(st: &S, id: &str, name: &str) {
    let text = remove_question(st.installed.borrow().get(id));
    let d = adw::AlertDialog::new(Some(&format!("Remove {name}?")), Some(&text));
    d.add_response("cancel", "Cancel");
    d.add_response("remove", "Remove");
    d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    d.set_close_response("cancel");
    let (st2, id, name) = (st.clone(), id.to_string(), name.to_string());
    d.connect_response(None, move |_, r| {
        if r != "remove" || !st2.removing.borrow_mut().insert(id.clone()) {
            return;
        }
        *st2.remove_error.borrow_mut() = None;
        app_changed(&st2, &id, None);
        let (st, id, name) = (st2.clone(), id.clone(), name.clone());
        glib::spawn_future_local(async move {
            let failed = remove(&st, &id).await.err();
            refresh_installed(&st).await;
            st.removing.borrow_mut().remove(&id);
            let here = st.page.borrow().as_ref().is_some_and(|(a, actions, _)| a.id == id && actions.root().is_some());
            if !here {
                *st.remove_error.borrow_mut() = failed.as_ref().map(|why| format!("{name} was not removed: {why}"));
            }
            app_changed(&st, &id, failed.filter(|_| here).map(|why| (format!("Not removed: {why}"), true)));
        });
    });
    d.present(Some(&st.window));
    if std::env::var_os("NIZHO_APPLIB_ACT").is_some() {
        let (d, w) = (d.clone(), st.window.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            shot(&w, "confirm-remove");
            d.emit_by_name::<()>("response", &[&"remove"]);
            d.force_close();
        });
    }
}

fn launch(id: &str) {
    let _ = gio::Subprocess::newv(
        &[std::ffi::OsStr::new("flatpak"), std::ffi::OsStr::new("run"), std::ffi::OsStr::new(id)],
        gio::SubprocessFlags::NONE,
    );
}

// ── Installed & updates ──────────────────────────────────────────────────────

/// Where installed Flatpak apps put their icons, the user's first.
fn export_dirs() -> [PathBuf; 2] {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    [home.join(".local/share/flatpak/exports/share/icons/hicolor"), PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor")]
}

fn exported_icon(bases: &[PathBuf], id: &str) -> Option<PathBuf> {
    // An id is one file name, never a path.
    if id.contains('/') {
        return None;
    }
    bases
        .iter()
        .flat_map(|base| {
            [("128x128", "png"), ("scalable", "svg"), ("256x256", "png"), ("64x64", "png")]
                .map(|(dir, ext)| base.join(dir).join("apps").join(format!("{id}.{ext}")))
        })
        .find(|p| p.is_file())
}

fn installed_icon(st: &S, id: &str) -> gtk4::Image {
    if let Some(p) = exported_icon(&export_dirs(), id) {
        let i = gtk4::Image::from_file(p);
        i.set_pixel_size(40);
        return i;
    }
    let apps = st.apps.borrow().clone();
    app_icon(find(&apps, id), 40)
}

/// What each update asks for that the installed app may not do yet, asked of Flatpak a few at a time;
/// None where one side could not be read.
async fn new_permissions(ups: &[Upd]) -> Vec<Option<Vec<perms::Reach>>> {
    let mut all = Vec::new();
    for some in ups.chunks(6) {
        let asked: Vec<_> = some
            .iter()
            .cloned()
            .map(|u| {
                glib::spawn_future_local(async move {
                    let branch = u.refname.rsplit('/').next().unwrap_or("");
                    let (had, old, _) = ask(&["flatpak", "info", "--user", "--show-metadata", &u.id, branch]).await;
                    let next = u.moves_to.as_ref().unwrap_or(&u.refname);
                    let (has, new, _) = ask(&["flatpak", "remote-info", "--user", "--show-metadata", &u.origin, next]).await;
                    let read = had && has && [&old, &new].iter().all(|text| text.contains("[Application]"));
                    read.then(|| updates::asks_for(&old, &new))
                })
            })
            .collect();
        for one in asked {
            all.push(one.await.ok().flatten());
        }
    }
    all
}

/// The question before updates that ask for more: which apps, and what they can do then.
fn permission_question(st: &S, asking: &[(Upd, Option<Vec<perms::Reach>>)], others: bool) -> adw::AlertDialog {
    let one = asking.len() == 1;
    let body = match asking.iter().any(|(_, asks)| asks.is_none()) {
        false if one => "With its update, this app can also:",
        false => "With their updates, these apps can also:",
        true if one => "What this update asks for could not be read.",
        true => "These updates ask for something new, or what they ask for could not be read.",
    };
    let d = adw::AlertDialog::new(Some("New permissions"), Some(body));
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let apps = st.apps.borrow().clone();
    for (at, (u, asks)) in asking.iter().enumerate() {
        let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        head.set_margin_top(if at == 0 { 6 } else { 20 });
        head.set_margin_bottom(10);
        head.append(&installed_icon(st, &u.id));
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        words.set_valign(gtk4::Align::Center);
        let name = st.installed.borrow().get(&u.id).map_or_else(|| u.id.clone(), |i| i.name.clone());
        let name = label(&name, &["al-name"]);
        name.set_lines(2);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        words.append(&name);
        if let Some(to) = moves_to(&apps, u) {
            words.append(&label(&to, &["al-dev", "dim-label"]));
        }
        head.append(&words);
        list.append(&head);
        match asks {
            Some(asks) => asks.iter().for_each(|r| list.append(&reach_row(r))),
            None => list.append(&reach_row(&perms::Reach { text: "Couldn't read what its update asks for".into(), wide: false, icon: "warning" })),
        }
    }
    let sc = gtk4::ScrolledWindow::new();
    sc.set_hscrollbar_policy(gtk4::PolicyType::Never);
    sc.set_propagate_natural_height(true);
    sc.set_max_content_height(360);
    // A list that goes on below shows its scroll bar, so that no permission is missed.
    sc.set_overlay_scrolling(false);
    // Room for a permission and "Broad access" on one line.
    sc.set_size_request(440, -1);
    sc.set_child(Some(&list));
    d.set_extra_child(Some(&sc));
    d.add_response("cancel", "Cancel");
    if others {
        d.add_response("others", "Update the others");
    }
    d.add_response("update", if others || !one { "Update all" } else { "Update" });
    d.set_response_appearance("update", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    d
}

/// "Moves to ..." for an app that another one takes the place of.
fn moves_to(apps: &[App], u: &Upd) -> Option<String> {
    let id = updates::id_of(u.moves_to.as_ref()?, "app")?;
    let name = find(apps, id).map_or(id, |a| a.name.as_str());
    Some(format!("Moves to {name}, which takes its place"))
}

/// Update one app, or all of them, then show the Installed page again. What was updated leaves
/// the list at once, so it isn't offered again while Flathub is asked for what's left.
/// Updates that ask for more than the app may do now are named first, once for all of them.
async fn update(st: &S, id: Option<&str>, button: &gtk4::Button) {
    let mut ups = st.updates.borrow().clone();
    ups.retain(|u| id.map_or(true, |id| u.id == id));
    let asks = new_permissions(&ups).await;
    if !ups.is_empty() && asks.iter().all(Option::is_none) {
        *st.update_error.borrow_mut() = Some("couldn't read what the updates ask for. Check the internet connection and try again.".into());
        show(st, INSTALLED);
        return;
    }
    let asking: Vec<_> = ups.iter().cloned().zip(asks).filter(|(_, a)| a.as_ref().map_or(true, |a| !a.is_empty())).collect();
    if !asking.is_empty() {
        let d = permission_question(st, &asking, asking.len() < ups.len());
        test_answer(st, &d);
        match d.choose_future(&st.window).await.as_str() {
            "update" => {}
            "others" => ups.retain(|u| !asking.iter().any(|(a, _)| a.id == u.id)),
            _ => {
                show(st, INSTALLED);
                return;
            }
        }
    }
    button.set_label("Updating…");
    // By name: whatever else has turned up since is not updated unasked.
    let mut cmd = vec!["flatpak", "update", "--user", "-y", "--noninteractive"];
    cmd.extend(ups.iter().map(|u| u.refname.as_str()));
    let parts = st.parts.borrow().clone();
    if id.is_none() {
        cmd.extend(parts.iter().map(String::as_str));
    }
    let (ok, out, err) = run(&cmd).await;
    *st.update_error.borrow_mut() = (!ok).then(|| last_line(if err.is_empty() { &out } else { &err }));
    if ok {
        st.updates.borrow_mut().retain(|u| !ups.iter().any(|done| done.id == u.id));
    }
    refresh_installed(st).await;
    check_updates(st).await;
    if std::env::var_os("NIZHO_APPLIB_ACT").is_some() {
        STEP.with(|c| c.set(2));
    }
    show(st, INSTALLED);
}

/// Test hook: NIZHO_APPLIB_ANSWER=update, others or cancel answers the question after its picture.
fn test_answer(st: &S, d: &adw::AlertDialog) {
    let Ok(answer) = std::env::var("NIZHO_APPLIB_ANSWER") else { return };
    let (d, w) = (d.clone(), st.window.clone());
    glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
        shot(&w, "ask-permissions");
        d.emit_by_name::<()>("response", &[&answer]);
        d.force_close();
    });
}

fn installed_page(st: &S) -> adw::NavigationPage {
    let (sc, body) = scaffold("Installed & updates", "", false);
    let ups = st.updates.borrow().clone();
    let inst = st.installed.borrow().clone();

    let h = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    h.set_margin_top(30);
    h.set_margin_bottom(14);
    let t = label("Updates", &["al-h2"]);
    t.set_hexpand(true);
    h.append(&t);
    let again = gtk4::Button::with_label("Check again");
    h.append(&again);
    let all = gtk4::Button::with_label("Update all");
    all.add_css_class("suggested-action");
    all.set_sensitive(!ups.is_empty());
    h.append(&all);
    body.append(&h);
    let failed = label("", &["caption", "al-err"]);
    failed.set_visible(false);
    failed.set_margin_bottom(10);
    body.append(&failed);
    if let Some(why) = st.update_error.borrow().as_ref() {
        failed.set_label(&format!("Not updated: {why}"));
        failed.set_visible(true);
    }
    {
        let st = st.clone();
        again.connect_clicked(move |b| {
            b.set_sensitive(false);
            b.set_label("Checking…");
            let st = st.clone();
            glib::spawn_future_local(async move {
                check_updates(&st).await;
                show(&st, INSTALLED);
            });
        });
    }
    {
        let st = st.clone();
        all.connect_clicked(move |b| {
            b.set_sensitive(false);
            b.set_label("Checking…");
            let (st, b) = (st.clone(), b.clone());
            glib::spawn_future_local(async move { update(&st, None, &b).await });
        });
    }

    // Test hook: press Update all once updates are listed (step 0 -> 1); update() sets step 2
    // when flatpak has returned, and the page it draws then is the "after" picture.
    if std::env::var("NIZHO_APPLIB_ACT").as_deref() == Ok("update-all") {
        let n = STEP.with(|c| c.get());
        let (w, all) = (st.window.clone(), all.clone());
        if n == 0 && !ups.is_empty() {
            STEP.with(|c| c.set(1));
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                shot(&w, "updates-before");
                all.emit_clicked();
            });
        } else if n == 2 {
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                shot(&w, "updates-after");
                w.close();
            });
        }
    }

    if ups.is_empty() {
        // The line below says why when there was no answer.
        match st.answered.get() {
            Some(true) => body.append(&label("No updates for the apps you installed.", &["dim-label"])),
            Some(false) => {}
            None => body.append(&label("Checking for updates…", &["dim-label"])),
        }
    } else {
        let list = gtk4::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        for u in &ups {
            let i = inst.get(&u.id);
            let name = i.map(|i| i.name.clone()).unwrap_or_else(|| u.id.clone());
            let from = i.map(|i| i.version.clone()).unwrap_or_default();
            let sub = match (from.is_empty(), u.version.is_empty()) {
                _ if u.moves_to.is_some() => moves_to(&st.apps.borrow(), u).unwrap_or_default(),
                _ if u.ended => "Its last version. It gets no more updates.".into(),
                (false, false) if from == u.version => format!("A newer build of {from}"),
                (false, false) => format!("{from} → {}", u.version),
                (true, false) => format!("New version {}", u.version),
                _ => "A newer build is available".into(),
            };
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&name).as_str()).subtitle(glib::markup_escape_text(&sub).as_str()).build();
            row.add_prefix(&installed_icon(st, &u.id));
            if !u.size.is_empty() {
                let s = label(&u.size, &["dim-label", "caption"]);
                s.set_wrap(false);
                s.set_valign(gtk4::Align::Center);
                row.add_suffix(&s);
            }
            let b = gtk4::Button::with_label("Update");
            b.set_valign(gtk4::Align::Center);
            let (st2, id) = (st.clone(), u.id.clone());
            b.connect_clicked(move |b| {
                b.set_sensitive(false);
                b.set_label("Checking…");
                let (st, id, b) = (st2.clone(), id.clone(), b.clone());
                glib::spawn_future_local(async move { update(&st, Some(&id), &b).await });
            });
            row.add_suffix(&b);
            list.append(&row);
        }
        body.append(&list);
    }
    let checked = st.checked.borrow().clone();
    let foot = label(format!("{checked} Nizho itself updates separately, in System Updates.").trim(), &["caption", "dim-label"]);
    foot.set_margin_top(10);
    body.append(&foot);

    heading(&body, "Installed apps", "A to Z");
    if let Some(why) = st.remove_error.borrow().as_ref() {
        let failed = label(why, &["caption", "al-err"]);
        failed.set_margin_bottom(10);
        body.append(&failed);
    }
    let mut ids: Vec<(String, Inst)> = inst.into_iter().collect();
    ids.sort_by_key(|(_, i)| i.name.to_lowercase());
    if ids.is_empty() {
        let none = if st.unlisted.get() { "Flatpak didn't say which apps are installed." } else { "Apps you install from App Library appear here." };
        body.append(&label(none, &["dim-label"]));
    } else {
        let list = gtk4::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        let apps = st.apps.borrow().clone();
        for (id, i) in ids {
            let mut sub = i.version.clone();
            if i.ended {
                sub.push_str(if sub.is_empty() { "Gets no more updates" } else { "  ·  gets no more updates" });
            }
            if !i.user {
                sub.push_str(&format!("  ·  {}", why_not_here(&i)));
            }
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&i.name).as_str()).subtitle(glib::markup_escape_text(sub.trim_start_matches("  ·  ")).as_str()).build();
            row.add_prefix(&installed_icon(st, &id));
            let open = gtk4::Button::with_label("Open");
            open.set_valign(gtk4::Align::Center);
            let id2 = id.clone();
            open.connect_clicked(move |_| launch(&id2));
            if i.user {
                let going = st.removing.borrow().contains(&id);
                let rm = gtk4::Button::with_label(if going { "Removing…" } else { "Remove" });
                rm.set_valign(gtk4::Align::Center);
                rm.add_css_class("flat");
                rm.set_sensitive(!going);
                open.set_sensitive(!going);
                let (st, id, name) = (st.clone(), id.clone(), i.name.clone());
                rm.connect_clicked(move |_| confirm_remove(&st, &id, &name));
                row.add_suffix(&rm);
            }
            row.add_suffix(&open);
            if let Some(a) = find(&apps, &id).cloned() {
                row.set_activatable(true);
                let st = st.clone();
                row.connect_activated(move |_| app_page(&st, &a));
            }
            list.append(&row);
        }
        body.append(&list);
    }
    adw::NavigationPage::new(&sc, "Installed & updates")
}

fn about(st: &S) {
    let d = adw::AboutDialog::builder()
        .application_name("App Library")
        .application_icon("nizho-capsule")
        .developer_name("Nizho contributors")
        .developers(vec!["Thulasi Ram K", "Nizho contributors"])
        .license_type(gtk4::License::Gpl30)
        .website("https://github.com/nizho-os/app-library")
        .issue_url("https://github.com/nizho-os/app-library/issues")
        .comments("Finds apps on Flathub and installs them for your account only, after showing what each one can reach. The apps Nizho picks are a selection, not an audit: nobody at Nizho has reviewed their code.")
        .build();
    d.add_credit_section(Some("Icons"), &["Phosphor Icons (MIT) https://phosphoricons.com"]);
    d.present(Some(&st.window));
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn a_pick_is_introduced_by_its_first_sentence() {
        assert_eq!(first_sentence("Video editor. Used in place of Final Cut."), "Video editor.");
        assert_eq!(first_sentence("Opens .docx files."), "Opens .docx files.");
        assert_eq!(first_sentence("Email."), "Email.");
    }

    #[test]
    fn a_question_without_an_answer_is_stopped() {
        let context = glib::MainContext::new();
        let started = std::time::Instant::now();
        let (slow, quick) = context
            .with_thread_default(|| {
                context.block_on(async {
                    let limit = |ms| Some(std::time::Duration::from_millis(ms));
                    (run_for(&["sleep", "30"], limit(200)).await, run_for(&["echo", "here"], limit(20_000)).await)
                })
            })
            .unwrap();
        assert_eq!(slow, (false, String::new(), TOO_LONG.into()));
        assert_eq!(quick, (true, "here\n".into(), String::new()));
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn progress_fields_are_read_in_order() {
        assert_eq!(parse_progress("944287 1068092 1 1 com.github.tchx84.Flatseal"), Some((944287, 1068092, 1, 1)));
        assert_eq!(parse_progress("0 0 0 0 "), Some((0, 0, 0, 0)));
        assert_eq!(parse_progress("12 x 1 1"), None);
        assert_eq!(parse_progress(""), None);
    }

    #[test]
    fn the_part_is_named_only_when_there_is_more_than_one() {
        assert!(!progress_text(5, 10, 1, 1, None).contains("part"));
        assert!(progress_text(5, 10, 2, 5, None).ends_with("part 2 of 5"));
        assert!(progress_text(5, 10, 2, 5, None).starts_with("Downloaded "));
        assert!(progress_text(5, 10, 2, 5, Some("about 3 min left")).ends_with("part 2 of 5\nabout 3 min left"));
    }

    #[test]
    fn time_left_rounds_up_and_waits_for_a_speed() {
        assert_eq!(time_left(1_000, 0.0), None);
        assert_eq!(time_left(10_000_000, 1_000_000.0).as_deref(), Some("less than a minute left"));
        assert_eq!(time_left(61_000_000, 1_000_000.0).as_deref(), Some("about 2 min left"));
        // 1.25 GB at 10 Mbit/s (1.25 MB/s) is 1000 s.
        assert_eq!(time_left(1_250_000_000, 1_250_000.0).as_deref(), Some("about 17 min left"));
        assert_eq!(time_left(5_000_000_000, 1_000_000.0).as_deref(), Some("about 1 h 24 min left"));
    }

    #[test]
    fn the_list_is_asked_for_once_a_day() {
        let now = 1_797_854_400;
        assert!(!a_day_old(Some(now - 3600), now));
        assert!(a_day_old(Some(now - 90_000), now));
        assert!(a_day_old(None, now) && a_day_old(Some(now + 60), now));
    }

    #[test]
    fn size_is_read_and_explained_only_when_shared_parts_matter() {
        assert_eq!(parse_size("NIZHO-SIZE 1248143260 271148767\n"), Some((1248143260, 271148767)));
        assert_eq!(parse_size("error: no\n"), None);
        let note = size_note(1_248_143_260, 271_148_767, true).unwrap();
        assert!(note.contains("271.1\u{a0}MB is the app") && note.contains("977.0\u{a0}MB is shared parts"), "{note}");
        assert_eq!(size_note(60_000_000, 58_000_000, true), None);
        assert_eq!(size_note(0, 0, true), None);
    }

    #[test]
    fn download_and_disk_count_the_same_parts_or_the_note_says_not() {
        let said = "NIZHO-SIZE 854500000 102600000\nNIZHO-DISK 2360000000 41000000000\n";
        assert_eq!(parse_disk(said), Some(2_360_000_000));
        assert_eq!(parse_disk("NIZHO-SIZE 854500000 102600000\n"), None);
        assert_eq!(parse_disk("NIZHO-DISK 0 41000000000\n"), None);
        assert!(size_note(854_500_000, 102_600_000, true).unwrap().starts_with("Both sizes count the app and the shared parts"));
        assert!(size_note(854_500_000, 102_600_000, false).unwrap().contains("The size on disk is the app alone."));
    }
}

#[cfg(test)]
mod link_tests {
    #[test]
    fn only_web_addresses_become_links() {
        assert_eq!(super::web_host("https://example.org/app/"), Some("example.org/app"));
        assert_eq!(super::web_host("HTTP://example.org"), Some("example.org"));
        for other in ["file:///etc/passwd", "smb://host/share", "javascript:alert(1)", "example.org", "https://", ""] {
            assert_eq!(super::web_host(other), None, "{other}");
        }
    }
}
