use std::{collections::BTreeMap, fmt, str::FromStr};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use serde::Deserialize;

/// Wikipediaの取得言語に影響しない、画面表示と操作の設定。
#[derive(Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UiConfig {
    pub language: Language,
    pub theme: Theme,
    pub body_percent: PanePercent,
    pub work_mode: bool,
    pub work_file: Option<String>,
    pub keys: BTreeMap<Action, Binding>,
}

impl UiConfig {
    /// 省略された操作は従来のキーを使う。
    pub fn key(&self, action: Action) -> Binding {
        self.keys
            .get(&action)
            .copied()
            .unwrap_or(action.default_key())
    }

    /// 既定の割り当ても含めて、どの二つの操作が競合しているかを返す。
    pub fn conflict(&self) -> Option<(Action, Action)> {
        for (index, &action) in Action::ALL.iter().enumerate() {
            if let Some(&other) = Action::ALL[..index]
                .iter()
                .find(|&&other| self.key(other) == self.key(action))
            {
                return Some((other, action));
            }
        }
        None
    }
}

/// アプリが翻訳を提供するTUIの言語。
#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Ja,
    En,
}

impl Language {
    /// 画面の表示言語でラベルを返す。記事やOSから受け取る詳細は翻訳しない。
    pub fn text(self, ja: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Ja => ja,
            Self::En => en,
        }
    }

    /// TOMLで使用する言語コード。
    pub fn code(self) -> &'static str {
        self.text("ja", "en")
    }
}

/// 色の役割を揃えたプリセット。端末既定の背景色は維持する。
#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Default,
    Amber,
    Monochrome,
}

impl Theme {
    /// 設定画面で選べる順序。
    pub const ALL: [Self; 3] = [Self::Default, Self::Amber, Self::Monochrome];

    /// TOMLで使用する安定したテーマ名。
    pub fn code(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Amber => "amber",
            Self::Monochrome => "monochrome",
        }
    }

    /// フォーカスと記事内リンクの色。
    pub fn accent(self) -> Color {
        match self {
            Self::Default => Color::Cyan,
            Self::Amber => Color::LightYellow,
            Self::Monochrome => Color::Reset,
        }
    }

    /// 見出しや読み込み状態の色。
    pub fn warning(self) -> Color {
        match self {
            Self::Default => Color::Yellow,
            Self::Amber => Color::LightRed,
            Self::Monochrome => Color::Reset,
        }
    }

    /// 成功状態の色。
    pub fn success(self) -> Color {
        match self {
            Self::Default => Color::Green,
            Self::Amber => Color::LightYellow,
            Self::Monochrome => Color::Reset,
        }
    }

    /// エラー状態の色。
    pub fn error(self) -> Color {
        match self {
            Self::Default | Self::Amber => Color::LightRed,
            Self::Monochrome => Color::Reset,
        }
    }
}

/// 本文が占める割合。リンク側にも最低30%を確保する。
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(try_from = "u16")]
pub struct PanePercent(u16);

impl Default for PanePercent {
    fn default() -> Self {
        Self(60)
    }
}

impl TryFrom<u16> for PanePercent {
    type Error = &'static str;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if (30..=70).contains(&value) {
            Ok(Self(value))
        } else {
            Err("ui.body_percent must be between 30 and 70")
        }
    }
}

impl PanePercent {
    /// レイアウトで使用する本文の割合。
    pub fn get(self) -> u16 {
        self.0
    }

    /// 設定画面から5ポイントで調整する。上限・下限を超えない。
    pub fn adjust(&mut self, step: i16) {
        self.0 = self.0.saturating_add_signed(step * 5).clamp(30, 70);
    }
}

/// キーボードだけで実行する、割り当て変更可能な操作。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Down,
    Up,
    Body,
    Links,
    Top,
    Bottom,
    HalfDown,
    HalfUp,
    Search,
    Help,
    Quit,
    Source,
    Retry,
    WorkMode,
}

impl Action {
    /// 設定画面と競合チェックで同じ順序を使う。
    pub const ALL: [Self; 14] = [
        Self::Down,
        Self::Up,
        Self::Body,
        Self::Links,
        Self::Top,
        Self::Bottom,
        Self::HalfDown,
        Self::HalfUp,
        Self::Search,
        Self::Help,
        Self::Quit,
        Self::Source,
        Self::Retry,
        Self::WorkMode,
    ];

