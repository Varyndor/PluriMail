use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::Path;

use fluent_syntax::{ast::*, parser};
use icu_locale_core::{LanguageIdentifier, Locale, subtags::Script};
use icu_plurals::{PluralCategory, PluralRules};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    fallback: Option<String>,
    languages: Vec<Language>,
    #[serde(default)]
    mail_patterns: BTreeMap<String, MailPattern>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Language {
    tag: String,
    name: String,
    direction: String,
    script: String,
    format: String,
    catalog: String,
    #[serde(default)]
    region_formats: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MailPattern {
    date: String,
    date_time: String,
}

pub(crate) fn generate(out: &Path) {
    let root = Path::new("locales");
    let main = read_registry(root);
    let fixture_dir = root.join("tests");
    let fixtures = fixture_dir
        .join("languages.toml")
        .is_file()
        .then(|| read_registry(&fixture_dir));
    let fixture_languages = fixtures
        .as_ref()
        .map_or(&[][..], |fixture| fixture.languages.as_slice());
    println!("cargo:rustc-check-cfg=cfg(locale_fixtures)");
    if !fixture_languages.is_empty() {
        println!("cargo:rustc-cfg=locale_fixtures");
    }
    let main_entries = main.languages.iter().map(|entry| (root.to_owned(), entry));
    let fixture_entries = fixture_languages
        .iter()
        .map(|entry| (fixture_dir.clone(), entry));
    let fallback_tag = main
        .fallback
        .as_deref()
        .expect("locales/languages.toml: missing fallback");
    let fallback = main
        .languages
        .iter()
        .position(|entry| entry.tag == fallback_tag)
        .expect("locales/languages.toml: fallback is not published");
    assert!(
        fixtures
            .as_ref()
            .is_none_or(|fixture| fixture.fallback.is_none() && fixture.mail_patterns.is_empty()),
        "locales/tests/languages.toml: unexpected fallback or mail patterns"
    );

    let mut output = format!("const FALLBACK: Language = Language({fallback});\n");
    let mut tags = BTreeSet::new();
    let mut formats = BTreeSet::new();
    let mut catalogs = Vec::new();
    for (dir, entry) in main_entries.chain(fixture_entries) {
        let path = dir.join("languages.toml");
        let tag: LanguageIdentifier = entry
            .tag
            .parse()
            .unwrap_or_else(|_| panic!("{} [{}]: invalid language tag", path.display(), entry.tag));
        let script: Script = entry
            .script
            .parse()
            .unwrap_or_else(|_| panic!("{} [{}]: invalid script", path.display(), entry.tag));
        assert!(
            entry.tag == tag.to_string()
                && !tag.language.is_unknown()
                && entry.script == script.as_str()
                && tag.script.is_none_or(|value| value == script)
                && tags.insert(&entry.tag),
            "{} [{}]: noncanonical or duplicate tag, or inconsistent script",
            path.display(),
            entry.tag,
        );
        assert!(
            matches!(entry.direction.as_str(), "ltr" | "rtl") && !entry.name.trim().is_empty(),
            "{} [{}]: invalid direction or empty name",
            path.display(),
            entry.tag,
        );
        assert!(
            entry.catalog == format!("{}.ftl", entry.tag),
            "{} [{}]: catalog must be named after its tag",
            path.display(),
            entry.tag,
        );
        for (region, code) in std::iter::once((None, &entry.format)).chain(
            entry
                .region_formats
                .iter()
                .map(|(region, code)| (Some(region), code)),
        ) {
            let locale: Locale = code.parse().unwrap_or_else(|_| {
                panic!(
                    "{} [{}]: invalid regional format {code}",
                    path.display(),
                    entry.tag
                )
            });
            assert!(
                *code == locale.to_string()
                    && locale.id.language == tag.language
                    && locale.id.script.is_none_or(|value| value == script)
                    && region.is_none_or(|region| locale
                        .id
                        .region
                        .is_some_and(|value| value.as_str() == region)),
                "{} [{}]: inconsistent regional format {code}",
                path.display(),
                entry.tag,
            );
            formats.insert(code);
        }
        catalogs.push((dir.join(&entry.catalog), tag));
    }

    let source_path = &catalogs[fallback].0;
    let source = read(source_path);
    let source_catalog = catalog(source_path, &catalogs[fallback].1, &source);
    validate_templates(&source_catalog);
    let mut structs = BTreeMap::<&str, Vec<&str>>::new();
    for &key in source_catalog
        .keys()
        .filter(|&&key| !matches!(key, "gate-version" | "folder-unread") && !is_ui(key))
    {
        let (group, field) = key.split_once('-').expect("use a message group prefix");
        assert!(
            matches!(group, "gate" | "folder" | "body")
                && !field.is_empty()
                && field.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "{}: invalid message key {key}",
            source_path.display(),
        );
        structs.entry(group).or_default().push(field);
    }

    for (&group, fields) in &structs {
        let name = struct_name(group);
        writeln!(output, "pub(crate) struct {name} {{").unwrap();
        for field in fields {
            writeln!(
                output,
                "    pub(crate) {}: &'static str,",
                field.replace('-', "_")
            )
            .unwrap();
        }
        writeln!(output, "}}").unwrap();
    }

    writeln!(output, "static LANGUAGES: &[LanguageData] = &[").unwrap();
    for (index, (entry, (path, tag))) in main
        .languages
        .iter()
        .chain(fixture_languages)
        .zip(&catalogs)
        .enumerate()
    {
        let contents = read(path);
        let messages = catalog(path, tag, &contents);
        let missing: Vec<_> = source_catalog
            .keys()
            .filter(|key| !messages.contains_key(*key))
            .collect();
        let extra: Vec<_> = messages
            .keys()
            .filter(|key| !source_catalog.contains_key(*key))
            .collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{} [{tag}]: missing {missing:?}, extra {extra:?}",
            path.display()
        );
        for (&key, message) in &messages {
            assert!(
                message.contract() == source_catalog[key].contract(),
                "{} [{tag}] {key}: message variables or selector differ from the source",
                path.display()
            );
        }

        if index >= main.languages.len() {
            writeln!(output, "    #[cfg(test)]").unwrap();
        }
        writeln!(
            output,
            "    LanguageData {{ tag: {:?}, name: {:?}, direction: {:?}, script: {:?},",
            entry.tag, entry.name, entry.direction, entry.script
        )
        .unwrap();
        writeln!(
            output,
            "        format: RegionalFormat({:?}), region_formats: &[",
            entry.format
        )
        .unwrap();
        for (region, code) in &entry.region_formats {
            writeln!(
                output,
                "            ({region:?}, RegionalFormat({code:?})),"
            )
            .unwrap();
        }
        writeln!(output, "        ],").unwrap();
        writeln!(
            output,
            "        catalog: include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", {:?})),",
            path.to_str().unwrap().replace('\\', "/")
        )
        .unwrap();
        for (&group, fields) in &structs {
            writeln!(output, "        {group}: {} {{", struct_name(group)).unwrap();
            for field in fields {
                let value = messages[format!("{group}-{field}").as_str()].static_text();
                writeln!(
                    output,
                    "            {}: {:?},",
                    field.replace('-', "_"),
                    value
                )
                .unwrap();
            }
            writeln!(output, "        }},").unwrap();
        }
        writeln!(output, "        ui: &[").unwrap();
        for (&key, message) in messages.iter().filter(|(key, _)| is_ui(key)) {
            match message {
                Message::Text { value, .. } => {
                    writeln!(output, "            ({key:?}, UiPattern::Text({value:?})),").unwrap();
                }
                Message::Plural { variants, .. } => {
                    writeln!(output, "            ({key:?}, UiPattern::Plural(&{variants:?})),").unwrap();
                }
            }
        }
        writeln!(output, "        ],").unwrap();
        writeln!(output, "    }},").unwrap();
    }
    writeln!(
        output,
        "];\nconst MAIL_PATTERNS: &[(&str, &str, &str)] = &["
    )
    .unwrap();
    for (code, pattern) in &main.mail_patterns {
        assert!(
            formats.contains(code),
            "locales/languages.toml: unused format {code}"
        );
        assert!(
            !pattern.date.is_empty() && !pattern.date_time.is_empty(),
            "locales/languages.toml: empty pattern for {code}"
        );
        writeln!(
            output,
            "    ({code:?}, {:?}, {:?}),",
            pattern.date, pattern.date_time
        )
        .unwrap();
    }
    writeln!(output, "];").unwrap();
    fs::write(out.join("languages.rs"), output).expect("write the embedded language registry");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn read_registry(dir: &Path) -> Registry {
    let path = dir.join("languages.toml");
    toml::from_str(&read(&path)).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn struct_name(group: &str) -> String {
    let mut name = group.to_owned();
    name[0..1].make_ascii_uppercase();
    name + "Messages"
}

fn catalog<'a>(
    path: &Path,
    tag: &LanguageIdentifier,
    source: &'a str,
) -> BTreeMap<&'a str, Message<'a>> {
    let resource = parser::parse(source)
        .unwrap_or_else(|(_, errors)| panic!("{} [{tag}]: {errors:?}", path.display()));
    let plurals = PluralRules::try_new_cardinal(Locale::from(tag.clone()).into())
        .expect("CLDR cardinal rules");
    let mut messages = BTreeMap::new();
    for entry in resource.body {
        let message = match entry {
            Entry::Message(message) => message,
            Entry::Comment(_) | Entry::GroupComment(_) | Entry::ResourceComment(_) => continue,
            _ => panic!("{} [{tag}]: expected a message or comment", path.display()),
        };
        let key = message.id.name;
        let bad = |reason: &str| panic!("{} [{tag}] {key}: {reason}", path.display());
        assert!(
            message.attributes.is_empty(),
            "{} [{tag}] {key}: attributes are unsupported",
            path.display()
        );
        let value = message
            .value
            .unwrap_or_else(|| panic!("{} [{tag}] {key}: missing value", path.display()));
        let text = match key {
            "gate-version" => {
                if !uses_variable(&value, "version") {
                    bad("expected the $version variable");
                }
                Message::plain("")
            }
            "folder-unread" => {
                if !plural_pattern(&value, &plurals) {
                    bad("expected $plural with CLDR categories and $count in each variant");
                }
                Message::plain("")
            }
            _ if is_ui(key) => ui_message(&value, &plurals).unwrap_or_else(|| {
                panic!("{} [{tag}] {key}: expected text, named variables or CLDR count variants", path.display())
            }),
            _ => match value.elements.as_slice() {
                [PatternElement::TextElement { value }] if !value.trim().is_empty() => Message::plain(value),
                _ => panic!("{} [{tag}] {key}: expected plain text", path.display()),
            },
        };
        if messages.insert(key, text).is_some() {
            bad("duplicate message key");
        }
    }
    for key in ["gate-version", "folder-unread"] {
        assert!(
            messages.contains_key(key),
            "{} [{tag}]: missing key {key}",
            path.display()
        );
    }
    messages
}

