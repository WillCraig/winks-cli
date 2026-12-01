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
    pub min_clicks: Option<i64>,
    pub max_clicks: Option<i64>,
    pub sort: SortKey,
    pub order: SortOrder,
    pub limit: Option<usize>,
}

/// Filters for `stats` when no link argument is given.
///
/// `sort` and `order` are optional so an unfiltered `stats` keeps the server's
/// order. `total_clicks` is summed after the click window and before `limit`.
#[derive(Debug, Clone)]
pub struct StatsQuery {
    pub min_clicks: Option<i64>,
    pub max_clicks: Option<i64>,
    pub sort: Option<SortKey>,
    pub order: Option<SortOrder>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsListed {
    pub total_clicks: i64,
    pub matched: usize,
    pub links: Vec<Link>,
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
    retain_click_bounds(&mut links, query.min_clicks, query.max_clicks);
    links.sort_by(|left, right| compare_links(left, right, query.sort, query.order));
    let total = links.len();
    if let Some(limit) = query.limit {
        links.truncate(limit);
    }
    Listed { total, links }
}

pub fn apply_stats_query(mut links: Vec<Link>, query: &StatsQuery) -> StatsListed {
    retain_click_bounds(&mut links, query.min_clicks, query.max_clicks);
    match (query.sort, query.order) {
        (Some(sort), order) => {
            let order = order.unwrap_or_else(|| sort.default_order());
            links.sort_by(|left, right| compare_links(left, right, sort, order));
        }
        (None, Some(order)) => {
            links.sort_by(|left, right| compare_links(left, right, SortKey::Created, order));
        }
        (None, None) => {}
    }
    let total_clicks = links
        .iter()
        .fold(0i64, |sum, link| sum.saturating_add(link.click_count));
    let matched = links.len();
    if let Some(limit) = query.limit {
        links.truncate(limit);
    }
    StatsListed {
        total_clicks,
        matched,
        links,
    }
}

fn retain_click_bounds(links: &mut Vec<Link>, min_clicks: Option<i64>, max_clicks: Option<i64>) {
    if let Some(min_clicks) = min_clicks {
        links.retain(|link| link.click_count >= min_clicks);
    }
    if let Some(max_clicks) = max_clicks {
        links.retain(|link| link.click_count <= max_clicks);
    }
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
            expires_at: None,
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
            min_clicks: None,
            max_clicks: None,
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
            min_clicks: None,
            max_clicks: None,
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
            min_clicks: None,
            max_clicks: None,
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
            min_clicks: None,
            max_clicks: None,
            sort: SortKey::Created,
            order: SortOrder::Asc,
            limit: None,
        };
        let listed = apply_list_query(links, &query);
        assert_eq!(created_key(&listed.links[0]).0, 0);
        assert_eq!(listed.links[0].id, "B");
        assert_eq!(listed.links[1].id, "A");
    }

    #[test]
    fn click_thresholds_apply_before_limit() {
        let query = ListQuery {
            slug: None,
            target: None,
            min_clicks: Some(4),
            max_clicks: Some(5),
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
    fn max_clicks_excludes_higher_counts() {
        let query = ListQuery {
            slug: None,
            target: None,
            min_clicks: None,
            max_clicks: Some(1),
            sort: SortKey::Slug,
            order: SortOrder::Asc,
            limit: None,
        };
        let slugs: Vec<_> = listed_slugs(&query);
        assert_eq!(slugs, ["beta"]);
    }

    #[test]
    fn stats_query_sums_clicks_before_limit_and_keeps_server_order() {
        let query = StatsQuery {
            min_clicks: Some(4),
            max_clicks: None,
            sort: None,
            order: None,
            limit: Some(1),
        };
        let listed = apply_stats_query(sample(), &query);
        assert_eq!(listed.total_clicks, 10);
        assert_eq!(listed.matched, 2);
        assert_eq!(listed.links.len(), 1);
        assert_eq!(listed.links[0].slug, "Alpha");
    }

    #[test]
    fn stats_query_sorts_only_when_asked() {
        let query = StatsQuery {
            min_clicks: None,
            max_clicks: None,
            sort: Some(SortKey::Slug),
            order: None,
            limit: None,
        };
        let listed = apply_stats_query(sample(), &query);
        let slugs: Vec<_> = listed.links.iter().map(|link| link.slug.as_str()).collect();
        assert_eq!(slugs, ["Alpha", "alpine", "beta"]);
        assert_eq!(listed.total_clicks, 11);
    }

    #[test]
    fn stats_order_without_sort_uses_created() {
        let query = StatsQuery {
            min_clicks: None,
            max_clicks: None,
            sort: None,
            order: Some(SortOrder::Asc),
            limit: None,
        };
        let listed = apply_stats_query(sample(), &query);
        let ids: Vec<_> = listed.links.iter().map(|link| link.id.as_str()).collect();
        assert_eq!(ids, ["C", "B", "A"]);
    }

    fn listed_slugs(query: &ListQuery) -> Vec<String> {
        apply_list_query(sample(), query)
            .links
            .into_iter()
            .map(|link| link.slug)
            .collect()
    }
}
