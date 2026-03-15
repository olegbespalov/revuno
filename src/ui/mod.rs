mod syntax;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    BarChart, Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap,
};

use self::syntax::highlight_code_spans;
use crate::app::{App, ContributorsPeriod, DiffMode, InputMode, Page};
use crate::input::HELP_LINES;
use crate::model::{CommitDetails, PatchLine};

const BG: Color = Color::Rgb(6, 34, 42);
const PANEL_BG: Color = Color::Rgb(10, 48, 58);
const BORDER: Color = Color::Rgb(93, 153, 171);
const ACCENT: Color = Color::Rgb(255, 205, 109);
const MUTED: Color = Color::Rgb(148, 181, 190);
const HASH: Color = Color::Rgb(106, 214, 222);
const TEXT: Color = Color::Rgb(224, 236, 240);
const SELECT_BG: Color = Color::Rgb(34, 76, 92);
const FOOTER_BG: Color = Color::Rgb(150, 197, 212);
const FOOTER_TEXT: Color = Color::Rgb(5, 18, 24);

pub fn render(frame: &mut Frame<'_>, app: &App) {
    frame.render_widget(
        Paragraph::new(" ").style(Style::default().bg(BG)),
        frame.area(),
    );

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(frame.area());

    render_page_tabs(frame, app, root[0]);

    match app.current_page() {
        Page::History => {
            if app.expanded {
                render_expanded(frame, app, root[1]);
            } else {
                render_default(frame, app, root[1]);
            }
        }
        Page::Review => render_placeholder_page(
            frame,
            root[1],
            "Review",
            "Pre-push checks and risk signals will live here.",
            &[
                "Pending: changed-files risk summary",
                "Pending: unreviewed diff hotspots",
                "Pending: test impact summary",
            ],
        ),
        Page::Contributors => render_contributors_page(frame, root[1], app),
        Page::Health => render_placeholder_page(
            frame,
            root[1],
            "Health",
            "Project health indicators and engineering metrics will live here.",
            &[
                "Pending: bus-factor estimate",
                "Pending: churn hotspots",
                "Pending: velocity and review-load trends",
            ],
        ),
    }

    render_footer(frame, app, root[2]);

    if app.input_mode == InputMode::BranchSelect {
        render_branch_picker(frame, app);
    }

    if app.show_help {
        render_help(frame, app);
    }
}

fn render_default(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let root = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);

    let left = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(5),
        ])
        .split(root[0]);

    render_stats(frame, app, left[0]);
    render_search(frame, app, left[1]);
    render_commit_list(frame, app, left[2]);

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(30), Constraint::Percentage(70)])
        .split(root[1]);

    render_details(frame, app, right[0]);
    render_files(frame, app, right[1]);
}

fn render_expanded(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(7), Constraint::Min(10)])
        .split(area);

    render_details(frame, app, chunks[0]);
    render_files(frame, app, chunks[1]);
}

fn render_commit_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let summary_width = area.width.saturating_sub(42) as usize;
    let header_height = 1;
    let border_height = 2;
    let visible_rows = area.height.saturating_sub(header_height + border_height) as usize;

    let start = app.selected.saturating_sub(visible_rows / 2);
    let end = (start + visible_rows).min(app.filtered_indices.len());
    let start = end.saturating_sub(visible_rows);

    let rows = app
        .filtered_indices
        .iter()
        .enumerate()
        .skip(start)
        .take(visible_rows)
        .map(|(_idx_in_filtered, &idx_in_commits)| {
            let c = &app.commits[idx_in_commits];
            let summary = truncate_text(&c.summary, summary_width.max(12));
            let author = truncate_text(&c.author, 16);
            Row::new(vec![
                Cell::from(Span::styled(
                    c.short_hash.clone(),
                    Style::default().fg(HASH),
                )),
                Cell::from(Span::styled(summary, Style::default().fg(TEXT))),
                Cell::from(Span::styled(author, Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    c.relative_date.clone(),
                    Style::default().fg(MUTED),
                )),
            ])
        })
        .collect::<Vec<_>>();

    let mut state = TableState::default();
    if !app.filtered_indices.is_empty() {
        state.select(Some(app.selected.saturating_sub(start)));
    }

    let header = Row::new(vec!["HASH", "SUMMARY", "AUTHOR", "AGE"]).style(
        Style::default()
            .fg(Color::Rgb(194, 223, 232))
            .bg(Color::Rgb(16, 59, 70))
            .add_modifier(Modifier::BOLD),
    );

    let table = Table::new(
        rows,
        [
            Constraint::Length(10),
            Constraint::Min(20),
            Constraint::Length(18),
            Constraint::Length(8),
        ],
    )
    .header(header)
    .column_spacing(1)
    .block(
        Block::default()
            .title(app.commit_list_title())
            .borders(Borders::ALL)
            .border_style(Style::default().fg(BORDER))
            .style(Style::default().bg(PANEL_BG)),
    )
    .row_highlight_style(
        Style::default()
            .bg(SELECT_BG)
            .fg(TEXT)
            .add_modifier(Modifier::BOLD),
    )
    .highlight_symbol("▸ ");

    frame.render_stateful_widget(table, area, &mut state);
}

