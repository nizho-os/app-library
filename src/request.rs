//! What a launch asks App Library to open: `--app ID` or `--page <page>`. The page grammar is the
//! one NIZHO_APPLIB_PAGE has always taken: app:<id> | section:<n> | installed | system | search:<words>.

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Request {
    App(String),
    Section(usize),
    Installed,
    System,
    Search(String),
}

pub const USAGE: &str = "usage: nizho-capsule [--app ID] [--page app:ID|section:N|installed|system|search:WORDS]";

/// One page spec, as written after `--page` or in NIZHO_APPLIB_PAGE.
pub fn parse_page(p: &str) -> Option<Request> {
    if let Some(id) = p.strip_prefix("app:") {
        (!id.is_empty()).then(|| Request::App(id.to_string()))
    } else if let Some(n) = p.strip_prefix("section:") {
        n.parse().ok().map(Request::Section)
    } else if let Some(q) = p.strip_prefix("search:") {
        (!q.trim().is_empty()).then(|| Request::Search(q.to_string()))
    } else if p == "installed" {
        Some(Request::Installed)
    } else if p == "system" {
        Some(Request::System)
    } else {
        None
    }
}

/// Parse the arguments after the program name. No arguments is `Ok(None)`; the last of
/// `--app`/`--page` wins. Anything unknown or without a usable value is an error message.
pub fn parse_args(args: &[String]) -> Result<Option<Request>, String> {
    let mut req = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        match name {
            "--app" | "--page" => {
                let Some(v) = inline.or_else(|| it.next().cloned()) else {
                    return Err(format!("{name} needs a value"));
                };
                req = Some(if name == "--app" {
                    if v.is_empty() {
                        return Err("--app needs an app id".into());
                    }
                    Request::App(v)
                } else {
                    parse_page(&v).ok_or_else(|| format!("unknown page \"{v}\""))?
                });
            }
            _ => return Err(format!("unknown option \"{a}\"")),
        }
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_args_is_no_request() {
        assert_eq!(parse_args(&[]), Ok(None));
    }

    #[test]
    fn app_id() {
        assert_eq!(parse_args(&args(&["--app", "com.usebottles.bottles"])), Ok(Some(Request::App("com.usebottles.bottles".into()))));
        assert_eq!(parse_args(&args(&["--app=org.videolan.VLC"])), Ok(Some(Request::App("org.videolan.VLC".into()))));
    }

    #[test]
    fn page_variants() {
        assert_eq!(parse_args(&args(&["--page", "app:x.y"])), Ok(Some(Request::App("x.y".into()))));
        assert_eq!(parse_args(&args(&["--page=section:3"])), Ok(Some(Request::Section(3))));
        assert_eq!(parse_args(&args(&["--page", "installed"])), Ok(Some(Request::Installed)));
        assert_eq!(parse_args(&args(&["--page", "system"])), Ok(Some(Request::System)));
        assert_eq!(parse_args(&args(&["--page", "search:video editor"])), Ok(Some(Request::Search("video editor".into()))));
    }

    #[test]
    fn last_one_wins() {
        assert_eq!(parse_args(&args(&["--page", "installed", "--app", "a.b"])), Ok(Some(Request::App("a.b".into()))));
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(parse_args(&args(&["--app"])).is_err());
        assert!(parse_args(&args(&["--app="])).is_err());
        assert!(parse_args(&args(&["--page"])).is_err());
        assert!(parse_args(&args(&["--page", "bogus"])).is_err());
        assert!(parse_args(&args(&["--page", "section:x"])).is_err());
        assert!(parse_args(&args(&["--page", "app:"])).is_err());
        assert!(parse_args(&args(&["--frobnicate"])).is_err());
        assert!(parse_args(&args(&["stray"])).is_err());
    }
}
