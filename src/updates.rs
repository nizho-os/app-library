//! What waits to be updated, as `flatpak remote-ls` and `flatpak list` print it, and what an update
//! asks for that the installed app may not do yet. Nothing here asks Flatpak anything.

use crate::catalog::plain_id;
use crate::perms::{self, Reach};

/// Columns for `flatpak remote-ls --user --updates --all`. The last one holds words from the source and may
/// break into further lines; those fail the checks in `waiting`.
pub const WAITING: &str = "--columns=application,ref,origin,version,download-size,options";
/// Columns for `flatpak list --app`. The last one again holds words from the source.
pub const INSTALLED: &str = "--columns=application,name,version,installation,ref,origin,options";

#[derive(Clone, Debug, PartialEq)]
pub struct Upd {
    pub id: String,
    /// What `flatpak update` is given: app/ID/arch/branch.
    pub refname: String,
    pub origin: String,
    pub version: String,
    pub size: String,
    /// The app that takes this one's place; Flatpak moves to it on update.
    pub moves_to: Option<String>,
    /// The source says this app gets no more updates after this one.
    pub ended: bool,
}

/// The app id in app/ID/arch/branch (or runtime/...), if the whole of it is well formed.
pub fn id_of<'a>(refname: &'a str, kind: &str) -> Option<&'a str> {
    let parts: Vec<&str> = refname.split('/').collect();
    let plain = |s: &str| !s.is_empty() && !s.starts_with(['-', '.']) && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    match parts[..] {
        [k, id, arch, branch] if k == kind && plain_id(id) && plain(arch) && plain(branch) => Some(id),
        _ => None,
    }
}

/// From Flatpak's "options": whether the source ended this app, and what it is replaced with.
/// None when a replacement is named that is no app.
pub fn end_of_life(options: &str) -> Option<(bool, Option<String>)> {
    let ended = options.starts_with("eol=") || options.contains(",eol=") || options.contains("eol-rebase=");
    match options.rsplit_once("eol-rebase=") {
        None => Some((ended, None)),
        Some((_, to)) => id_of(to, "app").map(|_| (true, Some(to.to_string()))),
    }
}

/// The apps and the shared parts that wait. `known` = the app is installed; a row that is not well formed,
/// not known or there twice is left out.
pub fn waiting(out: &str, known: impl Fn(&str) -> bool) -> (Vec<Upd>, Vec<String>) {
    let (mut apps, mut parts) = (Vec::<Upd>::new(), Vec::new());
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 5 {
            continue;
        }
        let (refname, options) = (f[1], f.get(5).copied().unwrap_or(""));
        if id_of(refname, "runtime") == Some(f[0]) {
            // One that gets no more updates is not worth a download; the daily updater leaves it out too.
            if options.is_empty() {
                parts.push(refname.to_string());
            }
        } else if id_of(refname, "app") == Some(f[0]) && plain_id(f[2]) && known(f[0]) && !apps.iter().any(|u| u.id == f[0]) {
            let Some((ended, moves_to)) = end_of_life(options) else { continue };
            apps.push(Upd {
                id: f[0].into(),
                refname: refname.into(),
                origin: f[2].into(),
                version: f[3].into(),
                // The size said is that of the app that goes away.
                size: if moves_to.is_some() { String::new() } else { f[4].trim().into() },
                moves_to,
                ended,
            });
        }
    }
    (apps, parts)
}

