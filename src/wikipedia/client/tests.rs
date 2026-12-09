use std::error::Error;

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

use super::*;
use crate::storage::tests::TestDirectory;

/// HTTP応答と、レスポンスを返す前に照合するクエリパラメータ。
struct Reply {
    params: &'static [(&'static str, &'static str)],
    status: &'static str,
    headers: &'static str,
    json: &'static str,
}

impl Reply {
    /// 通常のJSON応答のテストデータ。
    fn json(params: &'static [(&'static str, &'static str)], json: &'static str) -> Self {
        Self {
            params,
            status: "200 OK",
            headers: "",
            json,
        }
    }
}

/// 実際のWikipediaに接続せず、クエリと継続トークンを検証するHTTPサーバーを起動する。
async fn mock(replies: Vec<Reply>) -> Result<(Wikipedia, JoinHandle<()>), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = Url::parse(&format!("http://{}/w/api.php", listener.local_addr()?))?;
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()?;
    let wiki = Wikipedia {
        http,
        endpoint,
        retry_at: Arc::default(),
        cache: None,
        cache_warning: Arc::default(),
    };
    let server = tokio::spawn(async move {
        for reply in replies {
            let (mut stream, _) = listener.accept().await.expect("HTTP接続");
            let mut lines = BufReader::new(&mut stream).lines();
            let request = lines
                .next_line()
                .await
                .expect("リクエスト")
                .expect("リクエスト行");
            let path = request.split_whitespace().nth(1).expect("リクエストパス");
            let url = Url::parse(&format!("http://localhost{path}")).expect("リクエストURL");
            let params: HashMap<_, _> = url.query_pairs().collect();
            for &(key, value) in reply.params {
                assert_eq!(
                    params.get(key).map(|value| value.as_ref()),
                    Some(value),
                    "{key}"
                );
            }
            while let Some(line) = lines.next_line().await.expect("HTTPヘッダー") {
                if line.is_empty() {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n{}\r\n{}",
                reply.status,
                reply.json.len(),
                reply.headers,
                reply.json,
            );
            stream
                .write_all(response.as_bytes())
                .await
                .expect("HTTP応答");
        }
    });
    Ok((wiki, server))
}

#[tokio::test]
async fn article_links_are_paginated_and_checked_against_the_visible_html()
-> Result<(), Box<dyn Error>> {
    let (wiki, server) = mock(vec![
        Reply::json(
            &[("action", "parse"), ("pageid", "1"), ("parser", "legacy")],
            r##"{"parse":{"pageid":1,"title":"開始","revid":13,"text":"<h2>概要</h2><p>日本語 &amp; <a href=\"/wiki/Alias\">目標への別名</a> <a href=\"/wiki/Alias#section\">重複</a> <a href=\"/wiki/Goal\">同じ目標</a> <a href=\"/wiki/Other_page#section\">別の記事</a> <a href=\"/wiki/Missing\">赤リンク</a> <a href=\"/wiki/File:Picture\">ファイル</a> <a href=\"https://other.example/wiki/External\">外部サイト</a> <a href=\"#section\">同一記事内</a> <a href=\"/wiki/Self\">自己リンク</a> <span hidden><a href=\"/wiki/Hidden\">非表示リンク</a></span></p>"}}"##,
        ),
        Reply::json(
            &[("action", "query"), ("pageids", "1"), ("generator", "links"), ("gplnamespace", "0")],
            r#"{"continue":{"continue":"gplcontinue||","gplcontinue":"1|0|Next"},"query":{"pages":[
              {"pageid":4,"ns":0,"title":"Other page"},
              {"pageid":5,"ns":6,"title":"File:Picture"},
              {"ns":0,"title":"Missing","missing":true},
              {"pageid":6,"ns":0,"title":"External"},
              {"pageid":7,"ns":0,"title":"Hidden"},
              {"pageid":1,"ns":0,"title":"Self"}
            ]}}"#,
        ),
        Reply::json(
            &[("gplcontinue", "1|0|Next"), ("continue", "gplcontinue||"), ("redirects", "1")],
            r#"{"batchcomplete":true,"query":{
              "redirects":[{"from":"Alias","to":"Goal","tofragment":"section"}],
              "pages":[{"pageid":2,"ns":0,"title":"Goal"}]
            }}"#,
        ),
        Reply::json(
            &[("titles", "Alias"), ("redirects", "1")],
            r#"{"query":{"redirects":[{"from":"Alias","to":"Goal"}],
               "pages":[{"pageid":2,"ns":0,"title":"Goal"}]}}"#,
        ),
    ]).await?;

    let article = wiki
        .article(Page {
            id: 1,
            title: "開始".to_owned(),
        })
        .await?;
    assert_eq!(article.links, ["Alias", "Other page"]);
    assert_eq!(article.source.query(), Some("oldid=13"));
    assert!(article.body[0].heading);
    assert_eq!(article.body[0].spans[0].text, "概要");
    assert!(
        article
            .body
            .iter()
            .flat_map(|line| &line.spans)
            .any(|span| span.link == Some(0) && span.text.contains("目標への別名"))
    );
    assert!(
        article
            .body
            .iter()
            .flat_map(|line| &line.spans)
            .any(|span| span.text.contains("日本語 &"))
    );
    assert_eq!(wiki.resolve("Alias").await?.id, 2);
    server.await?;
    Ok(())
}

