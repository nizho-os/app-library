//! The picture cards' screenshots. They are fetched from Flathub while App Library is open,
//! kept in the app's cache and drawn from there. Flathub signs its list, not these files, so
//! every one is treated as a stranger's: one address prefix, no redirects, 3 MB, 10 seconds,
//! PNG, JPEG or WebP by content, 4000 px a side.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, gdk_pixbuf, gio, glib};

const PREFIX: &str = "https://dl.flathub.org/media/";
const MOST_BYTES: usize = 3 * 1024 * 1024;
const MOST_SIDE: u32 = 4000;
/// Smaller than this is no screenshot, and would be a smear once stretched over a card.
const LEAST: (u32, u32) = (200, 100);

pub fn allowed(url: &str) -> bool {
    url.len() < 2048 && url.starts_with(PREFIX) && !url.contains("..") && url.bytes().all(|b| b.is_ascii_graphic())
}

/// Width and height as the file's own header states them; nothing for any other format.
fn dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| Some(u32::from(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?)));
    let le = |i: usize, n: usize| Some(b.get(i..i + n)?.iter().rev().fold(0u32, |v, x| v << 8 | u32::from(*x)));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.get(12..16) == Some(b"IHDR") {
        return Some((u32::from_be_bytes(b.get(16..20)?.try_into().ok()?), u32::from_be_bytes(b.get(20..24)?.try_into().ok()?)));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return match b.get(12..16)? {
            b"VP8 " => Some((le(26, 2)? & 0x3fff, le(28, 2)? & 0x3fff)),
            b"VP8L" => {
                let v = le(21, 4)?;
                Some(((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1))
            }
            b"VP8X" => Some((le(24, 3)? + 1, le(27, 3)? + 1)),
            _ => None,
        };
    }
    if b.starts_with(b"\xff\xd8\xff") {
        let mut i = 2;
        while *b.get(i)? == 0xff {
            let marker = *b.get(i + 1)?;
            match marker {
                0xff => i += 1,
                // Markers without a length.
                0x01 | 0xd0..=0xd8 => i += 2,
                // A start of frame; C4, C8 and CC are not.
                0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&marker) => return Some((be16(i + 7)?, be16(i + 5)?)),
                0xd9 | 0xda => return None,
                _ => i += 2 + be16(i + 2)?.max(2) as usize,
            }
        }
    }
    None
}

fn acceptable(bytes: &[u8]) -> bool {
    bytes.len() <= MOST_BYTES
        && dimensions(bytes).is_some_and(|(w, h)| (LEAST.0..=MOST_SIDE).contains(&w) && (LEAST.1..=MOST_SIDE).contains(&h))
}

/// A decoded picture and the part of it that is drawn on (screenshots often carry an empty
/// margin around the window, and icons around the drawing).
#[derive(Clone)]
pub struct Art {
    pub texture: gdk::Texture,
    /// x, y, width, height in the texture's own pixels.
    pub ink: (f32, f32, f32, f32),
}