/// The words `nizho install` has for what an app's page does not list.
const SMALL: &[(&str, &str, &str, bool)] = &[
    ("shared", "ipc", "Share memory with other programs on this computer", false),
    ("sockets", "fallback-x11", "Use X11, an older display system, when Wayland is missing", false),
    ("sockets", "wayland", "Show windows on your screen", false),
    ("sockets", "inherit-wayland-socket", "Pass its screen connection to programs it starts", false),
    ("sockets", "session-bus", "Talk to every program and service on the desktop bus, with no filter", true),
    ("sockets", "system-bus", "Talk to every service on the system bus, with no filter", true),
    ("devices", "dri", "Use the graphics card", false),
    ("devices", "shm", "Use the memory folder all programs share (/dev/shm)", false),
    ("features", "multiarch", "Run programs built for another kind of processor", false),
    ("features", "per-app-dev-shm", "Share one memory folder between its own running copies", false),
    ("filesystems", "host-root", "Read and change the whole system and every file on it", true),
];

/// Groups that give an app nothing outside its own files.
const NOTHING: &[&str] = &["Application", "Runtime", "Environment", "Extension ", "ExtensionOf", "Extra Data", "Build", "X-"];
/// Whoever may talk to this one can start programs outside the sandbox.
const HOST_COMMANDS: &str = "org.freedesktop.Flatpak";

fn unknown(what: &str) -> Reach {
    Reach { text: format!("Something Nizho has no plain words for: {what}"), wide: true, icon: "warning" }
}

fn path_and_mode(entry: &str) -> (&str, u8) {
    match entry.rsplit_once(':') {
        Some((path, "ro")) => (path, 0),
        Some((path, "rw")) => (path, 1),
        Some((path, "create")) => (path, 2),
        _ => (entry, 1),
    }
}

/// More of the folders in `perms::FILES`, for what an app's page does not list.
const FOLDERS: &[(&str, &str)] = &[
    ("xdg-public-share", "your Public folder"),
    ("xdg-templates", "your Templates folder"),
    ("xdg-data", "the folder where your apps keep their data (~/.local/share)"),
    ("xdg-cache", "your cache folder (~/.cache)"),
];

fn folder(entry: &str) -> Option<Reach> {
    let (path, mode) = path_and_mode(entry);
    let verb = ["Read", "Read and change", "Read, change and create"][usize::from(mode)];
    let named = |name: &str| perms::FILES.iter().chain(FOLDERS).find(|(k, _)| *k == name).map(|(_, what)| *what);
    let (base, inside) = path.split_once('/').unwrap_or((path, ""));
    let (text, wide) = match (base, inside) {
        ("xdg-run", inside) if !inside.is_empty() => {
            (format!("{verb} {inside} in your session folder (/run/user), where running programs keep the sockets they talk through"), true)
        }
        (_, "") => (format!("{verb} {}", FOLDERS.iter().find(|(k, _)| *k == path)?.1), path == "xdg-data"),
        (base, inside) if !base.starts_with("host") => (format!("{verb} {inside} inside {}", named(base)?), false),
        _ => return None,
    };
    Some(Reach { text, wide, icon: "folder" })
}

/// One entry in the words of the app's page, else in those of `nizho install`, else by its Flatpak name.
fn words(key: &str, entry: &str) -> Reach {
    if let Some((_, _, text, wide)) = SMALL.iter().find(|(k, name, ..)| *k == key && *name == entry) {
        return Reach { text: text.to_string(), wide: *wide, icon: if *wide { "warning" } else { "plugs-connected" } };
    }
    let page = perms::parse(&format!("[Context]\n{key}={entry};\n"));
    // The page always has a line about files; it only says something here when files were asked about.
    let said = page.into_iter().find(|r| !r.text.starts_with("Your files:"));
    said.or_else(|| folder(entry).filter(|_| key == "filesystems")).unwrap_or_else(|| unknown(&format!("{key}={entry}")))
}

