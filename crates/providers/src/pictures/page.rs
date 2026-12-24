//! Finds the pictures of a web page that are worth showing, and its icon.

use html2text::{Element, Handle, RcDom};
use reqwest::Url;

const MAX_PICTURES: usize = 12;
const MAX_ADDRESS_CHARS: usize = 400;
const MAX_ALT_CHARS: usize = 80;
/// Icons, buttons and pixels that count visits are smaller than this.
const MIN_SIDE: u32 = 64;
/// What cannot be decoded here, or is only ever an icon.
const OTHER_KINDS: [&str; 8] = [
    ".svg", ".ico", ".avif", ".heic", ".bmp", ".tif", ".tiff", ".jxl",
];
/// Shown at 18 points, on a screen with two or more pixels for each.
const SHARP_ICON: u32 = 48;
const EMPTY_NAMES: [&str; 6] = ["pixel", "spacer", "blank", "1x1", "transparent", "clear"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PagePicture {
    pub address: Url,
    alt: Option<String>,
}

impl PagePicture {
    /// The words the page gives it, or else its file name, on one line.
    pub fn about(&self) -> String {
        let name = || {
            file_name(&self.address)
                .chars()
                .take(MAX_ALT_CHARS)
                .collect()
        };
        match self.alt.clone().unwrap_or_else(name) {
            about if about.is_empty() => "picture".into(),
            about => about,
        }
    }
}

type Attributes = Vec<(String, String)>;

fn value<'a>(attributes: &'a Attributes, name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

fn file_name(address: &Url) -> &str {
    address.path().rsplit('/').next().unwrap_or_default()
}

/// On one line, without anything that could pass for a line of its own.
fn one_line(text: &str) -> String {
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").chars().take(MAX_ALT_CHARS).collect()
}

/// An address that may be listed: https, as a browser would ask for it too.
fn listable(address: &str, base: &Url) -> Option<Url> {
    let mut address = base.join(address).ok()?;
    if address.scheme() == "http" {
        address.set_scheme("https").ok()?;
    }
    address.set_fragment(None);
    let fits = address.scheme() == "https" && address.as_str().len() <= MAX_ADDRESS_CHARS;
    fits.then_some(address)
}

fn usable(address: &str, base: &Url) -> Option<Url> {
    let address = listable(address, base)?;
    let path = address.path().to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    let fits = !OTHER_KINDS.iter().any(|kind| path.ends_with(kind)) && !EMPTY_NAMES.contains(&stem);
    fits.then_some(address)
}

/// The addresses in a `srcset`, largest first. They may contain commas.
fn by_size(srcset: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (address, after) = rest.split_at(end);
        // A comma right behind the address means that no size follows.
        let (size, after) = if address.ends_with(',') {
            ("", after)
        } else {
            after.split_once(',').unwrap_or((after, ""))
        };
        rest = after;
        let size = size.trim();
        let number = size.trim_end_matches(['w', 'x']).parse().unwrap_or(1.0_f32);
        if !(size.ends_with('w') && number < MIN_SIDE as f32) {
            found.push((number, address.trim_end_matches(',')));
        }
    }
    found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    found.into_iter().map(|(_, address)| address).collect()
}

fn is_tiny(attributes: &Attributes) -> bool {
    ["width", "height"].iter().any(|side| {
        value(attributes, side)
            .and_then(|size| size.trim_end_matches("px").trim().parse::<f32>().ok())
            .is_some_and(|size| size < MIN_SIDE as f32)
    })
}

fn picture_in(tag: &str, attributes: &Attributes, base: &Url) -> Option<PagePicture> {
    if tag == "meta" {
        let named = value(attributes, "property").or_else(|| value(attributes, "name"))?;
        if named != "og:image" {
            return None;
        }
        let address = usable(value(attributes, "content")?, base)?;
        return Some(PagePicture { address, alt: None });
    }
    if tag != "img" || is_tiny(attributes) {
        return None;
    }
    let sets = ["srcset", "data-srcset"].map(|name| value(attributes, name).unwrap_or_default());
    let single = ["data-src", "src"].map(|name| value(attributes, name));
    let address = sets
        .iter()
        .flat_map(|set| by_size(set))
        .chain(single.into_iter().flatten())
        .find_map(|address| usable(address, base))?;
    let alt = value(attributes, "alt").map(one_line);
    Some(PagePicture {
        address,
        alt: alt.filter(|alt| !alt.is_empty()),
    })
}

