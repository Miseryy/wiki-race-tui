use std::time::{Duration, Instant, SystemTime};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::wikipedia::{Article, Page};

/// リダイレクト解決後に開始記事と目標記事が一致した。
#[derive(Debug, Error)]
#[error("開始記事と目標記事には異なる記事を指定してください")]
pub struct SameArticle;

/// 取得に成功した記事を反映した結果。
pub enum MoveOutcome {
    Unchanged,
    Moved,
    Cleared,
}

/// 記事取得を挟んでも、それまでに計測したプレイ時間を保持する。
enum Clock {
    BeforeDisplay,
    Running { since: Instant, elapsed: Duration },
    Paused(Duration),
}

/// 現在の記事と、タイマー開始からリザルトまでの状態。
pub struct Game {
    pub current: Article,
    pub goal: Page,
    start: Page,
    mode: GameMode,
    route: Vec<String>,
    clock: Clock,
    played_at: Option<SystemTime>,
}

/// お題を選んだ方法。リトライでも元のモードを維持する。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    Custom,
    Random,
}

impl GameMode {
    /// 記録されたモードの日本語表示。
    pub fn label(self) -> &'static str {
        match self {
            Self::Custom => "カスタム",
            Self::Random => "ランダム",
        }
    }
}

/// クリア・中断時に確定する、履歴へ保存可能なプレイ成績。
#[derive(Clone, Deserialize, Serialize)]
pub struct Score {
    pub start: String,
    pub goal: String,
    pub turns: usize,
    pub elapsed: Duration,
    pub route: Vec<String>,
    pub played_at: String,
    pub mode: GameMode,
    pub language: String,
    pub cleared: bool,
}

/// 確定したスコアと、リトライおよび出典表示に必要な記事情報。
pub struct GameResult {
    pub score: Score,
    pub start: Page,
    pub goal: Page,
    pub source: Url,
}

impl Game {
    /// タイトルの表記が違っても、同じ記事IDなら開始できない。
    pub fn check_endpoints(start: &Page, goal: &Page) -> Result<(), SameArticle> {
        if start.id == goal.id {
            return Err(SameArticle);
        }
        Ok(())
    }

    /// 検証済みの開始・目標記事から、開始画面の描画を待つゲームを作る。
    pub fn new(current: Article, goal: Page, mode: GameMode) -> Self {
        let route = vec![current.page.title.clone()];
        Self {
            start: current.page.clone(),
            current,
            goal,
            mode,
            route,
            clock: Clock::BeforeDisplay,
            played_at: None,
        }
    }

    /// 開始記事を最初に描画できたときだけ計測を始める。
    pub fn start_clock(&mut self, now: Instant) {
        if matches!(self.clock, Clock::BeforeDisplay) {
            self.played_at = Some(SystemTime::now());
            self.clock = Clock::Running {
                since: now,
                elapsed: Duration::ZERO,
            };
        }
    }

    /// 記事を表示できた後だけ移動を受け付ける。
    pub fn has_started(&self) -> bool {
        !matches!(self.clock, Clock::BeforeDisplay)
    }

    /// 記事の取得を始める直前に計測済みの時間を固定する。
    pub fn pause_clock(&mut self, now: Instant) {
        if matches!(self.clock, Clock::Running { .. }) {
            self.clock = Clock::Paused(self.elapsed_at(now));
        }
    }

    /// 記事取得が終わった時刻から計測を再開する。
    pub fn resume_clock(&mut self, now: Instant) {
        if let Clock::Paused(elapsed) = self.clock {
            self.clock = Clock::Running {
                since: now,
                elapsed,
            };
        }
    }

    /// ヘッダーに表示する開始記事名。
    pub fn start_title(&self) -> &str {
        &self.start.title
    }

    /// 開始記事から現在の記事までの経路を表示に使う。
    pub fn route(&self) -> &[String] {
        &self.route
    }

