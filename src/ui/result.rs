use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};

use crate::{app::Scroll, game::Score};

/// 確定した成績と、開始記事からの全経路をスクロール可能な画面で表示する。
pub fn draw(
    frame: &mut Frame<'_>,
    area: Rect,
    score: &Score,
    scroll: &mut Scroll,
    loading: bool,
    error: Option<&str>,
) {
    let [summary, route, footer] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(vec![
            summary_line(score),
            Line::from(format!("開始: {}", score.start)),
            Line::from(format!("目標: {}", score.goal)),
        ])
        .block(Block::bordered().title("リザルト")),
        summary,
    );
    let block = Block::bordered().title("移動経路");
    let inner = block.inner(route);
    frame.render_widget(block, route);
    let lines: Vec<_> = score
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
    super::draw_footer(
        frame,
        footer,
        "r: リトライ  Enter: メニュー  j/k: スクロール  s: 出典",
        loading.then_some("開始記事を取得中… Escでキャンセル"),
        error,
    );
}

/// 保存済みの成績を新しいものから表示し、各プレイの経路も閲覧できるようにする。
pub fn draw_history(frame: &mut Frame<'_>, area: Rect, scores: &[Score], scroll: &mut Scroll) {
    let [content, footer] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let block = Block::bordered().title(format!("プレイ履歴（{}件）", scores.len()));
    let inner = block.inner(content);
    frame.render_widget(block, content);
    let mut lines = Vec::new();
    for score in scores.iter().rev() {
        lines.push(Line::from(format!(
            "{}　{}（{}版）",
            score.played_at,
            score.mode.label(),
            score.language
        )));
        lines.push(summary_line(score));
        lines.push(Line::from(format!(
            "開始: {}　目標: {}",
            score.start, score.goal
        )));
        lines.push(Line::from(format!("経路: {}", score.route.join(" → "))));
        lines.push(Line::default());
    }
    if lines.is_empty() {
        lines.push(Line::from("保存されたプレイ履歴はありません"));
    }
    super::draw_scrolled(
        frame,
        inner,
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        scroll,
    );
    frame.render_widget(
        Paragraph::new("Esc: メニュー  j/k: スクロール").dim(),
        footer,
    );
}

/// リザルトと履歴でクリア状態・ターン数・経過時間を同じ形式で示す。
fn summary_line(score: &Score) -> Line<'static> {
    let outcome = if score.cleared {
        "クリア！".green()
    } else {
        "中断".yellow()
    };
    let elapsed = super::game::format_elapsed(score.elapsed);
    Line::from(vec![
        outcome.bold(),
        format!("  {}ターン  {elapsed}", score.turns).into(),
    ])
}
