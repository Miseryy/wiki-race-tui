use std::collections::HashSet;

use ratatui::{
    Frame,
    layout::Rect,
    style::Stylize,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{app::Scroll, ui_config::Theme, wikipedia::Article};

/// ターミナル上で折り返した一行。本文の描画とリンクの検出で同じ断片を使う。
#[derive(Default)]
struct Row {
    heading: bool,
    parts: Vec<(String, Option<usize>)>,
}

impl Row {
    /// 同じリンクに属する連続する断片は一つのスパンにまとめる。
    fn push(&mut self, text: &str, link: Option<usize>) {
        if let Some((part, _)) = self.parts.last_mut().filter(|(_, id)| *id == link) {
            part.push_str(text);
        } else {
            self.parts.push((text.to_owned(), link));
        }
    }

    /// リンクの識別子を、端末向けの強調表示に変換する。
    fn line(&self, theme: Theme) -> Line<'_> {
        let mut line = Line::from_iter(self.parts.iter().map(|(part, link)| {
            let span = Span::raw(part.as_str());
            if link.is_some() {
                span.fg(theme.accent()).underlined()
            } else {
                span
            }
        }));
        if self.heading {
            line = line.fg(theme.warning()).bold();
        }
        line
    }
}

/// 記事を切り替えるか本文幅が変わるまで、折り返し結果を再利用する。
#[derive(Default)]
pub struct BodyLayout {
    rows: Vec<Row>,
}

impl BodyLayout {
    /// 本文を描画し、表示した行に登場するリンクを画面上の順番で返す。
    pub fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        article: &Article,
        scroll: &mut Scroll,
        theme: Theme,
    ) -> Vec<usize> {
        if scroll.width != area.width {
            self.wrap(article, usize::from(area.width));
            scroll.width = area.width;
            scroll.lines = self.rows.len();
        }
        scroll.height = area.height;
        let height = usize::from(area.height);
        scroll.max = u16::try_from(self.rows.len().saturating_sub(height)).unwrap_or(u16::MAX);
        scroll.offset = scroll.offset.min(scroll.max);
        let start = usize::from(scroll.offset);
        let end = (start + height).min(self.rows.len());
        let visible = &self.rows[start..end];
        frame.render_widget(
            Paragraph::new(
                visible
                    .iter()
                    .map(|row| row.line(theme))
                    .collect::<Vec<_>>(),
            ),
            area,
        );

        let mut seen = HashSet::new();
        visible
            .iter()
            .flat_map(|row| &row.parts)
            .filter_map(|(text, link)| (!text.trim().is_empty()).then_some(*link).flatten())
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// 空白での折り返しを優先し、長い語や日本語も書記素単位で折り返す。
    fn wrap(&mut self, article: &Article, width: usize) {
        self.rows.clear();
        if width == 0 {
            return;
        }
        for line in &article.body {
            let graphemes: Vec<_> = line
                .spans
                .iter()
                .flat_map(|span| {
                    span.text
                        .graphemes(true)
                        .map(|text| (text, text.width(), span.link))
                })
                .collect();
            let new_row = || Row {
                heading: line.heading,
                ..Row::default()
            };
            let mut row = new_row();
            let mut used = 0;
            let mut pending = &[][..];
            for word in graphemes
                .chunk_by(|left, right| left.0.trim().is_empty() == right.0.trim().is_empty())
            {
                if word[0].0.trim().is_empty() {
                    pending = word;
                    continue;
                }
                let word_width: usize = word.iter().chain(pending).map(|item| item.1).sum();
                if used > 0 && used + word_width > width {
                    self.rows.push(std::mem::replace(&mut row, new_row()));
                    used = 0;
                }
                if used > 0 {
                    for &(text, columns, link) in pending {
                        row.push(text, link);
                        used += columns;
                    }
                }
                pending = &[];
                for &(text, columns, link) in word {
                    if columns > width {
                        continue;
                    }
                    if used + columns > width {
                        self.rows.push(std::mem::replace(&mut row, new_row()));
                        used = 0;
                    }
                    row.push(text, link);
                    used += columns;
                }
            }
            self.rows.push(row);
        }
    }
}
