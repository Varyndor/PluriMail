use std::collections::BTreeMap;
use std::sync::LazyLock;

use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use icu_calendar::Gregorian;
use icu_datetime::{
    FixedCalendarDateTimeFormatter,
    fieldsets::{YMD, YMDT},
    input::{Date, DateTime, Time},
    options::{Alignment, YearStyle},
    pattern::{DateTimePattern, FixedCalendarDateTimeNames},
};
use icu_decimal::{DecimalFormatter, input::Decimal};
use icu_locale::LocaleExpander;
use icu_locale_core::{LanguageIdentifier, Locale, subtags::Variants};
use icu_plurals::{PluralCategory, PluralRules};
use writeable::{TryWriteable, Writeable};

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

static LIKELY_SUBTAGS: LocaleExpander = LocaleExpander::new_extended();

struct LanguageData {
    tag: &'static str,
    name: &'static str,
    direction: &'static str,
    script: &'static str,
    format: RegionalFormat,
    region_formats: &'static [(&'static str, RegionalFormat)],
    catalog: &'static str,
    gate: GateMessages,
    body: BodyMessages,
    folder: FolderMessages,
    ui: &'static [(&'static str, UiPattern)],
}

#[derive(Clone, Copy)]
enum UiPattern {
    Text(&'static str),
    Plural(&'static [(&'static str, &'static str)]),
}

struct MessageFormatter {
    bundle: FluentBundle<FluentResource>,
    plurals: PluralRules,
}

static MESSAGES: LazyLock<Vec<MessageFormatter>> = LazyLock::new(|| {
    LANGUAGES
        .iter()
        .map(|entry| {
            let mut bundle =
                FluentBundle::new_concurrent(vec![entry.tag.parse().expect("Fluent language tag")]);
            let catalog =
                FluentResource::try_new(entry.catalog.to_owned()).expect("validated Fluent syntax");
            bundle
                .add_resource(catalog)
                .expect("validated Fluent catalog");
            bundle.set_use_isolating(entry.direction == "rtl");
            let locale: Locale = entry.tag.parse().expect("validated language tag");
            let plurals =
                PluralRules::try_new_cardinal(locale.into()).expect("CLDR cardinal rules");
            MessageFormatter { bundle, plurals }
        })
        .collect()
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Language(usize);

impl Language {
    fn data(self) -> &'static LanguageData {
        &LANGUAGES[self.0]
    }

    pub fn all() -> impl Iterator<Item = Self> {
        (0..LANGUAGES.len()).map(Self)
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::all().find(|language| language.code() == code)
    }

    pub fn code(self) -> &'static str {
        self.data().tag
    }

    pub fn name(self) -> &'static str {
        self.data().name
    }

    pub fn direction(self) -> &'static str {
        self.data().direction
    }

