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
    app::{GameView, Pane},
    game::Game,
};

pub use body::BodyLayout;

/// 記事とリンクを60:40で並べ、経過時間・選択状態・通信状態を表示する。
pub fn draw(
    frame: &mut Frame<'_>,
    area: Rect,
    game: &Game,
    view: &mut GameView,
    loading: bool,
    error: Option<&str>,
    show_cursor: bool,
) {
    let [header, main, route, footer] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(0),
        Constraint::Length(if area.height < 14 { 1 } else { 3 }),
        Constraint::Length(3),
    ])
    .areas(area);
    let [body, links] =
        Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(main);

    let elapsed = format_elapsed(game.elapsed_at(Instant::now()));
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(format!("ターン: {}  経過: {elapsed}", game.turns())).bold(),
            Line::from(format!("開始: {}", game.start_title())),
            Line::from(format!("目標: {}", game.goal.title)),
        ])
        .block(
            Block::new()
                .title("ウィキレース")
                .borders(ratatui::widgets::Borders::TOP),
        ),
        header,
    );

    let body_block = pane(game.current.page.title.as_str(), view.focus == Pane::Body);
    let inner = body_block.inner(body);
    frame.render_widget(body_block, body);
    let visible = view
        .body_layout
        .draw(frame, inner, &game.current, &mut view.body);
    view.search
        .set_visible(&game.current.links, visible, &mut view.links);
    draw_links(frame, links, &game.current.links, view, show_cursor);
    draw_route(frame, route, game.route());
    let controls = if view.search.input().is_some() {
        "Enter: 検索確定  Esc: 取消"
    } else {
        "/: リンク検索  Enter: 移動  Tab: 切替  ?: ヘルプ  s: 出典  q: 中断"
    };
    super::draw_footer(
        frame,
        footer,
        controls,
        loading.then_some("記事を取得中（計測停止） Escでキャンセル"),
        error,
    );
}

/// 最新の移動が狭い端末でも確認できるよう、経路の末尾を右から詰める。
fn draw_route(frame: &mut Frame<'_>, area: Rect, route: &[String]) {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;

    let path = route.join(" → ");
    let (inner, prefix) = if area.height >= 3 {
        let block = Block::bordered().title("移動履歴");
        let inner = block.inner(area);
        frame.render_widget(block, area);
        (inner, "")
    } else {
        (area, "移動履歴: ")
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

/// 検索入力と絞り込んだリンクを、右ペインだけに表示する。
fn draw_links(
    frame: &mut Frame<'_>,
    area: Rect,
    titles: &[String],
    view: &mut GameView,
    show_cursor: bool,
) {
    let count = view.search.count();
    let title = if view.search.is_filtered() {
        format!("リンク ({count}/{})", view.search.visible_count())
    } else {
        format!("リンク ({count})")
    };
    let block = pane(title, view.focus == Pane::Links);
    let mut list = block.inner(area);
    frame.render_widget(block, area);

    if let Some(input) = view.search.input() {
        let [prompt, rest] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(list);
        let [prefix, field] =
            Layout::horizontal([Constraint::Length(2), Constraint::Min(0)]).areas(prompt);
        frame.render_widget(Paragraph::new("/ ").cyan(), prefix);
        super::draw_input_line(frame, field, input, show_cursor);
        list = rest;
    }

    view.link_height = list.height;
    if count == 0 {
        let message = if view.search.is_filtered() {
            "一致するリンクなし"
        } else {
            "表示範囲にリンクなし"
        };
        frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: false }), list);
    } else {
        let items = (0..count).filter_map(|row| view.search.link_at(titles, row));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(Style::new().cyan().reversed().bold()),
            list,
            &mut view.links,
        );
    }
}

/// フォーカス中のペインを枠色と記号で区別する。
fn pane<'a>(title: impl Into<Line<'a>>, focused: bool) -> Block<'a> {
    let title = title.into();
    if focused {
        let mut spans = vec![Span::raw("▶ ")];
        spans.extend(title.spans);
        Block::bordered()
            .title(Line::from(spans))
            .border_style(Style::new().cyan())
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
