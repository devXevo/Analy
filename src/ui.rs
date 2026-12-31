use crate::analytics::{fmt_dur, RangeKind, Summary};
use crate::collector::display_name;
use crate::skills::SkillsReport;
use chrono::{Datelike, Local, NaiveDate, Timelike};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Padding, Paragraph, Row, Table, Wrap};
use ratatui::{style::Stylize, Frame};
use std::time::Instant;

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Dashboard,
    Analytics,
    Skills,
}

pub struct App {
    pub view: View,
    pub theme: &'static Theme,
    pub trend: bool,
    pub bars: bool,
    pub kind: RangeKind,
    pub ref_date: NaiveDate,
    pub input: String,
    pub input_active: bool,
    pub show_help: bool,
    pub summary: Summary,
    pub buckets: Vec<(String, i64)>,
    pub trend_buckets: Vec<(String, i64)>,
    pub skills: SkillsReport,
    pub foreground: String,
    pub foreground_exe: String,
    pub foreground_since: Option<Instant>,
    pub ticks: u64,
    pub message: String,
}

fn app_color(theme: &Theme, name: &str) -> Color {
    let hash = name
        .bytes()
        .fold(0_u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
    let palette = [
        theme.green,
        theme.primary,
        theme.blue,
        theme.pink,
        theme.accent,
        theme.bright,
    ];
    palette[(hash as usize) % palette.len()]
}

fn app_label(exe_name: &str, exe_path: &str) -> String {
    let p = exe_path.to_lowercase();
    let n = exe_name.to_lowercase();
    if n == "chrome.exe" && p.contains("\\helium\\") {
        return "Helium".to_string();
    }
    display_name(exe_name)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    if max <= 2 {
        return text.chars().take(max).collect();
    }
    let mut s: String = text.chars().take(max - 2).collect();
    s.push_str("..");
    s
}

/// Index of the bucket containing today, if the selected period contains today.
fn today_bucket(app: &App) -> Option<usize> {
    let today = Local::now().date_naive();
    match app.kind {
        RangeKind::Day => (app.ref_date == today).then(|| Local::now().hour() as usize),
        RangeKind::Week => {
            let dow = app.ref_date.weekday().num_days_from_monday() as i64;
            let mon = app.ref_date - chrono::Duration::days(dow);
            let idx = (today - mon).num_days();
            (0..7).contains(&idx).then_some(idx as usize)
        }
        RangeKind::Month => (app.ref_date.year() == today.year()
            && app.ref_date.month() == today.month())
        .then_some((today.day() - 1) as usize),
    }
}

fn bold(color: Color) -> Style {
    Style::default().fg(color).bold()
}

fn tab(theme: &Theme, key: &str, name: &str, selected: bool) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!(" {key}"), bold(theme.pink)),
        Span::styled(
            format!("{name} "),
            if selected {
                bold(theme.bright)
            } else {
                Style::default().fg(theme.muted)
            },
        ),
    ]
}

