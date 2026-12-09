mod app;
mod config;
mod game;
mod storage;
mod ui;
mod wikipedia;

use std::{
    error::Error,
    io::{self, IsTerminal, stdin, stdout},
    panic,
    process::ExitCode,
    time::Duration,
};

use crossterm::{
    event::{DisableBracketedPaste, EnableBracketedPaste},
    execute,
};

use crate::{app::App, config::Config, storage::History, wikipedia::Wikipedia};

/// 設定を読み込み、端末が復元されてからエラーを報告する。
#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ウィキレース: {error}");
            ExitCode::FAILURE
        }
    }
}

/// アプリを起動する。イベントループがエラーで終わっても端末を復元する。
async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::load()?;
    if !stdin().is_terminal() || !stdout().is_terminal() {
        return Err("端末から起動してください".into());
    }
    let language = config.wikipedia.language;
    let timeout = config.http.timeout_seconds;
    let wiki = Wikipedia::new(&language, Duration::from_secs(u64::from(timeout)))?
        .with_cache(config.cache.open(&language));
    let mut app = App::new(wiki, language, timeout, History::open());

    let original_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Err(error) = execute!(stdout(), DisableBracketedPaste) {
            eprintln!("貼り付けモードの復元に失敗しました: {error}");
        }
        original_hook(info);
    }));
    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(error) => {
            ratatui::restore();
            return Err(error.into());
        }
    };

    let result = match execute!(stdout(), EnableBracketedPaste) {
        Ok(()) => app.run(&mut terminal).await,
        // 古いWindows端末では通常のキー入力でプレイできる。
        Err(error) if error.kind() == io::ErrorKind::Unsupported => app.run(&mut terminal).await,
        Err(error) => Err(error),
    };
    let restored = restore_terminal();
    result?;
    restored?;
    Ok(())
}

/// 貼り付けモードの復元に失敗しても、rawモードと代替画面の復元を試みる。
fn restore_terminal() -> io::Result<()> {
    let paste = execute!(stdout(), DisableBracketedPaste);
    paste.and(ratatui::try_restore())
}
