use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use crate::storage::{read_json, write_json};

use super::Article;

/// 一つのWikipedia言語版の取得済み記事を期限付きで保存する。
#[derive(Clone)]
pub struct ArticleCache {
    directory: PathBuf,
    ttl: Duration,
}

impl ArticleCache {
    /// `directory` は対象の言語専用とする。
    pub fn new(directory: PathBuf, ttl: Duration) -> Self {
        Self { directory, ttl }
    }

    /// 期限が切れた記事も形式を確認し、壊れたファイルは呼び出し元に通知する。
    pub(super) fn read(&self, id: u64) -> io::Result<Option<Article>> {
        let path = self.directory.join(format!("{id}.json"));
        let modified = match fs::metadata(&path) {
            Ok(metadata) => metadata.modified()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let Some(article): Option<Article> = read_json(&path)? else {
            return Ok(None);
        };
        if article.page.id != id
            || article
                .body
                .iter()
                .flat_map(|line| &line.spans)
                .any(|span| span.link.is_some_and(|index| index >= article.links.len()))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "記事とリンクの対応が不正です",
            ));
        }
        let fresh = SystemTime::now()
            .duration_since(modified)
            .is_ok_and(|age| age < self.ttl);
        Ok(fresh.then_some(article))
    }

    /// 取得と解析に成功した記事だけを公開する。
    pub(super) fn write(&self, article: &Article) -> io::Result<()> {
        write_json(
            &self.directory.join(format!("{}.json", article.page.id)),
            article,
        )
    }
}
