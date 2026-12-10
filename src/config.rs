use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use thiserror::Error;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

use crate::{
    storage::{lock_file, override_path, write_atomic},
    ui_config::{Action, Language, UiConfig},
    wikipedia::ArticleCache,
};

/// 起動時に読み込む設定。
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub wikipedia: WikipediaConfig,
    pub http: HttpConfig,
    pub cache: CacheConfig,
    pub ui: UiConfig,
}

/// 取得済みの記事をディスクから再利用する条件。
#[derive(Deserialize)]
#[serde(default)]
pub struct CacheConfig {
    pub enabled: bool,
    pub ttl_seconds: u64,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ttl_seconds: 86_400,
        }
    }
}

impl CacheConfig {
    /// 記事IDが別の言語版と衝突しないよう、言語別のディレクトリを使う。
    pub fn open(&self, language: &str) -> Option<ArticleCache> {
        (self.enabled && self.ttl_seconds > 0)
            .then(|| {
                override_path("WIKI_RACE_CACHE_DIR")
                    .or_else(|| dirs::cache_dir().map(|dir| dir.join("wiki-race-tui")))
                    .map(|path| {
                        ArticleCache::new(
                            path.join(language),
                            Duration::from_secs(self.ttl_seconds),
                        )
                    })
            })
            .flatten()
    }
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
    #[error("ui.keys: {0:?} と {1:?} の割り当てが重複しています")]
    KeyConflict(Action, Action),
    #[error("ui.work_file のパスに制御文字は使えません")]
    WorkFile,
    #[error("設定ファイルの保存先を特定できません")]
    NoPath,
    #[error("設定ファイル {path} を保存できません: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error("設定ファイル {0} は起動後に変更されました。再起動して編集してください")]
    Changed(PathBuf),
}

impl ConfigError {
    /// 設定画面から発生したエラーを表示言語で説明する。
    pub fn message(&self, lang: Language) -> String {
        if lang == Language::Ja {
            return self.to_string();
        }
        match self {
            Self::Read { path, source } => format!("Could not read {}: {source}", path.display()),
            Self::Parse { path, message } => {
                format!("Invalid configuration in {}: {message}", path.display())
            }
            Self::Language => "wikipedia.language must be a lowercase language code".into(),
            Self::Timeout => "http.timeout_seconds must be at least 1".into(),
            Self::KeyConflict(first, second) => {
                format!(
                    "{} and {} use the same key",
                    first.label(lang),
                    second.label(lang)
                )
            }
            Self::WorkFile => "ui.work_file cannot contain control characters".into(),
            Self::NoPath => "Could not locate the configuration file".into(),
            Self::Write { path, source } => format!("Could not save {}: {source}", path.display()),
            Self::Changed(path) => format!(
                "{} changed on disk. Restart before editing.",
                path.display()
            ),
        }
    }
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
    pub fn load(path: Option<&Path>) -> Result<Self, ConfigError> {
        path.map_or_else(|| Ok(Self::default()), Self::read)
    }

    /// 読み込みと設定画面からの保存に同じ場所を使う。
    pub fn path() -> Option<PathBuf> {
        override_path("WIKI_RACE_CONFIG")
            .or_else(|| dirs::config_dir().map(|dir| dir.join("wiki-race-tui/config.toml")))
    }

    /// 部分設定の省略値を補い、Wikipediaのホスト名に使う言語とタイムアウトを検証する。
    fn read(path: &Path) -> Result<Self, ConfigError> {
        Self::parse(path, &Self::read_source(path)?)
    }

