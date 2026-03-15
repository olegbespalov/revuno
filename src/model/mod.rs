use std::sync::OnceLock;
use std::time::Duration;

use chrono::Utc;
use ratatui::text::Span;

#[derive(Debug, Clone, Default)]
pub struct CommitFilter {
    pub author: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
    pub path: Option<String>,
    pub query: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ChangedFile {
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct CommitDetails {
    pub files: Vec<ChangedFile>,
    pub insertions: usize,
    pub deletions: usize,
    pub patch_files: Vec<PatchFile>,
    pub patch_truncated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PatchLine {
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub origin: char,
    pub text: String,
    pub highlighted: OnceLock<Vec<Span<'static>>>,
}

#[derive(Debug, Clone, Default)]
pub struct PatchFile {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub lines: Vec<PatchLine>,
}

impl CommitDetails {
    pub fn estimated_rendered_lines(&self) -> usize {
        const CONTEXT_COLLAPSE_MIN: usize = 9;
        const CONTEXT_KEEP: usize = 3;

        let mut total = 6; // top summary lines
        for file in &self.patch_files {
            total += 2; // file header + spacer
            let review_lines = file
                .lines
                .iter()
                .filter(|l| is_review_origin(l.origin))
                .collect::<Vec<_>>();
            let mut i = 0usize;
            while i < review_lines.len() {
                if review_lines[i].origin == ' ' {
                    let start = i;
                    while i < review_lines.len() && review_lines[i].origin == ' ' {
                        i += 1;
                    }
                    let run_len = i - start;
                    if run_len >= CONTEXT_COLLAPSE_MIN {
                        total += CONTEXT_KEEP * 2 + 1;
                    } else {
                        total += run_len;
                    }
                } else {
                    total += 1;
                    i += 1;
                }
            }
        }

        total + usize::from(self.patch_truncated)
    }

    pub fn estimated_raw_lines(&self) -> usize {
        let mut total = 4;
        for file in &self.patch_files {
            total += 2 + file.lines.len();
        }
        total + usize::from(self.patch_truncated)
    }
}

fn is_review_origin(origin: char) -> bool {
    matches!(origin, ' ' | '+' | '-')
}

#[derive(Debug, Clone, Default)]
pub struct CommitItem {
    pub hash: String,
    pub short_hash: String,
    pub summary: String,
    pub body: String,
    pub author: String,
    pub email: String,
    pub timestamp: i64,
    pub relative_date: String,
    pub refs: Vec<String>,
    pub details: Option<CommitDetails>,
    pub details_error: Option<String>,
}

pub fn matches_filter(item: &CommitItem, filter: &CommitFilter) -> bool {
    if let Some(author) = filter.author.as_deref() {
        let author = author.to_lowercase();
        if !item.author.to_lowercase().contains(&author)
            && !item.email.to_lowercase().contains(&author)
        {
            return false;
        }
    }

    if let Some(path) = filter.path.as_deref() {
        let path = path.to_lowercase();
        if let Some(details) = item.details.as_ref() {
            if !details
                .files
                .iter()
                .any(|f| f.path.to_lowercase().contains(&path))
            {
                return false;
            }
        }
        // If details are not loaded, we assume it matches if it's in the list 
        // (because we now filter at load time from Git).
    }

    if let Some(query) = filter.query.as_deref() {
        let q = query.trim();
        let text_hit = fuzzy_match_score(&item.summary, q).is_some()
            || fuzzy_match_score(&item.author, q).is_some()
            || fuzzy_match_score(&item.hash, q).is_some()
            || fuzzy_match_score(&item.short_hash, q).is_some();
        if !text_hit {
            return false;
        }
    }

    if let Some(since) = filter.since.as_deref() {
        match parse_time_expr(since) {
            Some(since_ts) if item.timestamp < since_ts => return false,
            Some(_) => {}
            None => return false,
        }
    }

    if let Some(until) = filter.until.as_deref() {
        match parse_time_expr(until) {
            Some(until_ts) if item.timestamp > until_ts => return false,
            Some(_) => {}
            None => return false,
        }
    }

    true
}

fn fuzzy_match_score(haystack: &str, needle: &str) -> Option<i64> {
    if needle.is_empty() {
        return Some(0);
    }

    let needle_lower = needle.to_lowercase();
    let haystack_lower = haystack.to_lowercase();
    let mut score = 0_i64;
    let mut consecutive_bonus = 0_i64;
    let mut last_match_idx = 0;

    for q in needle_lower.chars() {
        if let Some(i) = haystack_lower[last_match_idx..].find(q) {
            let actual_idx = last_match_idx + i;
            if actual_idx == last_match_idx {
                consecutive_bonus += 4;
            } else {
                consecutive_bonus = 0;
            }
            score += 10 + consecutive_bonus;
            score -= actual_idx as i64;
            last_match_idx = actual_idx + q.len_utf8();
        } else {
            return None;
        }
    }

    Some(score)
}

pub fn parse_filter_input(raw: &str) -> CommitFilter {
    let mut out = CommitFilter::default();
    for token in raw.split_whitespace() {
        if let Some((k, v)) = token.split_once('=') {
            match k {
                "author" => out.author = Some(v.to_string()),
                "since" => out.since = Some(v.to_string()),
                "until" => out.until = Some(v.to_string()),
                "path" => out.path = Some(v.to_string()),
                "query" | "q" => out.query = Some(v.to_string()),
                _ => {}
            }
        }
    }
    out
}

pub fn filter_to_input(filter: &CommitFilter) -> String {
    let mut parts = Vec::new();
    if let Some(v) = &filter.author {
        parts.push(format!("author={v}"));
    }
    if let Some(v) = &filter.since {
        parts.push(format!("since={v}"));
    }
    if let Some(v) = &filter.until {
        parts.push(format!("until={v}"));
    }
    if let Some(v) = &filter.path {
        parts.push(format!("path={v}"));
    }
    if let Some(v) = &filter.query {
        parts.push(format!("query={v}"));
    }
    parts.join(" ")
}

pub fn parse_time_expr(input: &str) -> Option<i64> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(input) {
        return Some(dt.timestamp());
    }

    if let Ok(date) = chrono::NaiveDate::parse_from_str(input, "%Y-%m-%d")
        && let Some(dt) = date.and_hms_opt(0, 0, 0)
    {
        return Some(dt.and_utc().timestamp());
    }

    if let Ok(duration) = humantime::parse_duration(input) {
        let ts = Utc::now().timestamp() - duration.as_secs() as i64;
        return Some(ts);
    }

    let days_suffix = input.strip_suffix('d')?;
    let days: u64 = days_suffix.parse().ok()?;
    let duration = Duration::from_secs(days * 24 * 60 * 60);
    Some(Utc::now().timestamp() - duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filter_bar_values() {
        let f = parse_filter_input("author=alice since=30d until=2025-01-01 path=src query=feat");
        assert_eq!(f.author.as_deref(), Some("alice"));
        assert_eq!(f.since.as_deref(), Some("30d"));
        assert_eq!(f.until.as_deref(), Some("2025-01-01"));
        assert_eq!(f.path.as_deref(), Some("src"));
        assert_eq!(f.query.as_deref(), Some("feat"));
    }

    #[test]
    fn filter_matches_text_query() {
        let item = CommitItem {
            hash: "abcdef123456".to_string(),
            short_hash: "abcdef1".to_string(),
            summary: "feat(api): add list endpoint".to_string(),
            author: "Alice".to_string(),
            email: "alice@example.com".to_string(),
            ..Default::default()
        };
        let filter = CommitFilter {
            query: Some("list endpoint".to_string()),
            ..Default::default()
        };
        assert!(matches_filter(&item, &filter));
    }

    #[test]
    fn filter_matches_fuzzy_query() {
        let item = CommitItem {
            hash: "abcdef123456".to_string(),
            short_hash: "abcdef1".to_string(),
            summary: "feat(api): add list endpoint".to_string(),
            author: "Alice".to_string(),
            email: "alice@example.com".to_string(),
            ..Default::default()
        };
        let filter = CommitFilter {
            query: Some("fapi lst end".to_string()),
            ..Default::default()
        };
        assert!(matches_filter(&item, &filter));
    }
}