#[tokio::test]
async fn rate_limit_respects_retry_after_without_sending_again() -> Result<(), Box<dyn Error>> {
    let (wiki, server) = mock(vec![Reply {
        params: &[("formatversion", "2")],
        status: "429 Too Many Requests",
        headers: "Retry-After: 60\r\n",
        json: "",
    }])
    .await?;
    assert!(matches!(
        wiki.resolve("東京").await,
        Err(WikipediaError::RateLimited(60))
    ));
    server.await?;
    assert!(matches!(
        wiki.resolve("東京").await,
        Err(WikipediaError::RateLimited(1..=60))
    ));
    Ok(())
}

#[tokio::test]
async fn api_error_payload_is_reported() -> Result<(), Box<dyn Error>> {
    let (wiki, server) = mock(vec![Reply::json(
        &[("pageid", "1")],
        r#"{"error":{"code":"missingtitle","info":"The specified page does not exist."}}"#,
    )])
    .await?;
    assert!(matches!(
        wiki.article(Page { id: 1, title: "missing".to_owned() }).await,
        Err(WikipediaError::Api(code)) if code == "missingtitle"
    ));
    server.await?;
    Ok(())
}

#[tokio::test]
async fn random_endpoints_skip_short_articles_disambiguation_and_duplicate_ids()
-> Result<(), Box<dyn Error>> {
    let (wiki, server) = mock(vec![
        Reply::json(
            &[("generator", "random"), ("grnnamespace", "0"), ("grnminsize", "4096"), ("ppprop", "disambiguation")],
            r#"{"query":{"pages":[
                {"pageid":1,"ns":0,"title":"短い記事","length":90},
                {"pageid":2,"ns":0,"title":"曖昧さ回避","length":6000,"pageprops":{"disambiguation":""}},
                {"pageid":3,"ns":0,"title":"開始","length":9000}
            ]}}"#,
        ),
        Reply::json(
            &[("generator", "random"), ("grnfilterredir", "nonredirects")],
            r#"{"query":{"pages":[
                {"pageid":3,"ns":0,"title":"開始","length":9000},
                {"pageid":4,"ns":0,"title":"目標","length":5500}
            ]}}"#,
        ),
    ]).await?;
    let (start, goal) = wiki.random_endpoints().await?;
    assert_eq!((start.id, goal.id), (3, 4));
    server.await?;
    Ok(())
}

#[tokio::test]
async fn cached_article_is_reused_and_expired_entries_are_ignored() -> Result<(), Box<dyn Error>> {
    let temporary = TestDirectory::new()?;
    let cache = ArticleCache::new(temporary.0.join("ja"), Duration::from_secs(60));
    let (wiki, server) = mock(vec![
        Reply::json(
            &[("action", "parse"), ("pageid", "5")],
            r#"{"parse":{"pageid":5,"title":"開始","revid":19,"text":"<p>本文</p>"}}"#,
        ),
        Reply::json(&[("generator", "links")], r#"{"query":{}}"#),
    ])
    .await?;
    let wiki = wiki.with_cache(Some(cache));
    let page = Page {
        id: 5,
        title: "開始".into(),
    };
    assert_eq!(
        wiki.article(page.clone()).await?.source.query(),
        Some("oldid=19")
    );
    server.await?;
    assert_eq!(wiki.article(page).await?.body[0].spans[0].text, "本文");
    let expired = ArticleCache::new(temporary.0.join("ja"), Duration::ZERO);
    assert!(expired.read(5)?.is_none());
    let other_language = ArticleCache::new(temporary.0.join("en"), Duration::from_secs(60));
    assert!(other_language.read(5)?.is_none());
    Ok(())
}