/// The smallest rectangle holding every pixel that is more than faintly there. `px` is
/// four bytes a pixel with alpha last.
fn ink_box(px: &[u8], w: usize, h: usize, stride: usize) -> (usize, usize, usize, usize) {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[y * stride + x * 4 + 3] > 24 {
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (0, 0, w, h);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

pub fn art(texture: gdk::Texture) -> Art {
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    let stride = w * 4;
    let mut px = vec![0u8; stride * h];
    texture.download(&mut px, stride);
    let (x, y, w, h) = ink_box(&px, w, h, stride);
    Art { texture, ink: (x as f32, y as f32, w as f32, h as f32) }
}

/// Checks the header first, so that a small file cannot ask the decoder for a huge picture.
fn decode(bytes: Vec<u8>) -> Option<Art> {
    if !acceptable(&bytes) {
        return None;
    }
    let loader = gdk_pixbuf::PixbufLoader::new();
    let written = loader.write(&bytes);
    // Closed whatever happened, as a loader must be.
    let closed = loader.close();
    written.ok()?;
    closed.ok()?;
    loader.pixbuf().map(|p| art(gdk::Texture::for_pixbuf(&p)))
}

fn read_capped(from: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(MOST_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= MOST_BYTES).then_some(bytes)
}

/// The one request this module makes. `curl` is a parameter so that tests can stand in for it.
/// `-q` first keeps a user's .curlrc out; without `-L` no redirect is followed; nothing is
/// stored or sent but the address, with no cookie and no name of ours.
fn download(curl: &Path, url: &str) -> Option<Vec<u8>> {
    if !allowed(url) {
        return None;
    }
    let mut child = Command::new(curl)
        .args(["-q", "--silent", "--proto", "=https", "--max-time", "10", "--max-filesize"])
        .arg(MOST_BYTES.to_string())
        .args(["--user-agent", "", "--globoff", "--write-out", "%{stderr}%{http_code}", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let body = child.stdout.take().and_then(read_capped);
    if body.is_none() {
        let _ = child.kill();
    }
    let mut code = String::new();
    if let Some(e) = child.stderr.take() {
        let _ = e.take(64).read_to_string(&mut code);
    }
    let ok = child.wait().is_ok_and(|s| s.success()) && code.trim() == "200";
    body.filter(|_| ok)
}

fn file_name(url: &str) -> String {
    glib::compute_checksum_for_string(glib::ChecksumType::Sha256, url).map(|s| s.to_string()).unwrap_or_default()
}

/// Writes beside the final name first, so that a half-written file is never read. A full disk
/// or a cache that cannot be written leaves nothing behind and is not an error.
fn store(dir: &Path, url: &str, bytes: &[u8]) {
    let name = file_name(url);
    let part = dir.join(format!("{name}.part{}", std::process::id()));
    let done = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::File::create(&part)?.write_all(bytes))
        .and_then(|()| std::fs::rename(&part, dir.join(&name)));
    if done.is_err() {
        let _ = std::fs::remove_file(part);
    }
}

fn cached(dir: &Path, url: &str) -> Option<Art> {
    let path = dir.join(file_name(url));
    let art = std::fs::File::open(&path).ok().and_then(read_capped).and_then(decode);
    if art.is_none() {
        // A damaged file is fetched again.
        let _ = std::fs::remove_file(path);
    }
    art
}

/// The picture, from the cache or else, where `fetch` allows it, from Flathub.
fn obtain(dir: &Path, curl: &Path, url: &str, fetch: bool) -> Option<Art> {
    if !allowed(url) {
        return None;
    }
    if let Some(art) = cached(dir, url) {
        return Some(art);
    }
    if !fetch {
        return None;
    }
    let bytes = download(curl, url)?;
    let art = decode(bytes.clone())?;
    store(dir, url, &bytes);
    Some(art)
}

/// Removes every cached picture that the page no longer shows.
fn prune(dir: &Path, keep: &[&str]) {
    let names: Vec<String> = keep.iter().map(|u| file_name(u)).collect();
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // A download still being written keeps its part file.
        let writing = name.ends_with(&format!(".part{}", std::process::id()));
        if !names.contains(&name) && !writing {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn dir() -> PathBuf {
    glib::user_cache_dir().join("nizho-capsule").join("pictures")
}

/// Not without a connection asked for, and not on a connection that counts its bytes.
fn may_fetch() -> bool {
    std::env::var_os("NIZHO_APPLIB_OFFLINE").is_none() && !gio::NetworkMonitor::default().is_network_metered()
}

type Waiter = Box<dyn Fn(Option<&Art>)>;

enum State {
    Pending(Vec<Waiter>),
    /// Kept for the rest of this run: a failed picture is tried again at the next opening.
    Done(Option<Art>),
}

/// One per window: asks for each address once, however often the page is rebuilt.
#[derive(Clone)]
pub struct Loader {
    map: Rc<RefCell<HashMap<String, State>>>,
    curl: PathBuf,
    dir: PathBuf,
}

impl Default for Loader {
    fn default() -> Loader {
        Loader { map: Rc::default(), curl: PathBuf::from("curl"), dir: dir() }
    }
}

impl Loader {
    /// What came of an address in this run: a picture, none, or `None` where it was not asked for
    /// or is still on its way.
    pub fn known(&self, url: &str) -> Option<Option<Art>> {
        match self.map.borrow().get(url)? {
            State::Pending(_) => None,
            State::Done(art) => Some(art.clone()),
        }
    }

    /// Calls `then` with the picture, at once if it is known. A `then` whose widgets are gone
    /// must do nothing; the download still ends by itself and is stored.
    pub fn get(&self, url: &str, then: impl Fn(Option<&Art>) + 'static) {
        self.get_when(url, may_fetch(), then);
    }

    fn get_when(&self, url: &str, fetch: bool, then: impl Fn(Option<&Art>) + 'static) {
        match self.map.borrow_mut().get_mut(url) {
            Some(State::Pending(waiting)) => return waiting.push(Box::new(then)),
            Some(State::Done(art)) => return then(art.as_ref()),
            None => {}
        }
        self.map.borrow_mut().insert(url.to_string(), State::Pending(vec![Box::new(then)]));
        let (map, url, dir, curl) = (self.map.clone(), url.to_string(), self.dir.clone(), self.curl.clone());
        glib::spawn_future_local(async move {
            let asked = url.clone();
            let art = gio::spawn_blocking(move || obtain(&dir, &curl, &asked, fetch)).await.ok().flatten();
            let before = map.borrow_mut().insert(url, State::Done(art.clone()));
            if let Some(State::Pending(waiting)) = before {
                for then in waiting {
                    then(art.as_ref());
                }
            }
        });
    }

    pub fn prune(&self, keep: &[&str]) {
        prune(&self.dir, keep);
    }
}

#[cfg(test)]
mod tests;
