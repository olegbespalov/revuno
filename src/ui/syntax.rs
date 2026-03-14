use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

struct SyntaxContext {
    syntax_set: SyntaxSet,
    theme: Theme,
}

static SYNTAX_CONTEXT: OnceLock<SyntaxContext> = OnceLock::new();

fn context() -> &'static SyntaxContext {
    SYNTAX_CONTEXT.get_or_init(|| {
        let syntax_set = SyntaxSet::load_defaults_newlines();
        let theme_set = ThemeSet::load_defaults();
        let theme = theme_set
            .themes
            .get("base16-ocean.dark")
            .cloned()
            .or_else(|| theme_set.themes.values().next().cloned())
            .unwrap_or_default();

        SyntaxContext { syntax_set, theme }
    })
}

fn syntax_for_path<'a>(ctx: &'a SyntaxContext, file_path: &str) -> &'a SyntaxReference {
    let ext = file_path.rsplit('.').next().unwrap_or_default();
    if !ext.is_empty()
        && let Some(syntax) = ctx.syntax_set.find_syntax_by_extension(ext)
    {
        return syntax;
    }
    ctx.syntax_set.find_syntax_plain_text()
}

pub fn highlight_code_spans(
    code: &str,
    file_path: &str,
    base_style: Style,
    emphasize: bool,
) -> Vec<Span<'static>> {
    let normalized = normalize_for_terminal(code);
    if normalized.is_empty() {
        return vec![Span::styled(String::new(), base_style)];
    }

    let ctx = context();
    let syntax = syntax_for_path(ctx, file_path);

    let mut highlighter = HighlightLines::new(syntax, &ctx.theme);
    let regions = match highlighter.highlight_line(&normalized, &ctx.syntax_set) {
        Ok(regions) => regions,
        Err(_) => {
            return vec![Span::styled(
                normalized,
                if emphasize {
                    base_style.add_modifier(Modifier::BOLD)
                } else {
                    base_style
                },
            )];
        }
    };

    regions
        .into_iter()
        .map(|(st, text)| {
            let mut style = base_style.fg(Color::Rgb(
                st.foreground.r,
                st.foreground.g,
                st.foreground.b,
            ));
            if emphasize {
                style = style.add_modifier(Modifier::BOLD);
            }
            Span::styled(text.to_string(), style)
        })
        .collect()
}

fn normalize_for_terminal(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\t' => out.push_str("    "),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