fn is_ui(key: &str) -> bool {
    ["ui-", "web-", "desktop-", "operator-"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

fn validate_templates(catalog: &BTreeMap<&str, Message<'_>>) {
    for name in ["src/account.html", "src/settings.html", "src/http/oauth-wait.html", "../../web/index.html"] {
        println!("cargo:rerun-if-changed={name}");
        let template = read(Path::new(name));
        for tail in template.split("{{").skip(1) {
            let Some((key, _)) = tail.split_once("}}") else { continue };
            if is_ui(key) {
                assert!(
                    catalog.get(key).is_some_and(|message| {
                        let (plural, variables) = message.contract();
                        !plural && variables.is_empty()
                    }),
                    "{name}: expected static UI message {key}",
                );
            }
        }
    }
}

enum Message<'a> {
    Text { value: String, variables: BTreeSet<&'a str> },
    Plural { variants: Vec<(&'a str, String)>, variables: BTreeSet<&'a str> },
}

impl<'a> Message<'a> {
    fn plain(value: &str) -> Self {
        Self::Text { value: value.to_owned(), variables: BTreeSet::new() }
    }

    fn static_text(&self) -> &str {
        match self {
            Self::Text { value, variables } if variables.is_empty() => value,
            _ => unreachable!("expected static text"),
        }
    }

    fn contract(&self) -> (bool, &BTreeSet<&'a str>) {
        match self {
            Self::Text { variables, .. } => (false, variables),
            Self::Plural { variables, .. } => (true, variables),
        }
    }
}

fn ui_pattern<'a>(pattern: &Pattern<&'a str>) -> Option<(String, BTreeSet<&'a str>)> {
    let mut value = String::new();
    let mut variables = BTreeSet::new();
    for element in &pattern.elements {
        match element {
            PatternElement::TextElement { value: text } => value.push_str(text),
            PatternElement::Placeable {
                expression: Expression::Inline(InlineExpression::VariableReference { id }),
            } => {
                variables.insert(id.name);
                write!(value, "{{${}}}", id.name).unwrap();
            }
            _ => return None,
        }
    }
    (!value.trim().is_empty()).then_some((value, variables))
}

fn ui_message<'a>(pattern: &Pattern<&'a str>, rules: &PluralRules) -> Option<Message<'a>> {
    let [PatternElement::Placeable {
        expression: Expression::Select {
            selector: InlineExpression::VariableReference { id },
            variants,
        },
    }] = pattern.elements.as_slice()
    else {
        let (value, variables) = ui_pattern(pattern)?;
        return Some(Message::Text { value, variables });
    };
    if id.name != "plural" {
        return None;
    }
    let mut categories: BTreeSet<_> = rules.categories().map(|category| category as u8).collect();
    let mut branches = Vec::new();
    let mut contract = None;
    for variant in variants {
        let VariantKey::Identifier { name } = variant.key else { return None };
        let category = PluralCategory::get_for_cldr_string(name)?;
        let (value, variables) = ui_pattern(&variant.value)?;
        if variant.default != (category == PluralCategory::Other)
            || !categories.remove(&(category as u8))
            || !variables.contains("count")
            || contract.as_ref().is_some_and(|expected| expected != &variables)
        {
            return None;
        }
        contract = Some(variables);
        branches.push((name, value));
    }
    categories.is_empty().then_some(Message::Plural { variants: branches, variables: contract? })
}

fn uses_variable(pattern: &Pattern<&str>, expected: &str) -> bool {
    let mut found = false;
    for element in &pattern.elements {
        match element {
            PatternElement::Placeable {
                expression: Expression::Inline(InlineExpression::VariableReference { id }),
            } if id.name == expected => found = true,
            PatternElement::TextElement { .. } => {}
            _ => return false,
        }
    }
    found
}

fn plural_pattern(pattern: &Pattern<&str>, rules: &PluralRules) -> bool {
    let [
        PatternElement::Placeable {
            expression:
                Expression::Select {
                    selector: InlineExpression::VariableReference { id },
                    variants,
                },
        },
    ] = pattern.elements.as_slice()
    else {
        return false;
    };
    let expected: BTreeSet<_> = rules.categories().map(|category| category as u8).collect();
    let mut actual = BTreeSet::new();
    id.name == "plural"
        && variants.iter().all(|variant| {
            let VariantKey::Identifier { name } = variant.key else {
                return false;
            };
            PluralCategory::get_for_cldr_string(name).is_some_and(|category| {
                variant.default == (category == PluralCategory::Other)
                    && actual.insert(category as u8)
                    && uses_variable(&variant.value, "count")
            })
        })
        && actual == expected
}
