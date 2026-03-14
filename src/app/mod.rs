use std::collections::HashSet;
use std::io::{self, Stdout};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::ExecutableCommand;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::actions;
use crate::git::GitRepo;
use crate::model::{CommitFilter, CommitItem, filter_to_input, matches_filter, parse_filter_input};
use crate::ui;

const INITIAL_HISTORY_WINDOW: usize = 300;
const HISTORY_BATCH_SIZE: usize = 500;
const PREFETCH_THRESHOLD: usize = 10;

#[derive(Debug)]
pub struct BootstrapOptions {
    pub repo: Option<PathBuf>,
    pub branch: Option<String>,
    pub filter: CommitFilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
    Filter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffMode {
    Unified,
    Raw,
}

pub struct App {
    repo: GitRepo,
    branch: Option<String>,
    next_skip: usize,
    has_more_commits: bool,
    pub repo_display: String,
    pub commits: Vec<CommitItem>,
    pub filtered_indices: Vec<usize>,
    pub selected: usize,
    pub expanded: bool,
    pub show_help: bool,
    pub input_mode: InputMode,
    pub status_message: Option<String>,
    pub diff_scroll: usize,
    pub diff_mode: DiffMode,

    filter: CommitFilter,
    search_input: String,
    filter_input: String,
}

impl App {
    pub fn bootstrap(opts: BootstrapOptions) -> Result<Self> {
        let repo = GitRepo::open(opts.repo.as_deref())?;
        let mut commits = repo.load_commits(opts.branch.as_deref(), 0, INITIAL_HISTORY_WINDOW)?;
        let has_more_commits = commits.len() == INITIAL_HISTORY_WINDOW;
        let next_skip = commits.len();
        commits.shrink_to_fit();

        let mut app = Self {
            repo_display: repo.workdir.display().to_string(),
            repo,
            branch: opts.branch,
            next_skip,
            has_more_commits,
            commits,
            filtered_indices: Vec::new(),
            selected: 0,
            expanded: false,
            show_help: false,
            input_mode: InputMode::Normal,
            status_message: None,
            diff_scroll: 0,
            diff_mode: DiffMode::Unified,
            search_input: opts.filter.query.clone().unwrap_or_default(),
            filter_input: filter_to_input(&opts.filter),
            filter: opts.filter,
        };
        app.refresh_filtered();
        app.ensure_selected_details_loaded();

        if app.commits.is_empty() {
            app.status_message = Some("No commits found in repository".to_string());
        }

        Ok(app)
    }

    pub fn run(&mut self) -> Result<()> {
        enable_raw_mode().context("Failed to enable raw terminal mode")?;
        let mut stdout = io::stdout();
        stdout
            .execute(EnterAlternateScreen)
            .context("Failed to enter alternate screen")?;

        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        let res = self.event_loop(&mut terminal);

        disable_raw_mode().ok();
        terminal.backend_mut().execute(LeaveAlternateScreen).ok();
        terminal.show_cursor().ok();

        res
    }

    fn event_loop(&mut self, terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
        loop {
            terminal.draw(|f| ui::render(f, self))?;

            if event::poll(Duration::from_millis(120))?
                && let Event::Key(key) = event::read()?
            {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                if self.handle_key(key)? {
                    break;
                }
            }
        }

        Ok(())
    }

    pub fn selected_commit(&self) -> Option<&CommitItem> {
        self.filtered_indices
            .get(self.selected)
            .and_then(|idx| self.commits.get(*idx))
    }

    pub fn commit_list_title(&self) -> String {
        let loaded_suffix = if self.has_more_commits { "+" } else { "" };
        format!(
            " Commits ({}/{}{loaded_suffix}) ",
            self.filtered_indices.len(),
            self.commits.len()
        )
    }

    pub fn project_stats_line(&self) -> String {
        let author_count = self
            .commits
            .iter()
            .map(|c| c.author.as_str())
            .collect::<HashSet<_>>()
            .len();

        let age = self.project_age_label();
        let approx_prefix = if self.has_more_commits { "~" } else { "" };
        let total = format!("{}{approx_prefix}", self.commits.len());

        format!("commits {total} | authors {author_count} | age {age}")
    }

