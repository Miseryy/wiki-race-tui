use serde::{Deserialize, Serialize};
use url::Url;

/// 選択したWikipedia内の、リダイレクト解決後の記事の識別情報。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Page {
    pub id: u64,
    pub title: String,
}

/// 表示する記事本文の一行。端末上での折り返しはUIが行う。
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct BodyLine {
    pub heading: bool,
    pub spans: Vec<BodySpan>,
}

/// 本文中の文字列と、対応する記事内リンク一覧のインデックス。
#[derive(Debug, Deserialize, Serialize)]
pub struct BodySpan {
    pub text: String,
    pub link: Option<usize>,
}

/// プレイ画面に表示できる記事。リンクは本文に登場する順に並ぶ。
#[derive(Debug, Deserialize, Serialize)]
pub struct Article {
    pub page: Page,
    pub source: Url,
    pub body: Vec<BodyLine>,
    pub links: Vec<String>,
}
