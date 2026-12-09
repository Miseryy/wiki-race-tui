mod game;
mod menu;
mod result;

pub use game::BodyLayout;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::Text,
    widgets::{Block, Clear, Paragraph, Wrap},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Dialog, Screen, Scroll};

/// 各画面とダイアログを描画し、開始記事が表示できたかを返す。
pub fn draw(frame: &mut Frame<'_>, app: &mut App) -> bool {
    let area = frame.area();
    if area.width < 26 || area.height < 11 {
        app.view.link_height = 0;
        frame.render_widget(
            Paragraph::new("端末を広げてください").wrap(Wrap { trim: false }),
            area,
        );
        return false;
    }

    let loading = app.loading();
    match &app.screen {
        Screen::Menu => menu::draw_menu(frame, area, app),
        Screen::Setup => menu::draw_setup(frame, area, app),
        Screen::Playing(game) => {
            game::draw(
                frame,
                area,
                game,
                &mut app.view,
                loading,
                app.error.as_deref(),
                app.dialog.is_none(),
            );
        }
        Screen::Result(result) => result::draw(
            frame,
            area,
            &result.score,
            &mut app.detail_scroll,
            loading,
            app.error.as_deref(),
        ),
        Screen::History(scores) => {
            result::draw_history(frame, area, scores, &mut app.detail_scroll)
        }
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
) {
    let [hint_area, status_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    frame.render_widget(Paragraph::new(controls).dim(), hint_area);
    let (text, color) = if let Some(error) = error {
        (error, Color::LightRed)
    } else {
        (status.unwrap_or_default(), Color::Yellow)
    };
    frame.render_widget(
        Paragraph::new(text).fg(color).wrap(Wrap { trim: false }),
        status_area,
    );
}

/// ヘルプ、終了確認、またはWikipediaの帰属情報を表示する。
fn draw_dialog(frame: &mut Frame<'_>, area: Rect, app: &App, dialog: Dialog) {
    let (title, text) = match dialog {
        Dialog::Help => (
            "操作方法",
            Text::raw(concat!(
                "j/k または ↑/↓：上下移動\n",
                "h/l または Tab：本文・リンクの切り替え\n",
                "gg / G：先頭 / 末尾\n",
                "Ctrl+d / Ctrl+u：半ページ下 / 上\n",
                "/：本文の表示範囲にあるリンクを絞り込む\n",
                "Enter：選択・記事移動\n",
                "Esc：戻る・入力や通信のキャンセル\n",
                "r：リザルトから同じお題をリトライ\n",
                "s：記事の出典とライセンス\n",
                "q：終了・中断の確認\n",
                "? / F1：ヘルプ　Esc：閉じる",
            )),
        ),
        Dialog::Quit | Dialog::Abort => {
            let question = if matches!(dialog, Dialog::Abort) {
                "このゲームを中断しますか？"
            } else {
                "アプリを終了しますか？"
            };
            (
                "確認",
                Text::raw(format!("{question}\n\nEnter: 確定    Esc: キャンセル")),
            )
        }
        Dialog::Source => {
            let source = match &app.screen {
                Screen::Playing(game) => &game.current.source,
                Screen::Result(result) => &result.source,
                _ => return,
            };
            (
                "出典とライセンス",
                Text::raw(format!(
                    "Wikipedia（{}）の執筆者\n記事と履歴: {source}\n\n\
                 CC BY-SA 4.0（追加条件は出典を参照）\nhttps://creativecommons.org/licenses/by-sa/4.0/\n\nEsc: 閉じる",
                    app.language,
                )),
            )
        }
    };
    let width = area.width.saturating_sub(2).min(76);
    let paragraph = Paragraph::new(text)
        .block(
            Block::bordered()
                .title(title)
                .border_style(Style::new().cyan()),
        )
        .wrap(Wrap { trim: false });
    let height = u16::try_from(paragraph.line_count(width))
        .unwrap_or(u16::MAX)
        .min(area.height);
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    frame.render_widget(paragraph, popup);
}
