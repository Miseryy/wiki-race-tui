use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex as SyncMutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use reqwest::{Client, Response, StatusCode, Url, header};
use serde::{Deserialize, de::DeserializeOwned};
use thiserror::Error;
use tokio::sync::Mutex;

use super::{Article, ArticleCache, Page, parser};

#[cfg(test)]
mod tests;

/// Retry-Afterを返さない負荷制限でも、すぐに同じリクエストを送り直さない。
const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(5);

/// 短い記事を外すための目安。単位はMediaWikiの本文バイト数。
const MIN_RANDOM_ARTICLE_LENGTH: u64 = 4_096;
/// 候補が不足しても記事選定だけでリクエストを繰り返しすぎない。
const RANDOM_ATTEMPTS: usize = 3;

/// 一つの言語版を対象とするMediaWikiクライアント。接続・負荷制限・キャッシュを共有する。
#[derive(Clone)]
pub struct Wikipedia {
    http: Client,
    endpoint: Url,
    retry_at: Arc<Mutex<Option<Instant>>>,
    cache: Option<ArticleCache>,
    cache_warning: Arc<SyncMutex<Option<String>>>,
}

/// Wikipediaから記事を安全に表示できなかった理由。
#[derive(Debug, Error)]
pub enum WikipediaError {
    #[error("通信がタイムアウトしました")]
    Timeout,
    #[error("Wikipediaとの通信に失敗しました: {0}")]
    Network(#[source] reqwest::Error),
    #[error("Wikipediaへの通信が制限されています。{0}秒後に再度お試しください")]
    RateLimited(u64),
    #[error("WikipediaがHTTP {0}を返しました")]
    Http(u16),
    #[error("MediaWiki APIエラー ({0})")]
    Api(String),
    #[error("Wikipediaからの応答を読み取れませんでした")]
    InvalidResponse,
    #[error("記事「{0}」が見つかりません。移動できるのはWikipediaの標準名前空間の記事のみです")]
    NoArticle(String),
    #[error("ランダムゲームに適した記事を2件選べませんでした。再度お試しください")]
    RandomSelection,
}

impl WikipediaError {
    /// TUIの表示言語に合わせ、APIや通信ライブラリの詳細は元のまま伝える。
    pub fn message(&self, lang: crate::ui_config::Language) -> String {
        if lang == crate::ui_config::Language::Ja {
            return self.to_string();
        }
        match self {
            Self::Timeout => "The request timed out.".into(),
            Self::Network(error) => format!("Could not reach Wikipedia: {error}"),
            Self::RateLimited(seconds) => {
                format!("Wikipedia rate limit reached. Try again in {seconds}s.")
            }
            Self::Http(status) => format!("Wikipedia returned HTTP {status}."),
            Self::Api(code) => format!("MediaWiki API error ({code})."),
            Self::InvalidResponse => "Could not read the response from Wikipedia.".into(),
            Self::NoArticle(title) => {
                format!("Article “{title}” was not found in Wikipedia's main namespace.")
            }
            Self::RandomSelection => {
                "Could not pick two suitable random articles. Try again.".into()
            }
        }
    }
}

impl Wikipedia {
    /// 検証済みの言語コードとリクエストごとのタイムアウトからクライアントを作る。
    pub fn new(language: &str, timeout: Duration) -> Result<Self, WikipediaError> {
        let endpoint = Url::parse(&format!("https://{language}.wikipedia.org/w/api.php"))
            .map_err(|_| WikipediaError::InvalidResponse)?;
        let http = Client::builder()
            .timeout(timeout)
            .user_agent(concat!(
                env!("CARGO_PKG_NAME"),
                "/",
                env!("CARGO_PKG_VERSION"),
                " (",
                env!("CARGO_PKG_REPOSITORY"),
                "/issues)"
            ))
            .build()
            .map_err(transport_error)?;
        Ok(Self {
            http,
            endpoint,
            retry_at: Arc::default(),
            cache: None,
            cache_warning: Arc::default(),
        })
    }

