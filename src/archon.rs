//! Live read-only image status. GIO performs the D-Bus call asynchronously.
use gtk4::{gio, glib, prelude::*};

type Status = (String, String, String, String, String, bool, bool, bool, bool);

fn status_text(status: &Status) -> String {
    let (image, version, staged_image, staged_version, state, restart, rollback, queued, read_only) = status;
    let yes = |v: &bool| if *v { "Yes" } else { "No" };
    let mut lines = Vec::new();
    if !version.is_empty() {
        lines.push(format!("Installed system: {version}"));
    }
    if !image.is_empty() {
        lines.push(format!("Image: {image}"));
    }
    let waiting = match state.as_str() {
        "staged" => Some("ready to apply"),
        "downloaded" => Some("downloaded, not yet applied"),
        _ => None,
    };
    match waiting {
        Some(how) => {
            lines.push(format!("Waiting update: {}", [staged_version.as_str(), how].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")));
            if !staged_image.is_empty() {
                lines.push(format!("Waiting image: {staged_image}"));
            }
        }
        None => lines.push("Waiting update: none".into()),
    }
    lines.push(format!("Restart needed: {}", yes(restart)));
    lines.push(format!("Previous system to go back to: {}", yes(rollback)));
    if *queued {
        lines.push("Going back is set for the next restart".into());
    }
    lines.push(format!("System files are read-only: {}", yes(read_only)));
    lines.join("\n")
}

/// Nizho has its own updates app. Where that is missing, the facts are shown here.
pub fn row() -> gtk4::Box {
    if let Some(updates) = glib::find_program_in_path("nizho-update") {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
        let label = gtk4::Label::new(Some("Nizho has its own updates"));
        label.set_wrap(true);
        label.set_xalign(0.0);
        let open = gtk4::Button::with_label("Open System Updates");
        open.set_valign(gtk4::Align::Center);
        open.connect_clicked(move |_| {
            if let Err(error) = gio::Subprocess::newv(&[updates.as_os_str()], gio::SubprocessFlags::NONE) {
                eprintln!("nizho-capsule: System Updates did not start: {error}");
            }
        });
        row.append(&label);
        row.append(&open);
        return row;
    }
    let page = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    let label = gtk4::Label::new(Some("Loading OS image status…"));
    label.set_wrap(true);
    label.set_selectable(true);
    label.set_xalign(0.0);
    let refresh = gtk4::Button::with_label("Refresh system status");
    refresh.set_valign(gtk4::Align::Center);
    page.append(&label);
    page.append(&refresh);
    let update = move || {
        let label = label.clone();
        glib::MainContext::default().spawn_local(async move {
            let result = async {
                let bus = gio::bus_get_future(if cfg!(debug_assertions) && std::env::var_os("NIZHO_ARCHON_TEST_SESSION").is_some() { gio::BusType::Session } else { gio::BusType::System }).await?;
                bus.call_future(Some("org.nizho.Archon1"), "/org/nizho/Archon1",
                    "org.nizho.Archon1.Manager", "GetSystemStatus", None, None,
                    gio::DBusCallFlags::NONE, 5000).await
            }.await;
            match result {
                Ok(value) => match value.get::<(Status,)>() {
                    Some((status,)) => label.set_text(&status_text(&status)),
                    None => label.set_text("Archon returned an unsupported status format."),
                },
                Err(error) => label.set_text(crate::packages::problem("GetSystemStatus", &error)),
            }
        });
    };
    update();
    refresh.connect_clicked(move |_| update());
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_system_status_is_words_and_leaves_out_what_is_missing() {
        let status: Status = (String::new(), "1.0".into(), String::new(), String::new(), "none".into(), false, true, false, true);
        assert_eq!(status_text(&status), "Installed system: 1.0\nWaiting update: none\nRestart needed: No\nPrevious system to go back to: Yes\nSystem files are read-only: Yes");
    }
}
