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
use crate::git::{BranchEntry, ContributorsSnapshot, GitRepo};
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
    Filter,
    BranchSelect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffMode {
    Unified,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Review,
    History,
    Contributors,
    Health,
}

impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Page::Review => "Review",
            Page::History => "History",
            Page::Contributors => "Contributors",
            Page::Health => "Health",
        }
    }

    fn next(self) -> Self {
        match self {
            Page::Review => Page::History,
            Page::History => Page::Contributors,
            Page::Contributors => Page::Health,
            Page::Health => Page::Review,
        }
    }

    fn prev(self) -> Self {
        match self {
            Page::Review => Page::Health,
            Page::History => Page::Review,
            Page::Contributors => Page::History,
            Page::Health => Page::Contributors,
        }
    }

    fn from_digit(c: char) -> Option<Self> {
        match c {
            '1' => Some(Page::Review),
            '2' => Some(Page::History),
            '3' => Some(Page::Contributors),
            '4' => Some(Page::Health),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContributorsPeriod {
    All,
    OneYear,
    SixMonths,
    ThreeMonths,
}

impl ContributorsPeriod {
    pub fn label(self) -> &'static str {
        match self {
            ContributorsPeriod::All => "All",
            ContributorsPeriod::OneYear => "1y",
            ContributorsPeriod::SixMonths => "6m",
            ContributorsPeriod::ThreeMonths => "3m",
        }
    }

    fn next(self) -> Self {
        match self {
            ContributorsPeriod::All => ContributorsPeriod::OneYear,
            ContributorsPeriod::OneYear => ContributorsPeriod::SixMonths,
            ContributorsPeriod::SixMonths => ContributorsPeriod::ThreeMonths,
            ContributorsPeriod::ThreeMonths => ContributorsPeriod::All,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BranchCandidate {
    pub name: String,
    pub is_remote: bool,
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
    current_page: Page,
    pub input_mode: InputMode,
    pub status_message: Option<String>,
    pub diff_scroll: usize,
    pub diff_mode: DiffMode,
    pub search_input: String,

    filter: CommitFilter,
    filter_input: String,
    branch_input: String,
    branch_include_remote: bool,
    branch_all: Vec<BranchCandidate>,
    branch_matches: Vec<BranchCandidate>,
    branch_selected: usize,
    contributors: Option<ContributorsSnapshot>,
    contributors_error: Option<String>,
    contributors_period: ContributorsPeriod,
}

impl App {
    pub fn bootstrap(opts: BootstrapOptions) -> Result<Self> {
        let repo = GitRepo::open(opts.repo.as_deref())?;
        let branch = if let Some(branch) = opts.branch {
            Some(branch)
        } else {
            repo.current_branch()?
        };
        let mut commits = repo.load_commits(branch.as_deref(), 0, INITIAL_HISTORY_WINDOW)?;
        let has_more_commits = commits.len() == INITIAL_HISTORY_WINDOW;
        let next_skip = commits.len();
        commits.shrink_to_fit();

        let mut app = Self {
            repo_display: repo.workdir.display().to_string(),
            repo,
            branch,
            next_skip,
            has_more_commits,
            commits,
            filtered_indices: Vec::new(),
            selected: 0,
            expanded: false,
            show_help: false,
            current_page: Page::History,
            input_mode: InputMode::Normal,
            status_message: None,
            diff_scroll: 0,
            diff_mode: DiffMode::Unified,
            search_input: opts.filter.query.clone().unwrap_or_default(),
            filter_input: filter_to_input(&opts.filter),
            filter: opts.filter,
            branch_input: String::new(),
            branch_include_remote: false,
            branch_all: Vec::new(),
            branch_matches: Vec::new(),
            branch_selected: 0,
            contributors: None,
            contributors_error: None,
            contributors_period: ContributorsPeriod::All,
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
        format!(" Commits [{}] ", self.current_branch_label())
    }

    pub fn commit_counts_label(&self) -> String {
        let loaded_suffix = if self.has_more_commits { "+" } else { "" };
        format!(
            "{}/{}{loaded_suffix}",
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

        format!(
            "branch {} | commits {total} | authors {author_count} | age {age}",
            self.current_branch_label()
        )
    }

    pub fn current_branch_label(&self) -> &str {
        self.branch.as_deref().unwrap_or("HEAD")
    }

    pub fn current_page(&self) -> Page {
        self.current_page
    }

    pub fn branch_input(&self) -> &str {
        &self.branch_input
    }

    pub fn branch_candidates(&self) -> &[BranchCandidate] {
        &self.branch_matches
    }

    pub fn branch_selected(&self) -> usize {
        self.branch_selected
    }

    pub fn branch_include_remote(&self) -> bool {
        self.branch_include_remote
    }

    pub fn contributors(&self) -> Option<&ContributorsSnapshot> {
        self.contributors.as_ref()
    }

    pub fn contributors_error(&self) -> Option<&str> {
        self.contributors_error.as_deref()
    }

    pub fn contributors_period(&self) -> ContributorsPeriod {
        self.contributors_period
    }

    fn handle_key(&mut self, key: KeyEvent) -> Result<bool> {
        self.status_message = None;
        match self.input_mode {
            InputMode::Normal => self.handle_normal(key),
            InputMode::Filter => {
                self.handle_filter(key);
                Ok(false)
            }
            InputMode::BranchSelect => self.handle_branch_select(key),
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) -> Result<bool> {
        if self.try_switch_page(key) {
            return Ok(false);
        }

        if self.current_page != Page::History {
            match key.code {
                KeyCode::Char('q') => return Ok(true),
                KeyCode::Char('?') => self.show_help = !self.show_help,
                KeyCode::Char('p') if self.current_page == Page::Contributors => {
                    self.contributors_period = self.contributors_period.next();
                    self.status_message = Some(format!(
                        "Contributors period: {}",
                        self.contributors_period.label()
                    ));
                }
                _ => {}
            }
            return Ok(false);
        }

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
            KeyCode::Backspace => {
                self.search_input.pop();
                self.apply_live_search();
            }
            KeyCode::Esc => {
                self.search_input.clear();
                self.apply_live_search();
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_diff_down(12)
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll_diff_up(12)
            }
            KeyCode::Char('?') => self.show_help = !self.show_help,
            KeyCode::Enter | KeyCode::Tab => self.expanded = !self.expanded,
            KeyCode::Char('/') => {}
            KeyCode::Char('f') => {
                self.input_mode = InputMode::Filter;
                self.filter_input = filter_to_input(&self.filter);
            }
            KeyCode::Char('b') => {
                if let Err(err) = self.open_branch_picker() {
                    self.status_message = Some(format!("Branch list failed: {err}"));
                }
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
            KeyCode::Char('c') => {
                if let Some(commit) = self.selected_commit() {
                    match actions::copy_to_clipboard(&commit.hash) {
                        Ok(()) => {
                            self.status_message = Some(format!("Copied {}", commit.short_hash))
                        }
                        Err(err) => self.status_message = Some(format!("Copy failed: {err}")),
                    }
                }
            }
            KeyCode::Char(c)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                self.search_input.push(c);
                self.apply_live_search();
            }
            _ => {}
        }
        Ok(false)
    }

    fn try_switch_page(&mut self, key: KeyEvent) -> bool {
        let target = match key.code {
            KeyCode::Char(']') => self.current_page.next(),
            KeyCode::Char('[') => self.current_page.prev(),
            KeyCode::Char(c) => {
                if let Some(page) = Page::from_digit(c) {
                    page
                } else {
                    return false;
                }
            }
            _ => return false,
        };
        self.switch_page(target);
        true
    }

    fn switch_page(&mut self, page: Page) {
        if self.current_page == page {
            return;
        }
        self.current_page = page;
        self.input_mode = InputMode::Normal;
        self.show_help = false;
        if page == Page::Contributors {
            self.ensure_contributors_loaded();
        }
        self.status_message = Some(format!("Page: {}", page.label()));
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

    fn handle_branch_select(&mut self, key: KeyEvent) -> Result<bool> {
        let mut show_filter_status = false;
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.branch_input.clear();
                self.branch_matches.clear();
                self.branch_selected = 0;
            }
            KeyCode::Enter => {
                if let Err(err) = self.switch_to_selected_branch() {
                    self.status_message = Some(format!("Branch switch failed: {err}"));
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.branch_matches.is_empty() {
                    return Ok(false);
                }
                self.branch_selected =
                    (self.branch_selected + 1).min(self.branch_matches.len() - 1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.branch_selected = self.branch_selected.saturating_sub(1);
            }
            KeyCode::Backspace => {
                self.branch_input.pop();
                self.refresh_branch_matches();
                show_filter_status = true;
            }
            KeyCode::Char('r') => {
                self.branch_include_remote = !self.branch_include_remote;
                if let Err(err) = self.reload_branch_catalog() {
                    self.status_message = Some(format!("Branch list failed: {err}"));
                } else {
                    self.refresh_branch_matches();
                    self.status_message = Some(format!(
                        "Remote branches: {}",
                        if self.branch_include_remote {
                            "on"
                        } else {
                            "off"
                        }
                    ));
                }
            }
            KeyCode::Char(c)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                self.branch_input.push(c);
                self.refresh_branch_matches();
                show_filter_status = true;
            }
            _ => {}
        }
        if show_filter_status {
            self.status_message = Some(format!("branch filter: {}", self.branch_input));
        }
        Ok(false)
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

    fn open_branch_picker(&mut self) -> Result<()> {
        self.reload_branch_catalog()?;
        if self.branch_all.is_empty() {
            self.status_message = Some("No branches found".to_string());
            return Ok(());
        }
        self.branch_input.clear();
        self.refresh_branch_matches();
        self.branch_selected = 0;
        self.show_help = false;
        self.input_mode = InputMode::BranchSelect;
        Ok(())
    }

    fn refresh_branch_matches(&mut self) {
        let query = self.branch_input.trim();
        if query.is_empty() {
            self.branch_matches = self.branch_all.clone();
            if let Some(current) = self.branch.as_deref()
                && let Some(idx) = self
                    .branch_matches
                    .iter()
                    .position(|item| !item.is_remote && item.name == current)
            {
                let current = self.branch_matches.remove(idx);
                self.branch_matches.insert(0, current);
            }
        } else {
            let mut ranked = self
                .branch_all
                .iter()
                .filter_map(|name| {
                    branch_match_score(&name.name, query).map(|score| (score, name.clone()))
                })
                .collect::<Vec<_>>();
            ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
            self.branch_matches = ranked.into_iter().map(|(_, item)| item).collect();
        }

        if self.branch_matches.is_empty() {
            self.branch_selected = 0;
        } else if self.branch_selected >= self.branch_matches.len() {
            self.branch_selected = self.branch_matches.len() - 1;
        }
    }

    fn switch_to_selected_branch(&mut self) -> Result<()> {
        let Some(branch) = self.branch_matches.get(self.branch_selected).cloned() else {
            self.status_message = Some("No matching branch".to_string());
            return Ok(());
        };

        if !branch.is_remote && self.branch.as_deref() == Some(branch.name.as_str()) {
            self.input_mode = InputMode::Normal;
            self.branch_input.clear();
            self.branch_matches.clear();
            self.branch_selected = 0;
            self.status_message = Some(format!("Already on {}", branch.name));
            return Ok(());
        }

        let switched_to = if branch.is_remote {
            self.repo.checkout_remote_branch(&branch.name)?
        } else {
            self.repo.checkout_branch(&branch.name)?;
            branch.name.clone()
        };
        self.branch = Some(switched_to.clone());
        self.input_mode = InputMode::Normal;
        self.branch_input.clear();
        self.branch_matches.clear();
        self.branch_selected = 0;
        self.reload_commits_for_current_branch()?;
        if branch.is_remote {
            self.status_message = Some(format!("Switched to {switched_to} (from {})", branch.name));
        } else {
            self.status_message = Some(format!("Switched to {switched_to}"));
        }
        Ok(())
    }

    fn reload_branch_catalog(&mut self) -> Result<()> {
        self.branch_all = self
            .repo
            .list_branches(self.branch_include_remote)?
            .into_iter()
            .map(to_branch_candidate)
            .collect();
        Ok(())
    }

    fn reload_commits_for_current_branch(&mut self) -> Result<()> {
        let mut commits =
            self.repo
                .load_commits(self.branch.as_deref(), 0, INITIAL_HISTORY_WINDOW)?;
        self.has_more_commits = commits.len() == INITIAL_HISTORY_WINDOW;
        self.next_skip = commits.len();
        commits.shrink_to_fit();
        self.commits = commits;
        self.filtered_indices.clear();
        self.selected = 0;
        self.expanded = false;
        self.diff_scroll = 0;
        self.refresh_filtered();
        self.ensure_selected_details_loaded();
        self.contributors = None;
        self.contributors_error = None;
        if self.commits.is_empty() {
            self.status_message = Some("No commits found in repository".to_string());
        }
        Ok(())
    }

    fn ensure_contributors_loaded(&mut self) {
        if self.contributors.is_some() || self.contributors_error.is_some() {
            return;
        }
        match self.repo.load_contributors_snapshot(self.branch.as_deref()) {
            Ok(snapshot) => self.contributors = Some(snapshot),
            Err(err) => self.contributors_error = Some(err.to_string()),
        }
    }

    fn apply_live_search(&mut self) {
        self.filter.query = if self.search_input.trim().is_empty() {
            None
        } else {
            Some(self.search_input.trim().to_string())
        };
        self.refresh_filtered();
        self.ensure_selected_details_loaded();
        self.diff_scroll = 0;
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

fn branch_match_score(haystack: &str, needle: &str) -> Option<i64> {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return Some(0);
    }

    let mut score = 0_i64;
    let mut consecutive_bonus = 0_i64;
    let mut pos = 0_usize;
    let chars = haystack.to_lowercase().chars().collect::<Vec<_>>();

    for q in needle.chars() {
        let mut found_at = None;
        for (i, c) in chars.iter().enumerate().skip(pos) {
            if *c == q {
                found_at = Some(i);
                break;
            }
        }
        let i = found_at?;
        if i == pos {
            consecutive_bonus += 4;
        } else {
            consecutive_bonus = 0;
        }
        score += 10 + consecutive_bonus;
        score -= i as i64;
        pos = i + 1;
    }

    Some(score)
}

fn to_branch_candidate(entry: BranchEntry) -> BranchCandidate {
    BranchCandidate {
        name: entry.name,
        is_remote: entry.is_remote,
    }
}
