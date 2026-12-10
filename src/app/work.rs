use std::{
    fs::{self, File},
    future::pending,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent};
use tokio::task::{self, JoinHandle};

use super::{Motion, Scroll, motion, scroll};
use crate::ui_config::UiConfig;

/// 大きすぎるファイルで端末の折り返し処理が止まらないようにする。
const MAX_BYTES: u64 = 1024 * 1024;

/// ゲーム画面とは独立した作業メモと、その表示位置。
pub struct WorkView {
    pub scroll: Scroll,
    pub document: Option<io::Result<String>>,
    load: Option<JoinHandle<io::Result<String>>>,
    waiting_for_top: bool,
}

impl WorkView {
    /// 切り替えるたびに設定されたパスを開く。未指定なら内蔵メモを使う。
    pub(super) fn open(path: Option<String>, config_path: Option<PathBuf>) -> Self {
        let load = path.map(|path| {
            task::spawn_blocking(move || read_document(Path::new(&path), config_path.as_deref()))
        });
        Self {
            scroll: Scroll::default(),
            document: None,
            load,
            waiting_for_top: false,
        }
    }

    /// ファイルの読込中も作業画面を閉じられるようにする。
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }

    /// 初回読込の結果で内蔵メモを置き換えるため、表示位置をリセットする。
    pub(super) fn finish(&mut self, result: io::Result<String>) {
        self.load = None;
        self.document = Some(result);
        self.scroll = Scroll::default();
        self.waiting_for_top = false;
    }

    /// ゲーム画面と同じVim風の割り当てに加え、従来の固定キーも受け付ける。
    pub(super) fn handle_key(&mut self, key: KeyEvent, ui: &UiConfig) {
        let movement = motion(key, ui, &mut self.waiting_for_top).or(match key.code {
            KeyCode::PageUp => Some(Motion::HalfUp),
            KeyCode::PageDown => Some(Motion::HalfDown),
            KeyCode::Home => Some(Motion::Top),
            KeyCode::End => Some(Motion::Bottom),
            _ => None,
        });
        if let Some(movement) = movement {
            scroll(&mut self.scroll, movement);
        }
    }
}

impl Drop for WorkView {
    fn drop(&mut self) {
        if let Some(load) = &self.load {
            load.abort();
        }
    }
}

/// 作業画面を開いている間だけ、対象ファイルの読込完了を待つ。
pub(super) async fn wait_for_work(work: &mut Option<WorkView>) -> io::Result<String> {
    match work.as_mut().and_then(|work| work.load.as_mut()) {
        Some(load) => load.await.map_err(io::Error::other)?,
        None => pending().await,
    }
}

/// 設定ファイルを基準にパスを解決し、リンク先を読み取り専用で開く。
fn read_document(path: &Path, config_path: Option<&Path>) -> io::Result<String> {
    let path = if let Ok(relative) = path.strip_prefix("~") {
        dirs::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME"))?
            .join(relative)
    } else if path.is_absolute() {
        path.to_owned()
    } else {
        config_path
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."))
            .join(path)
    };
    if !fs::metadata(&path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "larger than 1 MiB",
        ));
    }
    let mut text = String::from_utf8(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    // 外部ファイルの制御文字を端末に送らない。タブはインデントとして表示する。
    text.retain(|ch| matches!(ch, '\n' | '\t') || !ch.is_control());
    Ok(text.replace('\t', "    "))
}
