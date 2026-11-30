use crate::error::Error;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSource {
    pub slug: Option<String>,
    pub target_url: String,
}

pub fn parse_import(text: &str) -> Result<Vec<ImportSource>, Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_json(trimmed)
    } else {
        parse_tsv(text)
    }
}

fn parse_json(text: &str) -> Result<Vec<ImportSource>, Error> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| Error::validation(format!("Import file is not valid JSON: {err}")))?;
    let links = match &value {
        Value::Array(links) => links,
        Value::Object(map) => match map.get("links") {
            Some(Value::Array(links)) => links,
            Some(_) => return Err(Error::validation("Import JSON `links` must be an array.")),
            None => {
                return Err(Error::validation(
                    "Import JSON must contain a `links` array.",
                ))
            }
        },
        _ => {
            return Err(Error::validation(
                "Import JSON must be a list object or an array of links.",
            ))
        }
    };
    links
        .iter()
        .enumerate()
        .map(|(index, link)| parse_link_value(index, link))
        .collect()
}

fn parse_link_value(index: usize, value: &Value) -> Result<ImportSource, Error> {
    let Some(object) = value.as_object() else {
        return Err(Error::validation(format!(
            "Import row {index} must be an object."
        )));
    };
    let target_url = match object.get("targetURL") {
        Some(Value::String(target)) if !target.is_empty() => target.clone(),
        Some(Value::String(_)) => {
            return Err(Error::validation(format!(
                "Import row {index} needs a targetURL."
            )));
        }
        _ => {
            return Err(Error::validation(format!(
                "Import row {index} needs a string targetURL."
            )));
        }
    };
    let slug = match object.get("slug") {
        None | Some(Value::Null) => None,
        Some(Value::String(slug)) if slug.is_empty() => None,
        Some(Value::String(slug)) => Some(slug.clone()),
        Some(_) => {
            return Err(Error::validation(format!(
                "Import row {index} slug must be a string."
            )));
        }
    };
    Ok(ImportSource { slug, target_url })
}

fn parse_tsv(text: &str) -> Result<Vec<ImportSource>, Error> {
    let mut rows = Vec::new();
    let mut saw_header = false;
    for (offset, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if !saw_header {
            saw_header = true;
            if is_header(line) {
                continue;
            }
        }
        rows.push(parse_tsv_line(offset + 1, line)?);
    }
    Ok(rows)
}

fn is_header(line: &str) -> bool {
    let columns: Vec<&str> = line.split('\t').collect();
    columns.len() == 2 && columns[0].trim() == "slug" && columns[1].trim() == "targetURL"
}

fn parse_tsv_line(line_number: usize, line: &str) -> Result<ImportSource, Error> {
    let columns: Vec<&str> = line.split('\t').collect();
    if columns.len() != 2 {
        return Err(Error::validation(format!(
            "Import line {line_number} must be slug and targetURL separated by a tab."
        )));
    }
    let slug = columns[0].trim();
    let target_url = columns[1].trim();
    if target_url.is_empty() {
        return Err(Error::validation(format!(
            "Import line {line_number} needs a targetURL."
        )));
    }
    Ok(ImportSource {
        slug: if slug.is_empty() {
            None
        } else {
            Some(slug.to_string())
        },
        target_url: target_url.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_json_and_a_bare_array_keep_slug_and_target() {
        let listed = r#"{
            "ok": true,
            "command": "list",
            "links": [
                {
                    "id": "550E8400-E29B-41D4-A716-446655440000",
                    "slug": "docs",
                    "targetURL": "https://example.com/docs",
                    "shortURL": "https://willc.pro/docs",
                    "createdAt": "2026-01-02T03:04:05Z",
                    "clickCount": 4
                },
                {"targetURL": "https://example.com/generated"},
                {"slug": "", "targetURL": "https://example.com/also"},
                {"slug": null, "targetURL": "https://example.com/null-slug"}
            ]
        }"#;
        let rows = parse_import(listed).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].slug.as_deref(), Some("docs"));
        assert_eq!(rows[0].target_url, "https://example.com/docs");
        assert_eq!(rows[1].slug, None);
        assert_eq!(rows[2].slug, None);
        assert_eq!(rows[3].slug, None);

        let bare = r#"[{"slug":"docs","targetURL":"https://example.com/docs"}]"#;
        let rows = parse_import(bare).unwrap();
        assert_eq!(rows[0].slug.as_deref(), Some("docs"));
    }

    #[test]
    fn tsv_allows_a_header_blank_lines_and_an_empty_slug() {
        let text = "\nslug\ttargetURL\n\ndocs\thttps://example.com/docs\n\thttps://example.com/generated\n";
        let rows = parse_import(text).unwrap();
        assert_eq!(
            rows,
            vec![
                ImportSource {
                    slug: Some("docs".into()),
                    target_url: "https://example.com/docs".into(),
                },
                ImportSource {
                    slug: None,
                    target_url: "https://example.com/generated".into(),
                },
            ]
        );
    }

    #[test]
    fn empty_file_has_no_rows() {
        assert!(parse_import("").unwrap().is_empty());
        assert!(parse_import("\n\n").unwrap().is_empty());
        assert!(parse_import("{\"links\":[]}").unwrap().is_empty());
    }

    #[test]
    fn malformed_files_are_validation_errors() {
        assert!(parse_import("{").unwrap_err().message.contains("JSON"));
        assert_eq!(
            parse_import("{\"ok\":true}").unwrap_err().message,
            "Import JSON must contain a `links` array."
        );
        assert_eq!(
            parse_import("{\"links\":{}}").unwrap_err().message,
            "Import JSON `links` must be an array."
        );
        assert_eq!(
            parse_import("{\"links\":[1]}").unwrap_err().message,
            "Import row 0 must be an object."
        );
        assert_eq!(
            parse_import("{\"links\":[{\"slug\":\"docs\"}]}")
                .unwrap_err()
                .message,
            "Import row 0 needs a string targetURL."
        );
        assert_eq!(
            parse_import("{\"links\":[{\"slug\":1,\"targetURL\":\"https://example.com\"}]}")
                .unwrap_err()
                .message,
            "Import row 0 slug must be a string."
        );
        assert!(parse_import("only-one-column")
            .unwrap_err()
            .message
            .contains("tab"));
        assert!(parse_import("docs\thttps://example.com\textra")
            .unwrap_err()
            .message
            .contains("tab"));
        assert!(parse_import("docs\t  \n")
            .unwrap_err()
            .message
            .contains("targetURL"));
    }
}
