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
                        "Transaction completed. Refresh Installed to view the result.",
                    ),
                    "TransactionFailed" => {
                        if let Some((_, detail)) = value.get::<(String, String)>() {
                            progress.set_text(&format!("The change failed: {}", plain_detail(&detail)))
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

/// Names and values, as a window lists them.
type Facts = Vec<(&'static str, String)>;

/// One thing the user is asked to agree to.
#[derive(Debug, PartialEq)]
struct Item {
    name: String,
    /// Set for what comes with the app that was asked for.
    also: Option<&'static str>,
    reference: String,
    rows: Facts,
}

/// The items, the app first, and the totals when there is more than one. None if the plan
/// cannot be read.
fn plan_items(raw: &str, asked: &str, action: &str, app: &str, apps: &[App]) -> Option<(Vec<Item>, Facts)> {
    let value: Value = serde_json::from_str(raw).ok()?;
    // Nothing may be confirmed that was not shown: the format must be the known one, with
    // every change readable.
    if value["schema_version"].as_u64() != Some(1) {
        return None;
    }
    let changes = value["changes"].as_array().filter(|changes| !changes.is_empty())?;
    let readable = |c: &Value| c["package"].as_str().is_some_and(|p| !p.is_empty()) && matches!(c["action"].as_u64(), Some(0..=3));
    if !changes.iter().all(readable) {
        return None;
    }
    let size = |n: u64| if n > 0 { glib::format_size(n).to_string() } else { String::new() };
    let mut totals = (0u64, 0u64);
    let mut items: Vec<Item> = changes
        .iter()
        .map(|c| {
            let reference = c["package"].as_str().unwrap_or("Unknown").to_string();
            // libflatpak's operation types.
            let (verb, also) = match c["action"].as_u64() {
                Some(0 | 2) => ("Install", "Also installed"),
                Some(1) => ("Update", "Also updated"),
                Some(3) => ("Remove", "Also removed"),
                _ => ("Unknown", "Also changed"),
            };
            let main = reference == asked;
            let (download, installed) = (c["download_bytes"].as_u64().unwrap_or(0), c["installed_bytes"].as_u64().unwrap_or(0));
            totals = (totals.0.saturating_add(download), totals.1.saturating_add(installed));
            let mut rows = vec![
                // The heading already says what happens to the app, unless the plan differs.
                ("Action", if main && !verb.eq_ignore_ascii_case(action) { verb.to_string() } else { String::new() }),
                ("Source", c["repository"].as_str().unwrap_or("").to_string()),
                ("Download", size(download)),
                ("Installed size", size(installed)),
            ];
            rows.retain(|(_, value)| !value.is_empty());
            Item {
                name: if main { app.to_string() } else { display_name(&reference, "", apps) },
                also: (!main).then_some(also),
                reference,
                rows,
            }
        })
        .collect();
    items.sort_by_key(|item| item.also.is_some());
    let mut sums = vec![("Total download", size(totals.0)), ("Total installed size", size(totals.1))];
    sums.retain(|(_, value)| items.len() > 1 && !value.is_empty());
    Some((items, sums))
}

/// The app's icon, the items, scrolled when there are many, and what approving them needs.
/// Where the plan's changes come from, in one line.
fn source_line(items: &[Item]) -> String {
    let mut sources: Vec<String> = items
        .iter()
        .flat_map(|item| item.rows.iter().filter(|row| row.0 == "Source").map(|row| clean(&row.1)))
        .collect();
    sources.sort();
    sources.dedup();
    match sources.as_slice() {
        [] => "The plan does not name a source".into(),
        [one] if one == "flathub" => "Apps from Flathub, a third-party app repository".into(),
        [one] => format!("Apps from the app repository {one}"),
        _ => "Apps from more than one app repository".into(),
    }
}
fn review_list(icon: gtk4::Box, (items, totals): (Vec<Item>, Facts)) -> gtk4::Box {
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let mut sums = None;
    let line = |text: &str, class: &[&str]| {
        let label = gtk4::Label::new(Some(text));
        label.set_wrap(true);
        label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        label.set_max_width_chars(46);
        label.set_justify(gtk4::Justification::Center);
        for class in class {
            label.add_css_class(class);
        }
        label
    };
    for item in items {
        let block = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        block.append(&line(&item.name, &["heading"]));
        if let Some(also) = item.also {
            block.append(&line(also, &[]));
        }
        block.append(&line(&item.reference, &["caption", "dim-label"]));
        let facts = fact_grid(&item.rows);
        facts.set_margin_top(4);
        block.append(&facts);
        list.append(&block);
    }
    if !totals.is_empty() {
        sums = Some(totals);
    }
    let review = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    icon.set_halign(gtk4::Align::Center);
    review.append(&icon);
    review.append(&scrolled(&list, 320));
    if let Some(totals) = sums {
        review.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        review.append(&fact_grid(&totals));
    }
    review.append(&line("An administrator's password is needed. This page is valid for five minutes.", &[]));
    review
}
fn plan(parent: gtk4::Window, action: String, package: Package, status: gtk4::Label) {
    glib::MainContext::default().spawn_local(async move {
        status.set_text("Checking the app and required components…");
        let result=call("PlanTransaction",Some(&(action.clone(),package.0.clone(),package.4.clone()).to_variant()),false).await;
        let value=match result {Ok(value)=>value,Err(e)=>{status.set_text(&format!("Could not prepare the change: {}",reason("PlanTransaction",&e)));return}};
        let plan=value.get::<((String,u64,String,String),)>().map(|v|v.0);
        let Some((id,_,_,details))=plan else {status.set_text("Archon returned an unsupported plan format");return};
        let apps=known_apps();
        let name=display_name(&package.0,&package.1,&apps);
        let verb=match action.as_str() {"remove"=>"Remove","update"=>"Update",_=>"Install"};
        let Some(read)=plan_items(&details,&package.0,&action,&name,&apps) else {
            let dialog=adw::MessageDialog::builder().transient_for(&parent).modal(true)
                .heading(&name)
                .body("This plan could not be read. Nothing was changed.").build();
            dialog.add_responses(&[("close","Close")]);
            dialog.set_close_response("close");
            status.set_text("The plan could not be read. Nothing was changed.");
            dialog.connect_response(None,move |dialog,_| {
                dialog.close();
                let id=id.clone();
                glib::MainContext::default().spawn_local(async move { let _=call("CancelTransaction",Some(&(id,).to_variant()),false).await; });
            });
            dialog.present();
            return
        };
        let dialog=adw::MessageDialog::builder().transient_for(&parent).modal(true)
            .heading(format!("{verb} {name}?"))
            .body(source_line(&read.0)).build();
        dialog.set_extra_child(Some(&review_list(icon_slot(&package.0,&name,52),read)));
        dialog.add_responses(&[("cancel","Cancel"),("commit",verb)]);
        dialog.set_response_appearance("commit",if action=="remove" {adw::ResponseAppearance::Destructive} else {adw::ResponseAppearance::Suggested});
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
                    Err(e)=>status.set_text(&format!("The change was not started: {}",reason("CommitTransaction",&e))),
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
        value.set_max_width_chars(if rows.iter().any(|r| r.1.len() >= 48) { 66 } else { 40 });
        grid.attach(&name, 0, line as i32, 1, 1);
        grid.attach(&value, 1, line as i32, 1, 1);
    }
    grid
}
/// The catalogue's description arrives with the XML file's indentation.
fn plain_description(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
fn scrolled(child: &gtk4::Box, most: i32) -> gtk4::ScrolledWindow {
    gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(most)
        .child(child)
        .build()
}
fn details(parent: gtk4::Window, package: Package, status: gtk4::Label, update: bool) {
    glib::MainContext::default().spawn_local(async move {
        let result=call("GetPackageDetails",Some(&(package.0.clone(),package.4.clone()).to_variant()),false).await;
        let apps=known_apps();
        let (about,rows)=match result {
            Ok(value)=>match value.get::<(String,)>().and_then(|v|serde_json::from_str::<Value>(&v.0).ok()) {
                Some(v)=>(plain_description(v["description"].as_str().unwrap_or("")),detail_rows(&package,&v,update,&apps)),
                None=>("Unsupported details format".into(),Vec::new()),
            },
            Err(e)=>(format!("Details unavailable: {}",reason("GetPackageDetails",&e)),Vec::new()),
        };
        let dialog=adw::MessageDialog::builder().transient_for(&parent).heading(display_name(&package.0,&package.1,&apps)).modal(true).build();
        let content=gtk4::Box::new(gtk4::Orientation::Vertical,16);
        if !about.is_empty() {
            let about=gtk4::Label::new(Some(&about));
            about.set_wrap(true);
            about.set_max_width_chars(46);
            about.set_justify(gtk4::Justification::Center);
            content.append(&about);
        }
        if !rows.is_empty() {
            content.append(&fact_grid(&rows));
        }
        // Wide enough that ids stay on one line, where the screen allows.
        let long = rows.iter().any(|r| r.1.len() >= 48);
        content.set_size_request((parent.width() - 96).clamp(300, if long { 680 } else { 460 }), -1);
        dialog.set_extra_child(Some(&scrolled(&content,360)));
        let action=if update {"update"} else if package.6 {"remove"} else {"install"};
        dialog.add_responses(&[("close","Close"),("action",if update {"Update…"} else if package.6 {"Remove…"} else {"Install…"})]);
        dialog.set_default_response(Some("close"));dialog.set_close_response("close");
        dialog.connect_response(Some("action"),move |dialog,_|{dialog.close();plan(parent.clone(),action.into(),package.clone(),status.clone())});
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

/// A plain name for a ref. The service sends the bare ID where it has no name.
/// Text from a catalogue or the service as one plain line: no line breaks, control or
/// direction signs, and about 80 characters at most.
fn clean(text: &str) -> String {
    let line: String = text
        .chars()
        .filter(|c| !matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

fn display_name(reference: &str, given: &str, apps: &[App]) -> String {
    let name = clean(&raw_name(reference, given, apps));
    if name.is_empty() {
        clean(app_id(reference))
    } else {
        name
    }
}
fn raw_name(reference: &str, given: &str, apps: &[App]) -> String {
    if let Some(runtime) = reference.strip_prefix("runtime/") {
        return runtime_name(runtime, apps);
    }
    let id = app_id(reference);
    if !given.is_empty() && given != id {
        return given.into();
    }
    crate::find(apps, id).map_or_else(|| id.into(), |a| a.name.clone())
}

/// "org.kde.Platform/x86_64/6.9" reads as "KDE Platform 6.9".
fn runtime_name(runtime: &str, apps: &[App]) -> String {
    let mut parts = runtime.split('/');
    let id = parts.next().unwrap_or(runtime);
    let branch = parts.nth(1).unwrap_or("");
    let platform = match id {
        "org.kde.Platform" => Some("KDE Platform"),
        "org.gnome.Platform" => Some("GNOME Platform"),
        "org.freedesktop.Platform" => Some("Freedesktop Platform"),
        _ => None,
    };
    let name = platform
        .map(str::to_string)
        .or_else(|| crate::find(apps, id).map(|a| a.name.clone()))
        .unwrap_or_else(|| id.to_string());
    format!("{name} {branch}").trim_end().to_string()
}

fn known_apps() -> Rc<Vec<App>> {
    CATALOG.with(|c| c.borrow().clone())
}

/// The service's failure text without the D-Bus error name in front of it.
fn plain_detail(detail: &str) -> &str {
    match detail.split_once(": ") {
        Some((name, rest)) if name.starts_with("org.freedesktop.") => rest,
        _ => detail,
    }
}

/// Why a call failed, in words.
fn reason(method: &str, error: &glib::Error) -> String {
    let said = problem(method, error);
    if said != "The system package service could not do that." {
        return said.into();
    }
    let mut error = error.clone();
    gio::DBusError::strip_remote_error(&mut error);
    error.message().to_string()
}

/// One past change in words. `original` is the service's own text, kept behind Details.
struct Past {
    name: String,
    what: String,
    why: Option<&'static str>,
    original: Option<String>,
}

/// Why a change failed, as far as the service's text shows.
fn why_it_failed(detail: &str) -> &'static str {
    if detail.contains("stale plan") {
        // The bridge refuses before anything is applied when the new result differs from the reviewed one.
        "Nothing was applied: something changed after you reviewed it. Review it again."
    } else if detail.contains("plan expired") {
        "Nothing was applied: the review was more than five minutes old."
    } else {
        "The change did not finish. Check Installed."
    }
}

fn past(row: &(String, String, String, String, u64, String), apps: &[App]) -> Past {
    let (_, state, reference, operation, _, detail) = row;
    let (ask, done, not, doing) = match operation.as_str() {
        "install" => ("Install", "Installed", "not installed", "Installing"),
        "remove" => ("Remove", "Removed", "not removed", "Removing"),
        "update" => ("Update", "Updated", "not updated", "Updating"),
        other => (other, other, "not applied", other),
    };
    let what = match state.as_str() {
        "planned" => format!("Reviewed, {not}"),
        "authorizing" => "Waiting for approval".into(),
        "running" => doing.into(),
        "succeeded" => done.into(),
        "cancelled" if detail.is_empty() => format!("{ask} cancelled"),
        // A change stopped while it ran can leave a required component behind.
        "cancelled" => format!("{ask} cancelled. Check Installed."),
        "failed" => format!("{ask} failed"),
        // A review that was never confirmed is marked the same way.
        "interrupted" => format!("{ask} did not finish or was never started. Check Installed."),
        other => format!("{ask}: {other}"),
    };
    Past {
        name: display_name(reference, "", apps),
        what,
        why: (state == "failed").then(|| why_it_failed(detail)),
        original: (!detail.is_empty()).then(|| detail.clone()),
    }
}

fn when(seconds: u64) -> Option<glib::DateTime> {
    i64::try_from(seconds).ok().and_then(|s| glib::DateTime::from_unix_local(s).ok())
}

/// Today, Yesterday, or the day and month in the user's language; the year only for another one.
fn day_label(day: &glib::DateTime, now: &glib::DateTime) -> String {
    if day.ymd() == now.ymd() {
        return "Today".into();
    }
    if now.add_days(-1).is_ok_and(|yesterday| day.ymd() == yesterday.ymd()) {
        return "Yesterday".into();
    }
    let format = if day.year() == now.year() { "%-d %B" } else { "%-d %B %Y" };
    day.format(format).map(|s| s.to_string()).unwrap_or_else(|_| "Time unavailable".into())
}

/// Hours and minutes on the clock the locale uses, told by how it writes three in the afternoon.
fn clock_format(three_pm: &str) -> &'static str {
    if three_pm.contains("15") {
        "%H:%M"
    } else {
        "%-l:%M %p"
    }
}

fn clock(time: &glib::DateTime) -> String {
    let three_pm = glib::DateTime::from_local(2000, 1, 1, 15, 0, 0.0).and_then(|t| t.format("%X"));
    time.format(clock_format(three_pm.as_deref().unwrap_or("15"))).map(|s| s.to_string()).unwrap_or_default()
}

/// A source of apps as name, address and state.
fn repository_entry(repository: &Value) -> (String, String, String) {
    let text = |key: &str| repository[key].as_str().filter(|v| !v.is_empty());
    let name = match text("title").or_else(|| text("name")) {
        Some(name) => name,
        None => match text("id") {
            Some("flathub") => "Flathub",
            id => id.unwrap_or("Unknown"),
        },
    };
    let state = match (repository["enabled"].as_bool(), repository["signature_required"].as_bool()) {
        (Some(enabled), Some(signed)) => format!(
            "{}, signature verification {}",
            if enabled { "On" } else { "Off" },
            if signed { "required" } else { "not required" }
        ),
        _ => String::new(),
    };
    (name.into(), text("url").unwrap_or_default().into(), state)
}

fn repository_row((name, url, state): &(String, String, String)) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    words.set_hexpand(true);
    words.append(&crate::label(name, &["al-name"]));
    if !url.is_empty() {
        words.append(&crate::label(url, &["al-dev", "dim-label"]));
    }
    row.append(&words);
    let state = crate::label(state, &["al-dev"]);
    state.set_valign(gtk4::Align::Center);
    state.set_wrap(false);
    row.append(&state);
    row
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
    let size = slot.width_request();
    let image = |image: gtk4::Image| {
        image.set_pixel_size(size);
        image.upcast::<gtk4::Widget>()
    };
    let icon = match icon_source(&apps, id, &crate::export_dirs(), |id| theme.has_icon(id)) {
        IconSource::Catalogue(_) => image(crate::app_icon(crate::find(&apps, id), size)),
        IconSource::Exported(path) => image(gtk4::Image::from_file(path)),
        IconSource::Theme => image(gtk4::Image::from_icon_name(id)),
        IconSource::Letter => {
            let tile = gtk4::Label::new(Some(&tile_letter(name)));
            tile.add_css_class("al-tile");
            tile.set_size_request(size, size);
            if size < 40 {
                tile.add_css_class("al-tile-small");
            }
            tile.upcast()
        }
    };
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    slot.append(&icon);
}

fn icon_slot(id: &str, name: &str, size: i32) -> gtk4::Box {
    let slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    slot.set_size_request(size, size);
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

/// The service's one trust value in words; anything else is marked as unknown.
fn trust_words(trust: &str) -> String {
    if trust == "signature-required" { "Signature verification required".into() } else { format!("Unknown (\"{}\")", clean(trust)) }
}

/// The details window's facts; what the service did not give is left out.
fn detail_rows(package: &Package, extra: &Value, update: bool, apps: &[App]) -> Vec<(&'static str, String)> {
    let text = |key: &str| extra[key].as_str().unwrap_or("").to_string();
    let size = |key: &str| extra[key].as_u64().filter(|n| *n > 0).map(glib::format_size).map(|s| s.to_string()).unwrap_or_default();
    let version = if update {
        "New commit"
    } else if is_commit(&package.3) {
        "Commit"
    } else {
        "Version"
    };
    let installed = package.2.strip_prefix("Installed commit: ").filter(|_| update);
    let mut dependencies = text("dependencies");
    // A runtime ref: its plain name first, the ref under it.
    if dependencies.split('/').count() == 3 {
        dependencies = format!("{}\n{dependencies}", runtime_name(&dependencies, apps));
    }
    let mut rows = vec![
        ("App ID", package.0.clone()),
        ("Installed commit", installed.unwrap_or_default().to_string()),
        (version, package.3.clone()),
        ("Repository", package.4.clone()),
        ("Trust", trust_words(&package.9)),
        ("Installed size", size("installed_bytes")),
        ("Download", size("download_bytes")),
        ("Dependencies", dependencies),
        ("License", text("license")),
        ("Homepage", text("homepage")),
    ];
    // The service writes "Not provided" for a runtime it does not know.
    rows.retain(|(_, value)| !value.is_empty() && value != "Not provided");
    // The long ids go last, so they push nothing else out of sight.
    rows.sort_by_key(|(name, _)| name.ends_with("ommit"));
    rows
}

/// One package as a card like Explore's. The caller puts the button under the text.
fn package_card(package: &Package, repository: Option<&str>, update: bool) -> (gtk4::Box, gtk4::Box) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    let apps = known_apps();
    let title = display_name(&package.0, &package.1, &apps);
    row.append(&icon_slot(&package.0, &title, 52));
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    col.set_hexpand(true);
    let name = crate::label(&title, &["al-name"]);
    // Up to two lines; the grid keeps the lines below level across a row.
    name.set_max_width_chars(22);
    name.set_lines(2);
    name.set_yalign(0.0);
    name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    col.append(&name);
    let line = if update {
        // The service sends commit ids, not version numbers.
        "Update available".into()
    } else {
        card_line(package.6, &package.3, repository)
    };
    let facts = crate::label(&line, &["al-dev", "dim-label"]);
    facts.set_max_width_chars(22);
    col.append(&facts);
    // For an update the service puts the installed commit here; the catalogue says what the app is.
    let summary = if update {
        crate::find(&apps, app_id(&package.0)).map(|a| a.summary.clone()).unwrap_or_default()
    } else if package.2.is_empty() {
        "No summary provided".into()
    } else {
        package.2.clone()
    };
    let summary = crate::label(&summary, &["al-sum"]);
    summary.set_max_width_chars(22);
    summary.set_width_chars(16);
    summary.set_margin_top(5);
    summary.set_lines(2);
    summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    if !summary.text().is_empty() {
        col.append(&summary);
    }
    row.append(&col);
    row.set_vexpand(true);
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    for class in ["card", "al-card", "al-still"] {
        card.add_css_class(class);
    }
    card.append(&row);
    (card, col)
}
/// A package card with its buttons: Details, or Update… and Details when there is an update.
fn action_card(package: Package, several: bool, update: bool, status: &gtk4::Label, page: &gtk4::Box) -> gtk4::Box {
    let (card, col) = package_card(&package, several.then_some(package.4.as_str()), update);
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    // Buttons sit at the foot of the card, so a row's buttons line up.
    buttons.set_vexpand(true);
    buttons.set_valign(gtk4::Align::End);
    buttons.set_margin_top(8);
    let button = |label: &str, act: fn(gtk4::Window, Package, gtk4::Label)| {
        let button = gtk4::Button::with_label(label);
        let (package, status, page) = (package.clone(), status.clone(), page.clone());
        button.connect_clicked(move |_| {
            if let Some(parent) = page.root().and_downcast::<gtk4::Window>() {
                act(parent, package.clone(), status.clone())
            }
        });
        buttons.append(&button);
    };
    if update {
        button("Update…", |parent, package, status| plan(parent, "update".into(), package, status));
        // The commits are in the details window.
        button("Details", |parent, package, status| details(parent, package, status, true));
    } else {
        button("Details", |parent, package, status| details(parent, package, status, false));
    }
    col.append(&buttons);
    card
}

/// Under the last row of a list. The lists themselves run to the window's edge.
const END: i32 = 40;

/// Discover: search all the system apps.
fn discover_page() -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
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
    filters.append(&category);
    filters.append(&refresh);
    filters.append(&next);
    controls.append(&filters);
    page.append(&controls);
    let status = text("Ready");
    page.append(&status);
    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    page.append(&spinner);
    let list = crate::grid::card_grid(0, None);
    list.set_margin_bottom(END);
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
        let (scroll, notice, controls) = (scroll.clone(), notice.clone(), controls.clone());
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
            let (scroll, notice, controls) = (scroll.clone(), notice.clone(), controls.clone());
            spinner.set_visible(true);
            spinner.start();
            status.set_text("Loading from Archon…");
            status.set_visible(scroll.is_visible());
            if !scroll.is_visible() {
                notice.show("Loading from Archon…", false);
            }
            glib::MainContext::default().spawn_local(async move {
                let method = "SearchPackages";
                let args = (query.clone(), category, start, 50u32).to_variant();
                let result = call(method, Some(&args), false).await;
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
                if rows.is_empty() {
                    nothing("No matching applications", false);
                    return;
                }
                controls.set_visible(true);
                notice.area.set_visible(false);
                scroll.set_visible(true);
                status.set_visible(true);
                status.set_text("Apps from Flathub, a third-party repository · Signature verification required");
                // Naming the repository tells nothing when there is only one.
                let several = rows.iter().any(|p| p.4 != rows[0].4);
                for package in rows {
                    let card = action_card(package, several, false, &status, &page);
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
/// A heading over a card grid; hidden until it has cards.
fn section(title: &str) -> (gtk4::Box, gtk4::Box) {
    let area = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    area.append(&crate::label(title, &["al-h2"]));
    let grid = crate::grid::card_grid(0, None);
    area.append(&grid);
    area.set_visible(false);
    // The cards' buttons expand inside their card only; the sections keep their own height.
    area.set_vexpand(false);
    (area, grid)
}

fn clear(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child)
    }
}

/// A list of thin rows in one frame.
fn row_list() -> gtk4::ListBox {
    let list = gtk4::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk4::SelectionMode::None);
    list
}

fn thin_row(list: &gtk4::ListBox, child: &impl IsA<gtk4::Widget>) {
    let row = gtk4::ListBoxRow::new();
    row.set_activatable(false);
    row.set_focusable(false);
    child.set_margin_top(10);
    child.set_margin_bottom(10);
    child.set_margin_start(14);
    child.set_margin_end(14);
    row.set_child(Some(child));
    list.append(&row);
}

/// What the update check came back with.
type Updates = Option<Result<Vec<Package>, String>>;

/// Installed apps, those with an update first, and where they come from.
fn installed_page() -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let search = gtk4::SearchEntry::new();
    search.set_size_request(640, -1);
    search.set_placeholder_text(Some("Search installed apps"));
    let refresh = gtk4::Button::with_label("Refresh");
    controls.append(&search);
    controls.append(&refresh);
    page.append(&controls);
    // Filled by the card buttons while a change is prepared.
    let status = text("");
    status.set_visible(false);
    status.connect_label_notify(|l| l.set_visible(!l.text().is_empty()));
    page.append(&status);
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 28);
    let (updates, updates_grid) = section("Updates");
    let quiet = crate::label("", &["dim-label"]);
    let (installed, installed_grid) = section("Installed");
    let none = crate::label("", &["dim-label"]);
    content.append(&updates);
    content.append(&quiet);
    content.append(&installed);
    content.append(&none);
    let system = row_list();
    thin_row(&system, &super::archon::row());
    content.append(&system);
    let sources = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    sources.append(&crate::label("Where these apps come from", &["al-h2"]));
    let repositories = row_list();
    sources.append(&repositories);
    sources.append(&crate::label("Apps you installed only for your account are under Installed & updates.", &["al-dev", "dim-label"]));
    content.append(&sources);
    content.set_margin_bottom(END);
    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&content)
        .build();
    scroll.set_visible(false);
    page.append(&scroll);
    let notice = Rc::new(Notice::new());
    page.append(&notice.area);

    let apps = Rc::new(RefCell::new(Vec::<Package>::new()));
    let found: Rc<RefCell<Updates>> = Rc::default();
    let render: Rc<dyn Fn()> = Rc::new({
        let (page, search, status, apps, found) = (page.clone(), search.clone(), status.clone(), apps.clone(), found.clone());
        let (updates, updates_grid, quiet, installed, installed_grid, none) = (updates.clone(), updates_grid.clone(), quiet.clone(), installed.clone(), installed_grid.clone(), none.clone());
        move || {
            let query = search.text().to_lowercase();
            let known = known_apps();
            let matches = |p: &Package| p.0.to_lowercase().contains(&query) || display_name(&p.0, &p.1, &known).to_lowercase().contains(&query);
            let found = found.borrow();
            let waiting: &[Package] = match found.as_ref() {
                Some(Ok(rows)) => rows,
                _ => &[],
            };
            let fill = |area: &gtk4::Box, grid: &gtk4::Box, rows: Vec<&Package>, update: bool| {
                clear(grid);
                area.set_visible(!rows.is_empty());
                let several = rows.iter().any(|p| p.4 != rows[0].4);
                for package in rows {
                    grid.append(&action_card(package.clone(), several, update, &status, &page));
                }
            };
            let first: Vec<&Package> = waiting.iter().filter(|p| matches(p)).collect();
            let apps = apps.borrow();
            let rest: Vec<&Package> = apps.iter().filter(|p| matches(p) && !waiting.iter().any(|u| u.0 == p.0)).collect();
            let line = match found.as_ref() {
                None => "Checking for updates…".to_string(),
                Some(Err(why)) => format!("Could not check for updates: {why}"),
                Some(Ok(rows)) if rows.is_empty() => "No updates found".into(),
                Some(Ok(_)) => String::new(),
            };
            quiet.set_text(&line);
            quiet.set_visible(!line.is_empty() && query.is_empty());
            let empty = first.is_empty() && rest.is_empty();
            none.set_text(if query.is_empty() { "No system apps are installed" } else { "No matching applications" });
            none.set_visible(empty);
            fill(&updates, &updates_grid, first, true);
            fill(&installed, &installed_grid, rest, false);
        }
    });
    let generation = Rc::new(Cell::new(0u64));
    let load: Rc<dyn Fn()> = Rc::new({
        let (render, apps, found, scroll, notice, controls, repositories) = (render.clone(), apps.clone(), found.clone(), scroll.clone(), notice.clone(), controls.clone(), repositories.clone());
        move || {
            generation.set(generation.get() + 1);
            let (current, generation) = (generation.get(), generation.clone());
            let (render, apps, found, scroll, notice, controls, repositories) = (render.clone(), apps.clone(), found.clone(), scroll.clone(), notice.clone(), controls.clone(), repositories.clone());
            if !scroll.is_visible() {
                notice.show("Loading from Archon…", false);
            }
            found.replace(None);
            glib::MainContext::default().spawn_local(async move {
                let rows = package_list("GetInstalledPackages").await;
                if generation.get() != current {
                    return;
                }
                match rows {
                    Ok(rows) => apps.replace(rows),
                    Err(why) => {
                        scroll.set_visible(false);
                        controls.set_visible(false);
                        notice.show(&why, true);
                        return;
                    }
                };
                notice.area.set_visible(false);
                scroll.set_visible(true);
                controls.set_visible(true);
                render();
                let reply = call("GetRepositories", None, false).await;
                if generation.get() != current {
                    return;
                }
                while let Some(row) = repositories.row_at_index(0) {
                    repositories.remove(&row);
                }
                let lines = match reply {
                    Ok(value) => value
                        .get::<(String,)>()
                        .and_then(|v| serde_json::from_str::<Value>(&v.0).ok())
                        .and_then(|v| v.as_array().map(|v| v.iter().map(repository_entry).collect::<Vec<_>>()))
                        .unwrap_or_else(|| vec![("Unsupported repository format".into(), String::new(), String::new())]),
                    Err(e) => vec![(reason("GetRepositories", &e), String::new(), String::new())],
                };
                for line in lines {
                    thin_row(&repositories, &repository_row(&line));
                }
                // Last: asking Flathub what is new can take a while.
                let rows = package_list("GetAvailableUpdates").await;
                if generation.get() != current {
                    return;
                }
                found.replace(Some(rows));
                render();
            });
        }
    });
    refresh.connect_clicked({
        let load = load.clone();
        move |_| load()
    });
    notice.retry.connect_clicked({
        let load = load.clone();
        move |_| load()
    });
    search.connect_search_changed(move |_| render());
    add_reload(&page, {
        let load = load.clone();
        move || load()
    });
    page.connect_map(move |_| load());
    page
}

/// A list of packages, or why there is none.
async fn package_list(method: &str) -> Result<Vec<Package>, String> {
    let value = call(method, None, false).await.map_err(|e| reason(method, &e))?;
    value.get::<(Vec<Package>,)>().map(|v| v.0).ok_or_else(|| "Archon returned an unsupported catalogue format.".into())
}

fn past_row(row: &(String, String, String, String, u64, String), apps: &[App], page: &gtk4::Box) -> gtk4::Box {
    let past = past(row, apps);
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    for class in ["card", "al-row"] {
        line.add_css_class(class);
    }
    let icon = icon_slot(&row.2, &past.name, 32);
    icon.set_valign(gtk4::Align::Center);
    line.append(&icon);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    words.set_valign(gtk4::Align::Center);
    words.set_hexpand(true);
    words.append(&crate::label(&past.name, &["al-name"]));
    words.append(&crate::label(&past.what, &["al-dev"]));
    if let Some(why) = past.why {
        let why = crate::label(why, &["al-dev", "dim-label"]);
        why.set_max_width_chars(52);
        words.append(&why);
    }
    line.append(&words);
    if let Some(original) = past.original {
        let more = gtk4::Button::with_label("Details");
        more.set_valign(gtk4::Align::Center);
        let (page, name) = (page.clone(), past.name.clone());
        more.connect_clicked(move |_| {
            let Some(parent) = page.root().and_downcast::<gtk4::Window>() else { return };
            let dialog = adw::MessageDialog::builder().transient_for(&parent).modal(true).heading(&name).body(&original).build();
            dialog.add_responses(&[("close", "Close")]);
            dialog.present();
        });
        line.append(&more);
    }
    let time = crate::label(&when(row.4).map(|t| clock(&t)).unwrap_or_default(), &["al-dev", "dim-label"]);
    time.set_wrap(false);
    line.append(&time);
    line
}

fn history_page() -> gtk4::Box {
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let refresh = gtk4::Button::with_label("Refresh");
    refresh.set_halign(gtk4::Align::Start);
    page.append(&refresh);
    let days = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    days.set_margin_bottom(END);
    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&days)
        .build();
    page.append(&scroll);
    let notice = Rc::new(Notice::new());
    page.append(&notice.area);
    refresh.set_visible(false);
    scroll.set_visible(false);
    let update = Rc::new({
        let (page, days, refresh, scroll, notice) = (page.clone(), days.clone(), refresh.clone(), scroll.clone(), notice.clone());
        move || {
            let (page, days, refresh, scroll, notice) = (page.clone(), days.clone(), refresh.clone(), scroll.clone(), notice.clone());
            if !scroll.is_visible() {
                notice.show("Loading from Archon…", false);
            }
            glib::MainContext::default().spawn_local(async move {
                type Row = (String, String, String, String, u64, String);
                let args = (0u32, 100u32).to_variant();
                let method = "GetTransactionHistory";
                let rows = match call(method, Some(&args), false).await {
                    Ok(value) => value.get::<(Vec<Row>,)>().map(|v| v.0).ok_or_else(|| "Unsupported history format".to_string()),
                    Err(e) => Err(reason(method, &e)),
                };
                let nothing = |message: &str, failed: bool| {
                    refresh.set_visible(false);
                    scroll.set_visible(false);
                    notice.show(message, failed);
                };
                let rows = match rows {
                    Ok(rows) if rows.is_empty() => return nothing("No records", false),
                    Ok(rows) => rows,
                    Err(why) => return nothing(&why, true),
                };
                clear(&days);
                let apps = known_apps();
                // The service sends the newest first, so a day's rows are together.
                let mut day = String::new();
                let mut grid = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                let now = glib::DateTime::now_local().ok();
                for row in rows {
                    let date = when(row.4).zip(now.as_ref()).map(|(t, now)| day_label(&t, now)).unwrap_or_else(|| "Time unavailable".into());
                    if date != day {
                        day = date;
                        let heading = crate::label(&day, &["al-h2"]);
                        if days.first_child().is_some() {
                            heading.set_margin_top(4);
                        }
                        days.append(&heading);
                        // Two columns from a 1600 px window.
                        grid = crate::grid::row_grid(1260);
                        days.append(&grid);
                    }
                    grid.append(&past_row(&row, &apps, &page));
                }
                refresh.set_visible(true);
                scroll.set_visible(true);
                notice.area.set_visible(false);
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
    add_reload(&page, {
        let update = update.clone();
        move || update()
    });
    page.connect_map(move |_| update());
    page
}
pub fn page() -> gtk4::Box {
    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    outer.set_margin_top(16);
    outer.set_vexpand(true);
    let stack = gtk4::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    let tabs = gtk4::StackSwitcher::new();
    tabs.set_stack(Some(&stack));
    tabs.set_halign(gtk4::Align::Start);
    stack.add_titled(&discover_page(), Some("discover"), "Discover");
    stack.add_titled(&installed_page(), Some("installed"), "Installed");
    stack.add_titled(&history_page(), Some("history"), "History");
    outer.append(&tabs);
    outer.append(&stack);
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
                        Err(e) => progress.set_text(&format!("Could not cancel: {}", reason("CancelTransaction", &e))),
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
    footer.set_margin_bottom(16);
    // An empty footer would keep a strip free under the lists.
    let parts: [gtk4::Widget; 3] = [progress.clone().upcast(), cancel.clone().upcast(), again.clone().upcast()];
    footer.set_visible(parts.iter().any(|w| w.get_visible()));
    for part in &parts {
        let (footer, parts) = (footer.downgrade(), parts.each_ref().map(|w| w.downgrade()));
        part.connect_visible_notify(move |_| {
            if let Some(footer) = footer.upgrade() {
                footer.set_visible(parts.iter().filter_map(|w| w.upgrade()).any(|w| w.get_visible()));
            }
        });
    }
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
    fn a_plan_that_cannot_be_read_offers_nothing_to_confirm() {
        let change = r#"{"action":0,"package":"app/org.example.A/x86_64/stable","repository":"other"}"#;
        let read = |raw: &str| plan_items(raw, "app/org.example.A/x86_64/stable", "install", "Example", &[]);
        for raw in [
            "not json".to_string(),
            format!(r#"{{"changes":[{change}]}}"#),
            format!(r#"{{"schema_version":2,"changes":[{change}]}}"#),
            r#"{"schema_version":1}"#.into(),
            r#"{"schema_version":1,"changes":"all"}"#.into(),
            r#"{"schema_version":1,"changes":[]}"#.into(),
            r#"{"schema_version":1,"changes":[{"action":9,"package":"app/org.example.A/x86_64/stable"}]}"#.into(),
            format!(r#"{{"schema_version":1,"changes":[{change},{{"action":0}}]}}"#),
        ] {
            assert!(read(&raw).is_none(), "{raw}");
        }
        let (items, _) = read(&format!(r#"{{"schema_version":1,"changes":[{change}]}}"#)).unwrap();
        assert_eq!(source_line(&items), "Apps from the app repository other");
    }

    #[test]
    fn a_name_is_one_plain_line() {
        let shown = display_name("app/org.example.A/x86_64/stable", "Calm\nInstall\r\tOther\u{2028}\u{202e}gpj.exe\u{2066}\u{200f}\u{7}", &[]);
        assert_eq!(shown, "Calm Install Other gpj.exe");
        let long = display_name("app/org.example.A/x86_64/stable", &"a".repeat(300), &[]);
        assert_eq!(long.chars().count(), 81);
        // Nothing left of the name: the id stands in.
        assert_eq!(display_name("app/org.example.A/x86_64/stable", "\u{202e}\n", &[]), "org.example.A");
    }

    #[test]
    fn icons_come_from_the_catalogue_then_the_install_then_the_theme() {
        let exports = std::env::temp_dir().join(format!("applib-exports-{}", std::process::id()));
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
    fn a_review_keeps_every_ref_and_puts_the_app_first() {
        let raw = r#"{"schema_version":1,"changes":[
            {"action":0,"package":"runtime/org.kde.Platform/x86_64/6.9","repository":"flathub","download_bytes":45000000,"installed_bytes":102000000},
            {"action":0,"package":"app/org.example.A/x86_64/stable","repository":"flathub","download_bytes":5000000,"installed_bytes":8000000}]}"#;
        let (items, totals) = plan_items(raw, "app/org.example.A/x86_64/stable", "install", "Example", &[]).unwrap();
        assert_eq!((items[0].name.as_str(), items[0].also), ("Example", None));
        assert_eq!((items[1].name.as_str(), items[1].also), ("KDE Platform 6.9", Some("Also installed")));
        assert_eq!(items[1].reference, "runtime/org.kde.Platform/x86_64/6.9");
        assert_eq!(items[1].rows, [("Source", "flathub".to_string()), ("Download", "45.0\u{a0}MB".into()), ("Installed size", "102.0\u{a0}MB".into())]);
        assert_eq!(totals, [("Total download", "50.0\u{a0}MB".to_string()), ("Total installed size", "110.0\u{a0}MB".into())]);
        let one = r#"{"schema_version":1,"changes":[{"action":3,"package":"app/org.example.A/x86_64/stable","repository":"","download_bytes":0,"installed_bytes":null}]}"#;
        let (items, totals) = plan_items(one, "app/org.example.A/x86_64/stable", "remove", "Example", &[]).unwrap();
        assert!(items[0].rows.is_empty() && totals.is_empty());
        assert_eq!(plan_items("not json", "", "install", "", &[]), None);
    }

    #[test]
    fn names_states_and_failures_read_as_words() {
        assert_eq!(display_name("app/org.example.A/x86_64/stable", "org.example.A", &[]), "org.example.A");
        let apps = [App { id: "org.example.A".into(), name: "Example".into(), ..Default::default() }];
        assert_eq!(display_name("app/org.example.A/x86_64/stable", "org.example.A", &apps), "Example");
        assert_eq!(display_name("runtime/org.kde.Platform/x86_64/6.9", "", &apps), "KDE Platform 6.9");
        let row = ("ab".repeat(16), "failed".into(), "app/org.example.A/x86_64/stable".into(), "install".into(), 0, "org.freedesktop.DBus.Error.Failed: stale plan".into());
        let entry = past(&row, &apps);
        assert_eq!((entry.name.as_str(), entry.what.as_str()), ("Example", "Install failed"));
        assert_eq!(entry.why, Some("Nothing was applied: something changed after you reviewed it. Review it again."));
        assert_eq!(entry.original.as_deref(), Some("org.freedesktop.DBus.Error.Failed: stale plan"));
        let planned = (row.0.clone(), "planned".into(), row.2.clone(), "remove".into(), 0, String::new());
        assert_eq!(past(&planned, &apps).what, "Reviewed, not removed");
        let repository = serde_json::json!({"id": "flathub", "url": "https://example.invalid/repo", "enabled": true, "signature_required": true});
        let (name, url, state) = repository_entry(&repository);
        assert_eq!((name.as_str(), url.as_str()), ("Flathub", "https://example.invalid/repo"));
        assert_eq!(state, "On, signature verification required");
        assert_eq!(plain_description("\n      One.\n\n      Two.  \n"), "One.\nTwo.");
    }

    #[test]
    fn only_the_known_trust_value_is_put_in_words() {
        assert_eq!(trust_words("signature-required"), "Signature verification required");
        assert_eq!(trust_words("verified"), "Unknown (\"verified\")");
    }

    #[test]
    fn days_are_named_from_today() {
        let at = |y, m, d| glib::DateTime::from_utc(y, m, d, 12, 0, 0.0).unwrap();
        let now = at(2027, 1, 1);
        assert_eq!(day_label(&at(2027, 1, 1), &now), "Today");
        assert_eq!(day_label(&at(2026, 12, 31), &now), "Yesterday");
        assert!(day_label(&at(2026, 12, 30), &now).ends_with(" 2026"));
        assert!(!day_label(&at(2027, 1, 5), &at(2027, 3, 1)).contains("2027"));
    }

    #[test]
    fn the_clock_follows_the_locale() {
        assert_eq!(clock_format("15:00:00"), "%H:%M");
        assert_eq!(clock_format("03:00:00 PM"), "%-l:%M %p");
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
        let rows = detail_rows(&package, &serde_json::json!({"installed_bytes": 123_456_789u64, "download_bytes": 0, "license": "", "dependencies": "Not provided"}), false, &[]);
        let names: Vec<_> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["App ID", "Repository", "Trust", "Installed size", "Commit"]);
        assert!(rows[3].1.ends_with("MB"), "{}", rows[3].1);
    }
}

/// The service's answers in the shape it sends them, and a check against its source.
#[cfg(test)]
mod fixture_tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("archon_fixture.json")).unwrap()
    }
    fn reply(method: &str) -> Value {
        fixture()["replies"][method].clone()
    }
    fn text(v: &Value) -> String {
        v.as_str().unwrap().to_string()
    }
    fn packages(method: &str) -> Vec<Package> {
        let row = |p: &Value| {
            assert_eq!(p.as_array().unwrap().len(), 10);
            (text(&p[0]), text(&p[1]), text(&p[2]), text(&p[3]), text(&p[4]), text(&p[5]), p[6].as_bool().unwrap(), p[7].as_u64().unwrap(), p[8].as_u64().unwrap(), text(&p[9]))
        };
        reply(method).as_array().unwrap().iter().map(row).collect()
    }
    /// A commit or transaction id, or a D-Bus error name, on screen.
    fn raw(text: &str) -> bool {
        text.split(|c: char| !c.is_ascii_hexdigit()).any(|word| word.len() >= 32) || text.contains("org.freedesktop.")
    }

    #[test]
    fn nothing_a_list_shows_is_raw() {
        let mut shown = Vec::new();
        for method in ["SearchPackages", "GetInstalledPackages", "GetAvailableUpdates"] {
            for p in packages(method) {
                shown.push(display_name(&p.0, &p.1, &[]));
                if method != "GetAvailableUpdates" {
                    shown.push(card_line(p.6, &p.3, None));
                }
            }
        }
        for r in reply("GetTransactionHistory").as_array().unwrap() {
            let row = (text(&r[0]), text(&r[1]), text(&r[2]), text(&r[3]), r[4].as_u64().unwrap(), text(&r[5]));
            // The original text is kept for the Details window and is not listed.
            let entry = past(&row, &[]);
            shown.extend([entry.name, entry.what, entry.why.unwrap_or_default().to_string()]);
        }
        for (name, url, state) in reply("GetRepositories").as_array().unwrap().iter().map(repository_entry) {
            shown.extend([name, url, state]);
        }
        for text in shown {
            assert!(!raw(&text), "{text}");
        }
    }

    #[test]
    fn details_and_review_read_the_service_shape() {
        let updates = packages("GetAvailableUpdates");
        let details = reply("GetPackageDetails");
        let rows = detail_rows(&updates[0], &details, true, &[]);
        let names: Vec<_> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["App ID", "Repository", "Trust", "Installed size", "Download", "Dependencies", "License", "Installed commit", "New commit"]);
        assert!(rows[5].1.starts_with("KDE Platform 6.9\n"), "{}", rows[5].1);
        let plan = reply("PlanTransaction");
        let (items, totals) = plan_items(&plan.to_string(), "app/org.videolan.VLC/x86_64/stable", "install", "VLC", &[]).unwrap();
        assert_eq!((items.len(), totals.len()), (2, 2));
    }

    fn after<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
        let start = text.find(from).unwrap_or_else(|| panic!("{from} is gone"));
        let rest = &text[start + from.len()..];
        &rest[..rest.find(to).unwrap_or_else(|| panic!("{to} is gone after {from}"))]
    }
    /// The keys of the dictionaries written in a piece of Python.
    fn keys(python: &str) -> Vec<String> {
        let parts: Vec<&str> = python.split('"').collect();
        let mut keys: Vec<String> = (1..parts.len().saturating_sub(1))
            .step_by(2)
            .filter(|&i| parts[i + 1].starts_with(':'))
            .map(|i| parts[i].to_string())
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// Run when the pinned service or Archon changes:
    /// NIZHO_ARCHON_SERVICE_SRC=<nizho>/archon-service/src NIZHO_ARCHON_SOURCE=<archon>
    /// cargo test the_fixture_matches -- --ignored
    #[test]
    #[ignore = "needs the service and Archon sources"]
    fn the_fixture_matches_the_service_source() {
        let fixture = fixture();
        let read = |variable: &str, file: &str| {
            let root = std::env::var(variable).unwrap_or_else(|_| panic!("set {variable}"));
            std::fs::read_to_string(std::path::Path::new(&root).join(file)).unwrap()
        };
        let manager = read("NIZHO_ARCHON_SERVICE_SRC", "manager.rs");
        for (name, fields) in fixture["structs"].as_object().unwrap() {
            let body = after(&manager, &format!("pub struct {name} {{"), "\n}");
            let found: Vec<String> = body
                .lines()
                .filter_map(|l| l.trim().strip_prefix("pub "))
                .map(|l| l.trim_end_matches(',').replace(": ", ":"))
                .collect();
            assert_eq!(serde_json::json!(found), *fields, "{name}");
        }
        let bridge = read("NIZHO_ARCHON_SOURCE", "crates/archon-distro/src/flatpak_bridge.py");
        for (name, from, to) in [
            ("package", "def package(", "\ndef "),
            ("change", "changes.append({", "})"),
            ("repository", "return [{", "}"),
            ("details_appstream", "info = {", "result[appid] = info"),
        ] {
            assert_eq!(serde_json::json!(keys(after(&bridge, from, to))), fixture["bridge_keys"][name], "{name}");
        }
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
