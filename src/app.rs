mod link_search;

use std::{
    future::pending,
    io,
    time::{Duration, Instant},
};

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures_util::StreamExt;
use ratatui::{DefaultTerminal, Frame, widgets::ListState};
use thiserror::Error;
use tokio::{
    task::{JoinError, JoinHandle},
    time::{self, MissedTickBehavior},
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    game::{Game, GameMode, GameResult, MoveOutcome, SameArticle, Score},
    storage::History,
    ui,
    wikipedia::{Article, Page, Wikipedia, WikipediaError},
};
use link_search::LinkSearch;

/// 開始、プレイ、結果の表示内容。
pub enum Screen {
    Menu,
    Setup,
    Playing(Game),
    Result(GameResult),
    History(Vec<Score>),
}

/// 同じ順番でメインメニューの描画と決定を行う。
pub const MENU_ITEMS: [MenuItem; 4] = [
    MenuItem::Random,
    MenuItem::Custom,
    MenuItem::History,
    MenuItem::Quit,
];

/// メインメニューから選べる操作。
pub enum MenuItem {
    Random,
    Custom,
    History,
    Quit,
}

impl MenuItem {
    /// 各操作の日本語表示。
    pub fn label(&self) -> &'static str {
        match self {
            Self::Random => "ランダムゲーム",
            Self::Custom => "カスタムゲーム",
            Self::History => "プレイ履歴",
            Self::Quit => "終了",
        }
    }
}

/// 一度に一つだけ表示するダイアログ。
#[derive(Clone, Copy)]
pub enum Dialog {
    Help,
    Source,
    Quit,
    Abort,
}

/// カスタムゲームで入力対象となる欄。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Field {
    #[default]
    Start,
    Goal,
}

/// 記事名の入力値。通信エラーの後も再入力を要求しない。
#[derive(Default)]
pub struct Setup {
    pub start: String,
    pub goal: String,
    pub field: Field,
}

impl Setup {
    /// 選択中の欄に入力を反映する。
    fn active(&mut self) -> &mut String {
        match self.field {
            Field::Start => &mut self.start,
            Field::Goal => &mut self.goal,
        }
    }
}

/// ゲーム画面内の現在の操作対象。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Body,
    Links,
}

/// 折り返し後の表示行数を使うスクロール位置。幅が変わるまで計算結果を再利用する。
#[derive(Default)]
pub struct Scroll {
    pub offset: u16,
    pub width: u16,
    pub height: u16,
    pub max: u16,
    pub lines: usize,
}

/// 記事を移動した時点で初期化する表示状態。
pub struct GameView {
    pub focus: Pane,
    pub body: Scroll,
    pub body_layout: ui::BodyLayout,
    pub links: ListState,
    pub link_height: u16,
    pub search: LinkSearch,
}

impl Default for GameView {
    fn default() -> Self {
        Self {
            focus: Pane::Links,
            body: Scroll::default(),
            body_layout: ui::BodyLayout::default(),
            links: ListState::default(),
            link_height: 0,
            search: LinkSearch::default(),
        }
    }
}

/// 通信タスクの正常終了時に反映する内容。
enum Loaded {
    Started(Game),
    Moved(Article),
}

/// お題の検証と記事取得で発生するエラー。
#[derive(Debug, Error)]
enum LoadError {
    #[error(transparent)]
    Wikipedia(#[from] WikipediaError),
    #[error(transparent)]
    SameArticle(#[from] SameArticle),
}

/// UIを待たせずに実行する一件の通信。
type LoadTask = JoinHandle<Result<Loaded, LoadError>>;

/// 入力と描画を管理し、通信が成功したときだけゲームの状態を更新する。
pub struct App {
    pub screen: Screen,
    pub dialog: Option<Dialog>,
    pub setup: Setup,
    pub view: GameView,
    pub detail_scroll: Scroll,
    pub language: String,
    pub timeout_seconds: u32,
    pub error: Option<String>,
    pub menu_choice: usize,
    wiki: Wikipedia,
    history: History,
    load: Option<LoadTask>,
    quit: bool,
    waiting_for_g: bool,
}

impl App {
    /// 初回はメインメニューを表示する。Wikipediaクライアントの言語は起動時に確定する。
    pub fn new(wiki: Wikipedia, language: String, timeout_seconds: u32, history: History) -> Self {
        Self {
            screen: Screen::Menu,
            dialog: None,
            setup: Setup::default(),
            view: GameView::default(),
            detail_scroll: Scroll::default(),
            language,
            timeout_seconds,
            error: None,
            menu_choice: 1,
            wiki,
            history,
            load: None,
            quit: false,
            waiting_for_g: false,
        }
    }

    /// 記事を取得中なら、画面のフッターに通信状態を表示する。
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }

    /// 通信・端末イベント・時計を待つ。通信中も同じイベントループで入力と描画を処理する。
    pub async fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        let mut events = EventStream::new();
        let mut ticks = time::interval(Duration::from_millis(200));
        ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);

