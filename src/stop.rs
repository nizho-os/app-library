//! A command that can be stopped while it runs, and what is said after an install was cancelled.
//! `nizho install` and everything it starts form one process group, so a stop reaches the download
//! itself and not only the command in front of it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4::{gio, glib, prelude::*};

/// How long a command may take to stop by itself, and how long after that it may take to be gone.
const GRACE: (Duration, Duration) =
    if cfg!(test) { (Duration::from_secs(2), Duration::from_secs(1)) } else { (Duration::from_secs(15), Duration::from_secs(3)) };

/// The way to stop one command. Asking before it has started, or twice, is fine.
pub struct Stop {
    asked: Cell<bool>,
    group: Cell<Option<i32>>,
    /// Set when waiting for the command makes no more sense.
    given_up: gio::Cancellable,
    grace: (Duration, Duration),
}

impl Stop {
    pub fn new() -> Rc<Self> {
        Self::within(GRACE)
    }

    fn within(grace: (Duration, Duration)) -> Rc<Self> {
        Rc::new(Stop { asked: Cell::new(false), group: Cell::new(None), given_up: gio::Cancellable::new(), grace })
    }

    pub fn asked(&self) -> bool {
        self.asked.get()
    }

    /// Asks the command to stop, and ends it when it has not after the grace.
    pub fn ask(self: &Rc<Self>) {
        if self.asked.replace(true) {
            return;
        }
        self.signal(libc::SIGTERM);
        let stop = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(stop.grace.0).await;
            stop.signal(libc::SIGKILL);
            glib::timeout_future(stop.grace.1).await;
            stop.given_up.cancel();
        });
    }

    fn signal(&self, signal: i32) {
        if let Some(group) = self.group.get() {
            // SAFETY: a plain system call. `group` is the one made for this command below, and is
            // forgotten once the command and its output have ended.
            unsafe { libc::kill(-group, signal) };
        }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum End {
    Done,
    Failed,
    /// It did not go away when it was ended, so what it still does is not known.
    Running,
}

/// Runs a command and hands each "NIZHO-PROGRESS" line from it to `on_progress` as it
/// arrives. Returns how it ended and its other output (errors included), so the
/// last line can say what failed.
pub async fn run(args: &[&str], stop: &Rc<Stop>, on_progress: impl Fn(&str)) -> (End, String) {
    if stop.asked() {
        return (End::Failed, String::new());
    }
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE);
    launcher.setenv("LC_ALL", "C", true);
    // SAFETY: runs in the child between fork and exec, where setpgid is allowed.
    launcher.set_child_setup(|| unsafe {
        libc::setpgid(0, 0);
    });
    let argv: Vec<&std::ffi::OsStr> = args.iter().map(|s| std::ffi::OsStr::new(*s)).collect();
    let p = match launcher.spawn(&argv) {
        Ok(p) => p,
        Err(e) => return (End::Failed, e.to_string()),
    };
    stop.group.set(p.identifier().and_then(|id| id.parse().ok()).filter(|id| *id > 1));
    let rest = RefCell::new(String::new());
    let take = |line: &[u8]| {
        let line = String::from_utf8_lossy(line);
        match line.strip_prefix("NIZHO-PROGRESS ") {
            Some(fields) => on_progress(fields),
            None => {
                let mut rest = rest.borrow_mut();
                rest.push_str(&line);
                rest.push('\n');
            }
        }
    };
    let whole = async {
        if let Some(out) = p.stdout_pipe() {
            // Bytes, not text: the command may also write what is no UTF-8.
            let mut text = Vec::new();
            while let Ok(piece) = out.read_bytes_future(8192, glib::Priority::DEFAULT).await {
                if piece.is_empty() {
                    break;
                }
                text.extend_from_slice(&piece);
                while let Some(at) = text.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = text.drain(..=at).collect();
                    take(&line[..at]);
                }
            }
            if !text.is_empty() {
                take(&text);
            }
        }
        p.wait_future().await.is_ok() && p.is_successful()
    };
    let end = match gio::CancellableFuture::new(whole, stop.given_up.clone()).await {
        Ok(true) => End::Done,
        Ok(false) => End::Failed,
        Err(_) => End::Running,
    };
    stop.group.set(None);
    (end, rest.into_inner())
}

