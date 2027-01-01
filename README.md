# App Library

Nizho's app store. It lists the apps on Flathub, shows what each one can reach before you
install it, and installs it for your account only, so no password is needed and the system
image doesn't change.

- **Real data only.** Names, publishers, summaries, icons, versions, licences and release
  dates come from the Flathub catalogue Flatpak already keeps on disk
  (`~/.local/share/flatpak/appstream/flathub/<arch>/active/appstream.xml`, or the system
  copy in `/var/lib/flatpak`). Permissions and sizes come from `flatpak remote-info`;
  for an app that isn't installed, both sizes come from `nizho size`, which counts the shared parts too.
- **What it can reach** uses the same words as `nizho install`, so the window and the
  terminal never disagree. Apps that reach well beyond themselves (all your files, every
  device, X11, your keys) are listed first, as broad access.
- **Picked by Nizho** is the short list in `/usr/share/nizho/apps.json`, the same one
  `nizho search` reads. It is a selection, not an audit: nobody at Nizho has reviewed these
  apps' code.
- **Explore** shows one lead app, up to four of the picks with a picture, a row of
  logos and what verified publishers updated lately. Which pick goes where is the `place` field in
  `apps.json`; a list without it gets the places in `data/apps.json.example`.
- **Installed & updates** lists your apps, checks Flathub for updates and updates one or all. If
  an update lets an app do more than it can now, a question names the app and its new
  permissions first. An app that Flathub has replaced is shown with the app it moves to; one that
  Flathub has ended says that it gets no more updates.
- **Cancel** stops an install, whatever part it is at. If the app itself was already in place by
  then, it is removed again. Shared parts (runtimes) that were already installed stay. An install
  goes on when you leave its page. If you close the window, it only goes out of sight, and App
  Library ends when the install or removal is done.
- **Remove** is there for every app in your account, also one that Flathub no longer lists. An app
  installed for every account says that System apps removes it.
- **System apps** (Cargo feature `archon`, on by default) is the page for apps installed for
  every account, run by Nizho's Archon package service over D-Bus (`org.nizho.Archon1`).

## Side bar and keys

The side bar has the sizes, letters and colours of the one in Nizho Settings: the kinds of apps
above, and Installed & updates (with the number of updates), System apps and About below. Its
last line says when updates were last checked.

| Key | Does |
|---|---|
| Tab, Shift+Tab | Side bar, search, then the page from top to bottom, and back |
| Up, Down, Home, End | Move in the side bar without opening anything |
| Enter, Space | Open the row, app or button that has the ring |
| Ctrl+F | Search |
| Escape | Empty the search, or go one page back |

## What it asks the network for

When you open App Library, it asks Flathub for its list of apps, for updates and for the
screenshots on the first page (up to four). Flathub, and Fastly, the company that delivers its
files, see your internet address and what was asked for.

- **The list:** `flatpak` fetches it when it was last checked more than a day ago. A list that is
  already on the computer is shown first.
- **Updates:** `flatpak remote-ls --updates` when App Library opens, and
  `flatpak remote-info --show-metadata` for each waiting update when you press Update.
- **The screenshots:** asked for when the first page is on screen and they are not
  already stored, about 1 MB for four. They are kept in `~/.cache/nizho-capsule/pictures/`; others there are
  removed. Not fetched on a connection marked as metered, or with `NIZHO_APPLIB_OFFLINE=1`.
  Flathub signs its list, not these files, so each is taken only from
  `https://dl.flathub.org/media/`, without following redirects, up to 3 MB, 10 seconds and
  4000 px a side, and only if it is a PNG, JPEG or WebP by content. No cookie is sent and
  the user agent is empty. A picture that does not arrive leaves the app's icon in its place.
- **App pages and installing:** `flatpak remote-info`, `nizho size` and `nizho install` for that
  app.
