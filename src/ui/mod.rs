mod game;
mod menu;
mod result;

pub use game::BodyLayout;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Text,
    widgets::{Block, Clear, Paragraph, Wrap},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{App, Dialog, Screen, Scroll, Settings, SettingsRow, WorkView},
    ui_config::{Action, Language, Theme},
};

/// 各画面とダイアログを描画し、開始記事が表示できたかを返す。
pub fn draw(frame: &mut Frame<'_>, app: &mut App) -> bool {
    let area = frame.area();
    let lang = app.ui.language;
    if let Some(work) = &mut app.work {
        draw_work(frame, area, lang, work);
        return false;
    }
    if area.width < 26 || area.height < 11 {
        app.view.link_height = 0;
        frame.render_widget(
            Paragraph::new(lang.text("端末を広げてください", "Enlarge the terminal"))
                .wrap(Wrap { trim: false }),
            area,
        );
        return false;
    }

    let loading = app.loading();
    match &mut app.screen {
        Screen::Menu => menu::draw_menu(frame, area, app),
        Screen::Setup => menu::draw_setup(frame, area, app),
        Screen::Playing(_) => game::draw(frame, area, app),
        Screen::Result(result) => result::draw(
            frame,
            area,
            &result.score,
            &mut app.detail_scroll,
            &app.ui,
            loading,
            app.error.as_deref(),
        ),
        Screen::History(scores) => {
            result::draw_history(frame, area, scores, &mut app.detail_scroll, &app.ui)
        }
        Screen::Settings(settings) => draw_settings(frame, area, settings),
    }

    if let Some(dialog) = app.dialog {
        draw_dialog(frame, area, app, dialog);
        return false;
    }
    matches!(app.screen, Screen::Playing(_))
}

/// 入力末尾を全角文字・結合文字の途中で切らず、カーソルが見えるように描画する。
fn draw_input_line(frame: &mut Frame<'_>, area: Rect, text: &str, show_cursor: bool) {
    if area.is_empty() {
        return;
    }
    let max_width = usize::from(area.width - 1);
    let mut start = text.len();
    let mut used = 0;
    for (offset, grapheme) in text.grapheme_indices(true).rev() {
        let width = grapheme.width();
        if used + width > max_width {
            break;
        }
        used += width;
        start = offset;
    }
    frame.render_widget(Paragraph::new(&text[start..]), area);
    if show_cursor {
        frame.set_cursor_position((area.x + used as u16, area.y));
    }
}

/// 常に現在のウィンドウ幅に合わせて折り返し、末尾で空画面にならないようにする。
fn draw_scrolled(frame: &mut Frame<'_>, area: Rect, paragraph: Paragraph<'_>, scroll: &mut Scroll) {
    if area.width != scroll.width {
        scroll.lines = paragraph.line_count(area.width);
        scroll.width = area.width;
    }
    scroll.height = area.height;
    scroll.max =
        u16::try_from(scroll.lines.saturating_sub(usize::from(area.height))).unwrap_or(u16::MAX);
    scroll.offset = scroll.offset.min(scroll.max);
    frame.render_widget(paragraph.scroll((scroll.offset, 0)), area);
}