        while !self.quit {
            let mut displayed_start = false;
            terminal.draw(|frame: &mut Frame<'_>| {
                displayed_start = ui::draw(frame, self);
            })?;
            if displayed_start && let Screen::Playing(game) = &mut self.screen {
                game.start_clock(Instant::now());
            }
            // 入力側を優先し続けると、リピート入力で通信結果が処理されないことがある。
            tokio::select! {
                loaded = wait_for_load(&mut self.load) => self.handle_load(loaded, Instant::now()),
                event = events.next() => match event {
                    Some(Ok(event)) => self.handle_event(event),
                    Some(Err(error)) => return Err(error),
                    None => return Ok(()),
                },
                _ = ticks.tick(), if matches!(self.screen, Screen::Playing(_)) && !self.loading() => {},
            }
        }
        Ok(())
    }

    /// テキスト入力中には通常の文字を優先し、IMEや貼り付けで記事名を入力できるようにする。
    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if key.kind == KeyEventKind::Press || key.code != KeyCode::Enter {
                    self.handle_key(key, Instant::now());
                }
            }
            Event::Paste(text) if self.dialog.is_none() => self.handle_paste(&text),
            _ => {}
        }
    }

    /// 貼り付けは表示中の入力欄だけに反映する。
    fn handle_paste(&mut self, text: &str) {
        let chars = text.chars().filter(|ch| !ch.is_control());
        match &self.screen {
            Screen::Setup if !self.loading() => {
                self.setup.active().extend(chars);
                self.error = None;
            }
            Screen::Playing(_) => {
                if let Some(input) = self.view.search.input_mut() {
                    input.extend(chars);
                    self.refresh_link_search();
                }
            }
            _ => {}
        }
    }

    /// ダイアログ、入力欄、各画面の順でキーを処理する。
    fn handle_key(&mut self, key: KeyEvent, now: Instant) {
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(dialog) = self.dialog {
            match (dialog, key.code) {
                (Dialog::Quit | Dialog::Abort, KeyCode::Enter) => self.confirm_quit(dialog, now),
                (_, KeyCode::Esc | KeyCode::Char('q') | KeyCode::F(1)) => self.dialog = None,
                (Dialog::Help, KeyCode::Char('?')) | (Dialog::Source, KeyCode::Char('s')) => {
                    self.dialog = None;
                }
                _ if ctrl_c => self.dialog = None,
                _ => {}
            }
            return;
        }
        if ctrl_c {
            self.request_quit();
            return;
        }
        if key.code == KeyCode::F(1) {
            self.open_dialog(Dialog::Help);
            return;
        }
        if self.view.search.input().is_some() && matches!(self.screen, Screen::Playing(_)) {
            self.handle_search(key);
            return;
        }
        if key.code == KeyCode::Char('?') && !matches!(self.screen, Screen::Setup) {
            self.open_dialog(Dialog::Help);
            return;
        }
        match &self.screen {
            Screen::Menu => self.handle_menu(key.code),
            Screen::Setup => self.handle_setup(key),
            Screen::Playing(_) => self.handle_game(key, now),
            Screen::Result(_) => self.handle_result(key),
            Screen::History(_) => self.handle_history(key),
        }
    }

    /// メインメニューの日本語項目を選択する。
    fn handle_menu(&mut self, code: KeyCode) {
        if self.loading() {
            match code {
                KeyCode::Esc => self.cancel_load(),
                KeyCode::Char('q') => self.request_quit(),
                _ => {}
            }
            return;
        }
        match code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.menu_choice = (self.menu_choice + 1).min(MENU_ITEMS.len() - 1);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.menu_choice = self.menu_choice.saturating_sub(1);
            }
            KeyCode::Enter => match MENU_ITEMS[self.menu_choice] {
                MenuItem::Random => self.start_random_game(),
                MenuItem::Custom => {
                    self.error = None;
                    self.screen = Screen::Setup;
                }
                MenuItem::History => self.open_history(),
                MenuItem::Quit => self.request_quit(),
            },
            KeyCode::Char('q') => self.request_quit(),
            _ => {}
        }
    }

    /// 保存済みのスコアだけを表示し、読み取りエラーと空の履歴を区別する。
    fn open_history(&mut self) {
        self.error = None;
        self.detail_scroll = Scroll::default();
        match self.history.read() {
            Ok(scores) => self.screen = Screen::History(scores),
            Err(error) => self.error = Some(format!("プレイ履歴を読み込めません: {error}")),
        }
    }

    /// 履歴は上下に閲覧し、Escでメニューへ戻る。
    fn handle_history(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.back_to_menu(),
            KeyCode::Char('q') => self.request_quit(),
            _ => self.scroll_details(key),
        }
    }

    /// 入力中は文字をそのまま受け付け、Enterで次の欄へ進むか取得を開始する。
    fn handle_setup(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            if self.loading() {
                self.cancel_load();
            } else {
                self.screen = Screen::Menu;
            }
            self.error = None;
            return;
        }
        if self.loading() {
            return;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                self.setup.field = if self.setup.field == Field::Start {
                    Field::Goal
                } else {
                    Field::Start
                };
            }
            KeyCode::Enter if self.setup.field == Field::Start => self.setup.field = Field::Goal,
            KeyCode::Enter => self.start_game(),
            _ => {
                if edit_text(self.setup.active(), key) {
                    self.error = None;
                }
            }
        }
    }

    /// 検索入力中に受け付けるキー。確定時には記事を移動しない。
    fn handle_search(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.view.search.confirm(),
            KeyCode::Esc => {
                if let Screen::Playing(game) = &self.screen {
                    self.view
                        .search
                        .cancel(&game.current.links, &mut self.view.links);
                }
            }
            _ => {
                if let Some(input) = self.view.search.input_mut()
                    && edit_text(input, key)
                {
                    self.refresh_link_search();
                }
            }
        }
    }

    /// 一覧が変わったら、以前の行番号が別のリンクを指さないように選択をリセットする。
    fn refresh_link_search(&mut self) {
        if let Screen::Playing(game) = &self.screen {
            let links = &game.current.links;
            self.view.search.refresh(links);
            let first = (self.view.search.count() > 0).then_some(0);
            self.view.links = ListState::default().with_selected(first);
        }
    }

    /// 選択中のリンクだけを移動対象にし、ペインごとの移動量を適用する。
    fn handle_game(&mut self, key: KeyEvent, now: Instant) {
        if let Some(motion) = motion(key, &mut self.waiting_for_g) {
            if self.view.focus == Pane::Body {
                scroll(&mut self.view.body, motion);
            } else if let Some(last) = self.view.search.count().checked_sub(1) {
                let index = self.view.links.selected().unwrap_or(0);
                self.view
                    .links
                    .select(Some(motion.apply(index, last, self.view.link_height)));
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('s') => self.open_dialog(Dialog::Source),
            KeyCode::Char('/') => {
                self.view.focus = Pane::Links;
                self.view.search.begin(&self.view.links);
            }
            KeyCode::Char('h') | KeyCode::Left => self.view.focus = Pane::Body,
            KeyCode::Char('l') | KeyCode::Right => self.view.focus = Pane::Links,
            KeyCode::Tab | KeyCode::BackTab => {
                self.view.focus = if self.view.focus == Pane::Body {
                    Pane::Links
                } else {
                    Pane::Body
                };
            }
            KeyCode::Esc if self.loading() => {
                self.cancel_load();
                if let Screen::Playing(game) = &mut self.screen {
                    game.resume_clock(now);
                }
                self.error = None;
            }
            KeyCode::Enter if self.view.focus == Pane::Links => self.follow_link(now),
            _ => {}
        }
    }

    /// リザルトから元と同じお題を再開するか、メニューに戻る。
    fn handle_result(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc if self.loading() => self.cancel_load(),
            KeyCode::Enter | KeyCode::Esc if !self.loading() => self.back_to_menu(),
            KeyCode::Char('r') if !self.loading() => self.retry_game(),
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('s') => self.open_dialog(Dialog::Source),
            _ => self.scroll_details(key),
        }
    }

    /// 経路と履歴の閲覧で同じ縦移動キーを使う。
    fn scroll_details(&mut self, key: KeyEvent) {
        if let Some(motion) = motion(key, &mut self.waiting_for_g) {
            scroll(&mut self.detail_scroll, motion);
        }
    }

    /// 前の画面のエラーやキー入力をメニューに持ち込まない。
    fn back_to_menu(&mut self) {
        self.screen = Screen::Menu;
        self.waiting_for_g = false;
        self.error = None;
    }

    /// ダイアログをまたいだgの二連打を認識しない。
    fn open_dialog(&mut self, dialog: Dialog) {
        self.waiting_for_g = false;
        self.dialog = Some(dialog);
    }

    /// 通信が確認中に完了しても、終了とラウンド中断の意図を変えない。
    fn request_quit(&mut self) {
        let dialog = if matches!(self.screen, Screen::Playing(_)) {
            Dialog::Abort
        } else {
            Dialog::Quit
        };
        self.open_dialog(dialog);
    }

    /// プレイ中ならラウンドを中断し、それ以外ならアプリを終了する。
    fn confirm_quit(&mut self, dialog: Dialog, now: Instant) {
        self.dialog = None;
        self.cancel_load();
        if matches!(dialog, Dialog::Quit) {
            self.quit = true;
        } else if matches!(&self.screen, Screen::Playing(game) if game.has_started()) {
            self.finish_game(false, now);
        } else {
            self.back_to_menu();
        }
    }

    /// 記事名を解決し、お題が成立する場合にだけ開始記事の本文を取得する。
    fn start_game(&mut self) {
        let (start, goal) = (self.setup.start.trim(), self.setup.goal.trim());
        if start.is_empty() || goal.is_empty() {
            self.error = Some("開始記事と目標記事の両方を入力してください".to_owned());
            return;
        }
        let (start, goal) = (start.to_owned(), goal.to_owned());
        let wiki = self.wiki.clone();
        self.error = None;
        self.load = Some(tokio::spawn(async move {
            let start = wiki.resolve(&start).await?;
            let goal = wiki.resolve(&goal).await?;
            load_game(&wiki, start, goal, GameMode::Custom).await
        }));
    }

    /// ランダムな記事選定も、記事取得と同じキャンセル可能なタスクで実行する。
    fn start_random_game(&mut self) {
        let wiki = self.wiki.clone();
        self.error = None;
        self.load = Some(tokio::spawn(async move {
            let (start, goal) = wiki.random_endpoints().await?;
            load_game(&wiki, start, goal, GameMode::Random).await
        }));
    }

    /// リトライは記事IDと元のモードを引き継ぎ、ターンとタイマーを新しくする。
    fn retry_game(&mut self) {
        let Screen::Result(result) = &self.screen else {
            return;
        };
        let (start, goal) = (result.start.clone(), result.goal.clone());
        let mode = result.score.mode;
        let wiki = self.wiki.clone();
        self.error = None;
        self.load = Some(tokio::spawn(async move {
            load_game(&wiki, start, goal, mode).await
        }));
    }

    /// 有効なリンクの取得を始めるときだけ、タイマーを一時停止する。
    fn follow_link(&mut self, now: Instant) {
        if self.loading() || self.view.link_height == 0 {
            return;
        }
        let Screen::Playing(game) = &mut self.screen else {
            return;
        };
        if !game.has_started() {
            return;
        }
        let Some(title) = self
            .view
            .links
            .selected()
            .and_then(|index| self.view.search.link_at(&game.current.links, index))
        else {
            return;
        };
        let title = title.to_owned();
        let wiki = self.wiki.clone();
        self.error = None;
        game.pause_clock(now);
        self.load = Some(tokio::spawn(async move {
            let page = wiki.resolve(&title).await?;
            Ok(Loaded::Moved(wiki.article(page).await?))
        }));
    }

    /// キャンセルした通信の結果を後から画面に反映しない。
    fn cancel_load(&mut self) {
        if let Some(load) = self.load.take() {
            load.abort();
            self.wiki.take_cache_warning();
        }
    }

    /// 移動の結果を反映し、プレイを続ける場合は通信の成否にかかわらず計測を再開する。
    fn handle_load(&mut self, result: Result<Result<Loaded, LoadError>, JoinError>, now: Instant) {
        self.load = None;
        match result {
            Ok(Ok(Loaded::Started(game))) => {
                self.screen = Screen::Playing(game);
                self.view = GameView::default();
                self.waiting_for_g = false;
            }
            Ok(Ok(Loaded::Moved(article))) => {
                if let Screen::Playing(game) = &mut self.screen {
                    match game.advance(article) {
                        MoveOutcome::Cleared => self.finish_game(true, now),
                        MoveOutcome::Moved => {
                            self.view = GameView {
                                focus: self.view.focus,
                                ..GameView::default()
                            };
                            self.waiting_for_g = false;
                        }
                        MoveOutcome::Unchanged => {
                            self.error = Some("リンク先は現在の記事と同じです".to_owned());
                        }
                    }
                }
            }
            Ok(Err(error)) => self.error = Some(error.to_string()),
            Err(_) => self.error = Some("記事の取得処理が予期せず終了しました".to_owned()),
        }
        if let Screen::Playing(game) = &mut self.screen {
            game.resume_clock(now);
        }
        if let Some(warning) = self.wiki.take_cache_warning() {
            self.report_error(warning);
        }
    }

    /// クリア・中断の瞬間に経過時間を確定する。
    fn finish_game(&mut self, cleared: bool, now: Instant) {
        if let Screen::Playing(game) = std::mem::replace(&mut self.screen, Screen::Menu) {
            let result = game.finish(cleared, now, &self.language);
            self.error = None;
            if let Err(error) = self.history.append(&result.score) {
                self.report_error(format!("プレイ結果を保存できません: {error}"));
            }
            self.screen = Screen::Result(result);
            self.view.search = LinkSearch::default();
            self.dialog = None;
            self.detail_scroll = Scroll::default();
            self.waiting_for_g = false;
        }
    }

    /// キャッシュと履歴のエラーが同時に起きても、片方を隠さない。
    fn report_error(&mut self, message: String) {
        if let Some(error) = &mut self.error {
            error.push('\n');
            error.push_str(&message);
        } else {
            self.error = Some(message);
        }
    }
}

