use std::collections::HashMap;

use percent_encoding::percent_decode_str;
use scraper::{ElementRef, Html, Node};

use super::article::{BodyLine, BodySpan};

/// HTMLを段落・見出し・リンク付き本文に変換し、本文から辿れるリンクを集める。
pub fn parse(html: &str, targets: &HashMap<String, u64>) -> (Vec<BodyLine>, Vec<String>) {
    let document = Html::parse_fragment(html);
    let mut body = BodyBuilder::default();
    body.visit(document.root_element(), targets, None);
    body.finish_line();
    body.lines.truncate(
        body.lines
            .iter()
            .rposition(|line| !line.spans.is_empty())
            .map_or(0, |last| last + 1),
    );
    (body.lines, body.links)
}

/// HTMLの空白と構造を維持しながら、本文とリンク一覧を同じ走査で作る。
#[derive(Default)]
struct BodyBuilder {
    lines: Vec<BodyLine>,
    current: BodyLine,
    pending_space: bool,
    seen: HashMap<u64, usize>,
    links: Vec<String>,
}

impl BodyBuilder {
    /// 非表示要素を飛ばし、子要素の文章と有効なリンクをソース順に処理する。
    fn visit(
        &mut self,
        element: ElementRef<'_>,
        targets: &HashMap<String, u64>,
        in_link: Option<usize>,
    ) {
        let tag = element.value().name();
        if matches!(
            tag,
            "script" | "style" | "noscript" | "template" | "rt" | "rp"
        ) || element.attr("hidden").is_some()
            || element
                .value()
                .has_class("mw-editsection", scraper::CaseSensitivity::CaseSensitive)
            || element.attr("style").is_some_and(|style| {
                style
                    .split(';')
                    .filter_map(|item| item.split_once(':'))
                    .any(|(name, value)| {
                        name.trim().eq_ignore_ascii_case("display")
                            && value
                                .split('!')
                                .next()
                                .is_some_and(|value| value.trim().eq_ignore_ascii_case("none"))
                    })
            })
        {
            return;
        }
        if tag == "br" {
            self.finish_line();
            return;
        }

        let heading = matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        let paragraph = heading
            || matches!(
                tag,
                "p" | "blockquote" | "pre" | "table" | "ul" | "ol" | "dl"
            );
        let row = matches!(tag, "li" | "dt" | "dd" | "tr" | "caption" | "figcaption");
        if paragraph {
            self.blank_line();
        } else if row {
            self.finish_line();
        }
        if heading {
            self.current.heading = true;
        }
        if tag == "li" {
            self.push_text("• ", None);
        }
        if matches!(tag, "td" | "th") && !self.current.spans.is_empty() {
            self.push_text(" │ ", None);
        }

        let link = (tag == "a")
            .then(|| element.attr("href").and_then(wiki_title))
            .flatten()
            .and_then(|title| targets.get(&title).map(|id| (title, *id)));
        let link = link
            .map(|(title, id)| {
                *self.seen.entry(id).or_insert_with(|| {
                    let index = self.links.len();
                    self.links.push(title);
                    index
                })
            })
            .or(in_link);
        for child in element.children() {
            match child.value() {
                Node::Text(text) => self.push_text(text, link),
                Node::Element(_) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        self.visit(child, targets, link);
                    }
                }
                _ => {}
            }
        }

        if paragraph {
            self.blank_line();
        } else if row {
            self.finish_line();
        }
    }

    /// インライン要素をまたぐ空白を畳み、端末制御文字を本文から除く。
    fn push_text(&mut self, text: &str, link: Option<usize>) {
        let mut output = String::new();
        for ch in text.chars() {
            if ch.is_whitespace() {
                self.pending_space = !output.is_empty() || !self.current.spans.is_empty();
            } else if !ch.is_control() {
                if std::mem::take(&mut self.pending_space) {
                    output.push(' ');
                }
                output.push(ch);
            }
        }
        if !output.is_empty() {
            if let Some(span) = self
                .current
                .spans
                .last_mut()
                .filter(|span| span.link == link)
            {
                span.text.push_str(&output);
            } else {
                self.current.spans.push(BodySpan { text: output, link });
            }
        }
    }

    /// 現在の行を確定する。テキストがない行は段落境界側で扱う。
    fn finish_line(&mut self) {
        self.pending_space = false;
        let line = std::mem::take(&mut self.current);
        if !line.spans.is_empty() {
            self.lines.push(line);
        }
    }

    /// 段落間に空行を一つ入れる。
    fn blank_line(&mut self) {
        self.finish_line();
        if self.lines.last().is_some_and(|line| !line.spans.is_empty()) {
            self.lines.push(BodyLine::default());
        }
    }
}

/// 同じWikipediaの本文用リンクから、APIと照合できる記事名を取り出す。
fn wiki_title(href: &str) -> Option<String> {
    let path = href.strip_prefix("/wiki/")?;
    let (title, _) = path.split_once('#').unwrap_or((path, ""));
    if title.contains('?') {
        return None;
    }
    let decoded = percent_decode_str(title).decode_utf8().ok()?;
    Some(decoded.replace('_', " "))
}
