use std::{
    env,
    fs::{self, File},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::game::Score;

/// 保存時の一時ファイル名を同一プロセス内でも一意にする。
static NEXT_TEMPORARY: AtomicUsize = AtomicUsize::new(0);

/// 環境変数でファイルまたはディレクトリを上書きできる。
pub fn override_path(variable: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 破損したデータとファイルが存在しない場合を区別する。
pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match File::open(path) {
        Ok(file) => serde_json::from_reader(BufReader::new(file))
            .map(Some)
            .map_err(io::Error::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 保存先と同じディレクトリに書いてから置き換え、途中までのJSONを公開しない。
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_atomic(path, |file| {
        serde_json::to_writer(&mut *file, value)?;
        file.write_all(b"\n")
    })
}

/// ファイルの書き込みが完了するまで、以前の内容を保持する。
pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let parent = parent_directory(path);
    fs::create_dir_all(parent)?;
    let (temporary, mut file) = loop {
        let serial = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".wiki-race-{}-{serial}.tmp", std::process::id()));
        match File::create_new(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = (|| {
        if let Ok(metadata) = fs::metadata(path) {
            file.set_permissions(metadata.permissions())?;
        }
        write(&mut file)?;
        file.sync_all()
    })();
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, path));
    if result.is_err()
        && let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        return result.map_err(|original| {
            io::Error::new(
                original.kind(),
                format!("{original}（一時ファイルの削除: {error}）"),
            )
        });
    }
    result
}

/// 読み取りから書き込みまで、アプリ間で同じファイルの更新を直列化する。
pub fn lock_file(path: &Path) -> io::Result<File> {
    fs::create_dir_all(parent_directory(path))?;
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.lock()?;
    Ok(lock)
}

/// 相対ファイル名だけが指定された場合はカレントディレクトリを使う。
fn parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// クリア・中断のスコアを保存する履歴ファイル。
#[derive(Default)]
pub struct History {
    path: Option<PathBuf>,
}

impl History {
    /// XDGまたはOS標準の保存先を選ぶ。環境変数でファイルを直接指定できる。
    pub fn open() -> Self {
        Self {
            path: override_path("WIKI_RACE_HISTORY")
                .or_else(|| dirs::data_dir().map(|dir| dir.join("wiki-race-tui/history.json"))),
        }
    }

    /// 既存の履歴を古い順に読み込む。
    pub fn read(&self) -> io::Result<Vec<Score>> {
        Ok(read_json(self.path()?)?.unwrap_or_default())
    }

    /// 別プロセスと読み取り・追記・置き換えが競合しても既存の結果を失わない。
    pub fn append(&self, score: &Score) -> io::Result<()> {
        let path = self.path()?;
        let _lock = lock_file(path)?;
        let mut scores: Vec<Score> = self.read()?;
        scores.push(score.clone());
        write_json(path, &scores)
    }

    /// 保存先を取得できない環境では、空の履歴と区別して通知する。
    fn path(&self) -> io::Result<&Path> {
        self.path
            .as_deref()
            .ok_or_else(|| io::Error::other("履歴の保存先を特定できません"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::game::GameMode;
    use std::time::Duration;

    /// 並列テストが同じ履歴やキャッシュを更新しないよう、一時ディレクトリを分ける。
    pub struct TestDirectory(pub PathBuf);

    impl TestDirectory {
        /// 他のプロセスのディレクトリを再利用せず、作成できたパスだけを所有する。
        pub fn new() -> io::Result<Self> {
            loop {
                let serial = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
                let path =
                    env::temp_dir().join(format!("wiki-race-test-{}-{serial}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Ok(Self(path)),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0) {
                eprintln!("テスト用ディレクトリを削除できません: {error}");
            }
        }
    }

    #[test]
    fn concurrent_history_saves_keep_both_scores_and_preserve_corrupt_file() -> io::Result<()> {
        let temporary = TestDirectory::new()?;
        let path = temporary.0.join("history.json");
        let history = History {
            path: Some(path.clone()),
        };
        let score = Score {
            start: "開始".into(),
            goal: "目標".into(),
            turns: 1,
            elapsed: Duration::from_secs(3),
            route: vec!["開始".into(), "目標".into()],
            played_at: "Wed, 09 Dec 2026 12:00:00 GMT".into(),
            mode: GameMode::Custom,
            language: "ja".into(),
            cleared: true,
        };
        std::thread::scope(|scope| -> io::Result<()> {
            let other = scope.spawn(|| {
                history.append(&Score {
                    cleared: false,
                    ..score.clone()
                })
            });
            history.append(&score)?;
            other.join().expect("並列の履歴保存")?;
            Ok(())
        })?;
        let scores = history.read()?;
        assert_eq!(scores.len(), 2);
        assert_eq!(scores.iter().filter(|score| score.cleared).count(), 1);
        assert_eq!(scores[0].route, ["開始", "目標"]);

        fs::write(&path, b"{broken")?;
        assert!(history.append(&score).is_err());
        assert_eq!(fs::read(&path)?, b"{broken");
        Ok(())
    }
}