/// How an install ended, for the line under the app's name.
pub struct Ended<'a> {
    pub name: &'a str,
    pub end: End,
    pub cancelled: bool,
    /// Whether Flatpak lists the app now; None when it did not say.
    pub listed: Option<bool>,
    /// A part that other apps can use too had been installed before the cancel.
    pub shared: bool,
    /// What the command said last.
    pub why: &'a str,
}

impl Ended<'_> {
    /// The line, and whether it is about something that went wrong. None when there is nothing to say.
    pub fn words(&self) -> Option<(String, bool)> {
        let Ended { name, why, .. } = self;
        let said = |text: String, wrong: bool| Some((text, wrong));
        match (self.end, self.cancelled, self.listed) {
            (End::Running, ..) => said(format!("The install did not stop. {name} may still be installed."), true),
            (_, true, None) => said(format!("Cancelled. Flatpak didn't say whether {name} is installed."), true),
            (_, true, Some(false)) => {
                let kept = if self.shared { " Shared parts that were already installed stay on this computer." } else { "" };
                said(format!("Cancelled. {name} is not installed.{kept}"), false)
            }
            (End::Done, true, Some(true)) => said(format!("{name} was installed before it could be cancelled."), false),
            (End::Failed, true, Some(true)) => said(format!("Cancelled, but {name} is still installed."), true),
            (End::Done, false, Some(true)) => None,
            (End::Done, false, Some(false)) => said(format!("{name} is not among the installed apps. Press Install to try again."), true),
            (End::Done, false, None) => said(format!("Flatpak didn't say whether {name} is installed."), true),
            (End::Failed, false, Some(true)) => said(format!("{name} is installed, but the install ended with an error: {why}"), true),
            (End::Failed, false, _) => said(format!("Not installed: {why}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    /// Runs `script` as the command, asks it to stop after `cancel`, and gives the end, the output
    /// and how long after the cancel it took.
    fn stopped(script: &str, cancel: Option<Duration>, twice: bool) -> (End, String, Duration, Vec<String>) {
        thread_local!(static N: Cell<u32> = const { Cell::new(0) });
        let n = N.with(|n| n.replace(n.get() + 1));
        let dir = std::env::temp_dir().join(format!("applib-stop-{}-{:?}-{n}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nizho");
        std::fs::write(&file, format!("#!/bin/bash\ncd '{}'\n{script}\n", dir.display())).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let context = glib::MainContext::new();
        let (end, said, took, seen) = context
            .with_thread_default(|| {
                context.block_on(async {
                    let stop = Stop::within((Duration::from_millis(900), Duration::from_millis(900)));
                    let asked = Rc::new(Cell::new(Instant::now()));
                    if let Some(after) = cancel {
                        let (stop, asked) = (stop.clone(), asked.clone());
                        glib::spawn_future_local(async move {
                            glib::timeout_future(after).await;
                            asked.set(Instant::now());
                            stop.ask();
                            if twice {
                                stop.ask();
                            }
                        });
                    }
                    let seen = RefCell::new(Vec::new());
                    let (end, said) = run(&[file.to_str().unwrap()], &stop, |l| seen.borrow_mut().push(l.to_string())).await;
                    (end, said, asked.get().elapsed(), seen.into_inner())
                })
            })
            .unwrap();
        // What the command started and left behind would still write here.
        std::thread::sleep(Duration::from_millis(400));
        let alive = dir.join("alive");
        let _ = std::fs::remove_file(&alive);
        std::thread::sleep(Duration::from_millis(400));
        assert!(!alive.exists(), "something it started goes on: {script}");
        std::fs::remove_dir_all(&dir).unwrap();
        (end, said, took, seen)
    }

    const FLATPAK: &str = "(while :; do touch alive; sleep 0.05; done) & wait";
    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_stop_reaches_what_the_command_started() {
        for after in [0, 5, 60, 400] {
            let (end, _, took, _) = stopped(FLATPAK, Some(MS(after)), false);
            assert_eq!(end, End::Failed);
            assert!(took < MS(700), "{after}: {took:?}");
        }
    }

    #[test]
    fn a_command_that_ignores_the_stop_is_ended() {
        let (end, _, took, _) = stopped(&format!("trap '' TERM; {FLATPAK}"), Some(MS(200)), true);
        assert_eq!(end, End::Failed);
        assert!(took >= MS(850) && took < MS(1700), "{took:?}");
    }

    #[test]
    fn a_child_that_ignores_the_stop_is_ended_after_its_command() {
        let (end, _, took, _) = stopped("(trap '' TERM; while :; do touch alive; sleep 0.05; done) & sleep 9", Some(MS(200)), false);
        assert_eq!(end, End::Failed);
        assert!(took >= MS(850) && took < MS(1700), "{took:?}");
    }

    #[test]
    fn a_command_may_clean_up_and_may_have_finished() {
        let (end, said, ..) = stopped("trap 'sleep 0.3; echo cleaned; exit 143' TERM; sleep 9 & wait", Some(MS(200)), true);
        assert_eq!((end, said.as_str()), (End::Failed, "cleaned\n"));
        let (end, ..) = stopped("trap 'exit 0' TERM; sleep 9 & wait", Some(MS(200)), false);
        assert_eq!(end, End::Done, "it says that it was done when the stop came");
    }

    #[test]
    fn what_the_command_says_is_read_to_its_end() {
        let (end, said, _, seen) = stopped("echo 'NIZHO-PROGRESS 1 2 1 1 a'; printf '\\xff\\n'; echo; echo 'error: no space left' >&2; exit 1", None, false);
        assert_eq!((end, said.as_str(), seen), (End::Failed, "\u{fffd}\n\nerror: no space left\n", vec!["1 2 1 1 a".to_string()]));
        assert_eq!(stopped("echo fine", None, false).0, End::Done);
    }

    #[test]
    fn a_missing_command_and_an_early_stop_end_at_once() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let (end, said) = run(&["/nowhere/nizho"], &Stop::new(), |_| {}).await;
                    assert_eq!(end, End::Failed);
                    assert!(said.contains("/nowhere/nizho"), "{said}");
                    let stop = Stop::new();
                    stop.ask();
                    assert_eq!(run(&["sleep", "30"], &stop, |_| {}).await, (End::Failed, String::new()));
                })
            })
            .unwrap();
    }

    #[test]
    fn every_end_is_told_as_it_is() {
        let words = |end, cancelled, listed, shared| Ended { name: "Krita", end, cancelled, listed, shared, why: "no space left" }.words();
        let text = |end, cancelled, listed| words(end, cancelled, listed, false).map(|w| w.0);
        assert_eq!(words(End::Failed, true, Some(false), false), Some(("Cancelled. Krita is not installed.".into(), false)));
        assert!(words(End::Failed, true, Some(false), true).unwrap().0.ends_with("Shared parts that were already installed stay on this computer."));
        assert_eq!(text(End::Done, false, Some(true)), None);
        assert_eq!(text(End::Failed, false, Some(false)).as_deref(), Some("Not installed: no space left"));
        // Whatever Flatpak lists is never called "not installed".
        for end in [End::Done, End::Failed, End::Running] {
            for cancelled in [true, false] {
                for listed in [Some(true), None] {
                    let said = text(end, cancelled, listed).unwrap_or_default();
                    assert!(!said.contains("Krita is not installed") && (listed.is_none() || !said.contains("Not installed")), "{said}");
                }
            }
        }
    }
}
