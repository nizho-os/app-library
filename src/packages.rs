//! Unprivileged Archon client. All package decisions are made by the service.
use crate::catalog::App;
use gtk4::{gio, glib, prelude::*};
use libadwaita::{self as adw, prelude::*};
use serde_json::Value;
use std::{cell::{Cell, RefCell}, path::PathBuf, rc::Rc};
thread_local! { static ACTIVE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
const BUS: &str = "org.nizho.Archon1";
const PATH: &str = "/org/nizho/Archon1";
const IFACE: &str = "org.nizho.Archon1.Manager";
/// The cancel button of the page on screen; it is shown only while a change is running.
type Cancel = glib::WeakRef<gtk4::Button>;
thread_local! { static CANCEL: std::cell::RefCell<Option<Cancel>> = const { std::cell::RefCell::new(None) }; }
/// The footer of the page on screen. One listener per program writes into it.
type Footer = (glib::WeakRef<gtk4::Label>, glib::WeakRef<gtk4::Button>);
thread_local! { static FOOTER: std::cell::RefCell<Option<Footer>> = const { std::cell::RefCell::new(None) }; }
thread_local! { static WATCHING: Cell<bool> = const { Cell::new(false) }; }
// The service went away during a change and nobody has pressed "Try again" yet.
thread_local! { static LOST: Cell<bool> = const { Cell::new(false) }; }
const UNKNOWN: &str = "The system package service stopped during a change. The result is not known.";

fn footer() -> Option<(gtk4::Label, gtk4::Button)> {
    FOOTER.with(|f| {
        let f = f.borrow();
        let (progress, again) = f.as_ref()?;
        Some((progress.upgrade()?, again.upgrade()?))
    })
}

fn service_gone() {
    if ACTIVE.with(|active| active.borrow().is_none()) {
        return;
    }
    set_active(None);
    LOST.set(true);
    if let Some((progress, again)) = footer() {
        progress.set_text(UNKNOWN);
        again.set_visible(true);
    }
}

/// Listen for progress, the end of a change and the service going away, once for the program.
fn watch() {
    if WATCHING.replace(true) {
        return;
    }
    glib::MainContext::default().spawn_local(async {
        let Ok(bus) = gio::bus_get_future(
            if cfg!(debug_assertions) && std::env::var_os("NIZHO_ARCHON_TEST_SESSION").is_some() {
                gio::BusType::Session
            } else {
                gio::BusType::System
            },
        )
        .await
        else {
            WATCHING.set(false);
            return;
        };
        bus.signal_subscribe(
            Some(BUS),
            Some(IFACE),
            None,
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            |_, _, _, _, name, value| {
                // The end of a change counts even when its page has been left.
                if matches!(name, "TransactionCompleted" | "TransactionFailed") {
                    let id = (value.n_children() > 0).then(|| value.child_value(0).get::<String>()).flatten();
                    if id.is_none() || ACTIVE.with(|active| *active.borrow() == id) {
                        set_active(None);
                    }
                }
                let Some((progress, _)) = footer() else {
                    return;
                };
                match name {
                    "TransactionProgress" => {
                        if let Some((_, percent, detail)) = value.get::<(String, u32, String)>() {
                            progress.set_text(&format!("{percent}% · {detail}"))
                        }
                    }
                    "TransactionCompleted" => progress.set_text(
                        "Transaction completed. Refresh Installed or Updates to view the result.",
                    ),
                    "TransactionFailed" => {
                        if let Some((_, detail)) = value.get::<(String, String)>() {
                            progress.set_text(&format!("Transaction failed: {detail}"))
                        }
                    }
                    _ => {}
                }
            },
        );
        gio::bus_watch_name_on_connection(
            &bus,
            BUS,
            gio::BusNameWatcherFlags::NONE,
            |_, _, _| {},
            |_, _| service_gone(),
        );
    });
}

fn set_active(id: Option<String>) {
    let running = id.is_some();
    ACTIVE.with(|active| *active.borrow_mut() = id);
    if running {
        LOST.set(false);
        if let Some((_, again)) = footer() {
            again.set_visible(false);
        }
    }
    if let Some(button) = CANCEL.with(|c| c.borrow().as_ref().and_then(|w| w.upgrade())) {
        button.set_visible(running);
    }
}

/// What to say when a call fails. The technical text goes to the log only.
pub fn problem(method: &str, error: &glib::Error) -> &'static str {
    use gio::DBusError as E;
    eprintln!("nizho-capsule: {method}: {error}");
    match error.kind::<E>() {
        Some(E::ServiceUnknown | E::NameHasNoOwner | E::SpawnServiceNotFound) => {
            "The system package service is not running."
        }
        Some(E::NoReply | E::Timeout | E::TimedOut | E::Disconnected | E::NoServer) => {
            "The system package service is not answering."
        }
        _ if gio::DBusError::is_remote_error(error) => {
            "The system package service could not do that."
        }
        _ => "The system package service is not answering.",
    }
}

