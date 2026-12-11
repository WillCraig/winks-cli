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

/// Column positions picked out of a header line (`slug_idx`, `target_idx`,
/// and the header's column count, which data rows must match).
struct HeaderColumns {
    slug: usize,
    target_url: usize,
    count: usize,
}

fn parse_tsv(text: &str) -> Result<Vec<ImportSource>, Error> {
    let mut rows = Vec::new();
    let mut header: Option<HeaderColumns> = None;
    let mut saw_first_line = false;
    for (offset, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        // `list --output plain` starts with `total=`/`returned=` summary
        // lines (and `stats` plain adds `total_clicks=`/`matched=`) before
        // its TSV header; skip them so that output feeds straight back in.
        if !saw_first_line && is_summary_line(line) {
            continue;
        }
        if !saw_first_line {
            saw_first_line = true;
            if let Some(columns) = header_columns(line)? {
                header = Some(columns);
                continue;
            }
        }
        rows.push(parse_tsv_line(offset + 1, line, header.as_ref())?);
    }
    Ok(rows)
}

fn is_summary_line(line: &str) -> bool {
    let trimmed = line.trim();
    ["total=", "returned=", "total_clicks=", "matched="]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

/// A header names both `slug` and `targetURL` somewhere in its columns, in
/// any position, so the seven-column plain list output works as well as the
/// two-column form. A first line naming only one of them is a malformed
/// header, not a data row.
fn header_columns(line: &str) -> Result<Option<HeaderColumns>, Error> {
    let columns: Vec<&str> = line.split('\t').map(str::trim).collect();
    let slug = columns.iter().position(|column| *column == "slug");
    let target_url = columns.iter().position(|column| *column == "targetURL");
    match (slug, target_url) {
        (Some(slug), Some(target_url)) => Ok(Some(HeaderColumns {
            slug,
            target_url,
            count: columns.len(),
        })),
        (None, None) => Ok(None),
        _ => Err(Error::validation(
            "Import header must contain slug and targetURL columns separated by tabs.",
        )),
    }
}

fn parse_tsv_line(
    line_number: usize,
    line: &str,
    header: Option<&HeaderColumns>,
) -> Result<ImportSource, Error> {
    let columns: Vec<&str> = line.split('\t').collect();
    let (slug, target_url) = match header {
        Some(header) => {
            if columns.len() != header.count {
                return Err(Error::validation(format!(
                    "Import line {line_number} must have {} tab-separated columns matching the header (slug and targetURL).",
                    header.count
                )));
            }
            (
                columns[header.slug].trim(),
                columns[header.target_url].trim(),
            )
        }
        None => {
            if columns.len() != 2 {
                return Err(Error::validation(format!(
                    "Import line {line_number} must be slug and targetURL separated by a tab."
                )));
            }
            (columns[0].trim(), columns[1].trim())
        }
    };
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
    fn plain_list_output_round_trips_into_import() {
        // Exactly what `list --output plain` emits (see `links_tsv` and
        // `ListView::plain` in output.rs): two summary lines, the
        // seven-column header, then one row per link.
        let text = "total=2\n\
            returned=2\n\
            id\tslug\ttargetURL\tshortURL\tcreatedAt\tclickCount\texpiresAt\n\
            550E8400-E29B-41D4-A716-446655440000\tdocs\thttps://example.com/docs\thttps://willc.pro/docs\t2026-01-02T03:04:05Z\t4\t\n\
            550E8400-E29B-41D4-A716-446655440001\talpha\thttps://example.com/alpha\thttps://willc.pro/alpha\t2026-01-03T03:04:05Z\t0\t2027-01-01T00:00:00Z\n";
        let rows = parse_import(text).unwrap();
        assert_eq!(
            rows,
            vec![
                ImportSource {
                    slug: Some("docs".into()),
                    target_url: "https://example.com/docs".into(),
                },
                ImportSource {
                    slug: Some("alpha".into()),
                    target_url: "https://example.com/alpha".into(),
                },
            ]
        );
    }

    #[test]
    fn two_column_tsv_still_works_positionally() {
        // No header at all: the original form stays the fallback.
        let rows =
            parse_import("docs\thttps://example.com/docs\n\thttps://example.com/generated\n")
                .unwrap();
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
        // A reordered two-column header picks columns out by name too.
        let rows = parse_import("targetURL\tslug\nhttps://example.com/docs\tdocs\n").unwrap();
        assert_eq!(rows[0].slug.as_deref(), Some("docs"));
        assert_eq!(rows[0].target_url, "https://example.com/docs");
    }

    #[test]
    fn header_rows_must_match_the_header_width() {
        let text = "id\tslug\ttargetURL\n1\tdocs\n";
        assert!(parse_import(text).unwrap_err().message.contains("tab"));
        let text = "id\tslug\ttargetURL\n1\tdocs\thttps://example.com/docs\textra\n";
        assert!(parse_import(text).unwrap_err().message.contains("tab"));
        // A header naming only one of the two columns is malformed.
        assert!(
            parse_import("id\tslug\tcreatedAt\n1\tdocs\t2026-01-01T00:00:00Z\n")
                .unwrap_err()
                .message
                .contains("header")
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
