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
        };
        let value = serde_json::to_value(&link).unwrap();
        assert_eq!(value["targetURL"], "https://example.com");
        assert_eq!(value["shortURL"], "https://willc.pro/docs");
        assert_eq!(value["createdAt"], "2026-01-01T00:00:00Z");
        assert_eq!(value["clickCount"], 3);
        assert!(value.get("target_url").is_none());
    }
}