- **Links** (a publisher's homepage, the picture credit) open in your browser, only when you
  press them.

A question to Flatpak that has no answer after a minute is stopped, and the page says so.
Downloads have no limit.

## Build

Needs Rust 1.79 or newer, GTK 4.14 or newer and libadwaita 1.5 or newer.

```
cargo build --release                         # with the System apps page
cargo build --release --no-default-features   # without Archon
cargo test
```

## Install

| File | Goes to |
|---|---|
| `target/release/nizho-capsule` | `/usr/bin/nizho-capsule` |
| `icons/` | `/usr/share/nizho-capsule/icons/` |
| `data/org.nizho.capsule.desktop` | `/usr/share/applications/` |
| `data/nizho-capsule.svg` | `/usr/share/icons/hicolor/scalable/apps/` |

The binary and app id keep an earlier name (`nizho-capsule`, `org.nizho.capsule`), so docks
and menus that pinned it keep working. At run time it needs `flatpak`, `curl`, the `nizho`
command from [nizho-os/nizho](https://github.com/nizho-os/nizho) (`apps/nizho-install`) and
the picks list. `data/apps.json.example` is a copy of that list, and
`data/flathub-answers.json` is what Flathub said about its apps when it was made. Nizho's
`scripts/check-flathub-ids.py --record` asks again.

## Tested so far

- The same code, under ArkaOS's names, ran in an ArkaOS virtual machine on 21 November 2026
  with the real `arka` command and Flathub: installing, removing and updating LocalSend
  worked, and a failed update showed its error and left the app as it was.
- This Nizho build compiles with and without `archon`, its unit tests pass, and its pages
  render in a headless preview.
- Earlier versions installed apps in a Nizho virtual machine (see Nizho's README). In November
  2026 the System apps page listed apps there through the real Archon service, and passed a test
  on the build computer against that service with a small signed test store (see
  `docs/ARCHON-INTEGRATION.md` in Nizho). No app has been installed or removed through that page
  in a virtual machine or on hardware, and its three tabs have only run with a stand-in for the
  service.
- The first page with pictures, the side bar and the keys (December 2026) have run on the build
  computer only, in a headless X server and a headless Wayland session, with made-up installed
  apps and a stand-in for the Archon service. An earlier version fetched the four screenshots
  from Flathub once; this one has only used stored pictures. They have not run on a Nizho image,
  and nobody has tried them with a screen reader.
- Updating with new permissions, an app that was replaced and one that was ended (30 December
  2026) ran on the build computer only, off screen, with the real Flatpak 1.18.1 and a small
  store of our own. Nothing from Flathub was updated that way.
- Cancelling an install and removing every kind of installed app (1 January 2027) ran on the build
  computer only, off screen, with stand-in scripts for `nizho` and `flatpak`. No real download has
  been cancelled with it yet.

## Previews and tests

| Variable | Does |
|---|---|
| `NIZHO_LOOK=light\|dark` | Force a look |
| `NIZHO_APPLIB_PAGE=app:ID\|section:N\|installed\|system\|search:WORDS` | Open that page |
| `NIZHO_APPLIB_OFFLINE=1` | Don't refresh the catalogue or fetch pictures |
| `NIZHO_APPLIB_ICONS=DIR` | Read the interface icons from DIR |
| `NIZHO_APPS_CATALOG=FILE` | Read the picks from FILE |
| `NIZHO_SHOT=FILE.png` | Save a picture of the window, then quit |
| `NIZHO_APPLIB_ACT=install,remove`, `install,cancel` or `update-all` | Press those buttons, for tests |
| `NIZHO_APPLIB_ANSWER=update\|others\|cancel` | Answer the question about new permissions, for tests |
| `NIZHO_APPLIB_SHOTS=DIR` | Save a picture of each test step |

## Licence

GPL-3.0-or-later, see `LICENSE`. The interface icons are from
[Phosphor Icons](https://phosphoricons.com) (MIT, see `icons/PHOSPHOR-LICENSE.txt`). App
names, icons and descriptions shown in App Library come from Flathub and belong to each app's
authors. The side bar's symbols are Phosphor's regular weight, `icons/applib-side-*.svg`.

The first page brings its own pictures:

- `icons/lead/org.gimp.GIMP.jpg`: a GIMP window with "ZeMarmot" by Aryeom (illustration
  CC BY-SA 4.0), cropped. See `icons/lead/SOURCE.txt`.
- `icons/apps/`: the logos of ten apps, shown before Flathub's list has arrived, each under
  its project's licence. `icons/apps/sources.json` names where each came from, its licence and
  who holds any trademark; the texts are in `icons/apps/licences/`.

The screenshots on the picture cards are not part of this repository. Flathub states no
licence for them; they are fetched to your computer and shown beside their app's name.

`src/packages.rs`, `src/archon.rs` and `src/packages_tests.rs` come from the
Archon integration in nizho-os/nizho.
