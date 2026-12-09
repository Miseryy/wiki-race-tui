use crate::app::{App, Field};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    widgets::{Block, List, ListState, Paragraph, Wrap},
};

/// Phase 1で選択可能な項目だけをメインメニューに表示する。
pub fn draw_menu(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let [title, list, settings, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(4),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new("ウィキレース")
            .bold()
            .centered()
            .block(Block::bordered()),
        title,
    );
    let mut selected = ListState::default().with_selected(Some(app.menu_choice));
    frame.render_stateful_widget(
        List::new(["カスタムゲーム", "終了"])
            .block(Block::bordered().title("メインメニュー"))
            .highlight_symbol("> ")
            .highlight_style(Style::new().cyan().bold()),
        list,
        &mut selected,
    );
    frame.render_widget(
        Paragraph::new(format!(
            "取得言語: {}    通信タイムアウト: {}秒\n現在の記事のリンクだけをたどり、目標記事を目指します。",
            app.language, app.timeout_seconds,
        )).wrap(Wrap { trim: false }),
        settings,
    );
    frame.render_widget(
        Paragraph::new("j/k: 選択  Enter: 決定  ?: ヘルプ").dim(),
        footer,
    );
}

/// 記事名を入力するフォーム。通信中は入力値を保持する。
pub fn draw_setup(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let [intro, start, goal, footer] = Layout::vertical([
        Constraint::Min(2),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(format!(
            "カスタムゲーム（{}版）\nWikipediaの記事名を入力してください。",
            app.language,
        ))
        .wrap(Wrap { trim: false }),
        intro,
    );
    for (field, title, text, area) in [
        (Field::Start, "開始記事", &app.setup.start, start),
        (Field::Goal, "目標記事", &app.setup.goal, goal),
    ] {
        let focused = app.setup.field == field;
        let border = if focused {
            Style::new().cyan().bold()
        } else {
            Style::new()
        };
        let block = Block::bordered().title(title).border_style(border);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        super::draw_input_line(
            frame,
            inner,
            text,
            focused && !app.loading() && app.dialog.is_none(),
        );
    }
    let status = app.loading().then_some("記事を取得中… Escでキャンセル");
    super::draw_footer(
        frame,
        footer,
        "Tab: 入力欄  Enter: 次へ/開始  Esc: 戻る  F1: ヘルプ",
        status,
        app.error.as_deref(),
    );
}
