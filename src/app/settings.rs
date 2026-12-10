use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;

use crate::ui_config::{Action, Binding, Language, Theme, UiConfig};

use super::edit_text;

/// 保存を選ぶまでは、実行中の設定と分離した下書きを編集する。
pub struct Settings {
    pub draft: UiConfig,
    pub state: ListState,
    pub capturing: bool,
    pub file_input: Option<String>,
    pub error: Option<String>,
}

/// 設定画面を処理した後にアプリが行う操作。
pub(super) enum Response {
    Stay,
    Save,
    Cancel,
}

/// 一覧の表示順と決定時の動作を同じ項目で管理する。
#[derive(Clone, Copy)]
pub enum Row {
    Language,
    Theme,
    PaneSize,
    WorkMode,
    WorkFile,
    Key(Action),
    Save,
}

impl Row {
    /// 画面に表示するすべての設定項目。
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::Language,
            Self::Theme,
            Self::PaneSize,
            Self::WorkMode,
            Self::WorkFile,
        ]
        .into_iter()
        .chain(Action::ALL.map(Self::Key))
        .chain([Self::Save])
    }

    /// 下書きの言語と値で設定行を表示する。
    pub fn label(self, draft: &UiConfig) -> String {
        let lang = draft.language;
        match self {
            Self::Language => format!(
                "{}: {}",
                lang.text("表示言語", "Display language"),
                lang.text("日本語", "English")
            ),
            Self::Theme => format!("{}: {}", lang.text("テーマ", "Theme"), draft.theme.code()),
            Self::PaneSize => {
                let body = draft.body_percent.get();
                format!(
                    "{}: {body}:{}",
                    lang.text("本文とリンクの比率", "Article / links"),
                    100 - body
                )
            }
            Self::WorkMode => format!(
                "{}: {}",
                lang.text("作業モードを許可", "Enable work mode"),
                if draft.work_mode {
                    lang.text("有効", "On")
                } else {
                    lang.text("無効", "Off")
                },
            ),
            Self::WorkFile => format!(
                "{}: {}",
                lang.text("作業用Markdown", "Work Markdown file"),
                draft
                    .work_file
                    .as_deref()
                    .map(|path| path.escape_debug().to_string())
                    .unwrap_or_else(|| lang.text("未指定", "Not set").into()),
            ),
            Self::Key(action) => format!("{}: {}", action.label(lang), draft.key(action)),
            Self::Save => lang.text("保存して戻る", "Save and return").to_owned(),
        }
    }
}

impl Settings {
    /// 最初の項目から、現在の値を確認・編集できる状態にする。
    pub fn new(draft: UiConfig) -> Self {
        Self {
            draft,
            state: ListState::default().with_selected(Some(0)),
            capturing: false,
            file_input: None,
            error: None,
        }
    }

    /// 固定の矢印キーで移動・調整し、Enterで決定する。
    pub(super) fn handle(&mut self, key: KeyEvent) -> Response {
        if let Some(input) = &mut self.file_input {
            match key.code {
                KeyCode::Esc => self.file_input = None,
                KeyCode::Enter => {
                    self.draft.work_file = self.file_input.take().filter(|path| !path.is_empty());
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    input.clear()
                }
                _ => {
                    edit_text(input, key);
                }
            }
            return Response::Stay;
        }
        let index = self.state.selected().unwrap_or(0);
        let Some(row) = Row::all().nth(index) else {
            return Response::Stay;
        };
        if self.capturing {
            if key.kind == KeyEventKind::Press
                && let Row::Key(action) = row
            {
                self.capture(action, key);
            }
            return Response::Stay;
        }
        self.error = None;
        match key.code {
            KeyCode::Esc => return Response::Cancel,
            KeyCode::Up => self.state.select(Some(index.saturating_sub(1))),
            KeyCode::Down => self
                .state
                .select(Some((index + 1).min(Row::all().count() - 1))),
            KeyCode::Home => self.state.select(Some(0)),
            KeyCode::End => self.state.select(Some(Row::all().count() - 1)),
            KeyCode::Enter if matches!(row, Row::Save) => return Response::Save,
            KeyCode::Enter if matches!(row, Row::WorkFile) => {
                self.file_input = Some(self.draft.work_file.clone().unwrap_or_default());
            }
            KeyCode::Enter if matches!(row, Row::Key(_)) => self.capturing = true,
            KeyCode::Left => self.adjust(row, -1),
            KeyCode::Right | KeyCode::Enter => self.adjust(row, 1),
            _ => {}
        }
        Response::Stay
    }

    /// 比率は調整し、選択肢は両方向に循環させる。
    fn adjust(&mut self, row: Row, step: i16) {
        match row {
            Row::Language => {
                self.draft.language = match self.draft.language {
                    Language::Ja => Language::En,
                    Language::En => Language::Ja,
                }
            }
            Row::Theme => {
                let index = Theme::ALL
                    .iter()
                    .position(|&theme| theme == self.draft.theme)
                    .unwrap_or_default();
                let len = Theme::ALL.len();
                let next = if step < 0 {
                    (index + len - 1) % len
                } else {
                    (index + 1) % len
                };
                self.draft.theme = Theme::ALL[next];
            }
            Row::PaneSize => self.draft.body_percent.adjust(step),
            Row::WorkMode => self.draft.work_mode = !self.draft.work_mode,
            Row::WorkFile | Row::Key(_) | Row::Save => {}
        }
    }

    /// 重複や固定キーを拒否し、入力する前の割り当てを維持する。
    fn capture(&mut self, action: Action, key: KeyEvent) {
        self.error = None;
        if key.code == KeyCode::Esc {
            self.capturing = false;
            return;
        }
        let lang = self.draft.language;
        let Some(binding) = Binding::from_event(key) else {
            self.error = Some(
                lang.text(
                    "このキーは割り当てられません",
                    "This key cannot be assigned",
                )
                .into(),
            );
            return;
        };
        if let Some(other) = Action::ALL
            .into_iter()
            .find(|&other| other != action && self.draft.key(other) == binding)
        {
            let label = lang.text("すでに使用中", "Already assigned");
            self.error = Some(format!("{label}: {}", other.label(lang)));
            return;
        }
        if binding != self.draft.key(action) {
            self.draft.keys.insert(action, binding);
        }
        self.capturing = false;
    }
}
