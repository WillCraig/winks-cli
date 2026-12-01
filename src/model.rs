use serde::{Deserialize, Serialize};

/// A link as returned by the Winks API. Field names match the server JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub slug: String,
    #[serde(rename = "targetURL")]
    pub target_url: String,
    #[serde(rename = "shortURL")]
    pub short_url: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "clickCount")]
    pub click_count: i64,
    /// Server deadline. Null when the link does not expire. Absent on an older server.
    #[serde(rename = "expiresAt", default)]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestPreview {
    pub method: &'static str,
    pub path: String,
    pub body: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_json_uses_api_field_names() {
        let link = Link {
            id: "ID".into(),
            slug: "docs".into(),
            target_url: "https://example.com".into(),
            short_url: "https://willc.pro/docs".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            click_count: 3,
            expires_at: None,
        };
        let value = serde_json::to_value(&link).unwrap();
        assert_eq!(value["targetURL"], "https://example.com");
        assert_eq!(value["shortURL"], "https://willc.pro/docs");
        assert_eq!(value["createdAt"], "2026-01-01T00:00:00Z");
        assert_eq!(value["clickCount"], 3);
        assert!(value["expiresAt"].is_null());
        assert!(value.get("target_url").is_none());

        let dated: Link = serde_json::from_value(serde_json::json!({
            "id": "ID",
            "slug": "docs",
            "targetURL": "https://example.com",
            "shortURL": "https://willc.pro/docs",
            "createdAt": "2026-01-01T00:00:00Z",
            "clickCount": 3,
            "expiresAt": "2026-12-31T23:59:59Z",
            "paused": false
        }))
        .unwrap();
        assert_eq!(dated.expires_at.as_deref(), Some("2026-12-31T23:59:59Z"));

        let missing: Link = serde_json::from_str(
            r#"{"id":"ID","slug":"docs","targetURL":"https://example.com","shortURL":"https://willc.pro/docs","createdAt":"2026-01-01T00:00:00Z","clickCount":3}"#,
        )
        .unwrap();
        assert_eq!(missing.expires_at, None);
    }
}