/// A short message in the middle of the space where a list would be.
struct Notice {
    area: gtk4::Box,
    message: gtk4::Label,
    retry: gtk4::Button,
}

impl Notice {
    fn new() -> Self {
        let area = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        area.set_vexpand(true);
        area.set_valign(gtk4::Align::Center);
        let message = gtk4::Label::new(None);
        message.set_wrap(true);
        message.set_justify(gtk4::Justification::Center);
        let retry = gtk4::Button::with_label("Try again");
        retry.set_halign(gtk4::Align::Center);
        area.append(&message);
        area.append(&retry);
        Notice { area, message, retry }
    }

    fn show(&self, message: &str, retry: bool) {
        self.message.set_text(message);
        self.retry.set_visible(retry);
        self.area.set_visible(true);
    }
}

type Package = (
    String,
    String,
    String,
    String,
    String,
    String,
    bool,
    u64,
    u64,
    String,
);
async fn call(
    method: &str,
    args: Option<&glib::Variant>,
    interactive: bool,
) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_future(
        if cfg!(debug_assertions) && std::env::var_os("NIZHO_ARCHON_TEST_SESSION").is_some() {
            gio::BusType::Session
        } else {
            gio::BusType::System
        },
    )
    .await?;
    bus.call_future(
        Some(BUS),
        PATH,
        IFACE,
        method,
        args,
        None,
        if interactive {
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION
        } else {
            gio::DBusCallFlags::NONE
        },
        120000,
    )
    .await
}
fn text(value: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(value));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_selectable(true);
    label
}
fn is_commit(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn local_time(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| glib::DateTime::from_unix_local(s).ok())
        .and_then(|d| d.format("%x %X").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Time unavailable".into())
}

type Change = (String, Vec<(&'static str, String)>);

/// What the user is asked to agree to: each ref with its facts. None if the plan cannot be read.
fn plan_changes(raw: &str) -> Option<Vec<Change>> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let Some(changes) = value["changes"].as_array() else {
        return Some(Vec::new());
    };
    let size = |v: &Value| v.as_u64().filter(|n| *n > 0).map(|n| glib::format_size(n).to_string()).unwrap_or_default();
    Some(
        changes
            .iter()
            .map(|c| {
                // libflatpak's operation types.
                let action = match c["action"].as_u64() {
                    Some(0 | 2) => "Install",
                    Some(1) => "Update",
                    Some(3) => "Remove",
                    _ => "",
                };
                let mut rows = vec![
                    ("Action", action.to_string()),
                    ("Source", c["repository"].as_str().unwrap_or("").to_string()),
                    ("Download", size(&c["download_bytes"])),
                    ("Installed size", size(&c["installed_bytes"])),
                ];
                rows.retain(|(_, value)| !value.is_empty());
                (c["package"].as_str().unwrap_or("Unknown").to_string(), rows)
            })
            .collect(),
    )
}
/// The changes, scrolled when there are many, and what approving them needs.
fn review_list(plan: Option<Vec<Change>>) -> gtk4::Box {
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let line = |text: &str| {
        let label = gtk4::Label::new(Some(text));
        label.set_wrap(true);
        label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        label.set_max_width_chars(46);
        label.set_justify(gtk4::Justification::Center);
        label
    };
    match plan {
        None => list.append(&line("Unsupported plan format")),
        Some(changes) if changes.is_empty() => list.append(&line("No package changes")),
        Some(changes) => {
            for (package, rows) in changes {
                let change = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                let name = line(&package);
                name.add_css_class("heading");
                change.append(&name);
                change.append(&fact_grid(&rows));
                list.append(&change);
            }
        }
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .child(&list)
        .build();
    let review = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    review.append(&scroll);
    review.append(&line("Administrator approval is required. This review expires in five minutes."));
    review
}
fn plan(parent: gtk4::Window, action: String, package: Package, status: gtk4::Label) {
    glib::MainContext::default().spawn_local(async move {
        status.set_text("Checking the app and required components…");
        let result=call("PlanTransaction",Some(&(action.clone(),package.0.clone(),package.4.clone()).to_variant()),false).await;
        let value=match result {Ok(value)=>value,Err(e)=>{status.set_text(&format!("Could not plan transaction: {e}"));return}};
        let plan=value.get::<((String,u64,String,String),)>().map(|v|v.0);
        let Some((id,_,_,details))=plan else {status.set_text("Archon returned an unsupported plan format");return};
        let dialog=adw::MessageDialog::builder().transient_for(&parent).modal(true)
            .heading(format!("Review {action}"))
            .body("Apps from Flathub, a third-party app repository").build();
        dialog.set_extra_child(Some(&review_list(plan_changes(&details))));
        dialog.add_responses(&[("cancel","Cancel"),("commit","Authorize and apply")]);
        dialog.set_response_appearance("commit",adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("cancel"));dialog.set_close_response("cancel");
        status.set_text("Review the transaction before authorizing");
        dialog.connect_response(None,move |dialog,response| {
            dialog.close();
            let id=id.clone();let status=status.clone();
            let commit=response=="commit";
            glib::MainContext::default().spawn_local(async move {
                if !commit {let _=call("CancelTransaction",Some(&(id,).to_variant()),false).await;status.set_text("Plan cancelled");return}
                match call("CommitTransaction",Some(&(id,).to_variant()),true).await {
                    Ok(value)=>{
                        if let Some((id,))=value.get::<(String,)>() { set_active(Some(id)); }
                        status.set_text("App change started. Progress and results appear below.");
                    },
                    Err(e)=>status.set_text(&format!("Transaction was not started: {e}")),
                }
            });
        });dialog.present();
    });
}
fn fact_grid(rows: &[(&str, String)]) -> gtk4::Grid {
    let grid = gtk4::Grid::new();
    grid.set_column_spacing(16);
    grid.set_row_spacing(8);
    grid.set_halign(gtk4::Align::Center);
    for (line, (name, value)) in rows.iter().enumerate() {
        let name = gtk4::Label::new(Some(name));
        name.add_css_class("dim-label");
        name.set_xalign(0.0);
        name.set_yalign(0.0);
        let value = gtk4::Label::new(Some(value));
        value.set_xalign(0.0);
        value.set_wrap(true);
        value.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        value.set_max_width_chars(34);
        grid.attach(&name, 0, line as i32, 1, 1);
        grid.attach(&value, 1, line as i32, 1, 1);
    }
    grid
}
fn details(parent: gtk4::Window, package: Package, status: gtk4::Label) {
    glib::MainContext::default().spawn_local(async move {
        let result=call("GetPackageDetails",Some(&(package.0.clone(),package.4.clone()).to_variant()),false).await;
        let (body,rows)=match result {
            Ok(value)=>match value.get::<(String,)>().and_then(|v|serde_json::from_str::<Value>(&v.0).ok()) {
                Some(v)=>(v["description"].as_str().unwrap_or("").to_string(),detail_rows(&package,&v)),
                None=>("Unsupported details format".into(),Vec::new()),
            },
            Err(e)=>(format!("Details unavailable: {e}"),Vec::new()),
        };
        let dialog=adw::MessageDialog::builder().transient_for(&parent).heading(&package.1).modal(true).body(body).build();
        if !rows.is_empty() {
            dialog.set_extra_child(Some(&fact_grid(&rows)));
        }
        dialog.add_responses(&[("close","Close"),("action",if package.6 {"Remove…"} else {"Install…"})]);
        dialog.set_default_response(Some("close"));dialog.set_close_response("close");
        dialog.connect_response(Some("action"),move |dialog,_|{dialog.close();plan(parent.clone(),if package.6 {"remove"}else{"install"}.into(),package.clone(),status.clone())});
        dialog.present();
    });
}
/// Flathub's catalogue, once the window has read it, and the icon places waiting for it.
type Slot = (glib::WeakRef<gtk4::Box>, String, String);
thread_local! { static CATALOG: RefCell<Rc<Vec<App>>> = RefCell::default(); }
thread_local! { static SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) }; }

/// Cards drawn before the catalogue was read get their icons now.
pub fn set_catalog(apps: Rc<Vec<App>>) {
    CATALOG.with(|c| *c.borrow_mut() = apps);
    SLOTS.with(|slots| {
        for (slot, id, name) in slots.borrow().iter() {
            if let Some(slot) = slot.upgrade() {
                fill_icon(&slot, id, name);
            }
        }
    });
}

#[derive(Debug, PartialEq)]
enum IconSource {
    Catalogue(PathBuf),
    Exported(PathBuf),
    Theme,
    Letter,
}

/// The service names an app by its full Flatpak ref, app/ID/arch/branch; icons go by the ID.
fn app_id(package: &str) -> &str {
    package.strip_prefix("app/").and_then(|rest| rest.split('/').next()).unwrap_or(package)
}

/// Where an app's icon comes from, by its id only: never guessed from the name.
fn icon_source(apps: &[App], id: &str, exports: &[PathBuf], themed: impl Fn(&str) -> bool) -> IconSource {
    if let Some(icon) = crate::find(apps, id).and_then(|a| a.icon.clone()) {
        return IconSource::Catalogue(icon);
    }
    if let Some(icon) = crate::exported_icon(exports, id) {
        return IconSource::Exported(icon);
    }
    if themed(id) {
        return IconSource::Theme;
    }
    IconSource::Letter
}

/// The first letter of a name, with the vowel signs that belong to it.
fn tile_letter(name: &str) -> String {
    use glib::{Unichar, UnicodeType as T};
    let mut chars = name.chars().skip_while(|c| !c.is_alphanumeric());
    let Some(first) = chars.next() else {
        return "?".into();
    };
    let marks = chars.take_while(|c| {
        matches!((*c).unicode_type(), T::SpacingMark | T::NonSpacingMark | T::EnclosingMark)
    });
    first.to_uppercase().chain(marks).collect()
}

fn fill_icon(slot: &gtk4::Box, id: &str, name: &str) {
    let id = app_id(id);
    let apps = CATALOG.with(|c| c.borrow().clone());
    let theme = gtk4::IconTheme::for_display(&slot.display());
    let image = |image: gtk4::Image| {
        image.set_pixel_size(52);
        image.upcast::<gtk4::Widget>()
    };
    let icon = match icon_source(&apps, id, &crate::export_dirs(), |id| theme.has_icon(id)) {
        IconSource::Catalogue(_) => image(crate::app_icon(crate::find(&apps, id), 52)),
        IconSource::Exported(path) => image(gtk4::Image::from_file(path)),
        IconSource::Theme => image(gtk4::Image::from_icon_name(id)),
        IconSource::Letter => {
            let tile = gtk4::Label::new(Some(&tile_letter(name)));
            tile.add_css_class("al-tile");
            tile.set_size_request(52, 52);
            tile.upcast()
        }
    };
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    slot.append(&icon);
}

fn icon_slot(id: &str, name: &str) -> gtk4::Box {
    let slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    slot.set_size_request(52, 52);
    slot.set_valign(gtk4::Align::Start);
    slot.set_halign(gtk4::Align::Start);
    fill_icon(&slot, id, name);
    SLOTS.with(|slots| {
        let mut slots = slots.borrow_mut();
        slots.retain(|(old, _, _)| old.upgrade().is_some());
        slots.push((slot.downgrade(), id.to_string(), name.to_string()));
    });
    slot
}

/// "Installed" or "Available", then the version. A commit id is not a version.
fn card_line(installed: bool, version: &str, repository: Option<&str>) -> String {
    let mut line = vec![if installed { "Installed" } else { "Available" }];
    if !version.is_empty() && !is_commit(version) {
        line.push(version);
    }
    line.extend(repository);
    line.join(" · ")
}

/// The details window's facts; what the service did not give is left out.
fn detail_rows(package: &Package, extra: &Value) -> Vec<(&'static str, String)> {
    let text = |key: &str| extra[key].as_str().unwrap_or("").to_string();
    let size = |key: &str| extra[key].as_u64().filter(|n| *n > 0).map(glib::format_size).map(|s| s.to_string()).unwrap_or_default();
    let version = if is_commit(&package.3) { "Commit" } else { "Version" };
    let mut rows = vec![
        ("App ID", package.0.clone()),
        (version, package.3.clone()),
        ("Repository", package.4.clone()),
        ("Trust", package.9.clone()),
        ("Installed size", size("installed_bytes")),
        ("Download", size("download_bytes")),
        ("Dependencies", text("dependencies")),
        ("License", text("license")),
        ("Homepage", text("homepage")),
    ];
    // The service writes "Not provided" for a runtime it does not know.
    rows.retain(|(_, value)| !value.is_empty() && value != "Not provided");
    rows
}

/// One package as a card like Explore's. The caller puts the button under the text.
fn package_card(package: &Package, repository: Option<&str>) -> (gtk4::Box, gtk4::Box) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    row.append(&icon_slot(&package.0, &package.1));
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    col.set_hexpand(true);
    let name = crate::label(&package.1, &["al-name"]);
    name.set_max_width_chars(32);
    name.set_wrap(false);
    name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    col.append(&name);
    let facts = crate::label(&card_line(package.6, &package.3, repository), &["al-dev", "dim-label"]);
    facts.set_max_width_chars(22);
    col.append(&facts);
    let summary = if package.2.is_empty() { "No summary provided" } else { &package.2 };
    let summary = crate::label(summary, &["al-sum"]);
    summary.set_max_width_chars(22);
    summary.set_width_chars(16);
    summary.set_margin_top(5);
    summary.set_lines(2);
    summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    col.append(&summary);
    row.append(&col);
    row.set_vexpand(true);
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    for class in ["card", "al-card", "al-still"] {
        card.add_css_class(class);
    }
    card.append(&row);
    (card, col)
}
fn list_page(kind: &'static str) -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let system = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    if kind == "updates" {
        system.append(&text("System image deployment"));
        system.append(&super::archon::page());
        system.append(&text("Application updates · Flatpak"));
        page.append(&system);
    }
    let controls = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    let filters = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let search = gtk4::SearchEntry::new();
    search.set_hexpand(true);
    search.set_placeholder_text(Some("Search applications"));
    let category = gtk4::DropDown::from_strings(&[
        "All categories",
        "AudioVideo",
        "Development",
        "Education",
        "Game",
        "Graphics",
        "Network",
        "Office",
        "Science",
        "System",
        "Utility",
    ]);
    category.set_tooltip_text(Some("Filter by AppStream category"));
    let refresh = gtk4::Button::with_label("Refresh");
    let next = gtk4::Button::with_label("Next page");
    controls.append(&search);
    if kind == "discover" {
        filters.append(&category)
    }
    filters.append(&refresh);
    if kind == "discover" {
        filters.append(&next)
    }
    controls.append(&filters);
    page.append(&controls);
    let status = text("Ready");
    page.append(&status);
    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    page.append(&spinner);
    let list = crate::grid::card_grid(0, None);
    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&list)
        .build();
    scroll.set_visible(false);
    page.append(&scroll);
    let notice = Rc::new(Notice::new());
    page.append(&notice.area);
    let offset = Rc::new(Cell::new(0u32));
    let generation = Rc::new(Cell::new(0u64));
    let update: Rc<dyn Fn()> = Rc::new({
        let category = category.clone();
        let list = list.clone();
        let search = search.clone();
        let status = status.clone();
        let spinner = spinner.clone();
        let page = page.clone();
        let offset = offset.clone();
        let generation = generation.clone();
        let (scroll, notice, controls, system) = (scroll.clone(), notice.clone(), controls.clone(), system.clone());
        move || {
            generation.set(generation.get() + 1);
            let current = generation.get();
            let generation = generation.clone();
            let list = list.clone();
            let status = status.clone();
            let spinner = spinner.clone();
            let page = page.clone();
            let query = search.text().to_string();
            let start = offset.get();
            let selected = category.selected();
            let category = if selected == 0 {
                String::new()
            } else {
                category
                    .selected_item()
                    .and_downcast::<gtk4::StringObject>()
                    .map(|s| s.string().to_string())
                    .unwrap_or_default()
            };
            let (scroll, notice, controls, system) = (scroll.clone(), notice.clone(), controls.clone(), system.clone());
            spinner.set_visible(true);
            spinner.start();
            status.set_text("Loading from Archon…");
            status.set_visible(scroll.is_visible());
            if !scroll.is_visible() {
                notice.show("Loading from Archon…", false);
            }
            glib::MainContext::default().spawn_local(async move {
                let method = match kind {
                    "installed" => "GetInstalledPackages",
                    "updates" => "GetAvailableUpdates",
                    _ => "SearchPackages",
                };
                let args = (query.clone(), category, start, 50u32).to_variant();
                let result = call(
                    method,
                    if kind == "discover" {
                        Some(&args)
                    } else {
                        None
                    },
                    false,
                )
                .await;
                if generation.get() != current {
                    return;
                }
                spinner.stop();
                spinner.set_visible(false);
                // Without a list, the message takes its place.
                let nothing = |message: &str, failed: bool| {
                    scroll.set_visible(false);
                    status.set_visible(false);
                    controls.set_visible(!failed);
                    system.set_visible(!failed);
                    notice.show(message, failed);
                };
                while let Some(child) = list.first_child() {
                    list.remove(&child)
                }
                let rows = match result {
                    Ok(value) => value.get::<(Vec<Package>,)>().map(|v| v.0),
                    Err(e) => {
                        nothing(problem(method, &e), true);
                        return;
                    }
                };
                let Some(rows) = rows else {
                    nothing("Archon returned an unsupported catalogue format.", true);
                    return;
                };
                let rows: Vec<_> = rows
                    .into_iter()
                    .filter(|p| {
                        kind == "discover"
                            || p.1.to_lowercase().contains(&query.to_lowercase())
                            || p.0.to_lowercase().contains(&query.to_lowercase())
                    })
                    .collect();
                if rows.is_empty() {
                    nothing("No matching applications", false);
                    return;
                }
                controls.set_visible(true);
                system.set_visible(true);
                notice.area.set_visible(false);
                scroll.set_visible(true);
                status.set_visible(true);
                status.set_text(if kind == "updates" {
                    "Application updates · System deployment status is shown above"
                } else {
                    "Apps from Flathub, a third-party repository · Signature verification required"
                });
                // Naming the repository tells nothing when there is only one.
                let several = rows.iter().any(|p| p.4 != rows[0].4);
                for package in rows {
                    let (card, col) = package_card(&package, several.then_some(package.4.as_str()));
                    let action = gtk4::Button::with_label(if kind == "updates" {
                        "Update…"
                    } else {
                        "Details"
                    });
                    action.set_halign(gtk4::Align::Start);
                    action.set_margin_top(8);
                    // At the foot of the card, so a row's buttons line up.
                    action.set_vexpand(true);
                    action.set_valign(gtk4::Align::End);
                    col.append(&action);
                    let status = status.clone();
                    let page = page.clone();
                    action.connect_clicked(move |_| {
                        if let Some(parent) = page.root().and_downcast::<gtk4::Window>() {
                            if kind == "updates" {
                                plan(parent, "update".into(), package.clone(), status.clone())
                            } else {
                                details(parent, package.clone(), status.clone())
                            }
                        }
                    });
                    list.append(&card);
                }
            });
        }
    });
    refresh.connect_clicked({
        let update = update.clone();
        move |_| update()
    });
    notice.retry.connect_clicked({
        let update = update.clone();
        move |_| update()
    });
    search.connect_search_changed({
        let update = update.clone();
        let offset = offset.clone();
        move |_| {
            offset.set(0);
            update()
        }
    });
    category.connect_selected_notify({
        let update = update.clone();
        let offset = offset.clone();
        move |_| {
            offset.set(0);
            update()
        }
    });
    next.connect_clicked({
        let update = update.clone();
        move |_| {
            offset.set(offset.get().saturating_add(50));
            update()
        }
    });
    add_reload(&page, {
        let update = update.clone();
        move || update()
    });
    page.connect_map(move |_| update());
    page
}
/// Lets the footer's "Try again" reload the page on screen.
fn add_reload(page: &gtk4::Box, reload: impl Fn() + 'static) {
    let action = gio::SimpleAction::new("reload", None);
    action.connect_activate(move |_, _| reload());
    let group = gio::SimpleActionGroup::new();
    group.add_action(&action);
    page.insert_action_group("list", Some(&group));
}
fn information_page(history: bool) -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let label = text("Loading…");
    let refresh = gtk4::Button::with_label("Refresh");
    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .child(&label)
        .build();
    page.append(&refresh);
    page.append(&scroll);
    let notice = Rc::new(Notice::new());
    page.append(&notice.area);
    refresh.set_visible(false);
    scroll.set_visible(false);
    let update = Rc::new({
        let label = label.clone();
        let (refresh, scroll, notice) = (refresh.clone(), scroll.clone(), notice.clone());
        move || {
            let label = label.clone();
            let (refresh, scroll, notice) = (refresh.clone(), scroll.clone(), notice.clone());
            if !scroll.is_visible() {
                notice.show("Loading from Archon…", false);
            }
            glib::MainContext::default().spawn_local(async move {
                let args = (0u32, 100u32).to_variant();
                let method = if history {
                    "GetTransactionHistory"
                } else {
                    "GetRepositories"
                };
                match call(
                    method,
                    if history { Some(&args) } else { None },
                    false,
                )
                .await
                {
                    Ok(value) => {
                        let display = if history {
                            type Row = (String, String, String, String, u64, String);
                            value
                                .get::<(Vec<Row>,)>()
                                .map(|v| {
                                    v.0.into_iter()
                                        .map(|r| {
                                            format!(
                                                "{} · {}\n{}\nApp change: {}\n{}\n{}",
                                                r.3,
                                                r.1,
                                                r.2,
                                                r.0,
                                                local_time(r.4),
                                                r.5
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n\n")
                                })
                                .unwrap_or_else(|| "Unsupported history format".into())
                        } else {
                            value
                                .get::<(String,)>()
                                .and_then(|v| serde_json::from_str::<Value>(&v.0).ok())
                                .and_then(|v| v.as_array().cloned())
                                .map(|v| {
                                    v.iter()
                                        .map(|r| {
                                            format!(
                                                "{}\n{}\nEnabled: {} · Signature verification: {}",
                                                r["id"].as_str().unwrap_or("Unknown"),
                                                r["url"].as_str().unwrap_or(""),
                                                r["enabled"],
                                                r["signature_required"]
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n\n")
                                })
                                .unwrap_or_else(|| "Unsupported repository format".into())
                        };
                        label.set_text(&display);
                        refresh.set_visible(true);
                        scroll.set_visible(!display.is_empty());
                        notice.area.set_visible(false);
                        if display.is_empty() {
                            notice.show("No records", false);
                        }
                    }
                    Err(e) => {
                        refresh.set_visible(false);
                        scroll.set_visible(false);
                        notice.show(problem(method, &e), true);
                    }
                }
            });
        }
    });
    add_reload(&page, {
        let update = update.clone();
        move || update()
    });
    refresh.connect_clicked({
        let update = update.clone();
        move |_| update()
    });
    notice.retry.connect_clicked({
        let update = update.clone();
        move |_| update()
    });
    page.connect_map(move |_| update());
    page
}
pub fn page() -> gtk4::Box {
    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    outer.set_margin_top(16);
    outer.set_vexpand(true);
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let stack = gtk4::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    let sidebar = gtk4::StackSidebar::new();
    sidebar.set_stack(&stack);
    content.append(&sidebar);
    content.append(&stack);
    stack.add_titled(&list_page("discover"), Some("discover"), "Discover");
    stack.add_titled(&list_page("installed"), Some("installed"), "Installed");
    stack.add_titled(&list_page("updates"), Some("updates"), "Updates");
    stack.add_titled(
        &information_page(false),
        Some("repositories"),
        "Repositories",
    );
    stack.add_titled(&information_page(true), Some("history"), "History");
    let settings = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    settings.append(&text("Archon manages the system Flatpak installation. Apps installed for your account alone stay in App Library’s Installed & updates. Repository trust changes require the administrator’s native tools. System package image building is unavailable until a verified builder is configured."));

    stack.add_titled(&settings, Some("settings"), "Settings");
    outer.append(&content);
    let running = ACTIVE.with(|active| active.borrow().is_some());
    let progress = text(if running { "An app change is running." } else { "" });
    progress.set_visible(running);
    progress.connect_label_notify(|l| l.set_visible(!l.text().is_empty()));
    let cancel = gtk4::Button::with_label("Cancel");
    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    // Cancel sits right after what it would cancel.
    footer.append(&progress);
    footer.append(&cancel);
    cancel.set_valign(gtk4::Align::Center);
    cancel.set_visible(running);
    CANCEL.with(|c| *c.borrow_mut() = Some(cancel.downgrade()));
    outer.append(&footer);
    cancel.connect_clicked({
        let progress = progress.clone();
        move |_| {
            let id = ACTIVE.with(|active| active.borrow().clone());
            let progress = progress.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Some(id) = id {
                    match call("CancelTransaction", Some(&(id,).to_variant()), false).await {
                        Ok(_) => progress
                            .set_text("Cancellation requested; waiting for the app manager"),
                        Err(e) => progress.set_text(&format!("Cancellation unavailable: {e}")),
                    }
                } else {
                    progress.set_text("No active transaction started by this window")
                }
            });
        }
    });
    let again = gtk4::Button::with_label("Try again");
    again.set_valign(gtk4::Align::Center);
    let lost = LOST.get() && !running;
    again.set_visible(lost);
    if lost {
        progress.set_text(UNKNOWN);
    }
    footer.append(&again);
    FOOTER.with(|f| *f.borrow_mut() = Some((progress.downgrade(), again.downgrade())));
    again.connect_clicked({
        let (progress, stack) = (progress.clone(), stack.clone());
        move |again| {
            LOST.set(false);
            again.set_visible(false);
            progress.set_text("");
            if let Some(page) = stack.visible_child() {
                // The Settings page has nothing to reload.
                let _ = page.activate_action("list.reload", None);
            }
        }
    });
    watch();
    outer
}

#[cfg(test)]
mod card_tests {
    use super::*;

    #[test]
    fn icons_come_from_the_catalogue_then_the_install_then_the_theme() {
        let exports = std::env::temp_dir().join(format!("applib-icons-{}", std::process::id()));
        let apps_dir = exports.join("128x128/apps");
        std::fs::create_dir_all(&apps_dir).unwrap();
        for id in ["org.example.Both", "org.example.Exported"] {
            std::fs::write(apps_dir.join(format!("{id}.png")), b"x").unwrap();
        }
        let catalogue = PathBuf::from("/catalogue/both.png");
        let apps = [App { id: "org.example.Both".into(), name: "Both".into(), icon: Some(catalogue.clone()), ..Default::default() }];
        let dirs = [exports.clone()];
        let source = |id| icon_source(&apps, id, &dirs, |_| true);
        assert_eq!(source("org.example.Both"), IconSource::Catalogue(catalogue));
        assert_eq!(source("org.example.Exported"), IconSource::Exported(apps_dir.join("org.example.Exported.png")));
        assert_eq!(source("org.example.Themed"), IconSource::Theme);
        // A name is not an id.
        assert_eq!(icon_source(&apps, "Both", &dirs, |_| false), IconSource::Letter);
        std::fs::remove_dir_all(exports).unwrap();
    }

    #[test]
    fn the_app_id_is_taken_from_a_full_ref() {
        assert_eq!(app_id("app/org.videolan.VLC/x86_64/stable"), "org.videolan.VLC");
        assert_eq!(app_id("org.videolan.VLC"), "org.videolan.VLC");
    }

    #[test]
    fn a_review_keeps_every_change_and_shows_sizes_in_megabytes() {
        let raw = r#"{"changes":[
            {"action":0,"package":"runtime/org.kde.Platform/x86_64/6.9","repository":"flathub","download_bytes":45000000,"installed_bytes":102000000},
            {"action":3,"package":"app/org.example.A/x86_64/stable","repository":"","download_bytes":0,"installed_bytes":null}]}"#;
        let changes = plan_changes(raw).unwrap();
        assert_eq!(changes[0].0, "runtime/org.kde.Platform/x86_64/6.9");
        assert_eq!(changes[0].1, [("Action", "Install".to_string()), ("Source", "flathub".into()), ("Download", "45.0\u{a0}MB".into()), ("Installed size", "102.0\u{a0}MB".into())]);
        assert_eq!(changes[1], ("app/org.example.A/x86_64/stable".to_string(), vec![("Action", "Remove".to_string())]));
        assert_eq!(plan_changes("not json"), None);
    }

    #[test]
    fn the_letter_tile_keeps_the_whole_first_letter() {
        assert_eq!(tile_letter("vlc"), "V");
        assert_eq!(tile_letter("  (old) tool"), "O");
        assert_eq!(tile_letter("\u{bae}\u{bbf}\u{ba9}\u{bcd}"), "\u{bae}\u{bbf}");
        assert_eq!(tile_letter("\u{ba4}\u{bae}\u{bbf}\u{bb4}\u{bcd}"), "\u{ba4}");
        assert_eq!(tile_letter("\u{e9}cole"), "\u{c9}");
        assert_eq!(tile_letter("..."), "?");
    }

    #[test]
    fn a_commit_is_not_shown_as_a_version_on_a_card() {
        let commit = "ab".repeat(32);
        assert_eq!(card_line(true, &commit, None), "Installed");
        assert_eq!(card_line(false, "3.0", Some("flathub")), "Available \u{b7} 3.0 \u{b7} flathub");
    }

    #[test]
    fn missing_details_are_left_out() {
        let commit = "ab".repeat(32);
        let package: Package = ("org.example.A".into(), "A".into(), String::new(), commit.clone(), "flathub".into(), String::new(), false, 0, 0, "Signature check required".into());
        let rows = detail_rows(&package, &serde_json::json!({"installed_bytes": 123_456_789u64, "download_bytes": 0, "license": "", "dependencies": "Not provided"}));
        let names: Vec<_> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["App ID", "Commit", "Repository", "Trust", "Installed size"]);
        assert!(rows[4].1.ends_with("MB"), "{}", rows[4].1);
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;
    #[test]
    fn only_a_missing_service_is_said_not_to_run() {
        let from_bus = |name: &str| -> glib::Error { gio::DBusError::new_for_dbus_error(name, "test") };
        for missing in ["ServiceUnknown", "NameHasNoOwner"] {
            let error = from_bus(&format!("org.freedesktop.DBus.Error.{missing}"));
            assert_eq!(problem("m", &error), "The system package service is not running.");
        }
        let slow = [
            glib::Error::new(gio::IOErrorEnum::TimedOut, "Timeout was reached"),
            from_bus("org.freedesktop.DBus.Error.NoReply"),
        ];
        for error in slow {
            assert_eq!(problem("m", &error), "The system package service is not answering.");
        }
        let refused = from_bus("org.freedesktop.DBus.Error.AccessDenied");
        assert_eq!(problem("m", &refused), "The system package service could not do that.");
    }
}