    fn handle_key(&mut self, key: KeyEvent) -> Result<bool> {
        self.status_message = None;
        match self.input_mode {
            InputMode::Normal => self.handle_normal(key),
            InputMode::Search => {
                self.handle_search(key);
                Ok(false)
            }
            InputMode::Filter => {
                self.handle_filter(key);
                Ok(false)
            }
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) -> Result<bool> {
        match key.code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Down | KeyCode::Char('j') => {
                if self.expanded {
                    self.scroll_diff_down(1);
                } else {
                    self.select_next();
                    self.maybe_load_more_commits()?;
                    self.ensure_selected_details_loaded();
                    self.diff_scroll = 0;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.expanded {
                    self.scroll_diff_up(1);
                } else {
                    self.select_prev();
                    self.ensure_selected_details_loaded();
                    self.diff_scroll = 0;
                }
            }
            KeyCode::PageDown => self.scroll_diff_down(20),
            KeyCode::PageUp => self.scroll_diff_up(20),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_diff_down(12)
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_diff_up(12)
            }
            KeyCode::Char('?') => self.show_help = !self.show_help,
            KeyCode::Enter | KeyCode::Tab => self.expanded = !self.expanded,
            KeyCode::Char('/') => {
                self.input_mode = InputMode::Search;
                self.search_input = self.filter.query.clone().unwrap_or_default();
            }
            KeyCode::Char('f') => {
                self.input_mode = InputMode::Filter;
                self.filter_input = filter_to_input(&self.filter);
            }
            KeyCode::Char('m') => {
                self.diff_mode = match self.diff_mode {
                    DiffMode::Unified => DiffMode::Raw,
                    DiffMode::Raw => DiffMode::Unified,
                };
                self.clamp_diff_scroll();
                self.status_message = Some(format!(
                    "diff mode: {}",
                    match self.diff_mode {
                        DiffMode::Unified => "unified",
                        DiffMode::Raw => "raw",
                    }
                ));
            }
            KeyCode::Char('y') => {
                if let Some(commit) = self.selected_commit() {
                    match actions::copy_to_clipboard(&commit.hash) {
                        Ok(()) => {
                            self.status_message = Some(format!("Copied {}", commit.short_hash))
                        }
                        Err(err) => self.status_message = Some(format!("Copy failed: {err}")),
                    }
                }
            }
            _ => {}
        }
        Ok(false)
    }

    fn handle_search(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.input_mode = InputMode::Normal,
            KeyCode::Enter => {
                self.filter.query = if self.search_input.trim().is_empty() {
                    None
                } else {
                    Some(self.search_input.trim().to_string())
                };
                self.refresh_filtered();
                self.ensure_selected_details_loaded();
                self.diff_scroll = 0;
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Backspace => {
                self.search_input.pop();
            }
            KeyCode::Char(c) => self.search_input.push(c),
            _ => {}
        }

        self.status_message = Some(format!("search: {}", self.search_input));
    }

    fn handle_filter(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.input_mode = InputMode::Normal,
            KeyCode::Enter => {
                let mut next = parse_filter_input(&self.filter_input);
                if next.query.is_none() {
                    next.query = self.filter.query.clone();
                }
                self.filter = next;
                self.refresh_filtered();
                self.ensure_selected_details_loaded();
                self.diff_scroll = 0;
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Backspace => {
                self.filter_input.pop();
            }
            KeyCode::Char(c) => self.filter_input.push(c),
            _ => {}
        }

        self.status_message = Some(format!("filter: {}", self.filter_input));
    }

    fn refresh_filtered(&mut self) {
        if self.filter.query.is_some()
            && let Err(err) = self.ensure_all_commit_summaries_loaded()
        {
            self.status_message = Some(format!("search load failed: {err}"));
        }

        if self.filter.path.is_some() {
            self.ensure_all_details_loaded();
        }

        self.filtered_indices = self
            .commits
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| matches_filter(item, &self.filter).then_some(idx))
            .collect();

        if self.filtered_indices.is_empty() {
            self.selected = 0;
            self.status_message = Some("No commits match current filters".to_string());
        } else if self.selected >= self.filtered_indices.len() {
            self.selected = self.filtered_indices.len() - 1;
        }
        self.clamp_diff_scroll();
    }

    fn ensure_selected_details_loaded(&mut self) {
        let Some(commit_idx) = self.filtered_indices.get(self.selected).copied() else {
            return;
        };
        self.ensure_details_for_index(commit_idx);
    }

    fn ensure_all_details_loaded(&mut self) {
        for idx in 0..self.commits.len() {
            self.ensure_details_for_index(idx);
        }
    }

