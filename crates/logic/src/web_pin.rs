//! A web page pinned to the dock (`WebPins`): its name, its shortcut file and where its icon may be.

/// The host of an address without `www.`: the name of the pin.
pub fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    // no user or port in the name
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("WWW."))
        .unwrap_or(host);
    (!host.is_empty()).then(|| host.to_string())
}

/// The name of its file: the host without characters a file name cannot have.
pub fn file_name(host: &str) -> String {
    host.chars()
        .filter(|c| {
            !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()
        })
        .collect()
}

/// The text of the `.url` shortcut.
pub fn shortcut(url: &str) -> String {
    format!("[InternetShortcut]\r\nURL={url}\r\n")
}

/// The pictures to try, in order: the icons the page names (not SVG), then `/favicon.ico`.
pub fn icon_addresses(page: &str, html: &str) -> Vec<String> {
    let mut out = vec![];
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<link") {
        let start = from + start;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        from = end;
        let tag = &html[start..end];
        let tag_lower = &lower[start..end];
        let Some(rel) = attribute(tag, tag_lower, "rel") else {
            continue;
        };
        if !rel.to_ascii_lowercase().contains("icon") {
            continue;
        }
        let Some(href) = attribute(tag, tag_lower, "href") else {
            continue;
        };
        let href = href.replace("&amp;", "&");
        if href.to_ascii_lowercase().ends_with(".svg") {
            continue;
        }
        if let Some(u) = join(page, &href) {
            out.push(u);
        }
    }
    if let Some(u) = join(page, "/favicon.ico") {
        out.push(u);
    }
    out
}

/// The value of `name="…"` or `name='…'` in a tag.
fn attribute<'a>(tag: &'a str, lower: &str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(name)?;
        from = at + name.len();
        // a whole word followed by =
        let before = lower[..at].chars().last();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-') {
            continue;
        }
        let rest = lower[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let open = lower.len() - rest.len() + 1;
        let close = open + lower[open..].find(quote)?;
        return Some(&tag[open..close]);
    }
}

/// A link of a page as a whole address.
fn join(page: &str, href: &str) -> Option<String> {
    let (scheme, rest) = page.split_once("://")?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = format!("{scheme}://{}", &rest[..host_end]);
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    if let Some(r) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{r}"));
    }
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    if href.contains(':') {
        // data: and others
        return None;
    }
    // next to the page: its folder
    let path = &rest[host_end..];
    let path = path.split(['?', '#']).next().unwrap_or("");
    let folder = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!("{origin}{folder}{href}"))
}

/// The end of the file of a picture that came: PNG or ICO; none for an error page.
pub fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 64 {
        return None;
    }
    if bytes[0] == 0x89 && bytes[1] == 0x50 {
        Some("png")
    } else if bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 {
        Some("ico")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(host("https://www.seznam.cz/").as_deref(), Some("seznam.cz"));
        assert_eq!(host("http://user@x.cz:8080/a").as_deref(), Some("x.cz"));
        assert_eq!(host("nothing"), None);
        assert_eq!(file_name("a:b?c"), "abc");
    }

    #[test]
    fn icons() {
        let html = r#"<html><link rel="stylesheet" href="a.css"><LINK REL='shortcut icon' HREF='/i.png?a=1&amp;b=2'>
            <link href="x.svg" rel="icon"><link rel="apple-touch-icon" href="//cdn.cz/t.png"><link rel=icon href="rel.ico">"#;
        assert_eq!(
            icon_addresses("https://x.cz/dir/page.html?q", html),
            [
                "https://x.cz/i.png?a=1&b=2",
                "https://cdn.cz/t.png",
                "https://x.cz/favicon.ico"
            ]
        );
        assert_eq!(
            join("https://x.cz", "a.png").as_deref(),
            Some("https://x.cz/a.png")
        );
        assert_eq!(
            join("https://x.cz/d/p", "a.png").as_deref(),
            Some("https://x.cz/d/a.png")
        );
    }

    #[test]
    fn pictures() {
        let mut png = vec![0u8; 64];
        png[..2].copy_from_slice(&[0x89, 0x50]);
        assert_eq!(picture_kind(&png), Some("png"));
        let mut ico = vec![0u8; 64];
        ico[2] = 1;
        assert_eq!(picture_kind(&ico), Some("ico"));
        assert_eq!(picture_kind(b"<html>"), None);
    }
}
