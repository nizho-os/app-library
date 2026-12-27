use super::*;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const URL: &str = "https://dl.flathub.org/media/org/kde/krita/1/screenshots/image-1_752x408@1.png";

/// A new empty directory, removed when the test ends. One test at a time holds one: a stand-in
/// that is being written while another test starts a program cannot be run ("text file busy").
struct Tmp(PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Tmp {
    fn new(name: &str) -> Tmp {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("applib-pictures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d, alone)
    }
    /// A stand-in for curl: a shell script that notes it was called.
    fn curl(&self, body: &str) -> PathBuf {
        let p = self.0.join("curl");
        std::fs::write(&p, format!("#!/bin/sh\necho x >>'{}/calls'\n{body}\n", self.0.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    fn calls(&self) -> usize {
        std::fs::read_to_string(self.0.join("calls")).map_or(0, |s| s.lines().count())
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
    /// A stand-in that answers 200 with these bytes.
    fn serving(&self, bytes: &[u8]) -> PathBuf {
        let p = self.file("body", bytes);
        self.curl(&format!("cat '{}'\nprintf 200 >&2", p.display()))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(w: i32, h: i32) -> Vec<u8> {
    let b = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, w, h).unwrap();
    b.fill(0xffff_ffff);
    b.save_to_bufferv("png", &[]).unwrap()
}

#[test]
fn only_flathubs_media_addresses() {
    assert!(allowed(URL));
    for no in [
        "http://dl.flathub.org/media/a.png",
        "https://dl.flathub.org.example.org/media/a.png",
        "https://dl.flathub.org/repo/a",
        "https://dl.flathub.org/media/../repo/a",
        "https://dl.flathub.org/media/a b.png",
        "file:///etc/passwd",
        "-o/tmp/x",
    ] {
        assert!(!allowed(no), "{no}");
    }
}

#[test]
fn headers_give_the_size_and_text_gives_none() {
    assert_eq!(dimensions(&png(752, 408)), Some((752, 408)));
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc2, 0, 11, 8, 1, 0x98, 2, 0xf0, 3, 0, 0, 0];
    assert_eq!(dimensions(&jpeg), Some((752, 408)));
    let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
    webp.extend_from_slice(&[0xef, 2, 0, 0x97, 1, 0]);
    assert_eq!(dimensions(&webp), Some((752, 408)));
    for no in [&b"<html>not found</html>"[..], b"GIF89a\x01\0\x01\0", b"<svg/>", b"", b"\xff\xd8\xff"] {
        assert_eq!(dimensions(no), None);
    }
}

#[test]
fn a_picture_is_fetched_once_then_read_from_the_cache() {
    let t = Tmp::new("once");
    let curl = t.serving(&png(752, 408));
    let cache = t.0.join("cache");
    assert!(obtain(&cache, &curl, URL, true).is_some());
    assert!(obtain(&cache, &curl, URL, true).is_some());
    assert_eq!(t.calls(), 1);
    assert!(cache.join(file_name(URL)).is_file());
}

#[test]
fn no_internet_gives_no_picture_and_stores_nothing() {
    let t = Tmp::new("offline");
    // curl's exit code when the name cannot be resolved.
    let curl = t.curl("printf 000 >&2\nexit 6");
    let cache = t.0.join("cache");
    assert!(obtain(&cache, &curl, URL, true).is_none());
    assert!(!cache.exists());
    // Asked not to fetch (offline, metered): curl is not run at all.
    assert!(obtain(&cache, &curl, URL, false).is_none());
    assert_eq!(t.calls(), 1);
}

#[test]
fn a_redirect_or_an_error_page_is_not_a_picture() {
    let t = Tmp::new("status");
    let body = t.file("body", &png(752, 408));
    for code in [301, 404] {
        let curl = t.curl(&format!("cat '{}'\nprintf {code} >&2", body.display()));
        assert!(obtain(&t.0.join("cache"), &curl, URL, true).is_none(), "{code}");
    }
}

#[test]
fn broken_tiny_and_oversized_pictures_are_refused() {
    let t = Tmp::new("broken");
    let mut cut = png(752, 408);
    cut.truncate(40);
    let mut wide = png(752, 408);
    wide[16..20].copy_from_slice(&20_000u32.to_be_bytes());
    for bytes in [&b"just text"[..], &cut, &png(1, 1), &wide] {
        let curl = t.serving(bytes);
        let cache = t.0.join("cache");
        assert!(obtain(&cache, &curl, URL, true).is_none());
        assert!(!cache.join(file_name(URL)).exists());
    }
}

#[test]
fn a_huge_picture_is_cut_off() {
    let t = Tmp::new("huge");
    // 20 MB behind a good header, from a stand-in that ignores --max-filesize.
    let head = t.file("head", &png(752, 408));
    let curl = t.curl(&format!("cat '{}'\nhead -c 20000000 /dev/zero\nprintf 200 >&2", head.display()));
    assert!(download(&curl, URL).is_none());
    assert!(obtain(&t.0.join("cache"), &curl, URL, true).is_none());
}

#[test]
fn a_slow_answer_ends_with_no_picture() {
    let t = Tmp::new("slow");
    // What curl does at --max-time: exit 28. Here after one second.
    let curl = t.curl("sleep 1\nprintf 000 >&2\nexit 28");
    assert!(obtain(&t.0.join("cache"), &curl, URL, true).is_none());
}

/// The real curl against a socket on this computer that never answers: it gives up by itself.
/// The address is not an allowed one, so this goes to curl with the module's own limit.
#[test]
fn the_real_curl_is_given_a_ten_second_limit() {
    let t = Tmp::new("limit");
    let curl = t.curl("printf '%s\\n' \"$@\" >\"$(dirname \"$0\")/args\"\nexit 28");
    let started = Instant::now();
    assert!(download(&curl, URL).is_none());
    assert!(started.elapsed() < Duration::from_secs(5));
    let args = std::fs::read_to_string(t.0.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(&args[..2], ["-q", "--silent"]);
    assert!(args.windows(2).any(|w| w == ["--max-time", "10"]));
    assert!(args.windows(2).any(|w| w == ["--proto", "=https"]));
    assert!(!args.contains(&"-L") && !args.contains(&"--location") && !args.contains(&"--insecure"));
    assert_eq!(args[args.len() - 2..], ["--", URL]);
}

#[test]
fn a_cache_that_cannot_be_written_still_shows_the_picture() {
    let t = Tmp::new("full");
    let curl = t.serving(&png(752, 408));
    // A file where the directory should be: every write fails, as on a full disk.
    let cache = t.file("cache", b"");
    assert!(obtain(&cache, &curl, URL, true).is_some());
    assert_eq!(std::fs::read(&cache).unwrap(), b"");
}

#[test]
fn only_the_pictures_on_the_page_are_kept() {
    let t = Tmp::new("prune");
    let cache = t.0.join("cache");
    let other = "https://dl.flathub.org/media/old.png";
    store(&cache, URL, b"a");
    store(&cache, other, b"b");
    std::fs::write(cache.join("left.part1"), b"c").unwrap();
    prune(&cache, &[URL]);
    let left: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, [file_name(URL).as_str()]);
}

#[test]
fn a_damaged_cache_file_is_fetched_again() {
    let t = Tmp::new("damaged");
    let curl = t.serving(&png(752, 408));
    let cache = t.0.join("cache");
    store(&cache, URL, b"not a picture");
    assert!(obtain(&cache, &curl, URL, true).is_some());
    assert_eq!(t.calls(), 1);
}

#[test]
fn empty_margins_are_left_out() {
    let mut px = vec![0u8; 10 * 8 * 4];
    for y in 2..5 {
        for x in 3..9 {
            px[(y * 10 + x) * 4 + 3] = 255;
        }
    }
    assert_eq!(ink_box(&px, 10, 8, 40), (3, 2, 6, 3));
    assert_eq!(ink_box(&[0; 16], 2, 2, 8), (0, 0, 2, 2));
}

#[test]
fn closing_the_page_during_a_download_is_harmless() {
    let t = Tmp::new("closed");
    let body = t.file("body", &png(752, 408));
    let curl = t.curl(&format!("sleep 0.3\ncat '{}'\nprintf 200 >&2", body.display()));
    let cache = t.0.join("cache");
    let loader = Loader { map: Rc::default(), curl, dir: cache.clone() };
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            // What a page does: hold its widget weakly, and ask twice when rebuilt.
            let widget = Rc::new(());
            let heard = Rc::new(std::cell::Cell::new((0, 0)));
            for _ in 0..2 {
                let (weak, heard) = (Rc::downgrade(&widget), heard.clone());
                loader.get_when(URL, true, move |art| {
                    let (n, shown) = heard.get();
                    heard.set((n + 1, shown + usize::from(art.is_some() && weak.upgrade().is_some())));
                });
            }
            drop(widget);
            let end = Instant::now() + Duration::from_secs(10);
            while heard.get().0 < 2 && Instant::now() < end {
                context.iteration(true);
            }
            assert_eq!(heard.get(), (2, 0));
        })
        .unwrap();
    assert_eq!(t.calls(), 1);
    assert!(cache.join(file_name(URL)).is_file());
}
