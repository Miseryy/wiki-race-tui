mod body;

use std::time::{Duration, Instant};

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{Block, List, Paragraph, Wrap},
};

use crate::{
    app::{App, GameView, Pane, Screen},
    ui_config::{Action, Language, Theme, UiConfig},
};

pub use body::BodyLayout;

/// 記事とリンクを設定された比率で並べ、表示範囲のリンクだけを候補とする。
pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let loading = app.loading();
    let Screen::Playing(game) = &app.screen else {
        return;
    };
    let view = &mut app.view;
    let ui = &app.ui;
    let lang = ui.language;
    let stacked = area.width < 54 && area.height >= 16;
    let [header, main, route, footer] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(0),
        Constraint::Length(if stacked || area.height < 14 { 1 } else { 3 }),
        Constraint::Length(3),
    ])
    .areas(area);
    let percent = ui.body_percent.get();
    let [body, links] = if stacked {
        // 検索中も入力欄とリンクの各1行を同時に表示する。
        let proportional = (u32::from(main.height) * u32::from(percent) / 100) as u16;
        let body_height = proportional.clamp(3, main.height - 4);
        Layout::vertical([Constraint::Length(body_height), Constraint::Min(0)]).areas(main)
    } else {
        Layout::horizontal([
            Constraint::Percentage(percent),
            Constraint::Percentage(100 - percent),
        ])
        .areas(main)
    };

    let elapsed = format_elapsed(game.elapsed_at(Instant::now()));
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!(
                "{}: {}  {}: {elapsed}",
                lang.text("ターン", "Turns"),
                game.turns(),
                lang.text("経過", "Elapsed")
            ))
            .bold(),
            Line::from(format!(
                "{}: {}",
                lang.text("開始", "Start"),
                game.start_title()
            )),
            Line::from(format!(
                "{}: {}",
                lang.text("目標", "Goal"),
                game.goal.title
            )),
        ])
        .block(
            Block::new()
                .title(lang.text("ウィキレース", "Wiki Race"))
                .borders(ratatui::widgets::Borders::TOP),
        ),
        header,
    );

    let body_block = pane(
        game.current.page.title.as_str(),
        view.focus == Pane::Body,
        ui.theme,
    );
    let inner = body_block.inner(body);
    frame.render_widget(body_block, body);
    let visible = view
        .body_layout
        .draw(frame, inner, &game.current, &mut view.body, ui.theme);
    view.search
        .set_visible(&game.current.links, visible, &mut view.links);
    draw_links(
        frame,
        links,
        &game.current.links,
        view,
        app.dialog.is_none(),
        ui,
    );
    draw_route(frame, route, game.route(), lang);
    let controls = if view.search.input().is_some() {
        lang.text("Enter: 検索確定  Esc: 取消", "Enter: Apply  Esc: Cancel")
            .to_owned()
    } else {
        format!(
            "{}: {}  {}",
            ui.key(Action::Search),
            lang.text("検索", "Filter"),
            lang.text("Tab: 切替  F1: ヘルプ", "Tab: Switch  F1: Help")
        )
    };
    super::draw_footer(
        frame,
        footer,
        &controls,
        loading.then_some(lang.text(
            "記事を取得中（計測停止） Escでキャンセル",
            "Loading article (timer paused). Esc to cancel",
        )),
        app.error.as_deref(),
        ui.theme,
    );
}

/// 最新の移動が狭い端末でも確認できるよう、経路の末尾を右から詰める。
fn draw_route(frame: &mut Frame<'_>, area: Rect, route: &[String], lang: Language) {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;

    let path = route.join(" → ");
    let (inner, prefix) = if area.height >= 3 {
        let block = Block::bordered().title(lang.text("移動履歴", "Route"));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        (inner, "")
    } else {
        (area, lang.text("移動履歴: ", "Route: "))
    };
    let width = usize::from(inner.width).saturating_sub(prefix.width());
    let tail = if path.width() > width {
        let mut remaining = width.saturating_sub(1);
        let mut start = path.len();
        for (index, text) in path.grapheme_indices(true).rev() {
            let Some(next) = remaining.checked_sub(text.width()) else {
                break;
            };
            start = index;
            remaining = next;
        }
        format!("…{}", &path[start..])
    } else {
        path
    };
    frame.render_widget(Paragraph::new(format!("{prefix}{tail}")), inner);
}

/// リンクペインに検索入力と絞り込みの結果を表示する。
fn draw_links(
    frame: &mut Frame<'_>,
    area: Rect,
    titles: &[String],
    view: &mut GameView,
    show_cursor: bool,
    ui: &UiConfig,
) {
    let lang = ui.language;
    let accent = ui.theme.accent();
    let count = view.search.count();
    let label = lang.text("リンク", "Links");
    let title = if view.search.is_filtered() {
        format!("{label} ({count}/{})", view.search.visible_count())
    } else {
        format!("{label} ({count})")
    };
    let block = pane(title, view.focus == Pane::Links, ui.theme);
    let mut list = block.inner(area);
    frame.render_widget(block, area);

    if let Some(input) = view.search.input() {
        let [prompt, rest] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(list);
        let [prefix, field] =
            Layout::horizontal([Constraint::Length(2), Constraint::Min(0)]).areas(prompt);
        frame.render_widget(Paragraph::new("> ").fg(accent), prefix);
        super::draw_input_line(frame, field, input, show_cursor);
        list = rest;
    }

    view.link_height = list.height;
    if count == 0 {
        let message = if view.search.is_filtered() {
            lang.text("一致するリンクなし", "No matching links")
        } else {
            lang.text("表示範囲にリンクなし", "No links in view")
        };
        frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: false }), list);
    } else {
        let items = (0..count).filter_map(|row| view.search.link_at(titles, row));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(Style::new().fg(accent).reversed().bold()),
            list,
            &mut view.links,
        );
    }
}

/// フォーカス中のペインを枠色と記号で区別する。
fn pane<'a>(title: impl Into<Line<'a>>, focused: bool, theme: Theme) -> Block<'a> {
    let title = title.into();
    if focused {
        let mut spans = vec![Span::raw("▶ ")];
        spans.extend(title.spans);
        Block::bordered()
            .title(Line::from(spans))
            .border_style(Style::new().fg(theme.accent()))
    } else {
        Block::bordered().title(title)
    }
}

/// 単調増加時計で測った時間を分:秒.小数一桁に整形する。
pub(super) fn format_elapsed(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!(
        "{:02}:{:02}.{}",
        seconds / 60,
        seconds % 60,
        elapsed.subsec_millis() / 100
    )
}
