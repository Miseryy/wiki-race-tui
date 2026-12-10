use crate::app::{App, Field, MENU_ITEMS};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    widgets::{Block, List, ListState, Paragraph, Wrap},
};

/// メインメニューと、ランダムゲームの読み込み状況を表示する。
pub fn draw_menu(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let lang = app.ui.language;
    let theme = app.ui.theme;
    let [title, list, settings, footer] = Layout::vertical([
        Constraint::Length(if area.height < 13 { 1 } else { 3 }),
        Constraint::Length(MENU_ITEMS.len() as u16 + 2),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(lang.text("ウィキレース", "Wiki Race"))
            .bold()
            .centered(),
        title,
    );
    let mut selected = ListState::default().with_selected(Some(app.menu_choice));
    frame.render_stateful_widget(
        List::new(MENU_ITEMS.iter().map(|item| item.label(lang)))
            .block(Block::bordered().title(lang.text("メインメニュー", "Main Menu")))
            .highlight_symbol("> ")
            .highlight_style(Style::new().fg(theme.accent()).bold()),
        list,
        &mut selected,
    );
    frame.render_widget(
        Paragraph::new(format!(
            "{}: {}    {}: {}s\n{}",
            lang.text("取得言語", "Wikipedia language"),
            app.language,
            lang.text("通信タイムアウト", "Request timeout"),
            app.timeout_seconds,
            lang.text(
                "現在の記事のリンクだけをたどり、目標記事を目指します。",
                "Reach the goal by following links in the current article.",
            ),
        ))
        .wrap(Wrap { trim: false }),
        settings,
    );
    super::draw_footer(
        frame,
        footer,
        lang.text(
            "↑↓: 選択  Enter: 決定  F1: ヘルプ",
            "↑↓: Select  Enter: OK  F1: Help",
        ),
        app.loading().then_some(lang.text(
            "ランダム記事を取得中… Escでキャンセル",
            "Loading random articles… Esc to cancel",
        )),
        app.error.as_deref(),
        theme,
    );
}

/// 記事名を入力するフォーム。通信中は入力値を保持する。
pub fn draw_setup(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let lang = app.ui.language;
    let theme = app.ui.theme;
    let [intro, start, goal, footer] = Layout::vertical([
        Constraint::Min(2),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(format!(
            "{} ({})\n{}",
            lang.text("カスタムゲーム", "Custom Game"),
            app.language,
            lang.text(
                "Wikipediaの記事名を入力してください。",
                "Enter Wikipedia article titles."
            ),
        ))
        .wrap(Wrap { trim: false }),
        intro,
    );
    for (field, title, text, area) in [
        (
            Field::Start,
            lang.text("開始記事", "Start article"),
            &app.setup.start,
            start,
        ),
        (
            Field::Goal,
            lang.text("目標記事", "Goal article"),
            &app.setup.goal,
            goal,
        ),
    ] {
        let focused = app.setup.field == field;
        let border = if focused {
            Style::new().fg(theme.accent()).bold()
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
    let status = app.loading().then_some(lang.text(
        "記事を取得中… Escでキャンセル",
        "Loading articles… Esc to cancel",
    ));
    super::draw_footer(
        frame,
        footer,
        lang.text(
            "Tab: 入力欄  Enter: 次へ/開始  Esc: 戻る  F1: ヘルプ",
            "Tab: Switch field  Enter: Next/start  Esc: Back  F1: Help",
        ),
        status,
        app.error.as_deref(),
        theme,
    );
}