fn render_stats(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let text = Line::from(vec![
        Span::styled(
            " Stats ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(app.project_stats_line(), Style::default().fg(TEXT)),
    ]);
    let widget = Paragraph::new(text).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(BORDER))
            .style(Style::default().bg(PANEL_BG)),
    );
    frame.render_widget(widget, area);
}

fn render_search(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let query = if app.search_input.is_empty() {
        if app.input_mode == InputMode::Search {
            "type to search...".to_string()
        } else {
            "press / or s to search...".to_string()
        }
    } else {
        app.search_input.clone()
    };
    let line = Line::from(vec![
        Span::styled(
            " (s)earch ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(query, Style::default().fg(TEXT)),
        Span::raw("  "),
        Span::styled(
            format!("[{}]", app.commit_counts_label()),
            Style::default().fg(MUTED),
        ),
    ]);

    let widget = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(BORDER))
            .style(Style::default().bg(PANEL_BG)),
    );
    frame.render_widget(widget, area);
}

fn render_details(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let lines = if let Some(commit) = app.selected_commit() {
        let full_dt = full_datetime_label(commit.timestamp);
        let relative_date = verbose_relative_age_label(&commit.relative_date);

        let mut lines = vec![
            Line::from(vec![
                Span::styled(
                    " ",
                    Style::default()
                        .bg(Color::Rgb(17, 73, 88))
                        .fg(Color::Rgb(17, 73, 88)),
                ),
                Span::styled(
                    format!(" {} ", commit.summary),
                    Style::default()
                        .fg(Color::Rgb(230, 245, 250))
                        .bg(Color::Rgb(17, 73, 88))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " ",
                    Style::default()
                        .bg(Color::Rgb(17, 73, 88))
                        .fg(Color::Rgb(17, 73, 88)),
                ),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    format!(" {} ", commit.short_hash),
                    Style::default()
                        .fg(Color::Rgb(8, 30, 38))
                        .bg(HASH)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::styled(
                    format!(" {} ", relative_date),
                    Style::default().fg(Color::Rgb(20, 30, 35)).bg(MUTED),
                ),
                Span::raw(" "),
                Span::styled(full_dt, Style::default().fg(TEXT)),
                Span::raw(" "),
                Span::styled(
                    format!(" {} ", commit.author),
                    Style::default()
                        .fg(Color::Rgb(31, 21, 0))
                        .bg(ACCENT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::styled(
                    if commit.refs.is_empty() {
                        " refs:- ".to_string()
                    } else {
                        format!(" refs:{} ", commit.refs.join(","))
                    },
                    Style::default()
                        .fg(Color::Rgb(15, 36, 43))
                        .bg(Color::Rgb(110, 172, 192)),
                ),
                Span::raw(" "),
                Span::styled(" ", Style::default().fg(TEXT)),
                match &commit.details {
                    Some(details) => Span::styled(
                        format!(
                            "{} files, ",
                            details.patch_files.len().max(details.files.len())
                        ),
                        Style::default().fg(TEXT),
                    ),
                    None if commit.details_error.is_some() => {
                        Span::styled("changes unavailable", Style::default().fg(MUTED))
                    }
                    None => Span::styled("changes loading...", Style::default().fg(MUTED)),
                },
                match &commit.details {
                    Some(details) => Span::styled(
                        format!("+{}", details.insertions),
                        Style::default().fg(Color::Rgb(92, 214, 141)),
                    ),
                    _ => Span::raw(""),
                },
                match &commit.details {
                    Some(details) => Span::styled(
                        format!(" -{}", details.deletions),
                        Style::default().fg(Color::Rgb(244, 123, 124)),
                    ),
                    _ => Span::raw(""),
                },
            ]),
            Line::from(vec![Span::styled(
                "Body  ",
                Style::default().fg(MUTED).add_modifier(Modifier::BOLD),
            )]),
        ];

        if commit.body.is_empty() {
            lines.push(Line::from("(no commit body)"));
        } else {
            for line in commit.body.lines().take(3) {
                lines.push(Line::from(line.to_string()));
            }
        }

        lines
    } else {
        vec![Line::from("No commit selected")]
    };

    let details = Paragraph::new(lines)
        .block(
            Block::default()
                .title(" Commit Details ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .wrap(Wrap { trim: true });

    frame.render_widget(details, area);
}

fn render_files(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let mut highlight_budget = if app.expanded { 1200 } else { 260 };

    let (mode_label, rendered) = if let Some(commit) = app.selected_commit() {
        if let Some(details) = &commit.details {
            let mode = match app.diff_mode {
                DiffMode::Unified => "unified",
                DiffMode::Raw => "raw",
            };
            let rendered = match app.diff_mode {
                DiffMode::Unified => build_unified_file_sections(details, &mut highlight_budget),
                DiffMode::Raw => build_raw_file_sections(details, &mut highlight_budget),
            };
            (mode.to_string(), rendered)
        } else if let Some(err) = &commit.details_error {
            (
                "unified".to_string(),
                vec![
                    RenderedLine::plain("Failed to load file changes for this commit"),
                    RenderedLine::plain(""),
                    RenderedLine::plain(err),
                ],
            )
        } else {
            (
                "unified".to_string(),
                vec![RenderedLine::plain("Loading commit file changes...")],
            )
        }
    } else {
        (
            "unified".to_string(),
            vec![RenderedLine::plain("No file data")],
        )
    };

    let sticky = current_sticky_label(&rendered, app.diff_scroll);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);

    let sticky_widget = Paragraph::new(if let Some(s) = sticky {
        Line::from(vec![
            Span::styled(" ", Style::default().fg(ACCENT)),
            Span::styled(s, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)),
        ])
    } else {
        Line::from("")
    })
    .style(Style::default().bg(Color::Rgb(20, 63, 74)));
    frame.render_widget(sticky_widget, chunks[0]);

    let lines = rendered.into_iter().map(|r| r.line).collect::<Vec<_>>();
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .title(format!(" Diff ({mode_label}) [m] "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .scroll((app.diff_scroll.min(u16::MAX as usize) as u16, 0))
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, chunks[1]);
}

fn render_page_tabs(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let pages = [
        Page::Review,
        Page::History,
        Page::Contributors,
        Page::Health,
    ];
    let mut spans = vec![Span::styled(" ", Style::default().bg(PANEL_BG))];

    for page in pages {
        let is_active = app.current_page() == page;
        spans.push(Span::styled(
            format!(
                "{} {} ",
                match page {
                    Page::Review => "1",
                    Page::History => "2",
                    Page::Contributors => "3",
                    Page::Health => "4",
                },
                page.label()
            ),
            if is_active {
                Style::default()
                    .fg(Color::Rgb(8, 30, 38))
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(MUTED).bg(PANEL_BG)
            },
        ));
        spans.push(Span::styled("  ", Style::default().bg(PANEL_BG)));
    }
    spans.push(Span::styled(
        "[ prev   ] next  (use 1-4 too)",
        Style::default().fg(MUTED).bg(PANEL_BG),
    ));

    let tabs = Paragraph::new(Line::from(spans)).style(Style::default().bg(PANEL_BG));
    frame.render_widget(tabs, area);
}

fn render_contributors_page(frame: &mut Frame<'_>, area: Rect, app: &App) {
    if let Some(err) = app.contributors_error() {
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    " Contributors ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "failed to load contributor analytics",
                    Style::default().fg(TEXT),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                err.to_string(),
                Style::default().fg(Color::Rgb(255, 156, 148)),
            )),
        ];
        let widget = Paragraph::new(lines)
            .block(
                Block::default()
                    .title(" Contributors ")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(BORDER))
                    .style(Style::default().bg(PANEL_BG)),
            )
            .style(Style::default().fg(TEXT))
            .wrap(Wrap { trim: true });
        frame.render_widget(widget, area);
        return;
    }

    let Some(snapshot) = app.contributors() else {
        let widget = Paragraph::new("Loading contributors...")
            .block(
                Block::default()
                    .title(" Contributors ")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(BORDER))
                    .style(Style::default().bg(PANEL_BG)),
            )
            .style(Style::default().fg(TEXT));
        frame.render_widget(widget, area);
        return;
    };

    let (from_week, to_week, weekly_totals, offset) =
        contributors_period_slice(snapshot, app.contributors_period());

    let top = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(20), Constraint::Min(6)])
        .split(area);

    let overview = sparkline(&weekly_totals, top[0].width.saturating_sub(12) as usize);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                " Contributors ",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Contributions per week to current branch, excluding merge commits",
                Style::default().fg(TEXT),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                "weekly from {} to {} | commits {} | contributors {}",
                from_week,
                to_week,
                snapshot.total_commits,
                snapshot.contributors.len()
            ),
            Style::default().fg(TEXT),
        )),
        Line::from(Span::styled(
            if snapshot.truncated {
                format!(
                    "{} weekly buckets | period {} | sampled {} commits (capped for speed)",
                    weekly_totals.len(),
                    app.contributors_period().label(),
                    snapshot.analyzed_commits
                )
            } else {
                format!(
                    "{} weekly buckets | period {} | analyzed {} commits",
                    weekly_totals.len(),
                    app.contributors_period().label(),
                    snapshot.analyzed_commits
                )
            },
            Style::default().fg(MUTED),
        )),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .title(" Contributors Summary ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .wrap(Wrap { trim: true });
    let chart_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(6)])
        .split(top[0]);
    frame.render_widget(widget, chart_chunks[0]);

    let bar_points = compress_for_bars(
        &weekly_totals,
        chart_chunks[1].width.saturating_sub(8).max(12) as usize,
    );
    let avg = if weekly_totals.is_empty() {
        0.0
    } else {
        weekly_totals.iter().copied().sum::<u32>() as f64 / weekly_totals.len() as f64
    };
    let max = weekly_totals.iter().copied().max().unwrap_or(0);

    let mark_positions = major_ticks(bar_points.len());
    let chart_data = bar_points
        .iter()
        .enumerate()
        .map(|(i, (src_idx, v))| {
            let label = if mark_positions.contains(&i) {
                short_week_label(
                    snapshot
                        .week_starts
                        .get(offset + *src_idx)
                        .map(String::as_str)
                        .unwrap_or(""),
                )
            } else {
                String::new()
            };
            (label, *v as u64)
        })
        .collect::<Vec<_>>();
    let chart_data_refs = chart_data
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect::<Vec<_>>();
    let chart_widget = BarChart::default()
        .block(
            Block::default()
                .title(" Commits Over Time ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .bar_width(1)
        .bar_gap(0)
        .value_style(Style::default().fg(PANEL_BG).bg(PANEL_BG))
        .label_style(Style::default().fg(MUTED))
        .bar_style(Style::default().fg(Color::Rgb(95, 219, 214)))
        .data(&chart_data_refs);
    let chart_area = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(7), Constraint::Length(2)])
        .split(chart_chunks[1]);
    frame.render_widget(chart_widget, chart_area[0]);
    let overview_widget = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" overview  max {} /w  avg {:.1} /w  ", max, avg),
            Style::default().fg(MUTED),
        ),
        Span::styled(
            format!("{}  ->  {}", from_week, to_week),
            Style::default().fg(Color::Rgb(124, 156, 222)),
        ),
        Span::styled("  ", Style::default().fg(MUTED)),
        Span::styled(overview, Style::default().fg(Color::Rgb(124, 156, 222))),
    ]))
    .block(
        Block::default()
            .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
            .border_style(Style::default().fg(BORDER))
            .style(Style::default().bg(PANEL_BG)),
    );
    frame.render_widget(overview_widget, chart_area[1]);

    let rows = snapshot
        .contributors
        .iter()
        .take(14)
        .enumerate()
        .map(|(i, c)| {
            let trend = sparkline(c.weekly_commits.get(offset..).unwrap_or(&[]), 20);
            Row::new(vec![
                Cell::from(format!("#{}", i + 1)),
                Cell::from(format!("{} <{}>", c.author, truncate_text(&c.email, 18))),
                Cell::from(format!("{}", c.commits)),
                Cell::from(Span::styled(trend, Style::default().fg(HASH))),
            ])
        })
        .collect::<Vec<_>>();

    let header = Row::new(vec!["RANK", "AUTHOR", "COMMITS", "TREND"]).style(
        Style::default()
            .fg(Color::Rgb(194, 223, 232))
            .bg(Color::Rgb(16, 59, 70))
            .add_modifier(Modifier::BOLD),
    );
    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Min(24),
            Constraint::Length(10),
            Constraint::Min(20),
        ],
    )
    .header(header)
    .column_spacing(1)
    .block(
        Block::default()
            .title(" Top Contributors ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(BORDER))
            .style(Style::default().bg(PANEL_BG)),
    );
    frame.render_widget(table, top[1]);
}

