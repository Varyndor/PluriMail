// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

pub fn clean(raw: &str) -> String {
    static CLEANER: std::sync::LazyLock<ammonia::Builder<'static>> = std::sync::LazyLock::new(cleaner);
    CLEANER.clean(raw).to_string()
}

fn cleaner() -> ammonia::Builder<'static> {
    let mut builder = ammonia::Builder::default();
    builder.link_rel(Some("noopener noreferrer"))
        .add_tags(["pre", "font", "center"])
        .add_generic_attributes(["style"])
        .filter_style_properties([
            "color", "background-color", "font", "font-family", "font-size", "font-weight", "font-style",
            "line-height", "text-align", "text-decoration", "vertical-align", "white-space",
            "border", "border-color", "border-style", "border-width", "border-radius",
            "border-collapse", "border-spacing", "width", "max-width", "height", "max-height",
            "padding", "padding-left", "padding-right", "padding-top", "padding-bottom",
            "margin", "margin-left", "margin-right", "margin-top", "margin-bottom",
        ].into())
        .add_tag_attributes("a", ["download"])
        .add_tag_attributes("font", ["color", "face", "size"])
        .add_tag_attributes("img", ["width", "height"])
        .add_tag_attributes("table", ["width", "cellspacing", "cellpadding", "border", "align", "bgcolor"])
        .add_tag_attributes("td", ["width", "height", "align", "valign", "bgcolor"])
        .add_tag_attributes("th", ["width", "height", "align", "valign", "bgcolor"])
        .url_schemes(["http", "https", "mailto", "data"].into());
    builder
}

pub fn show(raw: &str, load_images: bool) -> String {
    if load_images { return clean(raw); }
    static WITHOUT_REMOTE: std::sync::LazyLock<ammonia::Builder<'static>> = std::sync::LazyLock::new(|| {
        let mut builder = cleaner();
        builder.attribute_filter(|element, attribute, value| {
            if element == "img" && attribute == "src" {
                let value = value.trim();
                if !value.starts_with("data:image/") && !value.starts_with("/ek?") {
                    return Some(std::borrow::Cow::Borrowed(""));
                }
            }
            Some(std::borrow::Cow::Borrowed(value))
        });
        builder
    });
    WITHOUT_REMOTE.clean(raw).to_string()
}

pub(crate) fn split_attachments(raw: &str) -> (&str, &str) {
    let mut rest = raw;
    while rest.starts_with("<p class=\"ek\"><a download=\"") {
        let Some(end) = rest.find("</a></p>") else { break };
        rest = &rest[end + "</a></p>".len()..];
    }
    raw.split_at(raw.len() - rest.len())
}

pub(crate) fn text_preview(raw: &str) -> String {
    let (_, raw) = split_attachments(raw);
    if raw.starts_with("<p class=\"ek\">") { return String::new(); }
    let mut remaining = raw;
    let mut visible = String::new();
    while let Some(start) = remaining.find('<') {
        visible.push_str(&remaining[..start]);
        let Some(end) = remaining[start..].find('>') else { break };
        visible.push(' ');
        remaining = &remaining[start + end + 1..];
    }
    if !remaining.contains('<') { visible.push_str(remaining); }
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}
