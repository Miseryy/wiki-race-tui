use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};

use crate::{app::Scroll, game::GameResult};

/// 確定した成績と、開始記事からの全経路をスクロール可能な画面で表示する。
pub fn draw(frame: &mut Frame<'_>, area: Rect, result: &GameResult, scroll: &mut Scroll) {
    let [summary, route, footer] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    let outcome = if result.cleared {
        "クリア！".green()
    } else {
        "中断".yellow()
    };
    let elapsed = super::game::format_elapsed(result.elapsed);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                outcome.bold(),
                format!("  {}ターン  {elapsed}", result.route.len() - 1).into(),
            ]),
            Line::from(format!("開始: {}", result.route[0])),
            Line::from(format!("目標: {}", result.goal)),
        ])
        .block(Block::bordered().title("リザルト")),
        summary,
    );
    let block = Block::bordered().title("移動経路");
    let inner = block.inner(route);
    frame.render_widget(block, route);
    let lines: Vec<_> = result
        .route
        .iter()
        .enumerate()
        .map(|(index, title)| Line::from(format!("{index}: {title}")))
        .collect();
    super::draw_scrolled(
        frame,
        inner,
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        scroll,
    );
    frame.render_widget(
        Paragraph::new("Enter: メインメニュー  j/k: スクロール  s: 出典").dim(),
        footer,
    );
}
