use std::ops::Range;

use roxmltree::{Document, Node};

use super::language::{Language, of_label};
use super::{Candidate, Entry, Style, is_id_name, is_identifier, is_service_name, is_value_name};
use crate::FormatError;

pub fn read(body: &str) -> Result<Vec<Candidate>, FormatError> {
    let document = Document::parse(body)
        .map_err(|error| FormatError::new(format!("ошибка в XML: {error}")))?;
    let mut walk = Walk {
        body,
        found: Vec::new(),
    };
    walk.visit(document.root_element(), "", None);
    Ok(walk.found)
}

struct Walk<'a> {
    body: &'a str,
    found: Vec<Candidate>,
}

impl Walk<'_> {
    fn visit(&mut self, node: Node<'_, '_>, parent: &str, language: Option<Language>) {
        let tag = node.tag_name().name();
        let language = own_language(node).or(language);
        let path = match (parent, id(node)) {
            ("", None) => tag.to_owned(),
            ("", Some(id)) => format!("{tag}#{id}"),
            (_, None) => format!("{parent}.{tag}"),
            (_, Some(id)) => format!("{parent}.{tag}#{id}"),
        };
        for attribute in node.attributes() {
            let name = attribute.name();
            let label = of_label(name);
            // У атрибутов по умолчанию всё служебное: текст там бывает редко.
            if label.is_none() && !is_value_name(name) {
                continue;
            }
            self.push(
                format!("{path}@{name}"),
                parent,
                attribute.value(),
                attribute.range_value(),
                Style::XmlAttribute,
                label.or(language),
                !is_identifier(attribute.value()),
            );
        }
        if node.children().any(|child| child.is_element()) {
            // Текст вперемешку с тегами остаётся как есть.
            for child in node.children().filter(Node::is_element) {
                self.visit(child, &path, language);
            }
            return;
        }
        let texts: Vec<_> = node.children().filter(Node::is_text).collect();
        let (Some(first), Some(last)) = (texts.first(), texts.last()) else {
            return;
        };
        if node.children().any(|child| !child.is_text()) {
            return;
        }
        let range = first.range().start..last.range().end;
        let text: String = texts.iter().filter_map(Node::text).collect();
        let raw = &self.body[range.clone()];
        let style = if raw.starts_with("<![CDATA[")
            && raw.matches("<![CDATA[").count() == 1
            && raw.ends_with("]]>")
        {
            Style::XmlCdata
        } else {
            Style::XmlText
        };
        let is_id = is_id_name(tag) && has_value_beside(node);
        let is_text = !is_id && !is_service_name(tag) && !is_identifier(&text);
        self.push(path, parent, &text, range, style, language, is_text);
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        key: String,
        section: &str,
        text: &str,
        range: Range<usize>,
        style: Style,
        language: Option<Language>,
        is_text: bool,
    ) {
        self.found.push(Candidate {
            entry: Entry {
                key,
                text: text.to_owned(),
                section: (!section.is_empty()).then(|| section.to_owned()),
                range,
                style,
            },
            language,
            is_text,
            column: None,
        });
    }
}

/// `<en>`, `<Language name="English">`, `<text lang="en">`.
fn own_language(node: Node<'_, '_>) -> Option<Language> {
    let tag = node.tag_name().name();
    let marks = ["lang", "language", "locale", "culture"];
    if let Some(language) = node
        .attributes()
        .filter(|attribute| marks.contains(&attribute.name().to_lowercase().as_str()))
        .find_map(|attribute| of_label(attribute.value()))
    {
        return Some(language);
    }
    if marks.contains(&tag.to_lowercase().as_str()) {
        return node
            .attributes()
            .find_map(|attribute| of_label(attribute.value()));
    }
    of_label(tag)
}

/// Номер строки: атрибут `name="menu_play"` или соседний `<key>menu_play</key>`.
fn id(node: Node<'_, '_>) -> Option<String> {
    let attribute = node
        .attributes()
        .find(|attribute| is_id_name(attribute.name()))
        .map(|attribute| attribute.value().to_owned());
    attribute.or_else(|| {
        node.children()
            .find(|child| child.is_element() && is_id_name(child.tag_name().name()))
            .and_then(|child| child.text())
            .map(|text| text.trim().to_owned())
    })
}

fn has_value_beside(node: Node<'_, '_>) -> bool {
    node.parent().is_some_and(|parent| {
        parent.children().filter(Node::is_element).any(|child| {
            let name = child.tag_name().name();
            is_value_name(name) || of_label(name).is_some()
        })
    })
}
