use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

/// Phase 1で起動時に読み込む設定。
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub wikipedia: WikipediaConfig,
    pub http: HttpConfig,
}

/// 記事を取得するWikipediaの言語。TUIの表示言語とは独立している。
#[derive(Deserialize)]
#[serde(default)]
pub struct WikipediaConfig {
    pub language: String,
}

/// Wikipediaへの各HTTPリクエストに適用する設定。
#[derive(Deserialize)]
#[serde(default)]
pub struct HttpConfig {
    pub timeout_seconds: u32,
}

/// 設定ファイルの読み込み、または値の検証に失敗した理由。
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("設定ファイル {path} を読み込めません: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("設定ファイル {path} の形式が正しくありません: {message}")]
    Parse { path: PathBuf, message: String },
    #[error(
        "wikipedia.language には ja、en、zh-min-nan などの小文字の言語コードを指定してください"
    )]
    Language,
    #[error("http.timeout_seconds は1以上にしてください")]
    Timeout,
}

impl Default for WikipediaConfig {
    fn default() -> Self {
        Self {
            language: "ja".to_owned(),
        }
    }
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            timeout_seconds: 15,
        }
    }
}

impl Config {
    /// 環境変数またはOS標準の場所から設定を読み込む。ファイルがなければ既定値を使う。
    pub fn load() -> Result<Self, ConfigError> {
        let path = env::var_os("WIKI_RACE_CONFIG")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|dir| dir.join("wiki-race-tui/config.toml")));
        path.as_deref()
            .map_or_else(|| Ok(Self::default()), Self::read)
    }

    /// 部分設定の省略値を補い、Wikipediaのホスト名に使う言語とタイムアウトを検証する。
    fn read(path: &Path) -> Result<Self, ConfigError> {
        let source = match fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        Self::parse(path, &source)
    }

    /// 値が省略された項目には既定値を使い、通信先の組み立てに必要な入力を検証する。
    fn parse(path: &Path, source: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(source).map_err(|error| ConfigError::Parse {
            path: path.to_owned(),
            message: error.message().to_owned(),
        })?;

        let language = &config.wikipedia.language;
        if language.len() > 63
            || !language.starts_with(|c: char| c.is_ascii_lowercase())
            || !language.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            })
        {
            return Err(ConfigError::Language);
        }
        if config.http.timeout_seconds == 0 {
            return Err(ConfigError::Timeout);
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_config_keeps_defaults() -> Result<(), ConfigError> {
        let path = Path::new("config.toml");
        let defaults = Config::parse(path, "")?;
        assert_eq!(defaults.wikipedia.language, "ja");

        let config = Config::parse(path, "[wikipedia]\nlanguage = 'en'\n")?;
        assert_eq!(config.wikipedia.language, "en");
        assert_eq!(config.http.timeout_seconds, defaults.http.timeout_seconds);
        Ok(())
    }

    #[test]
    fn invalid_config_is_reported() {
        let path = Path::new("config.toml");
        assert!(matches!(
            Config::parse(path, "[http]\ntimeout_seconds = 0\n"),
            Err(ConfigError::Timeout)
        ));
        assert!(matches!(
            Config::parse(path, "[wikipedia]\nlanguage = 'a.example.org'\n"),
            Err(ConfigError::Language)
        ));
        assert!(matches!(
            Config::parse(path, "[http"),
            Err(ConfigError::Parse { .. })
        ));
    }
}