/// What `new` (Flatpak metadata) lets the app do that `old` does not, broad access first; empty when nothing.
pub fn asks_for(old: &str, new: &str) -> Vec<Reach> {
    let (old, new) = (perms::sections(old), perms::sections(new));
    let value = |secs: &[(String, Vec<(String, String)>)], group: &str, key: &str| -> Option<String> {
        // Like Flatpak: of a key that is there twice, the last counts.
        secs.iter().filter(|(g, _)| g == group).flat_map(|(_, kv)| kv).filter(|(k, _)| k == key).last().map(|(_, v)| v.clone())
    };
    let mut asks: Vec<Reach> = Vec::new();
    for (group, keys) in &new {
        if NOTHING.iter().any(|n| group == n || (n.ends_with([' ', '-']) && group.starts_with(n))) {
            continue;
        }
        let bus = match group.as_str() {
            "Session Bus Policy" => Some("desktop"),
            "System Bus Policy" => Some("system"),
            _ => None,
        };
        let (mut talk, mut own, mut see) = (Vec::new(), Vec::new(), Vec::new());
        for (key, now) in keys {
            let before = value(&old, group, key).unwrap_or_default();
            if *now == before {
                continue;
            }
            if let Some(bus) = bus {
                let rank = |v: &str| ["none", "", "see", "talk", "own"].iter().position(|x| *x == v);
                if rank(now).zip(rank(&before)).is_some_and(|(now, before)| now <= before.max(1)) {
                    continue;
                }
                let host = key == HOST_COMMANDS || key.strip_prefix(HOST_COMMANDS).is_some_and(|rest| rest.starts_with('.'));
                match now.as_str() {
                    "talk" | "own" if host => asks.push(Reach {
                        text: format!("Start programs outside its sandbox, by talking to Flatpak itself ({key})"),
                        wide: true,
                        icon: "warning",
                    }),
                    "talk" => talk.push(key.as_str()),
                    "own" => own.push(key.as_str()),
                    "see" => see.push(key.as_str()),
                    _ => asks.push(unknown(&format!("{key}={now} on the {bus} bus"))),
                }
                continue;
            }
            if group == "USB Devices" && key == "enumerable-devices" {
                let names: Vec<&str> = now.split(';').filter(|e| !e.is_empty() && !before.split(';').any(|b| b == *e)).collect();
                if !names.is_empty() {
                    asks.push(Reach { text: format!("List these USB devices and ask to use them: {}", names.join(", ")), wide: false, icon: "usb" });
                }
                continue;
            }
            if group != "Context" {
                asks.push(unknown(&format!("{key}={now} in [{group}]")));
                continue;
            }
            if key == "unset-environment" {
                continue;
            }
            let list = |v: &str| -> Vec<String> { v.split(';').filter(|e| !e.is_empty()).map(String::from).collect() };
            let (now, before) = (list(now), list(&before));
            for entry in now.iter().filter(|e| !e.starts_with('!')) {
                let held = |e: &String| {
                    if key != "filesystems" {
                        return e == entry;
                    }
                    let ((path, mode), (had, had_mode)) = (path_and_mode(entry), path_and_mode(e));
                    path == had && mode <= had_mode
                };
                if before.iter().any(held) {
                    continue;
                }
                if key == "persistent" {
                    continue; // a folder of its own, apart from yours
                }
                asks.push(words(key, entry));
            }
            // An exception that is gone gives the app what it was kept from.
            asks.extend(before.iter().filter(|e| e.starts_with('!') && !now.contains(e)).map(|e| unknown(&format!("{key}={e} is no longer there"))));
        }
        if let Some(bus) = bus {
            for (start, names) in [("Talk to", talk), ("Take the name of", own), ("See", see)] {
                if !names.is_empty() {
                    asks.push(Reach {
                        text: format!("{start} {} other service{} on the {bus} bus: {}", names.len(), if names.len() == 1 { "" } else { "s" }, names.join(", ")),
                        wide: names.iter().any(|n| n.ends_with('*')),
                        icon: "plugs-connected",
                    });
                }
            }
        }
    }
    let mut seen = Vec::new();
    asks.retain(|r| !seen.contains(&r.text) && { seen.push(r.text.clone()); true });
    asks.sort_by_key(|r| !r.wide);
    asks
}