fn render_placeholder_page(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    summary: &str,
    bullets: &[&str],
) {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {title} "),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(summary.to_string(), Style::default().fg(TEXT)),
        ]),
        Line::from(""),
    ];

    for bullet in bullets {
        lines.push(Line::from(vec![
            Span::styled("• ", Style::default().fg(ACCENT)),
            Span::styled((*bullet).to_string(), Style::default().fg(TEXT)),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("Tip  ", Style::default().fg(MUTED)),
        Span::styled(
            "Press 2 to jump to History and continue commit review.",
            Style::default().fg(TEXT),
        ),
    ]));

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .title(format!(" {title} "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let mode = match app.input_mode {
        InputMode::Normal => "NORMAL",
        InputMode::Search => "SEARCH",
        InputMode::Filter => "FILTER",
        InputMode::BranchSelect => "BRANCH",
    };

    let base = match app.input_mode {
        InputMode::Normal => match app.current_page() {
            Page::History => format!(
                "[{mode}] [{}] (b)ranch | (s)earch | (c)opy | f filters | ? help | q quit",
                app.current_branch_label()
            ),
            Page::Contributors => format!(
                "[{mode}] period {} (p cycle) | 1 review | 2 history | 3 contributors | 4 health | ? help | q quit",
                app.contributors_period().label()
            ),
            _ => format!(
                "[{mode}] 1 review | 2 history | 3 contributors | 4 health | ? help | q quit"
            ),
        },
        InputMode::Search => {
            format!("[{mode}] type query | Enter/Esc close | Backspace delete | ? help")
        }
        InputMode::Filter => format!("[{mode}] type filters | Enter apply | Esc close | ? help"),
        InputMode::BranchSelect => {
            format!(
                "[{mode}] type to filter | Enter switch | j/k move | r remotes:{} | Esc close",
                if app.branch_include_remote() {
                    "on"
                } else {
                    "off"
                }
            )
        }
    };

    let text = if let Some(msg) = app.status_message.as_deref() {
        format!("{base} | {msg}")
    } else {
        base
    };

    let footer = Paragraph::new(truncate_text(&text, area.width as usize))
        .style(Style::default().fg(FOOTER_TEXT).bg(FOOTER_BG));

    frame.render_widget(footer, area);
}

fn render_branch_picker(frame: &mut Frame<'_>, app: &App) {
    let area = centered_rect(60, 70, frame.area());
    frame.render_widget(Clear, area);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("Current  ", Style::default().fg(MUTED)),
            Span::styled(
                app.current_branch_label().to_string(),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Filter   ", Style::default().fg(MUTED)),
            Span::styled(
                if app.branch_input().is_empty() {
                    "type branch name...".to_string()
                } else {
                    app.branch_input().to_string()
                },
                Style::default().fg(TEXT),
            ),
        ]),
        Line::from(vec![
            Span::styled("Remotes  ", Style::default().fg(MUTED)),
            Span::styled(
                if app.branch_include_remote() {
                    "on (press r to hide)".to_string()
                } else {
                    "off (press r to show)".to_string()
                },
                Style::default().fg(TEXT),
            ),
        ]),
        Line::from(""),
    ];

    let items = app.branch_candidates();
    if items.is_empty() {
        lines.push(Line::from(Span::styled(
            "No matching branches",
            Style::default().fg(MUTED),
        )));
    } else {
        let max_rows = area.height.saturating_sub(7) as usize;
        let selected = app.branch_selected();
        let start = selected.saturating_sub(max_rows / 2);
        let end = (start + max_rows).min(items.len());
        for (idx, name) in items.iter().enumerate().take(end).skip(start) {
            let is_selected = idx == selected;
            lines.push(Line::from(vec![
                Span::styled(
                    if is_selected { "▸ " } else { "  " },
                    Style::default().fg(ACCENT),
                ),
                Span::styled(
                    if name.is_remote {
                        format!("{}  [remote]", name.name)
                    } else {
                        name.name.clone()
                    },
                    if is_selected {
                        Style::default()
                            .fg(TEXT)
                            .bg(SELECT_BG)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(TEXT)
                    },
                ),
            ]));
        }
    }

    let picker = Paragraph::new(lines)
        .alignment(Alignment::Left)
        .block(
            Block::default()
                .title(" Switch Branch ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .wrap(Wrap { trim: true });
    frame.render_widget(picker, area);
}

fn render_help(frame: &mut Frame<'_>, app: &App) {
    let area = centered_rect(68, 65, frame.area());
    frame.render_widget(Clear, area);

    let mut lines = vec![Line::from("reviewer keybindings"), Line::from("")];
    lines.extend(HELP_LINES.iter().map(|line| Line::from(*line)));
    lines.push(Line::from(""));
    lines.push(Line::from("Filter input example:"));
    lines.push(Line::from("author=alice since=30d path=src query=fix"));
    lines.push(Line::from(""));
    lines.push(Line::from(format!(
        "Current branch: {}",
        app.current_branch_label()
    )));
    lines.push(Line::from(format!("Current repo: {}", app.repo_display)));

    let help = Paragraph::new(lines)
        .alignment(Alignment::Left)
        .block(
            Block::default()
                .title(" Help ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(PANEL_BG)),
        )
        .style(Style::default().fg(TEXT))
        .wrap(Wrap { trim: true });
    frame.render_widget(help, area);
}

fn truncate_text(input: &str, max: usize) -> String {
    let count = input.chars().count();
    if count <= max {
        return input.to_string();
    }
    let keep = max.saturating_sub(3);
    input.chars().take(keep).collect::<String>() + "..."
}

fn sparkline(values: &[u32], width: usize) -> String {
    if width == 0 || values.is_empty() {
        return String::new();
    }
    let blocks = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let bins = if values.len() <= width {
        values.to_vec()
    } else {
        let mut out = Vec::with_capacity(width);
        let chunk = values.len() as f64 / width as f64;
        for i in 0..width {
            let start = (i as f64 * chunk).floor() as usize;
            let mut end = ((i as f64 + 1.0) * chunk).floor() as usize;
            if end <= start {
                end = (start + 1).min(values.len());
            }
            let avg = values[start..end].iter().copied().sum::<u32>() as f64
                / (end.saturating_sub(start).max(1) as f64);
            out.push(avg.round() as u32);
        }
        out
    };

    let max = bins.iter().copied().max().unwrap_or(0);
    if max == 0 {
        return "·".repeat(bins.len());
    }

    bins.iter()
        .map(|v| {
            let idx = ((*v as f64 / max as f64) * ((blocks.len() - 1) as f64)).round() as usize;
            blocks[idx.min(blocks.len() - 1)]
        })
        .collect()
}

fn contributors_period_slice(
    snapshot: &crate::git::ContributorsSnapshot,
    period: ContributorsPeriod,
) -> (String, String, Vec<u32>, usize) {
    if snapshot.weekly_totals.is_empty() || snapshot.week_starts.is_empty() {
        return ("n/a".to_string(), "n/a".to_string(), Vec::new(), 0);
    }

    let keep = match period {
        ContributorsPeriod::All => snapshot.weekly_totals.len(),
        ContributorsPeriod::OneYear => 52,
        ContributorsPeriod::SixMonths => 26,
        ContributorsPeriod::ThreeMonths => 13,
    };
    let len = snapshot.weekly_totals.len();
    let offset = len.saturating_sub(keep.min(len));
    let totals = snapshot.weekly_totals[offset..].to_vec();
    let from = snapshot.week_starts[offset].clone();
    let to = snapshot.week_starts[len - 1].clone();
    (from, to, totals, offset)
}

fn compress_for_bars(values: &[u32], target_bars: usize) -> Vec<(usize, u32)> {
    if values.is_empty() {
        return vec![];
    }
    let target = target_bars.max(1);
    if values.len() <= target {
        return values.iter().copied().enumerate().collect();
    }
    let chunk = values.len() as f64 / target as f64;
    let mut out = Vec::with_capacity(target);
    for i in 0..target {
        let start = (i as f64 * chunk).floor() as usize;
        let mut end = ((i as f64 + 1.0) * chunk).floor() as usize;
        if end <= start {
            end = (start + 1).min(values.len());
        }
        let sum = values[start..end].iter().copied().sum::<u32>() as f64;
        let avg = sum / (end.saturating_sub(start).max(1) as f64);
        let center = (start + end.saturating_sub(1)) / 2;
        out.push((center, avg.round() as u32));
    }
    out
}

fn major_ticks(len: usize) -> Vec<usize> {
    if len <= 1 {
        return vec![0];
    }
    let points = [0usize, len / 3, (2 * len) / 3, len - 1];
    let mut out = Vec::new();
    for p in points {
        if out.last().copied() != Some(p) {
            out.push(p);
        }
    }
    out
}

fn short_week_label(raw: &str) -> String {
    if raw.len() >= 7 {
        raw[..7].to_string()
    } else {
        raw.to_string()
    }
}

struct RenderedLine {
    line: Line<'static>,
    sticky_label: Option<String>,
}

impl RenderedLine {
    fn plain(text: &str) -> Self {
        Self {
            line: Line::from(text.to_string()),
            sticky_label: None,
        }
    }
}

fn build_unified_file_sections(
    details: &CommitDetails,
    highlight_budget: &mut usize,
) -> Vec<RenderedLine> {
    let mut out = vec![];

    for file in &details.patch_files {
        let sticky = format!("{} +{} -{}", file.path, file.additions, file.deletions);
        out.push(RenderedLine {
            line: Line::from(vec![
                Span::styled(file.path.clone(), Style::default().fg(TEXT)),
                Span::raw(" "),
                Span::styled(
                    format!("+{}", file.additions),
                    Style::default().fg(Color::Rgb(147, 255, 173)),
                ),
                Span::raw(" "),
                Span::styled(
                    format!("-{}", file.deletions),
                    Style::default().fg(Color::Rgb(255, 156, 148)),
                ),
            ]),
            sticky_label: Some(sticky.clone()),
        });
        out.push(RenderedLine::plain(""));
        out.extend(build_pretty_patch_lines(
            &file.path,
            &sticky,
            &file.lines,
            highlight_budget,
        ));
        out.push(RenderedLine::plain(""));
    }

    if details.patch_truncated {
        out.push(RenderedLine::plain(""));
        out.push(RenderedLine {
            line: Line::from(Span::styled(
                "... patch output truncated ...",
                Style::default().fg(MUTED),
            )),
            sticky_label: None,
        });
    }

    out
}

fn build_raw_file_sections(
    details: &CommitDetails,
    highlight_budget: &mut usize,
) -> Vec<RenderedLine> {
    let mut out = vec![];

    for file in &details.patch_files {
        let sticky = format!("{} +{} -{}", file.path, file.additions, file.deletions);
        out.push(RenderedLine {
            line: Line::from(vec![
                Span::styled(file.path.clone(), Style::default().fg(TEXT)),
                Span::raw(" "),
                Span::styled(
                    format!("+{}", file.additions),
                    Style::default().fg(Color::Rgb(147, 255, 173)),
                ),
                Span::raw(" "),
                Span::styled(
                    format!("-{}", file.deletions),
                    Style::default().fg(Color::Rgb(255, 156, 148)),
                ),
            ]),
            sticky_label: Some(sticky.clone()),
        });
        out.push(RenderedLine::plain(""));
        for line in &file.lines {
            out.push(RenderedLine {
                line: styled_patch_line(line, &file.path, highlight_budget),
                sticky_label: Some(sticky.clone()),
            });
        }
        out.push(RenderedLine::plain(""));
    }

    if details.patch_truncated {
        out.push(RenderedLine::plain(""));
        out.push(RenderedLine::plain("... patch output truncated ..."));
    }
    out
}

fn build_pretty_patch_lines(
    file_path: &str,
    sticky: &str,
    lines: &[PatchLine],
    highlight_budget: &mut usize,
) -> Vec<RenderedLine> {
    const CONTEXT_KEEP: usize = 3;
    const CONTEXT_COLLAPSE_MIN: usize = 9;

    let review_lines = lines
        .iter()
        .filter(|line| matches!(line.origin, ' ' | '+' | '-'))
        .collect::<Vec<_>>();

    let mut out = Vec::with_capacity(review_lines.len());
    let mut i = 0usize;
    while i < review_lines.len() {
        let line = review_lines[i];
        if line.origin == ' ' {
            let start = i;
            while i < review_lines.len() && review_lines[i].origin == ' ' {
                i += 1;
            }
            let run_len = i - start;
            if run_len >= CONTEXT_COLLAPSE_MIN {
                for context in &review_lines[start..start + CONTEXT_KEEP] {
                    out.push(RenderedLine {
                        line: styled_patch_line(context, file_path, highlight_budget),
                        sticky_label: Some(sticky.to_string()),
                    });
                }
                let hidden = run_len - (CONTEXT_KEEP * 2);
                out.push(RenderedLine {
                    line: Line::from(Span::styled(
                        format!("      | ...{hidden} lines..."),
                        Style::default().fg(MUTED),
                    )),
                    sticky_label: Some(sticky.to_string()),
                });
                for context in &review_lines[i - CONTEXT_KEEP..i] {
                    out.push(RenderedLine {
                        line: styled_patch_line(context, file_path, highlight_budget),
                        sticky_label: Some(sticky.to_string()),
                    });
                }
                continue;
            }
            for context in &review_lines[start..i] {
                out.push(RenderedLine {
                    line: styled_patch_line(context, file_path, highlight_budget),
                    sticky_label: Some(sticky.to_string()),
                });
            }
            continue;
        }

        if line.origin == '-' && i + 1 < review_lines.len() && review_lines[i + 1].origin == '+' {
            let (minus, plus) = styled_inline_pair(
                review_lines[i],
                review_lines[i + 1],
                file_path,
                highlight_budget,
            );
            out.push(RenderedLine {
                line: minus,
                sticky_label: Some(sticky.to_string()),
            });
            out.push(RenderedLine {
                line: plus,
                sticky_label: Some(sticky.to_string()),
            });
            i += 2;
            continue;
        }

        out.push(RenderedLine {
            line: styled_patch_line(line, file_path, highlight_budget),
            sticky_label: Some(sticky.to_string()),
        });
        i += 1;
    }

    out
}

fn styled_patch_line(
    line: &PatchLine,
    file_path: &str,
    highlight_budget: &mut usize,
) -> Line<'static> {
    let lineno = display_lineno(line);
    let gutter = format!("{lineno:>5}");
    let (gutter_style, code_style) = match line.origin {
        '+' => (
            Style::default()
                .fg(Color::Rgb(178, 255, 192))
                .bg(Color::Rgb(24, 74, 59)),
            Style::default()
                .fg(Color::Rgb(147, 255, 173))
                .bg(Color::Rgb(24, 74, 59)),
        ),
        '-' => (
            Style::default()
                .fg(Color::Rgb(255, 196, 190))
                .bg(Color::Rgb(78, 42, 47)),
            Style::default()
                .fg(Color::Rgb(255, 156, 148))
                .bg(Color::Rgb(78, 42, 47)),
        ),
        _ => (Style::default().fg(MUTED), Style::default().fg(TEXT)),
    };

    let mut spans = vec![Span::styled(gutter, gutter_style), Span::raw(" | ")];
    
    if consume_highlight_budget(highlight_budget) {
        let highlighted = line.highlighted.get_or_init(|| {
            highlight_code_spans(&line.text, file_path, Style::default(), false)
        });
        
        // Apply background and other styles from code_style to cached spans
        for span in highlighted {
            let mut s = span.clone();
            s.style = s.style.patch(code_style);
            spans.push(s);
        }
    } else {
        spans.push(Span::styled(line.text.clone(), code_style));
    }
    Line::from(spans)
}

fn styled_inline_pair(
    old: &PatchLine,
    new: &PatchLine,
    file_path: &str,
    highlight_budget: &mut usize,
) -> (Line<'static>, Line<'static>) {
    let old_chars = old.text.chars().collect::<Vec<_>>();
    let new_chars = new.text.chars().collect::<Vec<_>>();

    let mut prefix = 0usize;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix] == new_chars[prefix]
    {
        prefix += 1;
    }

    let mut old_suffix = old_chars.len();
    let mut new_suffix = new_chars.len();
    while old_suffix > prefix
        && new_suffix > prefix
        && old_chars[old_suffix - 1] == new_chars[new_suffix - 1]
    {
        old_suffix -= 1;
        new_suffix -= 1;
    }

    let do_highlight = consume_highlight_budget(highlight_budget);
    let old_line =
        styled_patch_line_with_segments(old, file_path, prefix, old_suffix, do_highlight);
    let new_line =
        styled_patch_line_with_segments(new, file_path, prefix, new_suffix, do_highlight);
    (old_line, new_line)
}

fn styled_patch_line_with_segments(
    line: &PatchLine,
    file_path: &str,
    prefix: usize,
    suffix_start: usize,
    do_highlight: bool,
) -> Line<'static> {
    let chars = line.text.chars().collect::<Vec<_>>();
    let head = chars[..prefix].iter().collect::<String>();
    let mid = chars[prefix..suffix_start].iter().collect::<String>();
    let tail = chars[suffix_start..].iter().collect::<String>();

    let lineno = display_lineno(line);
    let gutter = format!("{lineno:>5}");

    let (gutter_style, base_style, strong_style) = match line.origin {
        '+' => (
            Style::default()
                .fg(Color::Rgb(178, 255, 192))
                .bg(Color::Rgb(24, 74, 59)),
            Style::default()
                .fg(Color::Rgb(147, 255, 173))
                .bg(Color::Rgb(24, 74, 59)),
            Style::default()
                .fg(Color::Rgb(225, 255, 233))
                .bg(Color::Rgb(24, 74, 59))
                .add_modifier(Modifier::BOLD),
        ),
        '-' => (
            Style::default()
                .fg(Color::Rgb(255, 196, 190))
                .bg(Color::Rgb(78, 42, 47)),
            Style::default()
                .fg(Color::Rgb(255, 156, 148))
                .bg(Color::Rgb(78, 42, 47)),
            Style::default()
                .fg(Color::Rgb(255, 222, 217))
                .bg(Color::Rgb(78, 42, 47))
                .add_modifier(Modifier::BOLD),
        ),
        _ => (
            Style::default().fg(MUTED),
            Style::default().fg(TEXT),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    };

    let mut spans = vec![Span::styled(gutter, gutter_style), Span::raw(" | ")];
    if do_highlight {
        spans.extend(highlight_code_spans(&head, file_path, base_style, false));
        spans.extend(highlight_code_spans(&mid, file_path, strong_style, true));
        spans.extend(highlight_code_spans(&tail, file_path, base_style, false));
    } else {
        spans.push(Span::styled(head, base_style));
        spans.push(Span::styled(mid, strong_style));
        spans.push(Span::styled(tail, base_style));
    }
    Line::from(spans)
}

fn current_sticky_label(lines: &[RenderedLine], scroll: usize) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let mut last = None;
    let max = scroll.min(lines.len().saturating_sub(1));
    for line in &lines[..=max] {
        if let Some(f) = &line.sticky_label {
            last = Some(f.clone());
        }
    }
    last
}