    /// TOML内の操作名。
    pub fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::Body => "body",
            Self::Links => "links",
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::HalfDown => "half_down",
            Self::HalfUp => "half_up",
            Self::Search => "search",
            Self::Help => "help",
            Self::Quit => "quit",
            Self::Source => "source",
            Self::Retry => "retry",
            Self::WorkMode => "work_mode",
        }
    }

    /// 設定画面やヘルプ用の操作名。
    pub fn label(self, lang: Language) -> &'static str {
        let (ja, en) = match self {
            Self::Down => ("下へ", "Move down"),
            Self::Up => ("上へ", "Move up"),
            Self::Body => ("本文へ", "Focus article"),
            Self::Links => ("リンク一覧へ", "Focus links"),
            Self::Top => ("先頭へ（2回押す）", "Go to top (press twice)"),
            Self::Bottom => ("末尾へ", "Go to bottom"),
            Self::HalfDown => ("半ページ下へ", "Half page down"),
            Self::HalfUp => ("半ページ上へ", "Half page up"),
            Self::Search => ("表示範囲のリンク検索", "Filter visible links"),
            Self::Help => ("ヘルプ", "Help"),
            Self::Quit => ("終了・中断", "Quit / abort"),
            Self::Source => ("出典とライセンス", "Sources and license"),
            Self::Retry => ("リトライ", "Retry"),
            Self::WorkMode => ("作業モード", "Work mode"),
        };
        lang.text(ja, en)
    }

    /// 従来のキー割り当てと、作業モード用の既定キー。
    fn default_key(self) -> Binding {
        match self {
            Self::Down => Binding::Char('j'),
            Self::Up => Binding::Char('k'),
            Self::Body => Binding::Char('h'),
            Self::Links => Binding::Char('l'),
            Self::Top => Binding::Char('g'),
            Self::Bottom => Binding::Char('G'),
            Self::HalfDown => Binding::Ctrl('d'),
            Self::HalfUp => Binding::Ctrl('u'),
            Self::Search => Binding::Char('/'),
            Self::Help => Binding::Char('?'),
            Self::Quit => Binding::Char('q'),
            Self::Source => Binding::Char('s'),
            Self::Retry => Binding::Char('r'),
            Self::WorkMode => Binding::Function(12),
        }
    }
}

/// 端末と設定ファイルの双方で扱えるキー。Esc、F1、Ctrl+C、矢印などは固定操作用。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub enum Binding {
    Char(char),
    Ctrl(char),
    Function(u8),
}

impl Binding {
    /// 固定操作や未対応の修飾キーを割り当て候補から除く。
    pub fn from_event(key: KeyEvent) -> Option<Self> {
        match (key.code, key.modifiers) {
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT)
                if ch.is_ascii_graphic() =>
            {
                Some(Self::Char(ch))
            }
            (KeyCode::Char(ch), KeyModifiers::CONTROL) => Self::control(ch),
            (KeyCode::F(number @ 2..=12), KeyModifiers::NONE) => Some(Self::Function(number)),
            _ => None,
        }
    }

    /// Ctrl+I/M/Hなど、端末によって固定キーと区別できない文字を除く。
    fn control(ch: char) -> Option<Self> {
        let ch = ch.to_ascii_lowercase();
        (ch.is_ascii_lowercase() && !matches!(ch, 'c' | 'h' | 'i' | 'j' | 'm'))
            .then_some(Self::Ctrl(ch))
    }
}

impl FromStr for Binding {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let binding = match value.as_bytes() {
            [ch] if ch.is_ascii_graphic() => Some(Self::Char(char::from(*ch))),
            [b'C', b't', b'r', b'l', b'+', ch] => Self::control(char::from(*ch)),
            _ => value.strip_prefix('F').and_then(|number| {
                let number: u8 = number.parse().ok()?;
                (2..=12).contains(&number).then_some(Self::Function(number))
            }),
        };
        binding.ok_or(
            "use a printable ASCII character, Ctrl+letter, or F2–F12 (excluding reserved keys)",
        )
    }
}

impl TryFrom<String> for Binding {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Char(ch) => write!(formatter, "{ch}"),
            Self::Ctrl(ch) => write!(formatter, "Ctrl+{ch}"),
            Self::Function(number) => write!(formatter, "F{number}"),
        }
    }
}