#[cfg(test)]
mod tests {
    use super::*;

    const REF: &str = "app/org.lab.A/x86_64/stable";

    #[test]
    fn rows_are_read_and_odd_ones_left_out() {
        // As Flatpak 1.18.1 printed it, then what words from a source could add to it.
        let out = "org.lab.A\tapp/org.lab.A/x86_64/stable\tflathub\t2\t174\u{a0}bytes\t\n\
                   org.lab.Dead\tapp/org.lab.Dead/x86_64/stable\tflathub\t\t1 kB\teol=No longer kept up\n\
                   org.lab.Old\tapp/org.lab.Old/x86_64/stable\tflathub\t\t1 kB\teol=Gone, sorry,eol-rebase=app/org.lab.new_app/x86_64/stable\n\
                   org.lab.Platform\truntime/org.lab.Platform/x86_64/1\tflathub\t\t1 kB\t\n\
                   org.lab.Platform\truntime/org.lab.Platform/x86_64/0\tflathub\t\t1 kB\teol=old\n\
                   org.lab.A\tapp/org.lab.A/x86_64/stable\tflathub\t9\t1 kB\t\n\
                   org.lab.B\tapp/org.lab.A/x86_64/stable\tflathub\t9\t1 kB\t\n\
                   --system\tapp/--system/x86_64/stable\tflathub\t9\t1 kB\t\n\
                   org.not.Here\tapp/org.not.Here/x86_64/stable\tflathub\t9\t1 kB\t\n\
                   org.lab.B\tapp/org.lab.B/x86_64/stable\tflathub\t9\t1 kB\teol-rebase=--system\n\
                   words\n\n";
        let (apps, parts) = waiting(out, |id| id != "org.not.Here");
        let ids: Vec<&str> = apps.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(ids, ["org.lab.A", "org.lab.Dead", "org.lab.Old"]);
        assert_eq!((apps[0].version.as_str(), apps[0].refname.as_str(), apps[0].ended), ("2", REF, false));
        assert_eq!((apps[1].ended, &apps[1].moves_to), (true, &None));
        assert_eq!(apps[2].moves_to.as_deref(), Some("app/org.lab.new_app/x86_64/stable"));
        assert_eq!(apps[2].size, "", "the size said is that of the app that goes away");
        assert_eq!(parts, ["runtime/org.lab.Platform/x86_64/1"]);
    }

    #[test]
    fn the_end_of_life_of_an_installed_app_is_read() {
        assert_eq!(end_of_life("user,current"), Some((false, None)));
        assert_eq!(end_of_life("user,current,eol=No longer kept up"), Some((true, None)));
        let to = "app/org.mozilla.thunderbird_esr/x86_64/stable";
        assert_eq!(end_of_life(&format!("user,current,eol=a,b,eol-rebase={to}")), Some((true, Some(to.into()))));
        assert_eq!(end_of_life("eol-rebase=../x"), None);
    }

    fn texts(old: &str, new: &str) -> Vec<String> {
        asks_for(old, new).into_iter().map(|r| r.text).collect()
    }

    #[test]
    fn only_what_is_new_is_listed_broad_access_first() {
        let old = "[Application]\nname=org.lab.A\n[Context]\nshared=network;ipc;\nsockets=x11;wayland;\nfilesystems=xdg-download;home:ro;\n[Session Bus Policy]\norg.a=talk\norg.c=own\n";
        assert!(asks_for(old, old).is_empty());
        let new = "[Application]\nname=org.lab.B\nruntime=other\n[Context]\nshared=ipc;network;\nsockets=wayland;pulseaudio;\ndevices=all;\nfilesystems=xdg-download:ro;home;\n[Session Bus Policy]\norg.a=talk\norg.b=talk\norg.c=talk\n";
        assert_eq!(
            texts(old, new),
            [
                "Use every device, including cameras and USB devices",
                "Read and change your whole home folder",
                "Play sound and use the microphone",
                "Talk to 1 other service on the desktop bus: org.b",
            ]
        );
        assert!(asks_for(old, new)[0].wide && !asks_for(old, new)[2].wide);
    }