    fn ensure_details_for_index(&mut self, idx: usize) {
        let Some(commit) = self.commits.get(idx) else {
            return;
        };
        if commit.details.is_some() || commit.details_error.is_some() {
            return;
        }

        let hash = commit.hash.clone();
        match self.repo.load_commit_details(&hash) {
            Ok(details) => {
                if let Some(commit) = self.commits.get_mut(idx) {
                    commit.details = Some(details);
                }
            }
            Err(err) => {
                if let Some(commit) = self.commits.get_mut(idx) {
                    commit.details_error = Some(err.to_string());
                }
            }
        }
    }

    fn select_next(&mut self) {
        if self.filtered_indices.is_empty() {
            return;
        }
        self.selected = (self.selected + 1).min(self.filtered_indices.len().saturating_sub(1));
    }

    fn select_prev(&mut self) {
        if self.filtered_indices.is_empty() {
            return;
        }
        self.selected = self.selected.saturating_sub(1);
    }

    fn maybe_load_more_commits(&mut self) -> Result<()> {
        if !self.has_more_commits || self.filtered_indices.is_empty() {
            return Ok(());
        }

        let remaining = self
            .filtered_indices
            .len()
            .saturating_sub(self.selected + 1);
        if remaining > PREFETCH_THRESHOLD {
            return Ok(());
        }

        let next =
            self.repo
                .load_commits(self.branch.as_deref(), self.next_skip, HISTORY_BATCH_SIZE)?;
        if next.is_empty() {
            self.has_more_commits = false;
            return Ok(());
        }

        self.next_skip += next.len();
        if next.len() < HISTORY_BATCH_SIZE {
            self.has_more_commits = false;
        }

        let loaded = next.len();
        self.commits.extend(next);
        self.refresh_filtered();
        self.status_message = Some(format!(
            "Loaded {loaded} more commits ({} total)",
            self.commits.len()
        ));
        self.clamp_diff_scroll();
        Ok(())
    }

    fn ensure_all_commit_summaries_loaded(&mut self) -> Result<()> {
        if !self.has_more_commits {
            return Ok(());
        }

        loop {
            let next = self.repo.load_commits(
                self.branch.as_deref(),
                self.next_skip,
                HISTORY_BATCH_SIZE,
            )?;
            if next.is_empty() {
                self.has_more_commits = false;
                break;
            }

            self.next_skip += next.len();
            if next.len() < HISTORY_BATCH_SIZE {
                self.has_more_commits = false;
            }
            self.commits.extend(next);
        }

        Ok(())
    }

    fn scroll_diff_down(&mut self, lines: usize) {
        self.diff_scroll = (self.diff_scroll + lines).min(self.max_diff_scroll());
    }

    fn scroll_diff_up(&mut self, lines: usize) {
        self.diff_scroll = self.diff_scroll.saturating_sub(lines);
    }

    fn clamp_diff_scroll(&mut self) {
        self.diff_scroll = self.diff_scroll.min(self.max_diff_scroll());
    }

    fn max_diff_scroll(&self) -> usize {
        let Some(commit) = self.selected_commit() else {
            return 0;
        };

        let Some(details) = &commit.details else {
            return 0;
        };

        match self.diff_mode {
            DiffMode::Unified => details.estimated_rendered_lines(),
            DiffMode::Raw => details.estimated_raw_lines(),
        }
    }

    fn project_age_label(&self) -> String {
        let Some(oldest_ts) = self.commits.iter().map(|c| c.timestamp).min() else {
            return "n/a".to_string();
        };
        let now = chrono::Utc::now().timestamp();
        let delta = now.saturating_sub(oldest_ts);
        human_duration(delta)
    }
}

fn human_duration(seconds: i64) -> String {
    if seconds <= 0 {
        return "0m".to_string();
    }

    let days = seconds / 86_400;
    let years = days / 365;
    let months = (days % 365) / 30;
    let rem_days = days % 30;

    if years > 0 {
        if months > 0 {
            return format!("{years}y {months}mo");
        }
        return format!("{years}y");
    }

    if months > 0 {
        if rem_days > 0 {
            return format!("{months}mo {rem_days}d");
        }
        return format!("{months}mo");
    }

    if days > 0 {
        return format!("{days}d");
    }

    let hours = seconds / 3_600;
    if hours > 0 {
        return format!("{hours}h");
    }

    let mins = seconds / 60;
    if mins > 0 {
        return format!("{mins}m");
    }

    format!("{seconds}s")
}