/// 記事の選定方法にかかわらず、同じ条件で新しいプレイを開始する。
async fn load_game(
    wiki: &Wikipedia,
    start: Page,
    goal: Page,
    mode: GameMode,
) -> Result<Loaded, LoadError> {
    Game::check_endpoints(&start, &goal)?;
    let article = wiki.article(start).await?;
    Ok(Loaded::Started(Game::new(article, goal, mode)))
}

/// 文字入力では、結合文字を含む末尾の一文字をまとめて削除できるようにする。
fn edit_text(text: &mut String, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Backspace => {
            if let Some((index, _)) = text.grapheme_indices(true).next_back() {
                text.truncate(index);
            }
        }
        KeyCode::Char(ch) if !ch.is_control() && !key.modifiers.contains(KeyModifiers::CONTROL) => {
            text.push(ch);
        }
        _ => return false,
    }
    true
}

impl Drop for App {
    fn drop(&mut self) {
        self.cancel_load();
    }
}

/// 取得中だけタスクの完了を待つ。
async fn wait_for_load(
    load: &mut Option<LoadTask>,
) -> Result<Result<Loaded, LoadError>, JoinError> {
    match load {
        Some(load) => load.await,
        None => pending().await,
    }
}

/// 記事・リンク・リザルトに共通の縦移動。
#[derive(Clone, Copy)]
enum Motion {
    Up,
    Down,
    Top,
    Bottom,
    HalfUp,
    HalfDown,
}