    #[test]
    fn less_than_before_is_not_asked_about() {
        let old = "[Context]\nshared=network;\nfilesystems=home;xdg-music;\npersistent=.a;\n[System Bus Policy]\norg.a=own\norg.b=talk\n[Environment]\nX=1\n";
        let new = "[Context]\nfilesystems=home:ro;!xdg-music;\npersistent=.a;.b;\n[System Bus Policy]\norg.a=see\norg.b=none\n[Environment]\nX=2\n";
        assert_eq!(texts(old, new), Vec::<String>::new());
    }

    #[test]
    fn nothing_new_is_passed_over_in_silence() {
        let new = "[Context]\nshared=ipc;\nsockets=session-bus;future;\ndevices=all;if:all:never;\nfilesystems=xdg-run/gnupg:ro;xdg-config/app:create;xdg-data;host-root;odd;\nnovel=yes;\n\
                   [Session Bus Policy]\norg.freedesktop.Flatpak=talk\norg.x.*=own\norg.y=weird\n[USB Devices]\nenumerable-devices=all;\n[Policy new]\na=b\n";
        let said = texts("", new);
        for want in [
            "Share memory with other programs on this computer",
            "Talk to every program and service on the desktop bus, with no filter",
            "Something Nizho has no plain words for: sockets=future",
            "Use every device, including cameras and USB devices",
            "Something Nizho has no plain words for: devices=if:all:never",
            "Read gnupg in your session folder (/run/user), where running programs keep the sockets they talk through",
            "Read, change and create app inside your settings folder (~/.config)",
            "Read and change the folder where your apps keep their data (~/.local/share)",
            "Read and change the whole system and every file on it",
            "Something Nizho has no plain words for: filesystems=odd",
            "Something Nizho has no plain words for: novel=yes",
            "Start programs outside its sandbox, by talking to Flatpak itself (org.freedesktop.Flatpak)",
            "Take the name of 1 other service on the desktop bus: org.x.*",
            "Something Nizho has no plain words for: org.y=weird on the desktop bus",
            "List these USB devices and ask to use them: all",
            "Something Nizho has no plain words for: a=b in [Policy new]",
        ] {
            assert!(said.iter().any(|s| s == want), "{want}\n{said:#?}");
        }
        assert_eq!(said.len(), 16, "{said:#?}");
        // An exception that goes away widens what the app reaches.
        assert_eq!(texts("[Context]\nfilesystems=host;!~/.ssh;\n", "[Context]\nfilesystems=host;\n").len(), 1);
    }

    #[test]
    fn thunderbirds_move_asks_for_nothing_new() {
        // The permissions Flathub gave for both on 30 December 2026.
        let same = "devices=all;\nfeatures=devel;\nfilesystems=xdg-download;xdg-run/gnupg:ro;/run/.heim_org.h5l.kcm-socket;~/.gnupg;xdg-run/speech-dispatcher:ro;\npersistent=.thunderbird;\n\n[Session Bus Policy]\norg.mozilla.thunderbird.*=own\norg.gtk.vfs.*=talk\norg.a11y.Bus=talk\n";
        let old = format!("[Application]\nname=org.mozilla.Thunderbird\n\n[Context]\nshared=network;ipc;\nsockets=x11;wayland;pulseaudio;fallback-x11;pcsc;cups;\n{same}org.mozilla.thunderbird_beta.*=own\n");
        let new = format!("[Application]\nname=org.mozilla.thunderbird_esr\n\n[Context]\nshared=ipc;network;\nsockets=cups;fallback-x11;pcsc;pulseaudio;wayland;\n{same}");
        assert_eq!(texts(&old, &new), Vec::<String>::new());
    }
}
