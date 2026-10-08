use std::cmp::Ordering;

use chrono::DateTime;
use clap::ValueEnum;

use crate::model::Link;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortKey {
    Created,
    Clicks,
    Slug,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortKey {
    pub fn default_order(self) -> SortOrder {
        match self {
            Self::Created | Self::Clicks => SortOrder::Desc,
            Self::Slug | Self::Target => SortOrder::Asc,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListQuery {
    pub slug: Option<String>,
    pub target: Option<String>,
    pub sort: SortKey,
    pub order: SortOrder,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub total: usize,
    pub links: Vec<Link>,
}

pub fn apply_list_query(mut links: Vec<Link>, query: &ListQuery) -> Listed {
    if let Some(slug) = &query.slug {
        links.retain(|link| link.slug.contains(slug));
    }
    if let Some(target) = &query.target {
        let needle = target.to_lowercase();
        links.retain(|link| link.target_url.to_lowercase().contains(&needle));
    }
    links.sort_by(|left, right| compare_links(left, right, query.sort, query.order));
    let total = links.len();
    if let Some(limit) = query.limit {
        links.truncate(limit);
    }
    Listed { total, links }
}

fn compare_links(left: &Link, right: &Link, sort: SortKey, order: SortOrder) -> Ordering {
    let primary = match sort {
        SortKey::Created => created_key(left).cmp(&created_key(right)),
        SortKey::Clicks => left.click_count.cmp(&right.click_count),
        SortKey::Slug => left.slug.cmp(&right.slug),
        SortKey::Target => left.target_url.cmp(&right.target_url),
    };
    let primary = match order {
        SortOrder::Asc => primary,
        SortOrder::Desc => primary.reverse(),
    };
    primary.then_with(|| left.id.cmp(&right.id))
}

fn created_key(link: &Link) -> (i8, i64, String) {
    match DateTime::parse_from_rfc3339(&link.created_at) {
        Ok(parsed) => {
            let nanos = parsed
                .timestamp_nanos_opt()
                .unwrap_or_else(|| parsed.timestamp_micros().saturating_mul(1_000));
            (0, nanos, link.id.clone())
        }
        Err(_) => (1, 0, link.created_at.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(id: &str, slug: &str, target: &str, created: &str, clicks: i64) -> Link {
        Link {
            id: id.into(),
            slug: slug.into(),
            target_url: target.into(),
            short_url: format!("https://willc.pro/{slug}"),
            created_at: created.into(),
            click_count: clicks,
        }
    }

    fn sample() -> Vec<Link> {
        vec![
            link(
                "B",
                "beta",
                "https://Example.com/B",
                "2026-01-02T00:00:00Z",
                1,
            ),
            link(
                "A",
                "Alpha",
                "https://example.com/a",
                "2026-01-03T00:00:00Z",
                5,
            ),
            link(
                "C",
                "alpine",
                "https://other.test/a",
                "2026-01-01T00:00:00Z",
                5,
            ),
        ]
    }

    #[test]
    fn filters_sorts_and_limits() {
        let query = ListQuery {
            slug: Some("a".into()),
            target: Some("example.com".into()),
            sort: SortKey::Clicks,
            order: SortOrder::Desc,
            limit: Some(1),
        };
        let listed = apply_list_query(sample(), &query);
        assert_eq!(listed.total, 2);
        assert_eq!(listed.links.len(), 1);
        assert_eq!(listed.links[0].slug, "Alpha");
    }

    #[test]
    fn slug_filter_is_case_sensitive() {
        let query = ListQuery {
            slug: Some("A".into()),
            target: None,
            sort: SortKey::Slug,
            order: SortOrder::Asc,
            limit: None,
        };
        let listed = apply_list_query(sample(), &query);
        let slugs: Vec<_> = listed.links.iter().map(|link| link.slug.as_str()).collect();
        assert_eq!(slugs, ["Alpha"]);
    }

    #[test]
    fn created_sort_parses_rfc3339_and_breaks_ties_by_id() {
        let mut links = sample();
        links.push(link(
            "D",
            "same",
            "https://example.com",
            "2026-01-03T00:00:00.100Z",
            0,
        ));
        let query = ListQuery {
            slug: None,
            target: None,
            sort: SortKey::Created,
            order: SortOrder::Desc,
            limit: None,
        };
        let listed = apply_list_query(links, &query);
        assert_eq!(listed.links[0].id, "D");
        assert_eq!(listed.links[1].id, "A");
        assert_eq!(listed.links.last().unwrap().id, "C");
    }

    #[test]
    fn created_sort_keeps_nanosecond_order() {
        let links = vec![
            link(
                "B",
                "b",
                "https://example.com/b",
                "2026-10-08T16:06:24.848415852Z",
                0,
            ),
            link(
                "A",
                "a",
                "https://example.com/a",
                "2026-10-08T16:06:24.848415853Z",
                0,
            ),
        ];
        let query = ListQuery {
            slug: None,
            target: None,
            sort: SortKey::Created,
            order: SortOrder::Asc,
            limit: None,
        };
        let listed = apply_list_query(links, &query);
        assert_eq!(created_key(&listed.links[0]).0, 0);
        assert_eq!(listed.links[0].id, "B");
        assert_eq!(listed.links[1].id, "A");
    }
}
