use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{Datelike, Duration, NaiveDate};
use git2::{BranchType, DiffFormat, Oid, Repository, Sort, build::CheckoutBuilder};

use crate::model::{ChangedFile, CommitDetails, CommitItem, PatchFile, PatchLine};

pub struct GitRepo {
    repo: Repository,
    pub workdir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct BranchEntry {
    pub name: String,
    pub is_remote: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ContributorActivity {
    pub author: String,
    pub email: String,
    pub commits: usize,
    pub weekly_commits: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct ContributorsSnapshot {
    pub week_starts: Vec<String>,
    pub weekly_totals: Vec<u32>,
    pub contributors: Vec<ContributorActivity>,
    pub total_commits: usize,
    pub analyzed_commits: usize,
    pub truncated: bool,
}

impl GitRepo {
    pub fn open(path: Option<&Path>) -> Result<Self> {
        let repo = match path {
            Some(p) => Repository::discover(p)
                .with_context(|| format!("Failed to open git repository from {}", p.display()))?,
            None => Repository::discover(".").context("Not inside a git repository")?,
        };

        let workdir = repo
            .workdir()
            .or_else(|| repo.path().parent())
            .map(Path::to_path_buf)
            .context("Unable to resolve repository path")?;

        Ok(Self { repo, workdir })
    }

    pub fn load_commits(
        &self,
        branch: Option<&str>,
        skip: usize,
        limit: usize,
        filter: Option<&crate::model::CommitFilter>,
    ) -> Result<Vec<CommitItem>> {
        let refs_map = self.reference_map()?;
        let mut walk = self.repo.revwalk().context("Failed to create revwalk")?;
        walk.set_sorting(Sort::TIME | Sort::TOPOLOGICAL)?;

        if let Some(branch_name) = branch {
            if let Ok(b) = self.repo.find_branch(branch_name, BranchType::Local) {
                let target = b
                    .into_reference()
                    .target()
                    .context("Branch has no target")?;
                walk.push(target)?;
            } else {
                walk.push_head().ok();
            }
        } else {
            walk.push_head().ok();
        }

        let mut out = Vec::with_capacity(limit);
        let mut skipped = 0;

        for oid_result in walk {
            let oid = oid_result?;
            let commit = self.repo.find_commit(oid)?;

            if let Some(f) = filter {
                if !self.matches_filter_at_load(&commit, f)? {
                    continue;
                }
            }

            if skipped < skip {
                skipped += 1;
                continue;
            }

            out.push(
                self.to_commit_summary(&commit, refs_map.get(&oid).cloned().unwrap_or_default()),
            );

            if out.len() >= limit {
                break;
            }
        }

        Ok(out)
    }

    fn matches_filter_at_load(
        &self,
        commit: &git2::Commit<'_>,
        filter: &crate::model::CommitFilter,
    ) -> Result<bool> {
        if let Some(author) = filter.author.as_deref() {
            let author = author.to_lowercase();
            let sig = commit.author();
            let name = sig.name().unwrap_or_default().to_lowercase();
            let email = sig.email().unwrap_or_default().to_lowercase();
            if !name.contains(&author) && !email.contains(&author) {
                return Ok(false);
            }
        }

        if let Some(query) = filter.query.as_deref() {
            let query = query.to_lowercase();
            let summary = commit.summary().unwrap_or_default().to_lowercase();
            if !summary.contains(&query) {
                return Ok(false);
            }
        }

        if let Some(path_filter) = filter.path.as_deref() {
            let tree = commit.tree()?;
            let parent_tree = if commit.parent_count() > 0 {
                Some(commit.parent(0)?.tree()?)
            } else {
                None
            };
            let diff = self
                .repo
                .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None)?;

            let mut matched = false;
            diff.foreach(
                &mut |delta, _| {
                    if let Some(path) = pick_delta_path(&delta) {
                        if path.to_lowercase().contains(path_filter) {
                            matched = true;
                            return false; // stop iteration
                        }
                    }
                    true
                },
                None,
                None,
                None,
            )?;
            if !matched {
                return Ok(false);
            }
        }

        // since/until are handled in the model/app layer for simplicity of parsing,
        // but could be added here too.

        Ok(true)
    }

    pub fn current_branch(&self) -> Result<Option<String>> {
        let head = self.repo.head().context("Failed to read HEAD")?;
        if !head.is_branch() {
            return Ok(None);
        }
        Ok(head.shorthand().map(|s| s.to_string()))
    }

    pub fn list_branches(&self, include_remote: bool) -> Result<Vec<BranchEntry>> {
        let mut out = Vec::new();
        let locals = self
            .repo
            .branches(Some(BranchType::Local))
            .context("Failed to list local branches")?;

        for branch in locals {
            let (branch, _) = branch?;
            if let Some(name) = branch.name().context("Invalid branch name")? {
                out.push(BranchEntry {
                    name: name.to_string(),
                    is_remote: false,
                });
            }
        }

        if include_remote {
            let remotes = self
                .repo
                .branches(Some(BranchType::Remote))
                .context("Failed to list remote branches")?;
            for branch in remotes {
                let (branch, _) = branch?;
                if let Some(name) = branch.name().context("Invalid remote branch name")? {
                    if name.ends_with("/HEAD") {
                        continue;
                    }
                    out.push(BranchEntry {
                        name: name.to_string(),
                        is_remote: true,
                    });
                }
            }
        }

        out.sort_by(|a, b| {
            a.is_remote
                .cmp(&b.is_remote)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(out)
    }

    pub fn checkout_branch(&self, branch_name: &str) -> Result<()> {
        let reference = format!("refs/heads/{branch_name}");
        self.repo
            .find_branch(branch_name, BranchType::Local)
            .with_context(|| format!("Branch not found: {branch_name}"))?;
        self.repo
            .set_head(&reference)
            .with_context(|| format!("Failed to set HEAD to {branch_name}"))?;

        let mut checkout = CheckoutBuilder::new();
        checkout.safe();
        self.repo
            .checkout_head(Some(&mut checkout))
            .with_context(|| format!("Failed to checkout branch {branch_name}"))?;
        Ok(())
    }

    pub fn checkout_remote_branch(&self, remote_name: &str) -> Result<String> {
        let remote = self
            .repo
            .find_branch(remote_name, BranchType::Remote)
            .with_context(|| format!("Remote branch not found: {remote_name}"))?;
        let commit = remote
            .get()
            .peel_to_commit()
            .with_context(|| format!("Remote branch has no commit target: {remote_name}"))?;

        let local_name = remote_name
            .split_once('/')
            .map(|(_, tail)| tail)
            .unwrap_or(remote_name)
            .to_string();

        if self
            .repo
            .find_branch(&local_name, BranchType::Local)
            .is_err()
        {
            let mut local = self
                .repo
                .branch(&local_name, &commit, false)
                .with_context(|| format!("Failed to create local branch {local_name}"))?;
            local
                .set_upstream(Some(remote_name))
                .with_context(|| format!("Failed to track upstream {remote_name}"))?;
        }

        self.checkout_branch(&local_name)?;
        Ok(local_name)
    }

    pub fn load_contributors_snapshot(&self, branch: Option<&str>) -> Result<ContributorsSnapshot> {
        const MAX_ANALYZED_COMMITS: usize = 15_000;

        let mut walk = self.repo.revwalk().context("Failed to create revwalk")?;
        walk.set_sorting(Sort::TIME | Sort::TOPOLOGICAL)?;

        if let Some(branch_name) = branch {
            let b = self
                .repo
                .find_branch(branch_name, BranchType::Local)
                .with_context(|| format!("Branch not found: {branch_name}"))?;
            let target = b
                .into_reference()
                .target()
                .with_context(|| format!("Branch has no target: {branch_name}"))?;
            walk.push(target)?;
        } else {
            walk.push_head().context("Failed to read HEAD")?;
        }

        #[derive(Default)]
        struct Acc {
            author: String,
            email: String,
            commits: usize,
            weekly: HashMap<NaiveDate, u32>,
        }

        let mut global_weekly: HashMap<NaiveDate, u32> = HashMap::new();
        let mut by_author: HashMap<String, Acc> = HashMap::new();
        let mut min_week: Option<NaiveDate> = None;
        let mut max_week: Option<NaiveDate> = None;
        let mut total_commits = 0usize;
        let mut analyzed_commits = 0usize;
        let mut truncated = false;

        for oid in walk {
            if analyzed_commits >= MAX_ANALYZED_COMMITS {
                truncated = true;
                break;
            }
            let commit = self.repo.find_commit(oid?)?;
            if commit.parent_count() > 1 {
                continue;
            }
            analyzed_commits += 1;

            let Some(week_start) = week_start_utc(commit.time().seconds()) else {
                continue;
            };
            min_week = Some(min_week.map_or(week_start, |d| d.min(week_start)));
            max_week = Some(max_week.map_or(week_start, |d| d.max(week_start)));
            *global_weekly.entry(week_start).or_insert(0) += 1;
            total_commits += 1;

            let author_sig = commit.author();
            let author = author_sig.name().unwrap_or("unknown").to_string();
            let email = author_sig.email().unwrap_or("unknown").to_string();
            let key = format!("{author}<{email}>");
            let acc = by_author.entry(key).or_insert_with(|| Acc {
                author: author.clone(),
                email: email.clone(),
                ..Acc::default()
            });
            acc.commits += 1;
            *acc.weekly.entry(week_start).or_insert(0) += 1;
        }

        let (Some(start), Some(end)) = (min_week, max_week) else {
            return Ok(ContributorsSnapshot::default());
        };

        let mut axis = Vec::new();
        let mut at = start;
        while at <= end {
            axis.push(at);
            at += Duration::days(7);
        }

        let week_starts = axis
            .iter()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .collect::<Vec<_>>();
        let weekly_totals = axis
            .iter()
            .map(|d| *global_weekly.get(d).unwrap_or(&0))
            .collect::<Vec<_>>();

        let mut contributors = by_author
            .into_values()
            .map(|acc| ContributorActivity {
                author: acc.author,
                email: acc.email,
                commits: acc.commits,
                weekly_commits: axis
                    .iter()
                    .map(|d| *acc.weekly.get(d).unwrap_or(&0))
                    .collect::<Vec<_>>(),
            })
            .collect::<Vec<_>>();
        contributors.sort_by(|a, b| {
            b.commits
                .cmp(&a.commits)
                .then_with(|| a.author.cmp(&b.author))
        });

        Ok(ContributorsSnapshot {
            week_starts,
            weekly_totals,
            contributors,
            total_commits,
            analyzed_commits,
            truncated,
        })
    }

    pub fn load_commit_details(&self, hash: &str) -> Result<CommitDetails> {
        const PATCH_LINE_LIMIT: usize = 1400;

        let oid = Oid::from_str(hash).with_context(|| format!("Invalid commit hash: {hash}"))?;
        let commit = self
            .repo
            .find_commit(oid)
            .with_context(|| format!("Commit not found: {hash}"))?;

        let tree = commit.tree()?;
        let parent_tree = if commit.parent_count() > 0 {
            Some(commit.parent(0)?.tree()?)
        } else {
            None
        };

        let diff = self
            .repo
            .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None)?;
        let stats = diff.stats()?;

        let mut files = Vec::new();
        diff.foreach(
            &mut |delta, _| {
                if let Some(path) = pick_delta_path(&delta) {
                    files.push(ChangedFile { path });
                }
                true
            },
            None,
            None,
            None,
        )?;

        let mut patch_files: Vec<PatchFile> = Vec::new();
        let mut file_idx: HashMap<String, usize> = HashMap::new();
        let mut patch_line_count = 0usize;
        diff.print(DiffFormat::Patch, |delta, _hunk, line| {
            let path = patch_path_from_delta(delta);
            let idx = if let Some(idx) = file_idx.get(&path) {
                *idx
            } else {
                let idx = patch_files.len();
                patch_files.push(PatchFile {
                    path: path.clone(),
                    additions: 0,
                    deletions: 0,
                    lines: Vec::new(),
                });
                file_idx.insert(path, idx);
                idx
            };

            if patch_line_count < PATCH_LINE_LIMIT {
                let origin = line.origin();
                let text = String::from_utf8_lossy(line.content())
                    .trim_end_matches('\n')
                    .to_string();

                if origin == '+' {
                    patch_files[idx].additions += 1;
                } else if origin == '-' {
                    patch_files[idx].deletions += 1;
                }

                patch_files[idx].lines.push(PatchLine {
                    old_lineno: line.old_lineno(),
                    new_lineno: line.new_lineno(),
                    origin,
                    text,
                    highlighted: Default::default(),
                });
            }
            patch_line_count += 1;
            true
        })?;

        Ok(CommitDetails {
            files,
            insertions: stats.insertions(),
            deletions: stats.deletions(),
            patch_files,
            patch_truncated: patch_line_count > PATCH_LINE_LIMIT,
        })
    }

    fn to_commit_summary(&self, commit: &git2::Commit<'_>, refs: Vec<String>) -> CommitItem {
        let hash = commit.id().to_string();
        let short_hash = hash.chars().take(8).collect::<String>();
        let summary = commit.summary().unwrap_or("<no message>").to_string();
        let body = commit.body().unwrap_or("").trim().to_string();
        let author_sig = commit.author();
        let author = author_sig.name().unwrap_or("unknown").to_string();
        let email = author_sig.email().unwrap_or("unknown").to_string();
        let timestamp = commit.time().seconds();
        let relative_date = relative_time(timestamp);

        CommitItem {
            hash,
            short_hash,
            summary,
            body,
            author,
            email,
            timestamp,
            relative_date,
            refs,
            details: None,
            details_error: None,
        }
    }

    fn reference_map(&self) -> Result<HashMap<Oid, Vec<String>>> {
        let mut out: HashMap<Oid, Vec<String>> = HashMap::new();
        let refs = self.repo.references()?;
        for rf in refs.flatten() {
            if let Some(oid) = rf.target()
                && let Some(name) = rf.shorthand()
            {
                out.entry(oid).or_default().push(name.to_string());
            }
        }
        Ok(out)
    }

    pub fn load_oldest_commit_timestamp(&self) -> Result<Option<i64>> {
        let mut walk = self.repo.revwalk().context("Failed to create revwalk")?;
        walk.set_sorting(Sort::TIME | Sort::REVERSE)?;
        walk.push_head().ok();
        if let Some(oid) = walk.next() {
            let commit = self.repo.find_commit(oid?)?;
            return Ok(Some(commit.time().seconds()));
        }
        Ok(None)
    }
}

fn pick_delta_path(delta: &git2::DiffDelta<'_>) -> Option<String> {
    delta
        .new_file()
        .path()
        .or_else(|| delta.old_file().path())
        .map(|p| p.display().to_string())
}

fn patch_path_from_delta(delta: git2::DiffDelta<'_>) -> String {
    delta
        .new_file()
        .path()
        .or_else(|| delta.old_file().path())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<unknown>".to_string())
}

fn relative_time(timestamp: i64) -> String {
    let now = chrono::Utc::now().timestamp();
    let delta = now.saturating_sub(timestamp);

    match delta {
        0..=59 => format!("{delta}s ago"),
        60..=3599 => format!("{}m ago", delta / 60),
        3600..=86_399 => format!("{}h ago", delta / 3600),
        86_400..=2_592_000 => format!("{}d ago", delta / 86_400),
        2_592_001..=31_536_000 => format!("{}mo ago", delta / 2_592_000),
        _ => format!("{}y ago", delta / 31_536_000),
    }
}

fn week_start_utc(timestamp: i64) -> Option<NaiveDate> {
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp(timestamp, 0)?;
    let date = dt.date_naive();
    let weekday = date.weekday().num_days_from_monday() as i64;
    Some(date - Duration::days(weekday))
}