/// An icon that the page names, and how wide it says it is.
fn icon_in(attributes: &Attributes, base: &Url) -> Option<(u32, Url)> {
    let rel = value(attributes, "rel")?.to_lowercase();
    let is_for_phones = rel
        .split_whitespace()
        .any(|word| word == "apple-touch-icon");
    if !is_for_phones && !rel.split_whitespace().any(|word| word == "icon") {
        return None;
    }
    let address = listable(value(attributes, "href")?, base)?;
    let path = address.path().to_lowercase();
    let is_drawn = value(attributes, "type").is_some_and(|kind| kind.contains("svg"));
    if is_drawn || [".svg", ".avif"].iter().any(|kind| path.ends_with(kind)) {
        return None;
    }
    let said = value(attributes, "sizes")
        .and_then(|sizes| sizes.to_lowercase().split_once('x')?.0.parse().ok());
    Some((
        said.unwrap_or(if is_for_phones { 180 } else { 16 }),
        address,
    ))
}

/// The smallest that is sharp enough, or else the largest.
fn better_icon(one: (u32, Url), other: (u32, Url)) -> (u32, Url) {
    let is_other = if one.0 >= SHARP_ICON {
        (SHARP_ICON..one.0).contains(&other.0)
    } else {
        other.0 > one.0
    };
    if is_other { other } else { one }
}

/// What a page has to show besides its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sights {
    /// In the order of the page, each once.
    pub pictures: Vec<PagePicture>,
    pub icon: Option<Icon>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Icon {
    /// Where the page was in the end, which may not be where it was asked for.
    pub site: String,
    pub address: Url,
}

/// The way every site is named here and on screen.
fn site_of(address: &Url) -> Option<String> {
    let host = address.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_owned())
}

pub(crate) fn sights_of(document: &RcDom, page: &Url) -> Sights {
    let mut base = page.clone();
    let mut has_base = false;
    let mut found: Vec<PagePicture> = Vec::new();
    let mut icon: Option<(u32, Url)> = None;
    // Not recursive, because a page can nest as deep as it likes.
    let mut waiting: Vec<Handle> = vec![document.document.clone()];
    while let Some(node) = waiting.pop() {
        waiting.extend(node.children.borrow().iter().rev().cloned());
        let Element { name, attrs, .. } = &node.data else {
            continue;
        };
        let tag: &str = &name.local;
        if !matches!(tag, "img" | "meta" | "base" | "link") {
            continue;
        }
        let attributes: Attributes = attrs
            .borrow()
            .iter()
            .map(|attribute| {
                (
                    attribute.name.local.to_string(),
                    attribute.value.to_string(),
                )
            })
            .collect();
        if tag == "base" && !has_base {
            // A long one would be copied for each picture.
            let given = value(&attributes, "href")
                .filter(|href| href.len() <= MAX_ADDRESS_CHARS)
                .and_then(|href| page.join(href).ok());
            has_base = given.is_some();
            base = given.unwrap_or(base);
        }
        if tag == "link" {
            icon = match (icon, icon_in(&attributes, &base)) {
                (Some(known), Some(new)) => Some(better_icon(known, new)),
                (known, new) => known.or(new),
            };
            continue;
        }
        let Some(picture) = picture_in(tag, &attributes, &base) else {
            continue;
        };
        let has_room = found.len() < MAX_PICTURES;
        match found
            .iter_mut()
            .find(|known| known.address == picture.address)
        {
            Some(known) => known.alt = known.alt.take().or(picture.alt),
            None if has_room => found.push(picture),
            None => {}
        }
    }
    let icon = icon
        .map(|(_, address)| address)
        // Where browsers look when a page names none.
        .or_else(|| listable("/favicon.ico", page));
    Sights {
        pictures: found,
        icon: site_of(page)
            .zip(icon)
            .map(|(site, address)| Icon { site, address }),
    }
}

#[cfg(test)]
mod tests {
    use html2text::config;

    use super::*;

    fn found(html: &str) -> Vec<(String, String)> {
        let page = Url::parse("https://example.com/blog/post").unwrap();
        let document = config::plain().parse_html(html.as_bytes()).unwrap();
        sights_of(&document, &page)
            .pictures
            .into_iter()
            .map(|picture| (picture.about(), picture.address.to_string()))
            .collect()
    }