/// 画面下に操作のヒント、通信状態、またはエラーを表示する。
fn draw_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    controls: &str,
    status: Option<&str>,
    error: Option<&str>,
    theme: Theme,
) {
    let [hint_area, status_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    frame.render_widget(Paragraph::new(controls).dim(), hint_area);
    let (text, color) = if let Some(error) = error {
        (error, theme.error())
    } else {
        (status.unwrap_or_default(), theme.warning())
    };
    frame.render_widget(
        Paragraph::new(text).fg(color).wrap(Wrap { trim: false }),
        status_area,
    );
}

/// ヘルプ、終了確認、またはWikipediaの帰属情報を表示する。
fn draw_dialog(frame: &mut Frame<'_>, area: Rect, app: &mut App, dialog: Dialog) {
    let lang = app.ui.language;
    let (title, text) = match dialog {
        Dialog::Help => {
            let mut lines = vec![
                lang.text("Enter: 選択・記事移動", "Enter: Select / follow link")
                    .to_owned(),
                lang.text(
                    "Esc: 戻る・入力や通信の取消",
                    "Esc: Back / cancel input or loading",
                )
                .to_owned(),
                lang.text("Tab / ← / →: ペイン切り替え", "Tab / ← / →: Switch panes")
                    .to_owned(),
                lang.text("↑ / ↓: 上下移動", "↑ / ↓: Move up / down")
                    .to_owned(),
            ];
            for action in Action::ALL {
                if action == Action::WorkMode && !app.ui.work_mode {
                    continue;
                }
                let key = app.ui.key(action);
                let label = action.label(lang);
                lines.push(if action == Action::Help {
                    format!("{key} / F1: {label}")
                } else {
                    format!("{key}: {label}")
                });
            }
            (
                lang.text("操作方法　↑↓: スクロール", "Help   ↑↓: Scroll"),
                Text::raw(lines.join("\n")),
            )
        }
        Dialog::Quit | Dialog::Abort => {
            let question = if matches!(dialog, Dialog::Abort) {
                lang.text("このゲームを中断しますか？", "Abort this game?")
            } else {
                lang.text("アプリを終了しますか？", "Quit Wiki Race?")
            };
            (
                lang.text("確認", "Confirm"),
                Text::raw(format!(
                    "{question}\n\n{}",
                    lang.text(
                        "Enter: 確定    Esc: キャンセル",
                        "Enter: Confirm    Esc: Cancel",
                    )
                )),
            )
        }
        Dialog::Source => {
            let source = match &app.screen {
                Screen::Playing(game) => &game.current.source,
                Screen::Result(result) => &result.source,
                _ => return,
            };
            (
                Action::Source.label(lang),
                Text::raw(format!(
                    "{} ({})\n{}: {source}\n\n{}\nhttps://creativecommons.org/licenses/by-sa/4.0/\n\n{}",
                    lang.text("Wikipediaの執筆者", "Wikipedia contributors"),
                    app.language,
                    lang.text("記事と履歴", "Article and history"),
                    lang.text(
                        "CC BY-SA 4.0（追加条件は出典を参照）",
                        "CC BY-SA 4.0 (see source for additional terms)"
                    ),
                    lang.text("Esc: 閉じる", "Esc: Close"),
                )),
            )
        }
    };
    let width = area.width.saturating_sub(2).min(76);
    let block = Block::bordered()
        .title(title)
        .border_style(Style::new().fg(app.ui.theme.accent()));
    let paragraph = Paragraph::new(text).wrap(Wrap { trim: false });
    let height = u16::try_from(
        paragraph
            .line_count(width.saturating_sub(2))
            .saturating_add(2),
    )
    .unwrap_or(u16::MAX)
    .min(area.height);
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    draw_scrolled(frame, inner, paragraph, &mut app.dialog_scroll);
}

/// 設定の下書きと、変更した色・言語をその場で確認する。
fn draw_settings(frame: &mut Frame<'_>, area: Rect, settings: &mut Settings) {
    use ratatui::widgets::List;

    let [list, footer] = Layout::vertical([Constraint::Min(0), Constraint::Length(4)]).areas(area);
    let lang = settings.draft.language;
    let theme = settings.draft.theme;
    frame.render_stateful_widget(
        List::new(SettingsRow::all().map(|row| row.label(&settings.draft)))
            .block(Block::bordered().title(lang.text("設定", "Settings")))
            .highlight_symbol("> ")
            .highlight_style(Style::new().fg(theme.accent()).bold()),
        list,
        &mut settings.state,
    );
    if let Some(input) = &settings.file_input {
        let [label, field, hint] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(footer);
        frame.render_widget(
            Paragraph::new(lang.text("Markdownファイルのパス", "Markdown file path")),
            label,
        );
        draw_input_line(frame, field, input, true);
        frame.render_widget(
            Paragraph::new(lang.text("Enter: 確定  Esc: 取消", "Enter: Apply  Esc: Cancel")).dim(),
            hint,
        );
        return;
    }
    let controls = if settings.capturing {
        lang.text("キーを入力  Esc: 取消", "Press a key  Esc: Cancel")
    } else {
        lang.text(
            "↑↓: 選択  ←→: 変更  Enter: 決定",
            "↑↓: Select  ←→: Change  Enter: OK",
        )
    };
    let hint = (!settings.capturing).then_some(lang.text(
        "End: 保存行へ  Esc: 保存せず戻る",
        "End: Jump to Save  Esc: Discard",
    ));
    draw_footer(
        frame,
        footer,
        controls,
        hint,
        settings.error.as_deref(),
        theme,
    );
}

/// ゲーム画面を描画せず、指定された文書または内蔵の作業メモを表示する。
fn draw_work(frame: &mut Frame<'_>, area: Rect, lang: Language, work: &mut WorkView) {
    use std::io::ErrorKind;

    let title = lang.text("作業メモ", "Project notes");
    let notes = lang.text(
        "進捗確認\n\n・確認事項を整理する\n・次回の対応項目をまとめる\n・レビュー結果を記録する",
        "Progress review\n\n- Organize open questions\n- Prepare follow-up items\n- Record review notes",
    );
    let text = match &work.document {
        Some(Ok(document)) => Text::raw(document.as_str()),
        Some(Err(error)) => {
            let reason = match error.kind() {
                ErrorKind::NotFound => lang.text(
                    "ファイルまたはリンク先が見つかりません",
                    "The file or link target was not found",
                ),
                ErrorKind::PermissionDenied => {
                    lang.text("ファイルを読む権限がありません", "Permission denied")
                }
                ErrorKind::InvalidInput => {
                    lang.text("通常のファイルを指定してください", "Select a regular file")
                }
                ErrorKind::InvalidData => {
                    lang.text("UTF-8のファイルを指定してください", "Select a UTF-8 file")
                }
                ErrorKind::FileTooLarge => lang.text(
                    "ファイルが1 MiBを超えています",
                    "The file is larger than 1 MiB",
                ),
                _ => lang.text("ファイルを読み込めません", "Could not read the file"),
            };
            Text::raw(format!("{reason}\n\n{notes}"))
        }
        None if work.loading() => Text::raw(lang.text("読み込み中…", "Loading…")),
        None => Text::raw(notes),
    };
    let block = Block::bordered().title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    draw_scrolled(
        frame,
        inner,
        Paragraph::new(text).wrap(Wrap { trim: false }),
        &mut work.scroll,
    );
}