    pub fn ui(self, key: &str) -> &'static str {
        let entries = self.data().ui;
        let index = entries.binary_search_by_key(&key, |entry| entry.0)
            .unwrap_or_else(|_| panic!("unknown UI message {key}"));
        match entries[index].1 {
            UiPattern::Text(value) => value,
            UiPattern::Plural(_) => panic!("count required for UI message {key}"),
        }
    }

    pub fn ui_with(self, key: &str, values: &[(&str, &str)]) -> String {
        let mut args = FluentArgs::new();
        for &(name, value) in values {
            args.set(name, value);
        }
        self.message(key, &args)
    }

    pub(crate) fn gate_messages(self) -> &'static GateMessages {
        &self.data().gate
    }

    pub(crate) fn body_messages(self) -> &'static BodyMessages {
        &self.data().body
    }

    pub(crate) fn folder_label<'a>(self, role: Option<&str>, name: &'a str) -> &'a str {
        let folders = &self.data().folder;
        match role {
            Some("inbox") => folders.inbox,
            Some("sent") => folders.sent,
            Some("drafts") => folders.drafts,
            Some("trash") => folders.trash,
            Some("spam") => folders.spam,
            Some("archive") => folders.archive,
            _ => name,
        }
    }

    pub(crate) fn folder_system_label(self, name: &str) -> String {
        self.ui_with("ui-folder-system", &[("name", name)])
    }

    pub(crate) fn all_inboxes(self) -> &'static str {
        self.data().folder.all_inboxes
    }

    pub(crate) fn version(self, version: &str) -> String {
        let mut args = FluentArgs::new();
        args.set("version", version);
        self.message("gate-version", &args)
    }

    pub(crate) fn unread_label(self, count: i64, formatted: &str) -> String {
        let category = self.plural(count);
        let mut args = FluentArgs::new();
        args.set("plural", category);
        args.set("count", formatted);
        self.message("folder-unread", &args)
    }

    fn plural(self, count: i64) -> &'static str {
        match MESSAGES[self.0].plurals.category_for(count.unsigned_abs()) {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        }
    }

    fn message(self, key: &str, args: &FluentArgs<'_>) -> String {
        let bundle = &MESSAGES[self.0].bundle;
        let message = bundle
            .get_message(key)
            .and_then(|message| message.value())
            .expect("validated message key");
        let mut errors = Vec::new();
        let value = bundle.format_pattern(message, Some(args), &mut errors);
        debug_assert!(errors.is_empty(), "{} {key}: {errors:?}", self.code());
        value.into_owned()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preference {
    Automatic,
    Manual(Language),
}

impl Default for Preference {
    fn default() -> Self {
        Self::Manual(FALLBACK)
    }
}

impl Preference {
    pub fn from_form(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Automatic),
            _ => Language::from_code(value).map(Self::Manual),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Automatic => "auto",
            Self::Manual(language) => language.code(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RegionalFormat(&'static str);

pub(crate) struct DecimalInput {
    pub(crate) digits: [char; 10],
    pub(crate) separator: char,
}

impl RegionalFormat {
    pub(crate) fn code(self) -> &'static str {
        self.0
    }

    fn formatters(self) -> &'static Formatters {
        &FORMATS[self.0]
    }

    pub(crate) fn integer(self, value: i64) -> String {
        self.formatters()
            .decimal
            .format(&value.into())
            .write_to_string()
            .into_owned()
    }

    pub(crate) fn decimal_input(self) -> &'static DecimalInput {
        &self.formatters().decimal_input
    }

    pub(crate) fn mail_date(self, local: &str, iso: Option<&str>) -> Option<String> {
        iso?;
        // PostgreSQL returns this timestamp in the session's time zone.
        let (date, clock) = local
            .split_once(' ')
            .map_or((local, None), |(date, time)| (date, Some(time)));
        let (day, rest) = date.split_once('.')?;
        let (month, year) = rest.split_once('.')?;
        let date =
            Date::try_new_gregorian(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
                .ok()?;
        let time = match clock {
            Some(clock) => {
                let (hour, minute) = clock.split_once(':')?;
                Some(Time::try_new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()?)
            }
            None => None,
        };
        self.formatters().mail.format(date, time)
    }
}

struct Formatters {
    decimal: DecimalFormatter,
    decimal_input: DecimalInput,
    mail: MailFormatter,
}

static FORMATS: LazyLock<BTreeMap<&str, Formatters>> = LazyLock::new(|| {
    LANGUAGES
        .iter()
        .flat_map(|entry| {
            std::iter::once(entry.format)
                .chain(entry.region_formats.iter().map(|&(_, format)| format))
        })
        .map(RegionalFormat::code)
        .map(|code| {
            let locale: Locale = code.parse().expect("validated format locale");
            let decimal = DecimalFormatter::try_new((&locale).into(), Default::default())
                .expect("CLDR number format");
            let digits = std::array::from_fn(|digit| {
                decimal.format(&Decimal::from(digit as u8)).write_to_string().chars().next().expect("CLDR digit")
            });
            let decimal_sample = "0.1".parse::<Decimal>().expect("decimal sample");
            let separator = decimal.format(&decimal_sample)
                .write_to_string().chars().find(|character| !digits.contains(character))
                .expect("CLDR decimal separator");
            let mail = MailFormatter::new(code, &locale);
            (code, Formatters { decimal, decimal_input: DecimalInput { digits, separator }, mail })
        })
        .collect()
});

enum MailFormatter {
    Locale {
        date: FixedCalendarDateTimeFormatter<Gregorian, YMD>,
        date_time: FixedCalendarDateTimeFormatter<Gregorian, YMDT>,
    },
    WithPattern {
        names: FixedCalendarDateTimeNames<Gregorian, YMDT>,
        date: DateTimePattern,
        date_time: DateTimePattern,
    },
}

impl MailFormatter {
    fn new(code: &str, locale: &Locale) -> Self {
        if let Some(&(_, date, date_time)) = MAIL_PATTERNS.iter().find(|pattern| pattern.0 == code)
        {
            let date = date.parse().expect("valid date pattern");
            let date_time = date_time.parse().expect("valid date and time pattern");
            let mut names =
                FixedCalendarDateTimeNames::try_new(locale.into()).expect("CLDR date fields");
            names
                .include_for_pattern(&date)
                .expect("data for date pattern");
            names
                .include_for_pattern(&date_time)
                .expect("data for date and time pattern");
            Self::WithPattern {
                names,
                date,
                date_time,
            }
        } else {
            let fields = YMD::short()
                .with_year_style(YearStyle::Full)
                .with_alignment(Alignment::Column);
            let date = FixedCalendarDateTimeFormatter::try_new(locale.into(), fields)
                .expect("CLDR date format");
            let date_time =
                FixedCalendarDateTimeFormatter::try_new(locale.into(), fields.with_time_hm())
                    .expect("CLDR date and time format");
            Self::Locale { date, date_time }
        }
    }

    fn format(&self, date: Date<Gregorian>, time: Option<Time>) -> Option<String> {
        match self {
            Self::Locale {
                date: date_formatter,
                date_time,
            } => Some(match time {
                Some(time) => date_time.format(&DateTime { date, time }).to_string(),
                None => date_formatter.format(&date).to_string(),
            }),
            Self::WithPattern {
                names,
                date: date_pattern,
                date_time,
            } => {
                let pattern = if time.is_some() {
                    date_time
                } else {
                    date_pattern
                };
                let input = DateTime {
                    date,
                    time: time.unwrap_or_else(Time::start_of_day),
                };
                Some(
                    names
                        .with_pattern_unchecked(pattern)
                        .format(&input)
                        .try_write_to_string()
                        .ok()?
                        .into_owned(),
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Context {
    pub(crate) preference: Preference,
    pub(crate) format: RegionalFormat,
    language: Language,
}

impl Context {
    fn manual(language: Language) -> Self {
        Self { preference: Preference::Manual(language), format: language.data().format, language }
    }

    #[cfg(feature = "desktop")]
    pub fn desktop(self, preference: Preference) -> Self {
        match preference {
            Preference::Automatic => self,
            Preference::Manual(language) => Self::manual(language),
        }
    }

    pub(crate) fn resolve<'a>(
        cookie: Option<&str>,
        headers: impl IntoIterator<Item = &'a [u8]>,
    ) -> Self {
        match cookie.and_then(Preference::from_form).unwrap_or_default() {
            Preference::Automatic => Self::automatic(headers),
            Preference::Manual(language) => Self::manual(language),
        }
    }

    pub(crate) fn automatic<'a>(headers: impl IntoIterator<Item = &'a [u8]>) -> Self {
        let mut best_weight = 0;
        let mut language = FALLBACK;
        let mut format = language.data().format;
        for header in headers {
            for item in header.split(|&byte| byte == b',') {
                if let Some((weight, candidate)) = language_range(item)
                    && weight > best_weight
                {
                    best_weight = weight;
                    (language, format) = candidate;
                }
            }
        }
        Self {
            preference: Preference::Automatic,
            format,
            language,
        }
    }

    pub fn language(self) -> Language {
        self.language
    }

    pub(crate) fn browser_messages(self) -> serde_json::Value {
        let messages: serde_json::Map<_, _> = self.language.data().ui.iter()
            .filter(|(key, _)| key.starts_with("web-"))
            .map(|&(key, pattern)| {
                let value = match pattern {
                    UiPattern::Text(text) => serde_json::Value::from(text),
                    UiPattern::Plural(variants) => serde_json::Value::Object(variants.iter()
                        .map(|&(category, text)| (category.to_owned(), text.into()))
                        .collect()),
                };
                (key.to_owned(), value)
            })
            .collect();
        serde_json::json!({
            "lang": self.language.code(),
            "dir": self.language.direction(),
            "format": self.format.code(),
            "messages": messages,
            "allInboxes": self.language.all_inboxes(),
        })
    }

    pub(crate) fn ui_count(self, key: &str, count: i64) -> String {
        self.language.ui_with(key, &[("plural", self.language.plural(count)), ("count", &self.format.integer(count))])
    }
}

pub fn operator_language() -> Language {
    match std::env::var("PLURIMAIL_LANG").ok().as_deref().and_then(Preference::from_form).unwrap_or_default() {
        Preference::Automatic => device_context().language(),
        Preference::Manual(language) => language,
    }
}

pub fn device_context() -> Context {
    let (language, format) = device_locale().unwrap_or((FALLBACK, FALLBACK.data().format));
    Context { preference: Preference::Automatic, format, language }
}

fn language_tag(tag: &str) -> Option<(Language, RegionalFormat)> {
    let locale: Locale = tag.parse().ok()?;
    negotiate(locale.id)
}

#[cfg(unix)]
fn device_locale() -> Option<(Language, RegionalFormat)> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty());
    locale.as_deref().and_then(std::ffi::OsStr::to_str)
        .and_then(|value| value.split(['.', '@']).next())
        .and_then(|value| language_tag(&value.replace('_', "-")))
}

#[cfg(windows)]
fn device_locale() -> Option<(Language, RegionalFormat)> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut length) = (0, 0);
    // A null buffer queries the number of UTF-16 units in the ordered MULTI_SZ.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut length) } == 0 {
        return None;
    }
    let mut names = vec![0; length as usize];
    // The allocated buffer has the length returned by the first query.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }
    names.split(|&unit| unit == 0).take(count as usize)
        .filter_map(|name| String::from_utf16(name).ok())
        .find_map(|name| language_tag(&name))
}