    /// ファイルがまだなければ空の設定として扱う。
    fn read_source(path: &Path) -> Result<String, ConfigError> {
        match fs::read_to_string(path) {
            Ok(source) => Ok(source),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// 値が省略された項目には既定値を使い、通信先の組み立てに必要な入力を検証する。
    fn parse(path: &Path, source: &str) -> Result<Self, ConfigError> {
        let mut config: Self = toml::from_str(source).map_err(|error| ConfigError::Parse {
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
        if let Some((first, second)) = config.ui.conflict() {
            return Err(ConfigError::KeyConflict(first, second));
        }
        if config.ui.work_file.as_deref() == Some("") {
            config.ui.work_file = None;
        }
        if config
            .ui
            .work_file
            .as_deref()
            .is_some_and(|path| path.chars().any(char::is_control))
        {
            return Err(ConfigError::WorkFile);
        }
        Ok(config)
    }

    /// 設定画面で編集したUI項目だけを更新し、手書きのコメントと他の項目を保持する。
    pub fn save_ui(
        path: Option<&Path>,
        current: &UiConfig,
        next: &UiConfig,
    ) -> Result<(), ConfigError> {
        if let Some((first, second)) = next.conflict() {
            return Err(ConfigError::KeyConflict(first, second));
        }
        if current == next {
            return Ok(());
        }
        let path = path.ok_or(ConfigError::NoPath)?;
        let write_error = |source| ConfigError::Write {
            path: path.to_owned(),
            source,
        };
        let target = match fs::symlink_metadata(path) {
            Ok(_) => path.canonicalize().map_err(write_error)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
            Err(error) => return Err(write_error(error)),
        };
        let _lock = lock_file(&target).map_err(write_error)?;
        let source = Self::read_source(&target)?;
        if Self::parse(path, &source)?.ui != *current {
            return Err(ConfigError::Changed(path.to_owned()));
        }
        let crlf = source.contains("\r\n")
            && source
                .split_inclusive('\n')
                .all(|line| !line.ends_with('\n') || line.ends_with("\r\n"));
        let mut document = source
            .parse::<DocumentMut>()
            .map_err(|error| ConfigError::Parse {
                path: path.to_owned(),
                message: error.message().to_owned(),
            })?;
        let ui = section(document.as_table_mut(), "ui").map_err(write_error)?;
        if current.language != next.language {
            set_value(ui, "language", value(next.language.code()));
        }
        if current.theme != next.theme {
            set_value(ui, "theme", value(next.theme.code()));
        }
        if current.body_percent != next.body_percent {
            set_value(
                ui,
                "body_percent",
                value(i64::from(next.body_percent.get())),
            );
        }
        if current.work_mode != next.work_mode {
            set_value(ui, "work_mode", value(next.work_mode));
        }
        if current.work_file != next.work_file {
            set_value(
                ui,
                "work_file",
                value(next.work_file.as_deref().unwrap_or_default()),
            );
        }
        if current.keys != next.keys {
            let keys = section(ui, "keys").map_err(write_error)?;
            for action in Action::ALL {
                let after = next.keys.get(&action);
                if current.keys.get(&action) != after {
                    if let Some(binding) = after {
                        set_value(keys, action.name(), value(binding.to_string()));
                    } else {
                        keys.remove(action.name());
                    }
                }
            }
        }
        let mut source = document.to_string();
        if crlf {
            source = source.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        Self::parse(path, &source)?;
        write_atomic(&target, |file| file.write_all(source.as_bytes())).map_err(write_error)
    }
}

/// 既存の通常テーブルとインラインテーブルの形式を維持する。
fn section<'a>(parent: &'a mut dyn TableLike, name: &str) -> io::Result<&'a mut dyn TableLike> {
    if !parent.contains_key(name) {
        parent.insert(name, Item::Table(Table::new()));
    }
    parent
        .get_mut(name)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{name} is not a TOML table"),
            )
        })
}

