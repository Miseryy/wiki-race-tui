use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};

use crate::{
    app::Scroll,
    game::{GameMode, Score},
    ui_config::{Action, UiConfig},
};

/// 確定した成績と、開始記事からの全経路をスクロール可能な画面で表示する。
pub fn draw(
    frame: &mut Frame<'_>,
    area: Rect,
    score: &Score,
    scroll: &mut Scroll,
    ui: &UiConfig,
    loading: bool,
    error: Option<&str>,
) {
    let lang = ui.language;
    let [summary, route, footer] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(vec![
            summary_line(score, ui),
            Line::from(format!("{}: {}", lang.text("開始", "Start"), score.start)),
            Line::from(format!("{}: {}", lang.text("目標", "Goal"), score.goal)),
        ])
        .block(Block::bordered().title(lang.text("リザルト", "Result"))),
        summary,
    );
    let block = Block::bordered().title(lang.text("移動経路", "Route"));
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
        &format!(
            "{}: {}  {}: {}  {}",
            ui.key(Action::Retry),
            Action::Retry.label(lang),
            ui.key(Action::Source),
            lang.text("出典", "Source"),
            lang.text("Esc: メニュー", "Esc: Menu")
        ),
        loading.then_some(lang.text(
            "開始記事を取得中… Escでキャンセル",
            "Loading start article… Esc to cancel",
        )),
        error,
        ui.theme,
    );
}

/// 保存済みの成績を新しいものから表示し、各プレイの経路も閲覧できるようにする。
pub fn draw_history(
    frame: &mut Frame<'_>,
    area: Rect,
    scores: &[Score],
    scroll: &mut Scroll,
    ui: &UiConfig,
) {
    let lang = ui.language;
    let [content, footer] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let block = Block::bordered().title(format!(
        "{} ({})",
        lang.text("プレイ履歴", "History"),
        scores.len()
    ));
    let inner = block.inner(content);
    frame.render_widget(block, content);
    let mut lines = Vec::new();
    for score in scores.iter().rev() {
        let mode = match score.mode {
            GameMode::Custom => lang.text("カスタム", "Custom"),
            GameMode::Random => lang.text("ランダム", "Random"),
        };
        lines.push(Line::from(format!(
            "{}  {mode} ({})",
            score.played_at, score.language
        )));
        lines.push(summary_line(score, ui));
        lines.push(Line::from(format!(
            "{}: {}  {}: {}",
            lang.text("開始", "Start"),
            score.start,
            lang.text("目標", "Goal"),
            score.goal,
        )));
        lines.push(Line::from(format!(
            "{}: {}",
            lang.text("経路", "Route"),
            score.route.join(" → ")
        )));
        lines.push(Line::default());
    }
    if lines.is_empty() {
        lines.push(Line::from(
            lang.text("保存されたプレイ履歴はありません", "No saved games"),
        ));
    }
    super::draw_scrolled(
        frame,
        inner,
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        scroll,
    );
    frame.render_widget(
        Paragraph::new(lang.text("Esc: メニュー  ↑↓: スクロール", "Esc: Menu  ↑↓: Scroll")).dim(),
        footer,
    );
}

/// リザルトと履歴でクリア状態・ターン数・経過時間を同じ形式で示す。
fn summary_line(score: &Score, ui: &UiConfig) -> Line<'static> {
    let lang = ui.language;
    let outcome = if score.cleared {
        lang.text("クリア！", "Cleared!").fg(ui.theme.success())
    } else {
        lang.text("中断", "Aborted").fg(ui.theme.warning())
    };
    let elapsed = super::game::format_elapsed(score.elapsed);
    Line::from(vec![
        outcome.bold(),
        format!(
            "  {}: {}  {elapsed}",
            lang.text("ターン", "Turns"),
            score.turns
        )
        .into(),
    ])
}