    /// 最初の記事は経路に含むが移動回数に含めない。
    pub fn turns(&self) -> usize {
        self.route.len() - 1
    }

    /// 記事の取得待ちを除いた経過時間。
    pub fn elapsed_at(&self, now: Instant) -> Duration {
        match self.clock {
            Clock::BeforeDisplay => Duration::ZERO,
            Clock::Running { since, elapsed } => elapsed + now.saturating_duration_since(since),
            Clock::Paused(elapsed) => elapsed,
        }
    }

    /// 取得に成功した別の記事だけを確定し、目標記事かどうかを返す。
    pub fn advance(&mut self, article: Article) -> MoveOutcome {
        if self.current.page.id == article.page.id {
            return MoveOutcome::Unchanged;
        }
        self.route.push(article.page.title.clone());
        self.current = article;
        if self.current.page.id == self.goal.id {
            MoveOutcome::Cleared
        } else {
            MoveOutcome::Moved
        }
    }

    /// クリア・中断時刻を固定し、経路を結果に渡す。
    pub fn finish(self, cleared: bool, now: Instant, language: &str) -> GameResult {
        let score = Score {
            start: self.start.title.clone(),
            goal: self.goal.title.clone(),
            turns: self.turns(),
            elapsed: self.elapsed_at(now),
            route: self.route,
            played_at: httpdate::fmt_http_date(self.played_at.unwrap_or_else(SystemTime::now)),
            mode: self.mode,
            language: language.to_owned(),
            cleared,
        };
        GameResult {
            score,
            start: self.start,
            goal: self.goal,
            source: self.current.source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示内容に依存しないゲームルールを検証するための記事。
    fn article(id: u64, title: &str) -> Result<Article, Box<dyn std::error::Error>> {
        Ok(Article {
            page: Page {
                id,
                title: title.to_owned(),
            },
            source: Url::parse("https://ja.wikipedia.org/w/index.php?oldid=1")?,
            body: Vec::new(),
            links: Vec::new(),
        })
    }

    #[test]
    fn clock_starts_on_display_and_finishes_with_the_route()
    -> Result<(), Box<dyn std::error::Error>> {
        let first = article(1, "東京")?;
        let goal = Page {
            id: 2,
            title: "東京都".to_owned(),
        };
        let mut game = Game::new(first, goal, GameMode::Custom);
        let ready = Instant::now();
        let displayed = ready + Duration::from_secs(10);
        assert_eq!(game.elapsed_at(displayed), Duration::ZERO);
        assert_eq!(game.turns(), 0);

        game.start_clock(displayed);
        game.start_clock(displayed + Duration::from_secs(1));
        assert!(matches!(
            game.advance(article(1, "同じ記事")?),
            MoveOutcome::Unchanged
        ));
        assert_eq!(game.turns(), 0);
        assert!(matches!(
            game.advance(article(3, "途中")?),
            MoveOutcome::Moved
        ));
        assert!(matches!(
            game.advance(article(1, "東京")?),
            MoveOutcome::Moved
        ));
        // プレイ開始後に目標記事の名前が変わっても、記事IDでクリアする。
        assert!(matches!(
            game.advance(article(2, "目標の新しい名前")?),
            MoveOutcome::Cleared
        ));
        assert_eq!(game.turns(), 3);
        let finished = game
            .finish(true, displayed + Duration::from_secs(7), "ja")
            .score;
        assert_eq!(finished.elapsed, Duration::from_secs(7));
        assert_eq!(finished.route, ["東京", "途中", "東京", "目標の新しい名前"]);
        assert!(finished.cleared);
        Ok(())
    }

    #[test]
    fn start_and_goal_cannot_resolve_to_the_same_id() {
        let start = Page {
            id: 5,
            title: "開始".to_owned(),
        };
        let goal = Page {
            id: 5,
            title: "別名".to_owned(),
        };
        assert!(Game::check_endpoints(&start, &goal).is_err());
    }
}