/// 値に付いた行末コメントと余白を保ったまま置き換える。
fn set_value(table: &mut dyn TableLike, name: &str, mut item: Item) {
    if let Some(old) = table.get_mut(name) {
        if let (Some(old_value), Some(new)) = (old.as_value(), item.as_value_mut()) {
            *new.decor_mut() = old_value.decor().clone();
        }
        *old = item;
    } else {
        table.insert(name, item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        storage::tests::TestDirectory,
        ui_config::{Binding, Theme},
    };

    #[test]
    fn partial_config_keeps_defaults() -> Result<(), ConfigError> {
        let path = Path::new("config.toml");
        let defaults = Config::parse(path, "")?;
        assert_eq!(defaults.wikipedia.language, "ja");

        let config = Config::parse(path, "[wikipedia]\nlanguage = 'en'\n")?;
        assert_eq!(config.wikipedia.language, "en");
        assert_eq!(config.http.timeout_seconds, defaults.http.timeout_seconds);
        assert!(config.ui.language == Language::Ja);
        assert_eq!(config.ui.body_percent.get(), 60);
        assert!(!config.ui.work_mode);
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
        assert!(matches!(
            Config::parse(path, "[ui.keys]\nsearch = 'q'"),
            Err(ConfigError::KeyConflict(Action::Search, Action::Quit))
        ));
        for source in [
            "[ui.keys]\nsearch = 'F1'",
            "[ui]\nbody_percent = 75",
            "[ui]\nlanguage = 'fr'",
        ] {
            assert!(matches!(
                Config::parse(path, source),
                Err(ConfigError::Parse { .. })
            ));
        }
    }

    #[test]
    fn ui_save_preserves_manual_settings_and_detects_conflicting_changes()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = TestDirectory::new()?;
        let path = directory.0.join("config.toml");
        let original = "# hand-written\n[wikipedia]\nlanguage = 'en' # article language\n\
                        [ui]\n'language' = 'ja' # display language\n\
                        [extension]\nvalue = 23\n";
        fs::write(&path, original)?;
        let previous = Config::read(&path)?.ui;
        let mut next = UiConfig {
            language: Language::En,
            theme: Theme::Amber,
            ..previous.clone()
        };
        next.keys.insert(Action::Search, Binding::Char('f'));
        Config::save_ui(Some(&path), &previous, &next)?;

        let source = fs::read_to_string(&path)?;
        for retained in [
            "# hand-written",
            "language = 'en' # article language",
            "'language' = \"en\" # display language",
            "[extension]\nvalue = 23",
        ] {
            assert!(source.contains(retained), "missing {retained:?}\n{source}");
        }
        let config = Config::read(&path)?;
        assert_eq!(config.wikipedia.language, "en");
        assert!(config.ui == next);
        assert!(matches!(
            Config::save_ui(Some(&path), &previous, &next),
            Err(ConfigError::Changed(_))
        ));
        assert_eq!(source, fs::read_to_string(&path)?);
        fs::write(&path, "[ui\n")?;
        assert!(Config::save_ui(Some(&path), &previous, &next).is_err());
        assert_eq!(fs::read_to_string(&path)?, "[ui\n");
        Ok(())
    }

    #[test]
    fn ui_save_supports_inline_and_dotted_tables() -> Result<(), Box<dyn std::error::Error>> {
        let directory = TestDirectory::new()?;
        let path = directory.0.join("config.toml");
        for source in ["ui = { theme = 'amber' }\r\n", "ui.theme = 'amber'\n"] {
            fs::write(&path, source)?;
            let previous = Config::read(&path)?.ui;
            let mut next = UiConfig {
                work_mode: true,
                ..previous.clone()
            };
            next.keys.insert(Action::Search, Binding::Char('f'));
            Config::save_ui(Some(&path), &previous, &next)?;
            assert!(Config::read(&path)?.ui == next);
            if source.ends_with("\r\n") {
                let saved = fs::read_to_string(&path)?;
                assert!(saved.lines().count() > 0);
                assert!(
                    saved
                        .split_inclusive('\n')
                        .all(|line| line.ends_with("\r\n"))
                );
            }
        }
        Ok(())
    }
}