fn display_lineno(line: &PatchLine) -> String {
    let lineno = match line.origin {
        '-' => line.old_lineno.or(line.new_lineno),
        '+' => line.new_lineno.or(line.old_lineno),
        _ => line.new_lineno.or(line.old_lineno),
    };
    lineno.map(|v| v.to_string()).unwrap_or_default()
}

fn consume_highlight_budget(highlight_budget: &mut usize) -> bool {
    if *highlight_budget == 0 {
        return false;
    }
    *highlight_budget -= 1;
    true
}

fn full_datetime_label(timestamp: i64) -> String {
    if let Some(utc) = chrono::DateTime::<chrono::Utc>::from_timestamp(timestamp, 0) {
        return utc
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S %:z")
            .to_string();
    }
    "invalid timestamp".to_string()
}

fn verbose_relative_age_label(relative_date: &str) -> String {
    let mut parts = relative_date.split_whitespace();
    let Some(compact) = parts.next() else {
        return relative_date.to_string();
    };
    if parts.next() != Some("ago") {
        return relative_date.to_string();
    }

    let unit = compact.chars().last();
    let count = compact
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .parse::<u64>()
        .ok();

    let Some(count) = count else {
        return relative_date.to_string();
    };
    let Some(unit) = unit else {
        return relative_date.to_string();
    };

    let label = match unit {
        's' => {
            if count == 1 {
                "second"
            } else {
                "seconds"
            }
        }
        'm' => {
            if count == 1 {
                "minute"
            } else {
                "minutes"
            }
        }
        'h' => {
            if count == 1 {
                "hour"
            } else {
                "hours"
            }
        }
        'd' => {
            if count == 1 {
                "day"
            } else {
                "days"
            }
        }
        'o' => {
            if count == 1 {
                "month"
            } else {
                "months"
            }
        }
        'y' => {
            if count == 1 {
                "year"
            } else {
                "years"
            }
        }
        _ => return relative_date.to_string(),
    };

    format!("{count} {label} ago")
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