    /// 設定で有効な場合だけ、同じ言語版のディスクキャッシュを使う。
    pub fn with_cache(mut self, cache: Option<ArticleCache>) -> Self {
        self.cache = cache;
        self
    }

    /// ゲームを続けられるキャッシュエラーもUIに伝える。
    pub fn take_cache_warning(&self) -> Option<String> {
        self.cache_warning
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// キャッシュエラーは通信へのフォールバック後も確認できるようにする。
    fn warn_cache(&self, error: impl std::fmt::Display) {
        *self
            .cache_warning
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
    }

    /// 記事長とページ属性を見て、異なる標準名前空間の記事を2件選ぶ。
    pub async fn random_endpoints(&self) -> Result<(Page, Page), WikipediaError> {
        let mut start: Option<Page> = None;
        let min_length = MIN_RANDOM_ARTICLE_LENGTH.to_string();
        for _ in 0..RANDOM_ATTEMPTS {
            let response: QueryResponse = self
                .get(&[
                    ("action", "query"),
                    ("generator", "random"),
                    ("grnnamespace", "0"),
                    ("grnfilterredir", "nonredirects"),
                    ("grnminsize", &min_length),
                    ("grnlimit", "5"),
                    ("prop", "info|pageprops"),
                    ("ppprop", "disambiguation"),
                ])
                .await?;
            for candidate in response.query.pages {
                if candidate.length.unwrap_or_default() < MIN_RANDOM_ARTICLE_LENGTH
                    || candidate.pageprops.contains_key("disambiguation")
                {
                    continue;
                }
                let Some(id) = candidate.article_id() else {
                    continue;
                };
                let page = Page {
                    id,
                    title: candidate.title,
                };
                match start {
                    Some(first) if first.id != id => return Ok((first, page)),
                    Some(_) => {}
                    None => {
                        start = Some(page);
                        // 一つの応答内の候補順は固定なので、目標記事は別の抽選で選ぶ。
                        break;
                    }
                }
            }
        }
        Err(WikipediaError::RandomSelection)
    }

    /// 記事名を正規化し、存在する標準名前空間の記事へリダイレクトを解決する。
    pub async fn resolve(&self, title: &str) -> Result<Page, WikipediaError> {
        if title.is_empty() || title.contains(['|', '#', '\x1f']) {
            return Err(WikipediaError::NoArticle(title.to_owned()));
        }
        let response: QueryResponse = self
            .get(&[
                ("action", "query"),
                ("prop", "info"),
                ("titles", title),
                ("redirects", "1"),
            ])
            .await?;
        response
            .query
            .pages
            .into_iter()
            .find_map(|page| {
                let id = page.article_id()?;
                Some(Page {
                    id,
                    title: page.title,
                })
            })
            .ok_or_else(|| WikipediaError::NoArticle(title.to_owned()))
    }

    /// 期限内のキャッシュを優先し、破損したキャッシュは保存し直さずに通信する。
    pub async fn article(&self, page: Page) -> Result<Article, WikipediaError> {
        let Some(cache) = self.cache.clone() else {
            return self.fetch_article(page).await;
        };
        let id = page.id;
        let reader = cache.clone();
        let writable = match tokio::task::spawn_blocking(move || reader.read(id)).await {
            Ok(Ok(Some(article))) => return Ok(article),
            Ok(Ok(None)) => true,
            Ok(Err(error)) => {
                self.warn_cache(error);
                false
            }
            Err(error) => {
                self.warn_cache(error);
                false
            }
        };
        let article = self.fetch_article(page).await?;
        if !writable {
            return Ok(article);
        }
        let (article, saved) = tokio::task::spawn_blocking(move || {
            let saved = cache.write(&article);
            (article, saved)
        })
        .await
        .map_err(|_| WikipediaError::InvalidResponse)?;
        if let Err(error) = saved {
            self.warn_cache(error);
        }
        Ok(article)
    }

    /// 記事本文・リンクと、帰属表示に使う本文の版指定URLを取得する。
    async fn fetch_article(&self, page: Page) -> Result<Article, WikipediaError> {
        let page_id = page.id.to_string();
        let response: ParseResponse = self
            .get(&[
                ("action", "parse"),
                ("pageid", &page_id),
                ("prop", "text|revid"),
                ("parser", "legacy"),
                ("disableeditsection", "1"),
                ("disabletoc", "1"),
                ("disablelimitreport", "1"),
            ])
            .await?;
        let parsed = response.parse.ok_or(WikipediaError::InvalidResponse)?;
        if parsed.pageid != page.id || parsed.revid == 0 {
            return Err(WikipediaError::InvalidResponse);
        }
        let targets = self.link_targets(&page_id, page.id).await?;
        let mut source = self
            .endpoint
            .join("index.php")
            .map_err(|_| WikipediaError::InvalidResponse)?;
        source
            .query_pairs_mut()
            .append_pair("oldid", &parsed.revid.to_string());

        // 大きい記事のHTML処理中もキー入力と描画を処理できるようにする。
        let (body, links) =
            tokio::task::spawn_blocking(move || parser::parse(&parsed.text, &targets))
                .await
                .map_err(|_| WikipediaError::InvalidResponse)?;
        Ok(Article {
            page: Page {
                title: parsed.title,
                ..page
            },
            source,
            body,
            links,
        })
    }

    /// ページネーションをたどり、実在する他の記事へのリンク名を解決後の記事IDに対応させる。
    async fn link_targets(
        &self,
        page_id: &str,
        current: u64,
    ) -> Result<HashMap<String, u64>, WikipediaError> {
        let mut targets = HashMap::new();
        let mut continuation = HashMap::<String, String>::new();
        let mut seen = HashSet::new();
        loop {
            let mut params = vec![
                ("action", "query"),
                ("pageids", page_id),
                ("generator", "links"),
                ("gplnamespace", "0"),
                ("gpllimit", "max"),
                ("redirects", "1"),
            ];
            params.extend(
                continuation
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            );

            let response: QueryResponse = self.get(&params).await?;
            response.query.add_targets(current, &mut targets);
            continuation = response.continuation;
            if continuation.is_empty() {
                return Ok(targets);
            }
            let cursor = continuation
                .get("gplcontinue")
                .ok_or(WikipediaError::InvalidResponse)?;
            if !seen.insert(cursor.clone()) {
                return Err(WikipediaError::InvalidResponse);
            }
        }
    }

    /// APIを1回呼び出す。エラー時の再試行はUIから行い、自動送信はしない。
    async fn get<T: DeserializeOwned>(&self, params: &[(&str, &str)]) -> Result<T, WikipediaError> {
        if let Some(remaining) = self
            .retry_at
            .lock()
            .await
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .filter(|remaining| !remaining.is_zero())
        {
            return Err(rate_limited(remaining));
        }
        let response = self
            .http
            .get(self.endpoint.clone())
            .query(&[("format", "json"), ("formatversion", "2"), ("maxlag", "5")])
            .query(params)
            .send()
            .await
            .map_err(transport_error)?;
        let retry_delay = retry_delay(&response);
        if response.status() == StatusCode::TOO_MANY_REQUESTS
            || response.status() == StatusCode::SERVICE_UNAVAILABLE && retry_delay.is_some()
        {
            return Err(self.pause_requests(retry_delay).await);
        }
        if !response.status().is_success() {
            return Err(WikipediaError::Http(response.status().as_u16()));
        }
        let data = response
            .json::<ApiResponse<T>>()
            .await
            .map_err(transport_error)?;
        match data.error {
            Some(error) if matches!(error.code.as_str(), "maxlag" | "ratelimited") => {
                Err(self.pause_requests(retry_delay).await)
            }
            Some(error) => Err(WikipediaError::Api(error.code)),
            None => Ok(data.data),
        }
    }

    /// UIで再試行されても期限までは新しいリクエストを送らない。
    async fn pause_requests(&self, delay: Option<Duration>) -> WikipediaError {
        let now = Instant::now();
        let delay = delay
            .filter(|delay| now.checked_add(*delay).is_some())
            .unwrap_or(DEFAULT_RETRY_DELAY);
        *self.retry_at.lock().await = now.checked_add(delay);
        rate_limited(delay)
    }
}

/// Retry-Afterの秒指定とHTTP日時指定の両方を扱う。
fn retry_delay(response: &Response) -> Option<Duration> {
    let value = response
        .headers()
        .get(header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    value.parse().ok().map(Duration::from_secs).or_else(|| {
        httpdate::parse_http_date(value)
            .ok()
            .map(|date| date.duration_since(SystemTime::now()).unwrap_or_default())
    })
}

/// 秒未満を切り上げ、表示より早い再試行を促さない。
fn rate_limited(delay: Duration) -> WikipediaError {
    WikipediaError::RateLimited(
        delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() > 0)),
    )
}

/// URLをエラーメッセージから除き、タイムアウトと応答形式の違いを伝える。
fn transport_error(error: reqwest::Error) -> WikipediaError {
    if error.is_timeout() {
        WikipediaError::Timeout
    } else if error.is_decode() {
        WikipediaError::InvalidResponse
    } else {
        WikipediaError::Network(error.without_url())
    }
}

/// formatversion=2の共通応答。APIエラーでは成功時のフィールドがない。
#[derive(Deserialize)]
struct ApiResponse<T> {
    error: Option<ApiError>,
    #[serde(flatten)]
    data: T,
}

/// MediaWikiがHTTP成功応答に含めるエラーコード。
#[derive(Deserialize)]
struct ApiError {
    code: String,
}

/// action=parseの応答。
#[derive(Deserialize)]
struct ParseResponse {
    parse: Option<ParsedPage>,
}

/// 本文の版を特定するため、本文と同じ応答からリビジョンIDを取得する。
#[derive(Deserialize)]
struct ParsedPage {
    pageid: u64,
    title: String,
    revid: u64,
    text: String,
}

/// action=queryの応答と、次のバッチへそのまま渡す継続パラメータ。
#[derive(Deserialize)]
struct QueryResponse {
    #[serde(default)]
    query: Query,
    #[serde(default, rename = "continue")]
    continuation: HashMap<String, String>,
}

/// クエリの結果。リンクのない記事ではpagesが省略される。
#[derive(Default, Deserialize)]
struct Query {
    #[serde(default)]
    pages: Vec<QueriedPage>,
    #[serde(default)]
    redirects: Vec<Redirect>,
}

impl Query {
    /// リダイレクト前の名前も照合できるように、同じバッチ中の正規記事を引く。
    fn add_targets(self, current: u64, targets: &mut HashMap<String, u64>) {
        let pages: HashMap<_, _> = self
            .pages
            .iter()
            .filter_map(|page| {
                let id = page.article_id()?;
                (id != current).then_some((page.title.as_str(), id))
            })
            .collect();
        let redirects: HashMap<_, _> = self
            .redirects
            .iter()
            .map(|redirect| (redirect.from.as_str(), redirect.to.as_str()))
            .collect();
        for (&title, &id) in &pages {
            targets.insert(title.to_owned(), id);
        }
        for (&from, &to) in &redirects {
            let mut destination = to;
            // 連鎖を解決しつつ、循環リダイレクトで停止しなくなるのを防ぐ。
            for _ in 0..=redirects.len() {
                if let Some(&id) = pages.get(destination) {
                    targets.insert(from.to_owned(), id);
                    break;
                }
                let Some(&next) = redirects.get(destination) else {
                    break;
                };
                destination = next;
            }
        }
    }
}

/// 名前空間・存在確認に必要なページ属性。
#[derive(Deserialize)]
struct QueriedPage {
    pageid: Option<u64>,
    ns: Option<i64>,
    title: String,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    redirect: bool,
    length: Option<u64>,
    #[serde(default)]
    pageprops: HashMap<String, serde_json::Value>,
}

impl QueriedPage {
    /// 未解決のリダイレクトや標準名前空間外のページを除外する。
    fn article_id(&self) -> Option<u64> {
        (!self.missing && !self.redirect && self.ns == Some(0))
            .then_some(self.pageid)
            .flatten()
    }
}

/// APIが解決したリンクの別名と転送先。
#[derive(Deserialize)]
struct Redirect {
    from: String,
    to: String,
}