fn trim_ows(value: &str) -> &str {
    value.trim_matches([' ', '\t'])
}

fn language_range(item: &[u8]) -> Option<(u16, (Language, RegionalFormat))> {
    let item = trim_ows(std::str::from_utf8(item).ok()?);
    let (tag, weight) = match item.split_once(';') {
        Some((tag, parameter)) => {
            let (name, value) = trim_ows(parameter).split_once('=')?;
            if !name.eq_ignore_ascii_case("q") {
                return None;
            }
            (trim_ows(tag), quality(value)?)
        }
        None => (item, 1000),
    };

    if !tag
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        || tag.ends_with('-')
    {
        return None;
    }
    let locale: Locale = tag.parse().ok()?;
    Some((weight, negotiate(locale.id)?))
}

fn negotiate(id: LanguageIdentifier) -> Option<(Language, RegionalFormat)> {
    let region = id.region;
    let language = match_language(id, |tag| {
        Language::from_code(tag).map(|language| (language, language.data().script))
    })?;
    let entry = language.data();
    let regional = region.and_then(|region| {
        entry
            .region_formats
            .iter()
            .find(|&&(code, _)| code == region.as_str())
            .map(|&(_, format)| format)
    });
    Some((language, regional.unwrap_or(entry.format)))
}

fn match_language<T>(
    mut tag: LanguageIdentifier,
    find: impl Fn(&str) -> Option<(T, &'static str)>,
) -> Option<T> {
    if tag.language.is_unknown() {
        return None;
    }
    if let Some((language, _)) = find(&tag.to_string()) {
        return Some(language);
    }
    if !tag.variants.is_empty() {
        tag.variants = Variants::new();
        if let Some((language, _)) = find(&tag.to_string()) {
            return Some(language);
        }
    }
    if tag.script.is_none() {
        let mut expanded = tag.clone();
        LIKELY_SUBTAGS.maximize(&mut expanded);
        tag.script = expanded.script;
        if let Some((language, _)) = find(&tag.to_string()) {
            return Some(language);
        }
    }
    if tag.region.take().is_some()
        && let Some((language, _)) = find(&tag.to_string())
    {
        return Some(language);
    }
    let (language, script) = find(tag.language.as_str())?;
    tag.script.is_none_or(|subtag| subtag.as_str() == script).then_some(language)
}

fn quality(value: &str) -> Option<u16> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let thousandths = fraction
        .bytes()
        .fold(0, |sum, byte| sum * 10 + u16::from(byte - b'0'))
        * 10_u16.pow(3 - fraction.len() as u32);
    match whole {
        "0" => Some(thousandths),
        "1" if thousandths == 0 => Some(1000),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn automatic(headers: &[&str]) -> Context {
        Context::resolve(Some("auto"), headers.iter().map(|header| header.as_bytes()))
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn desktop_automatic_keeps_the_device_region_and_manual_uses_the_default() {
        let device = automatic(&["en-US"]);
        assert_eq!(device.desktop(Preference::Automatic).format.code(), "en-US");
        let english = Preference::from_form("en").unwrap();
        assert_eq!(device.desktop(english).format.code(), "en-GB");
        let turkish = Preference::from_form("tr").unwrap();
        assert_eq!(device.desktop(turkish).format.code(), "tr-TR");
    }

    #[test]
    fn uses_weights_and_keeps_the_first_equal_match_across_headers() {
        for (headers, expected) in [
            (&["tr-TR,en;q=0.8"][..], "tr-TR"),
            (&["en-GB,tr;q=0.8"][..], "en-GB"),
            (&["en;q=0.2,tr;q=0.9"][..], "tr-TR"),
            (&["sv, tr;q=0.1", "EN-us; Q=0.101"][..], "en-US"),
            (&["tr;q=1.000", "en-US"][..], "tr-TR"),
            (&["en-US, tr"][..], "en-US"),
            (&["tr;q=0, en-Latn-US;q=0.001"][..], "en-US"),
            (&["en-x-US"][..], "en-GB"),
        ] {
            assert_eq!(automatic(headers).format.code(), expected, "{headers:?}");
        }
    }

    #[test]
    fn falls_back_when_no_valid_supported_range_has_positive_weight() {
        for headers in [
            &[][..],
            &["sv-SE,nl;q=0.5"][..],
            &["*, tr;q=0, en-US;q=0.000"][..],
            &["tr;q=1.001, tr;q=0.1234, tr;q=.9, tr;q=nan"][..],
            &["tr;q=2, tr;q=01, tr;q=0.2;q=1, tr;weight=1"][..],
            &["tr-, tr--TR, tr_XX, tr-abcdefgh9, tr-Cyrl-TR"][..],
        ] {
            let context = automatic(headers);
            assert_eq!(context.preference, Preference::Automatic);
            assert_eq!(context.format.code(), "en-GB", "{headers:?}");
        }
        let context = Context::resolve(Some("auto"), [&b"\xff;q=1, tr"[..]]);
        assert_eq!(context.format.code(), "tr-TR");
    }

    #[test]
    fn maps_spanish_regions_and_plural_categories() {
        for (input, language, format) in [
            ("es", "es", "es-ES"),
            ("es-ES", "es", "es-ES"),
            ("es-419", "es", "es-419"),
            ("es-AR", "es", "es-AR"),
            ("es-CL", "es", "es-CL"),
            ("es-CO", "es", "es-CO"),
            ("es-MX", "es", "es-MX"),
            ("es-PE", "es", "es-PE"),
            ("es-US", "es", "es-US"),
            ("es-UY", "es", "es-ES"),
            ("ES-mx", "es", "es-MX"),
        ] {
            let context = automatic(&[input]);
            assert_eq!(context.language().code(), language, "{input}");
            assert_eq!(context.format.code(), format, "{input}");
            assert_eq!(context.language().direction(), "ltr", "{input}");
        }
        for (headers, language, format) in [
            (&["es-Cyrl-ES, fr;q=0.8"][..], "fr", "fr-FR"),
            (&["es;q=0, sv-SE"][..], "en", "en-GB"),
            (&["es;q=0.5, sv-SE;q=0.6"][..], "es", "es-ES"),
        ] {
            let context = automatic(headers);
            assert_eq!(context.language().code(), language, "{headers:?}");
            assert_eq!(context.format.code(), format, "{headers:?}");
        }
        let context = automatic(&["es"]);
        for (count, expected) in [
            (0, "other"),
            (1, "one"),
            (2, "other"),
            (1_000_000, "many"),
            (2_000_000, "many"),
            (1_000_001, "other"),
        ] {
            assert_eq!(context.language().plural(count), expected, "{count}");
        }
        assert_eq!(
            context.ui_count("web-unread-count", 1_000_000),
            "1.000.000 de mensajes sin leer"
        );
        assert_eq!(context.ui_count("web-unread-count", 1), "1 mensaje sin leer");
    }

    #[test]
    fn maps_german_and_french_regions_and_plural_categories() {
        for (input, language, format) in [
            ("de", "de", "de-DE"),
            ("de-DE", "de", "de-DE"),
            ("de-AT", "de", "de-AT"),
            ("de-CH", "de", "de-CH"),
            ("DE-at", "de", "de-AT"),
            ("de-Latn-AT", "de", "de-AT"),
            ("de-UY", "de", "de-DE"),
            ("fr", "fr", "fr-FR"),
            ("fr-FR", "fr", "fr-FR"),
            ("fr-BE", "fr", "fr-BE"),
            ("fr-CA", "fr", "fr-CA"),
            ("fr-CH", "fr", "fr-CH"),
            ("FR-ca", "fr", "fr-CA"),
            ("fr-Latn-CA", "fr", "fr-CA"),
            ("fr-UY", "fr", "fr-FR"),
        ] {
            let context = automatic(&[input]);
            assert_eq!(context.language().code(), language, "{input}");
            assert_eq!(context.format.code(), format, "{input}");
            assert_eq!(context.language().direction(), "ltr", "{input}");
        }
        for (headers, language, format) in [
            (&["fr-Cyrl-CA"][..], "en", "en-GB"),
            (&["de;q=0, sv-SE"][..], "en", "en-GB"),
            (&["fr;q=0.5, de;q=0.5"][..], "fr", "fr-FR"),
            (&["de;q=0.5, fr;q=0.5"][..], "de", "de-DE"),
        ] {
            let context = automatic(headers);
            assert_eq!(context.language().code(), language, "{headers:?}");
            assert_eq!(context.format.code(), format, "{headers:?}");
        }
        let german = automatic(&["de"]);
        assert_eq!(german.format.decimal_input().separator, ',');
        assert_eq!(automatic(&["es"]).format.decimal_input().separator, ',');
        assert_eq!(automatic(&["en"]).format.decimal_input().separator, '.');
        for (count, expected) in [
            (0, "other"),
            (1, "one"),
            (2, "other"),
            (1_000_000, "other"),
            (2_000_000, "other"),
            (1_000_001, "other"),
        ] {
            assert_eq!(german.language().plural(count), expected, "{count}");
        }
        let number = german.format.integer(1_000_000);
        assert_eq!(german.ui_count("web-unread-count", 1_000_000), format!("{number} ungelesene Nachrichten"));
        let french = automatic(&["fr"]);
        assert_eq!(french.format.decimal_input().separator, ',');
        for (count, expected) in [
            (0, "one"),
            (1, "one"),
            (2, "other"),
            (1_000_000, "many"),
            (2_000_000, "many"),
            (1_000_001, "other"),
        ] {
            assert_eq!(french.language().plural(count), expected, "{count}");
        }
        let number = french.format.integer(1_000_000);
        assert_eq!(
            french.ui_count("web-unread-count", 1_000_000),
            format!("{number} de messages non lus")
        );
        assert_eq!(french.ui_count("web-unread-count", 1), "1 message non lu");
    }

    #[test]
    fn matches_regional_tags_without_crossing_explicit_scripts() {
        let supported = [
            ("zh", "Hans"),
            ("zh-Hans", "Hans"),
            ("zh-Hant", "Hant"),
            ("zh-Hant-HK", "Hant"),
        ];
        for (input, expected) in [
            ("ZH-cn", Some("zh-Hans")),
            ("zh-SG", Some("zh-Hans")),
            ("zh-TW", Some("zh-Hant")),
            ("zh-TW-u-nu-latn", Some("zh-Hant")),
            ("zh-HK", Some("zh-Hant-HK")),
            ("zh-Hant-CN", Some("zh-Hant")),
            ("zh-Hans-TW", Some("zh-Hans")),
            ("zh-Latn-TW", None),
            ("und-TW", None),
        ] {
            let locale: Locale = input.parse().unwrap();
            let matched = match_language(locale.id, |tag| {
                supported.iter().copied().find(|&(code, _)| code == tag)
            });
            assert_eq!(matched, expected, "{input}");
        }
    }

    #[test]
    fn exact_cookie_preference_overrides_the_header_and_chooses_its_default_format() {
        let headers = [&b"en-US"[..]];
        let turkish = Context::resolve(Some("tr"), headers);
        assert_eq!(
            turkish.preference,
            Preference::Manual(Language::from_code("tr").unwrap())
        );
        assert_eq!(turkish.format.code(), "tr-TR");
        let english = Context::resolve(Some("en"), headers);
        assert_eq!(
            english.preference,
            Preference::Manual(Language::from_code("en").unwrap())
        );
        assert_eq!(english.format.code(), "en-GB");
        assert_eq!(Context::resolve(Some("auto"), headers), automatic(&["en-US"]));
        for absent_or_invalid in [None, Some("TR"), Some("en-US"), Some("")] {
            assert_eq!(
                Context::resolve(absent_or_invalid, [&b"tr, en-US;q=0.8"[..]]),
                english
            );
        }
    }

    #[cfg(locale_fixtures)]
    #[test]
    fn third_language_uses_registry_direction_script_and_cldr() {
        let context = automatic(&["AR-Arab-EG"]);
        let language = context.language();
        assert_eq!(language.code(), "ar");
        assert_eq!(language.direction(), "rtl");
        assert_eq!(
            language.folder_label(Some("inbox"), "INBOX"),
            "البريد الوارد"
        );
        assert_eq!(
            language.folder_label(None, "Projects 01 / مشاريع"),
            "Projects 01 / مشاريع"
        );
        assert_eq!(automatic(&["ar-Latn-EG"]).language().code(), "en");
        assert_eq!(
            Context::resolve(Some("ar"), [&b"tr"[..]]).format.code(),
            "ar-EG"
        );

        for (count, needle) in [
            (0, "لا رسائل"),
            (1, "رسالة واحدة"),
            (2, "رسالتان"),
            (3, "رسائل غير"),
            (11, "رسالة غير"),
            (100, "الرسائل غير"),
        ] {
            let number = context.format.integer(count);
            let label = language.unread_label(count, &number);
            assert!(label.contains(&number) && label.contains(needle), "{label}");
        }
        assert_eq!(context.format.integer(12), "١٢");
    }

    #[test]
    fn current_mail_date_formats_keep_local_day_clock_and_four_digit_year() {
        let iso = Some("2026-12-05T21:15:00Z");
        for (locale, expected_date, expected_midnight, expected_noon) in [
            ("tr", "06.12.2026", "06.12.2026 00:15", "06.12.2026 12:15"),
            (
                "en-GB",
                "06/12/2026",
                "06/12/2026 00:15",
                "06/12/2026 12:15",
            ),
            (
                "en-US",
                "12/06/2026",
                "12/06/2026 12:15 AM",
                "12/06/2026 12:15 PM",
            ),
        ] {
            let format = automatic(&[locale]).format;
            assert_eq!(
                format.mail_date("06.12.2026", iso).as_deref(),
                Some(expected_date)
            );
            assert_eq!(
                format.mail_date("06.12.2026 00:15", iso).as_deref(),
                Some(expected_midnight)
            );
            assert_eq!(
                format.mail_date("06.12.2026 12:15", iso).as_deref(),
                Some(expected_noon)
            );
            assert_eq!(format.mail_date("06.12.2026", None), None);
            assert!(
                format
                    .mail_date("06.12.0001", Some("0001-12-06T00:00:00Z"))
                    .unwrap()
                    .contains("0001")
            );
        }
    }
}