fn pane(
    theme: &Theme,
    f: &mut Frame,
    area: Rect,
    title: Line,
    meta: String,
    focused: bool,
) -> Rect {
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(if focused {
            bold(theme.blue)
        } else {
            Style::default().fg(theme.grid)
        })
        .padding(Padding::horizontal(u16::from(area.width >= 32)));
    if title.width() + meta.len() + 6 <= area.width as usize && !meta.is_empty() {
        block = block.title(
            Line::styled(
                format!(" {meta} "),
                if focused { theme.text } else { theme.muted },
            )
            .right_aligned(),
        );
    }
    block = block.title(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

pub fn draw(f: &mut Frame, app: &App) {
    let theme = app.theme;
    let area = f.area();
    f.render_widget(Block::default().bg(theme.background).fg(theme.text), area);
    if area.width < 72 || area.height < 18 {
        f.render_widget(
            Paragraph::new("Analy needs at least 72x18 to render cleanly."),
            area,
        );
        return;
    }
    let [body, footer] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    if app.view == View::Skills {
        draw_skills(f, app, body)
    } else {
        draw_dashboard(f, app, body)
    }
    render_footer(f, footer, app);
    if app.show_help {
        let help = "Tab or 1/2/3   Dashboard / Analytics / Skills
d / w / m      Day / week / month
h/l or ←/→     Previous / next period
g              Current period
t              Activity / top app trend
b              Dotted line / bars
c              Cycle themes (saved automatically)
/theme dracula Select by name · /theme lists names
r              Refresh and scan skills
/              Enter a command
/dashboard   /analytics day|week|month   /skills
/day /week /month /prev /next /today /help /quit
Esc or ?       Close help";
        let popup = Rect::new(
            area.x + (area.width - 56) / 2,
            area.y + (area.height - 15) / 2,
            56,
            15,
        );
        f.render_widget(Clear, popup);
        f.render_widget(Block::default().bg(theme.background).fg(theme.text), popup);
        let inner = pane(
            theme,
            f,
            popup,
            Line::styled(" Analy ", bold(theme.bright)),
            "Help".into(),
            true,
        );
        f.render_widget(Paragraph::new(help), inner);
    }
}

fn draw_dashboard(f: &mut Frame, app: &App, area: Rect) {
    let theme = app.theme;
    use Constraint::*;
    let [left, right] = Layout::horizontal([Length((area.width * 3 / 10).max(24)), Fill(1)])
        .spacing(1)
        .areas(area);
    let gap = u16::from(area.height >= 28);
    let [clock, apps] = Layout::vertical([Percentage(50), Fill(1)])
        .spacing(gap)
        .areas(left);
    let [summary, chart] = Layout::vertical([Percentage(45), Fill(1)])
        .spacing(gap)
        .areas(right);
    let home = app.view == View::Dashboard;
    let names = match clock.width {
        38.. => [" Dashboard", " Analytics", " Skills"],
        29.. => [" Home", " Stats", " Skills"],
        _ => ["Home", "Stats", "Skills"],
    };
    let mut tabs = Vec::new();
    for (i, name) in names.iter().enumerate() {
        tabs.push(Span::styled(format!(" {}", i + 1), bold(theme.pink)));
        tabs.push(Span::styled(
            *name,
            if i == usize::from(!home) {
                bold(theme.bright)
            } else {
                Style::default().fg(theme.muted)
            },
        ));
    }
    let inner = pane(theme, f, clock, Line::from(tabs), String::new(), home);
    render_time(f, inner, app);
    let inner = pane(
        theme,
        f,
        apps,
        Line::styled(" Top apps ", bold(theme.text)),
        format!("{} apps", app.summary.distinct_apps),
        false,
    );
    render_apps(f, inner, app);
    let (start, _) = app.kind.bounds(app.ref_date);
    let date = match app.kind {
        RangeKind::Day => app.ref_date.format("%a %b %e, %Y").to_string(),
        RangeKind::Week => format!("Week of {}", &start[..10]),
        RangeKind::Month => app.ref_date.format("%B %Y").to_string(),
    };
    let mut periods = Vec::new();
    for (kind, key, rest) in [
        (RangeKind::Day, "D", "ay"),
        (RangeKind::Week, "W", "eek"),
        (RangeKind::Month, "M", "onth"),
    ] {
        periods.extend(tab(theme, key, rest, app.kind == kind));
    }
    // Keep the date visible: drop the clock first when both cannot fit.
    let time = Local::now().format("%H:%M:%S").to_string();
    let title_w: usize = periods.iter().map(|s| s.width()).sum();
    let combined = format!("{date} · {time}");
    let meta = if title_w + combined.len() + 6 > summary.width as usize {
        date
    } else {
        combined
    };
    let inner = pane(theme, f, summary, Line::from(periods), meta, false);
    render_summary(f, inner, app);
    let mut graphs = tab(theme, "", "Activity", !app.trend);
    graphs.extend(tab(theme, "T", "rend", app.trend));
    let inner = pane(
        theme,
        f,
        chart,
        Line::from(graphs),
        format!("{} skills loaded", app.skills.loaded.len()),
        !home,
    );
    render_chart(f, inner, app);
}

fn row(area: Rect, y: u16) -> Rect {
    Rect::new(area.x, area.y + y, area.width, 1)
}

fn centered(f: &mut Frame, area: Rect, y: u16, text: impl Into<String>, style: impl Into<Style>) {
    f.render_widget(Line::styled(text.into(), style).centered(), row(area, y));
}

// Five rows per glyph, with one cell of spacing between glyphs.
fn block_text(f: &mut Frame, area: Rect, text: &str, base: Color) {
    const FONT: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let glyph = |c| match c {
        b'0'..=b'9' => (3, FONT[(c - b'0') as usize]),
        b':' => (1, [0, 1, 0, 1, 0]),
        b'A' => (3, [2, 5, 7, 5, 5]),
        b'P' => (3, [7, 5, 7, 4, 4]),
        b'M' => (5, [17, 27, 21, 17, 17]),
        _ => (1, [0; 5]),
    };
    let width = text
        .bytes()
        .map(|c| glyph(c).0 + 1)
        .sum::<u16>()
        .saturating_sub(1);
    if width > area.width || area.height < 5 {
        return;
    }
    let mut x = area.x + (area.width - width) / 2;
    for c in text.bytes() {
        let (w, masks) = glyph(c);
        for (y, mask) in masks.iter().enumerate() {
            let color = match base {
                Color::Rgb(r, g, b) => {
                    let shade = |v: u8| (v as usize + (255 - v as usize) * (4 - y) / 6) as u8;
                    Color::Rgb(shade(r), shade(g), shade(b))
                }
                _ => base,
            };
            for i in 0..w {
                if mask & (1 << (w - i - 1)) != 0 {
                    f.buffer_mut()[(x + i, area.y + y as u16)]
                        .set_symbol("█")
                        .set_fg(color);
                }
            }
        }
        x += w + 1;
    }
}

fn render_time(f: &mut Frame, a: Rect, app: &App) {
    let theme = app.theme;
    let secs = app.summary.total_secs;
    let large = a.height >= 11;
    let top = (a.height.saturating_sub(11)) / 3;
    let mut y = top;
    if large {
        let clock = if secs < 3600 {
            format!("{:02}:{:02}", secs / 60, secs % 60)
        } else {
            format!("{:02}:{:02}", secs / 3600, secs / 60 % 60)
        };
        block_text(
            f,
            Rect {
                height: 5,
                ..row(a, y)
            },
            &clock,
            theme.accent,
        );
        y += 5;
    }
    centered(
        f,
        a,
        y,
        format!("Tracked  {}", fmt_dur(secs)),
        bold(if large { theme.text } else { theme.accent }),
    );
    centered(
        f,
        a,
        y + 1,
        format!("Focus time  {}", fmt_dur(app.summary.longest_secs)),
        theme.text,
    );
    let active = !app.foreground_exe.is_empty();
    let name = if active {
        display_name(&app.foreground_exe)
    } else {
        "Idle".into()
    };
    let elapsed = app
        .foreground_since
        .map(|t| t.elapsed().as_secs())
        .unwrap_or(0);
    let live = y + 2 + (a.height - y - 5) / 2;
    centered(f, a, live, "── Currently active ──", theme.muted);
    centered(
        f,
        a,
        live + 1,
        truncate(&name, a.width as usize),
        bold(theme.primary),
    );
    let dot = if active && app.ticks % 20 < 10 {
        "●"
    } else {
        "○"
    };
    centered(
        f,
        a,
        live + 2,
        format!(
            "{dot} {:02}:{:02}:{:02}",
            elapsed / 3600,
            elapsed / 60 % 60,
            elapsed % 60
        ),
        theme.green,
    );
}

fn render_summary(f: &mut Frame, a: Rect, app: &App) {
    let theme = app.theme;
    let [left, divider, right] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(a);
    let s = &app.summary;
    let peak = s
        .by_hour
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0)
        .max_by_key(|(_, v)| *v);
    let hour = peak
        .map(|(h, _)| format!("{} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }))
        .unwrap_or_else(|| "—".into());
    let big = a.height >= 10;
    let y = if big { 6 } else { 1 };
    for i in 0..a.height - 1 {
        f.render_widget(Line::styled("│", theme.grid), row(divider, i));
    }
    centered(f, left, 0, "Peak hour", theme.text);
    // Height >= 8: at 7 the block's last row (row 5) collides with the
    // `Now` line drawn at height - 2.
    if peak.is_some() && a.height >= 8 && left.width >= 19 {
        block_text(
            f,
            Rect {
                height: 5,
                ..row(left, 1)
            },
            &hour,
            theme.pink,
        );
    } else {
        centered(f, left, (a.height - 1) / 2, hour, bold(theme.primary));
    }
    centered(f, right, 0, "Apps used", theme.text);
    if big {
        block_text(
            f,
            Rect {
                height: 5,
                ..row(right, 1)
            },
            &s.distinct_apps.to_string(),
            theme.blue,
        );
    }
    centered(
        f,
        right,
        y,
        format!("{} apps", s.distinct_apps),
        bold(theme.primary),
    );
    if let Some(top) = s.top_apps.first() {
        centered(
            f,
            right,
            y + 1,
            truncate(
                &app_label(&top.exe_name, &top.exe_path),
                right.width as usize,
            ),
            bold(theme.blue),
        );
        if y + 2 < a.height - 1 {
            centered(
                f,
                right,
                y + 2,
                format!("{} in top app", fmt_dur(top.seconds)),
                theme.text,
            );
        }
    }
    let mut tabs = vec![Span::styled("[g today] ", bold(theme.primary))];
    for kind in [RangeKind::Day, RangeKind::Week, RangeKind::Month] {
        tabs.push(Span::styled(
            format!("[{}] ", kind.label()),
            if app.kind == kind {
                bold(theme.accent)
            } else {
                Style::default().fg(theme.muted)
            },
        ));
    }
    tabs.push(Span::styled(" h/l period", theme.text));
    f.render_widget(Line::from(tabs), row(a, a.height - 1));
    if a.height >= 4 {
        centered(
            f,
            left,
            a.height - 2,
            format!("Now  {}", Local::now().format("%H:%M:%S")),
            bold(theme.bright),
        );
    }
}
fn render_apps(f: &mut Frame, a: Rect, app: &App) {
    let theme = app.theme;
    let s = &app.summary;
    if s.top_apps.is_empty() {
        centered(f, a, 1, "No apps recorded", theme.muted);
        return;
    }
    let wide = a.width >= 30;
    let mut y = 0;
    if a.height >= 10 {
        f.render_widget(Line::styled("── Usage by app ──", theme.muted), row(a, 0));
        y += 1;
    }
    let values = if wide { 16 } else { 8 };
    let capacity = a.height - y;
    let gauges = (capacity.saturating_sub(s.top_apps.len().min(capacity as usize) as u16))
        .max(1)
        .min(capacity / 2);
    for (i, item) in s
        .top_apps
        .iter()
        .take((capacity - gauges) as usize)
        .enumerate()
    {
        let name = app_label(&item.exe_name, &item.exe_path);
        let style = if i == 0 {
            bold(theme.accent)
        } else {
            bold(theme.text)
        };
        let [label, time] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(values)]).areas(row(a, y));
        f.render_widget(
            Line::styled(truncate(&name, label.width as usize), style),
            label,
        );
        let fraction = item.seconds as f64 / s.total_secs.max(1) as f64;
        let mut value = fmt_dur(item.seconds);
        if wide {
            value.push_str(&format!(" {:5.1}%", fraction * 100.));
        }
        f.render_widget(
            Line::styled(
                value,
                if i == 0 {
                    theme.primary
                } else {
                    app_color(theme, &item.category)
                },
            )
            .right_aligned(),
            time,
        );
        y += 1;
        if i < gauges as usize {
            let units = (fraction.clamp(0., 1.) * a.width as f64 * 8.).round() as usize;
            let mut bar = "█".repeat(units / 8);
            if !units.is_multiple_of(8) {
                bar.push([' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'][units % 8]);
            }
            f.render_widget(
                Paragraph::new(bar).fg(theme.primary).bg(theme.grid),
                row(a, y),
            );
            y += 1;
        }
    }
}

fn render_chart(f: &mut Frame, a: Rect, app: &App) {
    let theme = app.theme;
    use Constraint::*;
    let data = if app.trend {
        &app.trend_buckets
    } else {
        &app.buckets
    };
    let subject = if app.trend {
        app.summary
            .top_apps
            .first()
            .map(|v| app_label(&v.exe_name, &v.exe_path))
            .unwrap_or_else(|| "Top app".into())
    } else {
        "Activity".into()
    };
    let unit = if app.kind == RangeKind::Day {
        "hour"
    } else {
        "day"
    };
    let [header, body, ticks, help] =
        Layout::vertical([Length(1), Min(3), Length(1), Length(1)]).areas(a);
    f.render_widget(
        Line::styled("t trend  ·  b line/bars  ·  r refresh", theme.text).right_aligned(),
        help,
    );
    let Some((index, (_, peak))) = data
        .iter()
        .enumerate()
        .filter(|(_, v)| v.1 > 0)
        .max_by_key(|(_, v)| v.1)
    else {
        centered(
            f,
            body,
            body.height / 2,
            "No activity in this period",
            theme.text,
        );
        return;
    };
    let when = |i: usize| match app.kind {
        RangeKind::Day => format!("{i:02}:00"),
        RangeKind::Week => data[i].0.clone(),
        RangeKind::Month => format!("Day {:02}", i + 1),
    };
    let peak_text = format!("Peak {} / {}", when(index), fmt_dur(*peak));
    let [title, value] = Layout::horizontal([Fill(1), Length(peak_text.len() as u16)])
        .spacing(1)
        .areas(header);
    f.render_widget(
        Line::styled(format!("{subject} by {unit}"), bold(theme.primary)),
        title,
    );
    f.render_widget(Line::styled(peak_text, bold(theme.pink)), value);
    let scale = axis_scale(*peak);
    let divisions = if body.height >= 12 && scale % 4 == 0 {
        4u16
    } else {
        2
    };
    let labels: Vec<_> = (0..=divisions)
        .map(|step| fmt_dur(scale * i64::from(divisions - step) / i64::from(divisions)))
        .collect();
    let gutter = labels.iter().map(String::len).max().unwrap_or(0) as u16 + 1;
    let details = if body.width >= 73 { 22 } else { 0 };
    let [list, axis, plot] =
        Layout::horizontal([Length(details), Length(gutter), Fill(1)]).areas(body);
    if details > 0 {
        f.render_widget(Line::styled("── Most active ──", theme.muted), row(list, 0));
        let mut ranked: Vec<_> = data.iter().enumerate().filter(|(_, b)| b.1 > 0).collect();
        ranked.sort_by_key(|(_, b)| std::cmp::Reverse(b.1));
        for (j, (i, (_, secs))) in ranked
            .into_iter()
            .take(list.height as usize - 1)
            .enumerate()
        {
            let color = if i == index { theme.accent } else { theme.text };
            f.render_widget(
                Line::styled(format!("{:<8} {:>8}", when(i), fmt_dur(*secs)), color),
                row(list, j as u16 + 1),
            );
        }
    }
    let last = plot.height - 1;
    for (step, label) in labels.iter().enumerate() {
        let offset = ((step * last as usize + divisions as usize / 2) / divisions as usize) as u16;
        f.render_widget(
            Line::styled(format!("{label} "), theme.text).right_aligned(),
            row(axis, offset),
        );
    }
    let current = today_bucket(app);
    if app.bars {
        f.render_widget(
            Line::styled("─".repeat(plot.width as usize), theme.grid),
            row(plot, last),
        );
        draw_bars(
            theme,
            f.buffer_mut(),
            Rect {
                height: last,
                ..plot
            },
            data,
            scale,
            current,
            theme.primary,
        );
    } else {
        draw_series(theme, f, plot, data, scale);
    }
    draw_labels(
        theme,
        f.buffer_mut(),
        Rect {
            x: plot.x,
            width: plot.width,
            ..ticks
        },
        app.kind,
        data,
        current,
    );
}

fn draw_series(theme: &Theme, f: &mut Frame, area: Rect, data: &[(String, i64)], scale: i64) {
    use ratatui::widgets::canvas::{Canvas, Line as Segment};
    // Two horizontal dots per cell. Sample at the same centers as the bar view.
    let x = |i| (slot(area, i, data.len()).0 - area.x) as f64 * 2.;
    let canvas = Canvas::default()
        .background_color(theme.background)
        .marker(ratatui::symbols::Marker::Braille)
        .x_bounds([0., area.width as f64 * 2. - 1.])
        .y_bounds([0., scale as f64])
        .paint(|ctx| {
            for (i, pair) in data.windows(2).enumerate() {
                ctx.draw(&Segment {
                    x1: x(i),
                    x2: x(i + 1),
                    y1: pair[0].1 as f64,
                    y2: pair[1].1 as f64,
                    color: theme.pink,
                });
            }
        });
    f.render_widget(canvas, area);
}

fn render_footer(f: &mut Frame, a: Rect, app: &App) {
    let theme = app.theme;
    if app.input_active || !app.message.is_empty() {
        let text = if app.input_active {
            format!("/{}", app.input)
        } else {
            app.message.clone()
        };
        f.render_widget(Line::styled(text, bold(theme.accent)), a);
        return;
    }
    let focus = match app.view {
        View::Dashboard => "dashboard",
        View::Analytics => "analytics",
        View::Skills => "skills",
    };
    let mut spans = vec![Span::styled(" Analy ", theme.text)];
    let now = Local::now().format("%H:%M:%S");
    if a.width >= 112 {
        spans.push(Span::styled(
            format!("v{} │ {} ", env!("CARGO_PKG_VERSION"), now),
            theme.text,
        ));
    } else {
        spans.push(Span::styled(format!("{now} "), theme.text));
    }
    spans.extend([
        Span::styled("│ Focus: ", theme.text),
        Span::styled(focus, bold(theme.primary)),
    ]);
    spans.extend([
        Span::styled(" │ c Theme: ", theme.text),
        Span::styled(theme.name, bold(theme.accent)),
    ]);
    let controls = if a.width >= 100 { // worst-case footer (dashboard+9-char theme) is 100 cells
        " │ Tab: switch · / command · ? help · q quit"
    } else {
        " │ ? help q quit" // narrow: room for the clock instead of "Tab /"
    };
    spans.push(Span::styled(controls, theme.text));
    f.render_widget(Line::from(spans), a);
}

// Round up to a readable duration with an integral midpoint.
fn axis_scale(peak: i64) -> i64 {
    [
        2, 6, 10, 20, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400, 21600, 43200, 86400,
    ]
    .into_iter()
    .find(|&s| s >= peak)
    .unwrap_or_else(|| ((peak + 7199) / 7200) * 7200)
}

// Share the same partition for bars, ticks and the top application's trend.
fn slot(area: Rect, i: usize, count: usize) -> (u16, u16) {
    let edge = |j| area.x + (area.width as usize * j / count) as u16;
    let left = edge(i);
    let width = edge(i + 1) - left;
    (left + width / 2, width)
}

fn draw_bars(
    theme: &Theme,
    buf: &mut Buffer,
    area: Rect,
    data: &[(String, i64)],
    scale: i64,
    current: Option<usize>,
    color: Color,
) {
    const LEVELS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    for (i, (_, secs)) in data.iter().enumerate() {
        if *secs <= 0 {
            continue;
        }
        let (center, width) = slot(area, i, data.len());
        let size = width.saturating_sub(1).clamp(1, 6);
        let units =
            ((*secs as f64 / scale as f64 * area.height as f64 * 8.).round() as usize).max(1);
        // Stagger the bands when neighboring bars have no room for a gap.
        let phase = if (area.width as usize) < data.len() * 2 {
            i % 2
        } else {
            0
        };
        for row in 0..area.height {
            let level = units.saturating_sub(row as usize * 8).min(8);
            if level == 0 {
                break;
            }
            let x = center - size / 2;
            let ink = if Some(i) == current {
                theme.accent
            } else if color == theme.primary && (row as usize + phase) % 2 == 1 {
                theme.band
            } else {
                color
            };
            buf.set_string(
                x,
                area.bottom() - 1 - row,
                LEVELS[level].repeat(size as usize),
                ink,
            );
        }
    }
}

fn draw_labels(
    theme: &Theme,
    buf: &mut Buffer,
    area: Rect,
    kind: RangeKind,
    data: &[(String, i64)],
    current: Option<usize>,
) {
    let n = data.len();
    let step = match kind {
        RangeKind::Day if area.width < 72 => 6,
        RangeKind::Month if area.width < 96 => 7,
        _ => 1,
    };
    let mut next = area.x;
    for (i, (label, _)) in data.iter().enumerate() {
        let last = i + 1 == n;
        if !last && i % step != 0 {
            continue;
        }
        let text = if kind == RangeKind::Day {
            format!("{i:02}")
        } else {
            label.clone()
        };
        let width = text.len() as u16;
        let (center, _) = slot(area, i, n);
        let x = center
            .saturating_sub(width / 2)
            .clamp(area.x, area.right() - width);
        if x < next || (!last && x + width + 3 > area.right()) {
            continue;
        }
        buf.set_string(
            x,
            area.y,
            text,
            if Some(i) == current {
                theme.accent
            } else {
                theme.text
            },
        );
        next = x + width + 1;
    }
}

fn draw_skills(f: &mut Frame, app: &App, area: Rect) {
    let theme = app.theme;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(6)])
        .split(area);
    let rows = app.skills.loaded.iter().map(|s| {
        Row::new(vec![
            Cell::from(Span::styled(
                s.name.clone(),
                Style::default()
                    .fg(app_color(theme, &s.name))
                    .add_modifier(Modifier::BOLD),
            )),
            Cell::from(Span::styled(
                s.description.clone(),
                Style::default().fg(theme.text),
            )),
            Cell::from(Span::styled(
                s.root.to_string_lossy().into_owned(),
                Style::default().fg(theme.muted),
            )),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(25),
            Constraint::Percentage(50),
            Constraint::Percentage(25),
        ],
    )
    .header(
        Row::new(vec!["Skill (loaded)", "Description", "Source root"]).style(
            Style::default()
                .fg(theme.muted)
                .add_modifier(Modifier::BOLD),
        ),
    );
    let inner = pane(
        theme,
        f,
        chunks[0],
        Line::styled(" 3 Skills ", bold(theme.bright)),
        format!("{} loaded", app.skills.loaded.len()),
        true,
    );
    f.render_widget(table, inner);

    let broken = if app.skills.broken.is_empty() {
        "Broken skill dirs (no SKILL.md): none".to_string()
    } else {
        let list: Vec<String> = app
            .skills
            .broken
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        format!(
            "Broken skill dirs (no SKILL.md) - not loaded:\n{}",
            list.join("\n")
        )
    };
    let inner = pane(
        theme,
        f,
        chunks[1],
        Line::styled(" Broken ", bold(theme.text)),
        String::new(),
        false,
    );
    f.render_widget(
        Paragraph::new(broken)
            .style(Style::default().fg(theme.muted))
            .wrap(Wrap { trim: true }),
        inner,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn sample_app(view: View) -> App {
        let mut summary = Summary {
            total_secs: 2 * 3600,
            distinct_apps: 3,
            longest_secs: 1800,
            ..Summary::default()
        };
        summary.by_hour[14] = 3600;
        summary.top_apps = vec![
            crate::analytics::AppUsage {
                exe_name: "chrome.exe".into(),
                exe_path:
                    "C:\\Users\\devha\\AppData\\Local\\imput\\Helium\\Application\\chrome.exe"
                        .into(),
                category: "browser".into(),
                seconds: 3600,
            },
            crate::analytics::AppUsage {
                exe_name: "opencode-with-a-very-long-name.exe".into(),
                exe_path: "C:\\opencode.exe".into(),
                category: "dev".into(),
                seconds: 1800,
            },
        ];
        App {
            view,
            theme: &crate::theme::THEMES[0],
            trend: false,
            bars: false,
            kind: RangeKind::Week,
            ref_date: NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(),
            input: String::new(),
            input_active: false,
            show_help: false,
            summary,
            buckets: (0..7).map(|i| (format!("d{i}"), i * 900)).collect(),
            trend_buckets: (0..7).map(|i| (format!("d{i}"), (7 - i) * 300)).collect(),
            skills: SkillsReport::default(),
            foreground: String::new(),
            foreground_exe: "chrome.exe".into(),
            foreground_since: Some(Instant::now()),
            ticks: 0,
            message: String::new(),
        }
    }

    fn screen(app: &App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend()
            .buffer()
            .content
            .chunks(w as usize)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn short_sessions_have_visible_bars_and_complete_labels() {
        let mut app = sample_app(View::Dashboard);
        app.kind = RangeKind::Day;
        app.bars = true;
        app.summary.total_secs = 64;
        app.summary.by_hour = [0; 24];
        app.summary.by_hour[22] = 60;
        app.summary.by_hour[18] = 4;
        app.buckets = app
            .summary
            .by_hour
            .iter()
            .enumerate()
            .map(|(i, s)| (i.to_string(), *s))
            .collect();
        app.trend_buckets = app.buckets.clone();
        for (w, h) in [(72, 18), (120, 30)] {
            let output = screen(&app, w, h);
            for text in [
                "1m 04s",
                "Peak 22:00 / 1m",
                "30s",
                "Currently active",
                "q quit",
            ] {
                assert!(output.contains(text), "{text}");
            }
            let lines: Vec<_> = output.lines().collect();
            let axis = lines.iter().position(|line| line.contains("0s ─")).unwrap();
            let ticks = lines[axis + 1];
            for label in ["00", "06", "12", "18", "23"] {
                assert!(ticks.contains(label));
            }
            let x = ticks[..ticks.find("18").unwrap()].chars().count();
            assert!(lines[axis - 1]
                .chars()
                .skip(x)
                .take(2)
                .any(|c| "▁▂▃▄▅▆▇█".contains(c)));
        }
    }

    #[test]
    fn line_and_trend_follow_the_selected_series_and_focus() {
        let mut app = sample_app(View::Dashboard);
        app.buckets = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .into_iter()
            .zip([0, 0, 0, 60, 0, 0, 0])
            .map(|(key, v)| (key.into(), v))
            .collect();
        app.trend_buckets = app.buckets.clone();
        app.trend_buckets[3].1 = 4;
        let mut term = Terminal::new(TestBackend::new(120, 30)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        assert_eq!(buf[(0, 0)].fg, app.theme.blue);
        let output = screen(&app, 120, 30);
        assert!(output.contains("Skills"));
        assert!(output.contains("Peak Thu / 1m"));
        let lines: Vec<_> = output.lines().collect();
        let ticks = lines
            .iter()
            .find(|l| l.contains("Mon") && l.contains("Sun"))
            .unwrap();
        let center = ticks[..ticks.find("Thu").unwrap()].chars().count() + 1;
        let peak_y = lines
            .iter()
            .position(|l| l.contains("Most active"))
            .unwrap();
        let dot = &buf[(center as u16, peak_y as u16)];
        assert_eq!(dot.fg, app.theme.pink);
        assert!(('\u{2800}'..='\u{28ff}').contains(&dot.symbol().chars().next().unwrap()));
        app.view = View::Analytics;
        app.trend = true;
        let output = screen(&app, 72, 18);
        assert!(output.contains("Helium by day"));
        assert!(output.contains("Peak Thu / 4s"));
        term.draw(|f| draw(f, &app)).unwrap();
        assert_eq!(term.backend().buffer()[(0, 0)].fg, app.theme.grid);
        assert_eq!(term.backend().buffer()[(37, 14)].fg, app.theme.blue);
    }

    #[test]
    fn themes_cycle_across_views_and_fit_the_footer() {
        let mut app = sample_app(View::Dashboard);
        for theme in crate::theme::THEMES {
            assert_eq!(app.theme, theme);
            for view in [View::Dashboard, View::Analytics, View::Skills] {
                app.view = view;
                let mut term = Terminal::new(TestBackend::new(72, 18)).unwrap();
                term.draw(|f| draw(f, &app)).unwrap();
                let buf = term.backend().buffer();
                assert_eq!(buf[(0, 0)].bg, theme.background);
                let border = if view == View::Analytics {
                    theme.grid
                } else {
                    theme.blue
                };
                assert_eq!(buf[(0, 0)].fg, border);
                let footer: String = (0..72).map(|x| buf[(x, 17)].symbol()).collect();
                assert!(footer.contains(theme.name));
                assert!(footer.contains("q quit"));
            }
            app.theme = app.theme.next();
        }
        assert_eq!(app.theme.name, "tokyonight");
        app.show_help = true;
        assert!(screen(&app, 72, 18).contains("/theme dracula"));
    }

    #[test]
    fn theme_command_persists_across_reopens() {
        use crate::store::Store;
        let path = std::env::temp_dir().join(format!(
            "analy-theme-{}-{}.db",
            std::process::id(),
            Local::now().timestamp_micros()
        ));
        let mut app = sample_app(View::Dashboard);
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.load_theme().unwrap().name, "tokyonight");
            crate::exec_command(&mut app, &store, "theme Dracula", &[]).unwrap();
            assert_eq!(app.theme.name, "dracula");
            crate::exec_command(&mut app, &store, "theme unknown", &[]).unwrap();
            assert!(app.message.contains("dracula"));
            assert_eq!(app.theme.name, "dracula");
        }
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.load_theme().unwrap().name, "dracula");
            store
                .conn
                .execute(
                    "UPDATE preferences SET value='missing' WHERE key='theme'",
                    [],
                )
                .unwrap();
            assert_eq!(store.load_theme().unwrap().name, "tokyonight");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn commands_refresh_real_buckets_and_keep_view_navigation() {
        let mut app = sample_app(View::Dashboard);
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        store
            .conn
            .execute_batch(
                "
            INSERT INTO apps VALUES (1,'demo.exe','demo.exe','test','','');
            INSERT INTO sessions VALUES (1,1,'','2026-12-15T22:00:00','2026-12-15T22:01:04',64);
        ",
            )
            .unwrap();
        crate::exec_command(&mut app, &store, "analytics week", &[]).unwrap();
        assert_eq!(app.view, View::Analytics);
        assert_eq!(app.buckets[1], ("Tue".into(), 64));
        assert_eq!(app.trend_buckets, app.buckets);
        crate::exec_command(&mut app, &store, "month", &[]).unwrap();
        assert_eq!(app.buckets[14], ("15".into(), 64));
        crate::exec_command(&mut app, &store, "prev", &[]).unwrap();
        assert_eq!(app.summary.total_secs, 0);
        crate::exec_command(&mut app, &store, "next", &[]).unwrap();
        assert_eq!(app.summary.total_secs, 64);
        crate::exec_command(&mut app, &store, "skills", &[]).unwrap();
        assert_eq!(app.view, View::Skills);
        crate::exec_command(&mut app, &store, "dashboard", &[]).unwrap();
        assert_eq!(app.kind, RangeKind::Day);
        assert_eq!(app.view, View::Dashboard);
        assert_eq!(app.buckets.len(), 24);
    }

    #[test]
    fn peak_hour_shows_one_twelve_hour_value() {
        let mut app = sample_app(View::Dashboard);
        for (h, expected) in [(0, "12 AM"), (12, "12 PM"), (23, "11 PM")] {
            app.summary.by_hour = [0; 24];
            app.summary.by_hour[h] = 60;
            for (w, height) in [(72, 18), (72, 30), (120, 30)] {
                let output = screen(&app, w, height);
                let mut lines = output.lines().skip(1);
                let title = lines.next().unwrap();
                let start = title.find("Peak hour").unwrap();
                let x = title[..start].chars().count() - 5;
                let values: Vec<_> = lines
                    .take_while(|line| !line.contains("[g today]"))
                    .map(|line| line.chars().skip(x).take(19).collect::<String>())
                    .filter(|text| !text.trim().is_empty() && !text.contains("Now"))
                    .collect();
                if height == 18 {
                    assert_eq!(values.len(), 1);
                    assert_eq!(values[0].trim(), expected);
                } else {
                    assert_eq!(values.len(), 5);
                    let number = if h == 23 {
                        " █   █ "
                    } else {
                        " █  ███"
                    };
                    let suffix = if h == 0 {
                        " █  █   █"
                    } else {
                        "███ █   █"
                    };
                    assert_eq!(values[0], format!("{number}   {suffix}"));
                    assert!(values[2].ends_with("███ █ █ █"));
                    assert!(values
                        .iter()
                        .all(|line| line.chars().all(|c| c == ' ' || c == '█')));
                }
            }
        }
    }

    #[test]
    fn wall_clock_shows_in_clock_pane_and_footer_even_when_narrow() {
        let app = sample_app(View::Dashboard);
        let before = Local::now().format("%H:%M").to_string();
        let output = screen(&app, 80, 30); // < 112 cols: footer used to hide the time
        let after = Local::now().format("%H:%M").to_string();
        assert!(output.contains("Now"), "peak hour pane missing Now line:\n{output}");
        let now_line = output.lines().find(|l| l.contains("Now")).unwrap();
        let now_x = now_line.find("Now").unwrap();
        assert!(
            now_x >= 20,
            "Now line should sit under Peak hour (right pane), x={now_x}:\n{now_line}"
        );
        let header = output.lines().next().unwrap_or("");
        assert!(
            header.contains(&before) || header.contains(&after),
            "summary pane header missing time ({before}/{after}): {header}"
        );
        let footer = output.lines().last().unwrap_or("");
        assert!(
            footer.contains(&before) || footer.contains(&after),
            "footer missing time ({before}/{after}): {footer}"
        );
        // 94-99 cols used to pick long controls and clip "q quit".
        let out96 = screen(&app, 96, 30);
        assert!(out96.lines().last().unwrap_or("").contains("q quit"), "q quit clipped at 96 cols");
    }

    #[test]
    fn empty_period_has_no_fictitious_peak() {
        let mut app = sample_app(View::Analytics);
        app.summary = Summary::default();
        app.buckets.clear();
        let output = screen(&app, 72, 18);
        assert!(output.contains("No activity in this period"));
        assert!(output.contains("No apps recorded"));
        assert!(!output.contains("11 PM"));
    }

    #[test]
    fn month_keeps_last_day_at_minimum_width() {
        let mut app = sample_app(View::Analytics);
        app.kind = RangeKind::Month;
        app.buckets = (1..=31)
            .map(|i| (format!("{i:02}"), if i == 31 { 890 } else { 0 }))
            .collect();
        app.trend_buckets = app.buckets.clone();
        let output = screen(&app, 72, 18);
        assert!(output
            .lines()
            .any(|l| l.contains("01") && l.contains("15") && l.contains("31")));
    }

    #[test]
    fn renders_at_multiple_sizes_without_panicking() {
        for (w, h) in [(72, 18), (100, 28), (173, 46)] {
            for view in [View::Dashboard, View::Analytics, View::Skills] {
                let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                let app = sample_app(view);
                term.draw(|f| draw(f, &app)).unwrap();
            }
        }
    }
}
