use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use git2::{BranchType, DiffFormat, Oid, Repository, Sort};

use crate::model::{ChangedFile, CommitDetails, CommitItem, PatchFile, PatchLine};

pub struct GitRepo {
    repo: Repository,
    pub workdir: PathBuf,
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
    ) -> Result<Vec<CommitItem>> {
        let refs_map = self.reference_map()?;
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

        let mut out = Vec::with_capacity(limit);
        for (idx, oid_result) in walk.enumerate() {
            if idx < skip {
                continue;
            }
            if out.len() >= limit {
                break;
            }
            let oid = oid_result?;
            let commit = self.repo.find_commit(oid)?;
            out.push(
                self.to_commit_summary(&commit, refs_map.get(&oid).cloned().unwrap_or_default()),
            );
        }

        Ok(out)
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