impl Motion {
    /// 現在位置に移動量を適用し、表示内容の範囲に収める。
    fn apply(self, offset: usize, max: usize, height: u16) -> usize {
        let half = usize::from((height / 2).max(1));
        match self {
            Self::Up => offset.saturating_sub(1),
            Self::Down => offset.saturating_add(1).min(max),
            Self::Top => 0,
            Self::Bottom => max,
            Self::HalfUp => offset.saturating_sub(half),
            Self::HalfDown => offset.saturating_add(half).min(max),
        }
    }
}

/// 改行後の行番号をRatatuiのスクロール範囲内で更新する。
fn scroll(state: &mut Scroll, motion: Motion) {
    state.offset = motion.apply(
        usize::from(state.offset),
        usize::from(state.max),
        state.height,
    ) as u16;
}

/// Vimライクなキーを縦移動に変換する。ggは別のキーを押すと取り消す。
fn motion(key: KeyEvent, waiting_for_g: &mut bool) -> Option<Motion> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let after_g = std::mem::take(waiting_for_g);
    match key.code {
        KeyCode::Char('g') if !ctrl && after_g => Some(Motion::Top),
        KeyCode::Char('g') if !ctrl => {
            *waiting_for_g = true;
            None
        }
        KeyCode::Char('G') if !ctrl => Some(Motion::Bottom),
        KeyCode::Char('j') if !ctrl => Some(Motion::Down),
        KeyCode::Char('k') if !ctrl => Some(Motion::Up),
        KeyCode::Down => Some(Motion::Down),
        KeyCode::Up => Some(Motion::Up),
        KeyCode::Char('d') if ctrl => Some(Motion::HalfDown),
        KeyCode::Char('u') if ctrl => Some(Motion::HalfUp),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wikipedia::{BodyLine, BodySpan};
    use ratatui::{Terminal, backend::TestBackend};

    /// タイマーの検証に必要な記事だけ用意する。
    fn article(id: u64, title: &str) -> Result<Article, Box<dyn std::error::Error>> {
        Ok(Article {
            page: Page {
                id,
                title: title.to_owned(),
            },
            source: reqwest::Url::parse("https://ja.wikipedia.org/w/index.php?oldid=1")?,
            body: Vec::new(),
            links: vec!["東京都".to_owned()],
        })
    }

    /// 開始記事の初回描画を終えて、移動を受け付ける状態を作る。
    fn playing_app(start: Instant) -> Result<App, Box<dyn std::error::Error>> {
        let wiki = Wikipedia::new("ja", Duration::from_secs(5))?;
        let mut app = App::new(wiki, "ja".to_owned(), 5, History::default());
        let mut game = Game::new(
            article(1, "東京")?,
            Page {
                id: 2,
                title: "東京都".to_owned(),
            },
            GameMode::Custom,
        );
        game.start_clock(start);
        app.view
            .search
            .set_visible(&game.current.links, vec![0], &mut app.view.links);
        app.screen = Screen::Playing(game);
        app.view.link_height = 10;
        Ok(app)
    }

    #[test]
    fn slash_from_body_filters_link_names_and_enter_only_confirms()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        let Screen::Playing(game) = &mut app.screen else {
            panic!("プレイ画面で検索できること");
        };
        game.current.links = ["東京", "JR東日本", "jr西日本", "東京都"]
            .map(str::to_owned)
            .to_vec();
        app.view
            .search
            .set_visible(&game.current.links, vec![0, 1, 2], &mut app.view.links);
        app.view.focus = Pane::Body;

        app.handle_key(KeyCode::Char('/').into(), start);
        assert!(app.view.focus == Pane::Links);
        assert_eq!(app.view.search.input(), Some(""));
        app.handle_key(KeyCode::Char('j').into(), start);
        app.handle_key(KeyCode::Char('r').into(), start);
        assert_eq!(app.view.search.input(), Some("jr"));
        let Screen::Playing(game) = &app.screen else {
            panic!("検索で記事を移動しないこと");
        };
        assert_eq!(app.view.search.count(), 2);
        assert_eq!(
            app.view.search.link_at(&game.current.links, 0),
            Some("JR東日本")
        );

        app.handle_key(KeyCode::Enter.into(), start);
        assert!(!app.loading());
        assert_eq!(app.view.search.input(), None);
        app.handle_key(KeyCode::Char('G').into(), start);
        let Screen::Playing(game) = &app.screen else {
            panic!("検索確定後にリンクを選択できること");
        };
        assert_eq!(app.view.links.selected(), Some(1));
        assert_eq!(
            app.view.search.link_at(&game.current.links, 1),
            Some("jr西日本")
        );
        assert_eq!(game.turns(), 0);
        assert_eq!(
            game.elapsed_at(start + Duration::from_secs(2)),
            Duration::from_secs(2)
        );
        Ok(())
    }

    #[test]
    fn escape_restores_previous_filter_and_selection_and_move_clears_search()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        let Screen::Playing(game) = &mut app.screen else {
            panic!("プレイ画面で検索できること");
        };
        game.current.links = ["東京", "東京都", "京都"].map(str::to_owned).to_vec();
        app.view
            .search
            .set_visible(&game.current.links, vec![0, 1, 2], &mut app.view.links);

        app.handle_key(KeyCode::Char('/').into(), start);
        app.handle_event(Event::Paste("東京".to_owned()));
        app.handle_key(KeyCode::Enter.into(), start);
        app.handle_key(KeyCode::Down.into(), start);
        app.handle_key(KeyCode::Char('/').into(), start);
        app.handle_key(KeyCode::Char('q').into(), start);
        app.handle_key(KeyCode::Char('?').into(), start);
        assert!(app.dialog.is_none());
        assert_eq!(app.view.search.input(), Some("東京q?"));
        assert_eq!(app.view.links.selected(), None);

        app.handle_key(KeyCode::Esc.into(), start);
        assert_eq!(app.view.search.input(), None);
        assert_eq!(app.view.search.count(), 2);
        assert_eq!(app.view.links.selected(), Some(1));

        app.handle_load(Ok(Ok(Loaded::Moved(article(3, "途中の記事")?))), start);
        assert!(!app.view.search.is_filtered());
        assert_eq!(app.view.links.selected(), None);
        Ok(())
    }

    #[test]
    fn wrapped_viewport_limits_link_search_and_navigation() -> Result<(), Box<dyn std::error::Error>>
    {
        let now = Instant::now();
        let mut app = playing_app(now)?;
        let Screen::Playing(game) = &mut app.screen else {
            panic!("プレイ画面で本文を描画できること");
        };
        game.current.links = ["最初", "後半"].map(str::to_owned).to_vec();
        game.current.body = ["界".repeat(22), "後半".to_owned()]
            .into_iter()
            .enumerate()
            .map(|(index, text)| BodyLine {
                spans: vec![BodySpan {
                    text,
                    link: Some(index),
                }],
                ..BodyLine::default()
            })
            .collect();
        let mut terminal = Terminal::new(TestBackend::new(40, 14))?;
        terminal.draw(|frame| {
            ui::draw(frame, &mut app);
        })?;
        assert_eq!(app.view.body.lines, 3);
        assert_eq!(app.view.search.visible_count(), 1);

        app.handle_key(KeyCode::Char('/').into(), now);
        app.handle_event(Event::Paste("後半".to_owned()));
        app.handle_key(KeyCode::Enter.into(), now);
        app.handle_key(KeyCode::Enter.into(), now);
        assert_eq!(app.view.search.count(), 0);
        assert!(!app.loading());

        app.handle_key(KeyCode::Char('h').into(), now);
        app.handle_key(KeyCode::Char('G').into(), now);
        terminal.draw(|frame| {
            ui::draw(frame, &mut app);
        })?;
        let Screen::Playing(game) = &app.screen else {
            panic!("スクロール中も同じ記事を表示すること");
        };
        assert_eq!(app.view.search.visible_count(), 2);
        assert_eq!(
            app.view.search.link_at(&game.current.links, 0),
            Some("後半")
        );
        assert_eq!(app.view.links.selected(), Some(0));
        assert_eq!(game.turns(), 0);
        Ok(())
    }

    #[test]
    fn failed_move_keeps_article_and_turns_and_resumes_clock()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        let Screen::Playing(game) = &mut app.screen else {
            panic!("プレイ画面で記事取得を開始できること");
        };
        game.pause_clock(start + Duration::from_secs(2));
        app.handle_load(
            Ok(Err(WikipediaError::Timeout.into())),
            start + Duration::from_secs(8),
        );
        let Screen::Playing(game) = &app.screen else {
            panic!("プレイ画面で再試行できること");
        };
        assert_eq!(game.current.page.id, 1);
        assert_eq!(game.turns(), 0);
        assert_eq!(
            game.elapsed_at(start + Duration::from_secs(11)),
            Duration::from_secs(5),
        );
        assert!(app.error.is_some());
        Ok(())
    }

    #[test]
    fn successful_move_resumes_clock_and_clear_excludes_final_load()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        let Screen::Playing(game) = &mut app.screen else {
            panic!("プレイ画面で記事取得を開始できること");
        };
        game.pause_clock(start + Duration::from_secs(2));
        app.handle_load(
            Ok(Ok(Loaded::Moved(article(3, "途中の記事")?))),
            start + Duration::from_secs(7),
        );
        let Screen::Playing(game) = &mut app.screen else {
            panic!("移動成功後もプレイを続けられること");
        };
        assert_eq!(game.turns(), 1);
        assert_eq!(
            game.elapsed_at(start + Duration::from_secs(8)),
            Duration::from_secs(3),
        );

        game.pause_clock(start + Duration::from_secs(9));
        app.handle_load(
            Ok(Ok(Loaded::Moved(article(2, "東京都")?))),
            start + Duration::from_secs(14),
        );
        let Screen::Result(result) = &app.screen else {
            panic!("目標記事でクリアになること");
        };
        assert!(result.score.cleared);
        assert_eq!(result.score.route, ["東京", "途中の記事", "東京都"]);
        assert_eq!(result.score.elapsed, Duration::from_secs(4));
        Ok(())
    }

    #[tokio::test]
    async fn escape_cancels_loading_and_resumes_clock() -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        app.handle_key(KeyCode::Enter.into(), start + Duration::from_secs(2));
        assert!(app.loading());
        let Screen::Playing(game) = &mut app.screen else {
            panic!("取得中もプレイ画面であること");
        };
        game.start_clock(start + Duration::from_secs(6));
        assert_eq!(
            game.elapsed_at(start + Duration::from_secs(8)),
            Duration::from_secs(2),
        );
        app.handle_key(KeyCode::Esc.into(), start + Duration::from_secs(8));
        assert!(!app.loading());
        let Screen::Playing(game) = &app.screen else {
            panic!("キャンセル後もプレイを続けられること");
        };
        assert_eq!(game.turns(), 0);
        assert_eq!(
            game.elapsed_at(start + Duration::from_secs(11)),
            Duration::from_secs(5),
        );
        Ok(())
    }

    #[tokio::test]
    async fn aborting_during_loading_keeps_paused_time() -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut app = playing_app(start)?;
        app.handle_key(KeyCode::Enter.into(), start + Duration::from_secs(2));
        app.handle_key(KeyCode::Char('q').into(), start + Duration::from_secs(3));
        app.handle_key(KeyCode::Enter.into(), start + Duration::from_secs(8));
        assert!(!app.loading());
        let Screen::Result(result) = &app.screen else {
            panic!("中断を確定したらリザルトが表示されること");
        };
        assert!(!result.score.cleared);
        assert_eq!(result.score.route, ["東京"]);
        assert_eq!(result.score.elapsed, Duration::from_secs(2));
        Ok(())
    }
}