    fn pair(about: &str, address: &str) -> (String, String) {
        (about.into(), address.into())
    }

    #[test]
    fn takes_the_pictures_a_reader_would_see() {
        let html = r#"<head><meta property="og:image" content="/cover.jpg"></head><body>
            <img src="data:image/gif;base64,R0lG" data-src="cat.jpg" alt=" A
              cat ">
            <img src="small.jpg" srcset="s.jpg 320w, https://cdn.example.com/a,b/l.jpg 1600w, m.jpg 800w">
            <img src="one.png" srcset="one.png, two.png 2x">
            <img src="http://example.com/old.gif#top" width="100%">
            <img src="cat.jpg" alt="again"><img src="/cover.jpg" alt="The cover"></body>"#;
        assert_eq!(
            found(html),
            [
                pair("The cover", "https://example.com/cover.jpg"),
                pair("A cat", "https://example.com/blog/cat.jpg"),
                pair("l.jpg", "https://cdn.example.com/a,b/l.jpg"),
                pair("two.png", "https://example.com/blog/two.png"),
                pair("old.gif", "https://example.com/old.gif"),
            ]
        );
    }

    #[test]
    fn takes_an_icon_that_is_sharp_and_can_be_read() {
        let icon = |head: &str| {
            let page = Url::parse("https://example.com/blog/post").unwrap();
            let document = config::plain().parse_html(head.as_bytes()).unwrap();
            sights_of(&document, &page)
                .icon
                .unwrap()
                .address
                .to_string()
        };
        let small = r#"<link rel="shortcut icon" href="s.png" sizes="16x16">"#;
        let phone = r#"<link rel="apple-touch-icon" href="/phone.png">"#;
        let right = r#"<link rel="ICON" href="//cdn.example.com/r.png" sizes="96X96">"#;
        for (head, address) in [
            (String::new(), "https://example.com/favicon.ico"),
            (small.into(), "https://example.com/blog/s.png"),
            (format!("{small}{phone}"), "https://example.com/phone.png"),
            (
                format!("{phone}{right}{small}"),
                "https://cdn.example.com/r.png",
            ),
            (
                r#"<link rel="icon" href="a.svg"><link rel="icon" type="image/svg+xml" href="b">
                <link rel="mask-icon" href="c.png"><link rel="icon" href="data:image/png;base64,AA">
                <link rel="stylesheet" href="d.png"><link rel="icon">"#
                    .into(),
                "https://example.com/favicon.ico",
            ),
        ] {
            assert_eq!(icon(&head), address, "{head}");
        }
    }

    #[test]
    fn leaves_out_what_is_not_a_picture_to_show() {
        let html = r#"<img src="logo.svg"><img src="LOGO.SVG?v=2"><img src="data:image/png;base64,AA">
            <img src="t.gif" width="1" height="1"><img src="icon.png" width="32px">
            <img src="/spacer.gif"><img src="ftp://example.com/a.jpg"><img src=""><img alt="x">
            <img src="javascript:alert(1)"><img srcset="tiny.jpg 16w"><img src="new.avif">"#;
        assert_eq!(found(html), []);
        let long = format!("<img src='/{}.jpg'>", "a".repeat(MAX_ADDRESS_CHARS));
        assert_eq!(found(&long), []);
    }

    #[test]
    fn follows_the_base_of_the_page_and_stops_at_enough() {
        let html = r#"<base href="https://img.example.org/x/"><img src="a.jpg">"#;
        assert_eq!(
            found(html),
            [pair("a.jpg", "https://img.example.org/x/a.jpg")]
        );
        let many: String = (0..40).map(|n| format!("<img src='{n}.jpg'>")).collect();
        assert_eq!(found(&many).len(), MAX_PICTURES);
        let endless = format!("<base href='/{}/'><img src='a.jpg'>", "a".repeat(9_000));
        assert_eq!(
            found(&endless),
            [pair("a.jpg", "https://example.com/blog/a.jpg")]
        );
        let deep = format!("{}<img src='deep.jpg'>", "<div>".repeat(5_000));
        assert_eq!(found(&deep).len(), 1);
    }
}
