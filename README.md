# wiki-race-tui

Wikipediaの記事内リンクだけをたどり、目標記事への到達を目指すターミナルゲームです。

## 起動

Rustと、UTF-8を表示できる端末が必要です。既定では日本語版Wikipediaに接続します。

```sh
cargo run
```

- **ランダムゲーム**: 開始記事と目標記事を自動で選びます。
- **カスタムゲーム**: 開始記事を入力して `Enter`、目標記事を入力して `Enter` を押します。
- **プレイ履歴**: 保存されたクリア・中断の成績と移動経路を、新しいものから確認できます。
- **設定**: 表示言語、テーマ、ペイン比率、キー割り当て、作業モードを変更して保存できます。

リンクペインには本文ペインに見えているリンクだけが並びます。`h` で本文に移り、`j` / `k` でスクロールして、リンクペインから移動先を選んでください。端末の幅が54列未満で高さが16行以上なら、本文とリンク一覧を上下に並べます。

既定の操作:

| キー                 | 操作                                                             |
| -------------------- | ---------------------------------------------------------------- |
| `j` / `k`、`↑` / `↓` | 本文のスクロール・リンクの選択                                   |
| `h` / `l`、`Tab`     | 本文とリンク一覧の切り替え                                       |
| `gg` / `G`           | 先頭 / 末尾                                                      |
| `Ctrl+d` / `Ctrl+u`  | 半ページ下 / 上                                                  |
| `/`                  | どちらのペインからでもリンク検索を開く                           |
| `Enter`              | 選択・記事移動                                                   |
| `Esc`                | 戻る・ダイアログを閉じる・通信をキャンセル                       |
| `?` / `F1`           | ヘルプ（記事名の入力中は `F1`）                                  |
| `s`                  | 記事の出典とライセンス                                           |
| `r`                  | リザルトから同じお題でリトライ                                   |
| `q`                  | 中断・終了の確認（記事名の入力中は `Ctrl+c`）                    |
| `F12`                | 作業モードの切り替え（有効時のみ。`Esc` でも元の画面に戻れます） |

移動に成功したときだけターン数が増えます。開始記事の表示後に計測が始まり、記事の取得中はタイマーが止まります。取得待ち時間はリザルトの経過時間に含まれません。
プレイ中は下部に最近の経路が表示され、リザルトとプレイ履歴では全経路を確認できます。結果はLinuxでは `${XDG_DATA_HOME:-$HOME/.local/share}/wiki-race-tui/history.json` に保存されます。`WIKI_RACE_HISTORY` でファイルを直接指定できます。

リンク検索は本文ペインに見えているリンク名を入力と同時に絞り込みます。`Enter` で絞り込みを確定し、もう一度 `Enter` を押すと選択中のリンクに移動します。入力中の `Esc` は検索前の絞り込みに戻ります。確定した絞り込みは本文のスクロール後も有効です。`/` で検索語を空にして確定するか、別の記事へ移動すると解除されます。

## 設定

Linuxでは `${XDG_CONFIG_HOME:-$HOME/.config}/wiki-race-tui/config.toml`、
macOSとWindowsではOS標準の設定ディレクトリ内に置きます。
`WIKI_RACE_CONFIG` で設定ファイルを直接指定することもできます。ファイルがない場合は既定値を使用します。

```toml
[wikipedia]
language = "ja"

[http]
timeout_seconds = 15

[cache]
enabled = true
ttl_seconds = 86400

[ui]
language = "ja"
theme = "default"
body_percent = 60
work_mode = false
# work_file = "work.md"

[ui.keys]
search = "/"
work_mode = "F12"
```

- `wikipedia.language` は取得するWikipediaの言語版です。変更は次の起動時に反映されます。`ui.language` はTUIの表示言語（`ja` / `en`）で、記事本文は取得した言語のまま表示されます。
- `ui.theme` は `default` / `amber` / `monochrome`、`ui.body_percent` は本文が占める割合（30〜70）です。比率は左右・上下どちらの配置にも適用されます。
- `ui.keys` は変更したい操作だけを指定できます。操作名は `down`、`up`、`body`、`links`、`top`、`bottom`、`half_down`、`half_up`、`search`、`help`、`quit`、`source`、`retry`、`work_mode` です。値にはASCIIの表示文字1文字（英字の大文字・小文字を区別）、`Ctrl+d` などの組み合わせ、`F2`〜`F12` を使えます。重複や固定キーとの競合はエラーになります。`top` は割り当てたキーを2回押します。変更後のキーは `F1` のヘルプで確認できます。
- `ui.work_mode = true` で、既定の `F12` を押すと作業メモ画面に切り替わります。再度同じキーか `Esc` を押すと元の画面に戻ります。作業メモを表示している間はプレイ時間に含まれません。
- 設定画面の「作業用Markdown」または `ui.work_file` で、自作の Markdown ファイル（UTF-8、1 MiBまで）を指定できます。相対パスは `config.toml` のあるディレクトリを基準にし、`~/` や絶対パス、シンボリックリンクも使えます。作業モードを開くたびに読み直し、Markdownをテキストとして表示します。空欄の場合や読み込めない場合は内蔵メモが表示されます。
- 作業モードでも `j` / `k` で上下へ、`gg` / `G` で先頭・末尾へ、`Ctrl+d` / `Ctrl+u` で半ページ移動できます。ゲームのスクロールキーを変更すると作業モードにも反映されます。矢印キー、`Home` / `End`、`PageUp` / `PageDown` も使えます。

設定画面では矢印で選択・変更します。キー割り当てと「作業用Markdown」は `Enter` で入力を開始します。パス入力中の `Ctrl+u` は入力内容を消去します。`End` で「保存して戻る」へ移動できます。保存するとすぐに反映され、`Esc` で保存せずに戻ります。

記事キャッシュはLinuxでは `${XDG_CACHE_HOME:-$HOME/.cache}/wiki-race-tui/` の下に言語別に保存されます。`WIKI_RACE_CACHE_DIR` で保存先を変更できます。`enabled = false` または `ttl_seconds = 0` で無効になります。

## 利用するAPI

記事本文・内部リンク・ランダムゲームの候補は、設定した言語版Wikipediaの [MediaWiki Action API](https://www.mediawiki.org/wiki/API:Main_page)（`/w/api.php`）から取得します。APIキーやWikipediaアカウントは不要です。

このアプリはWikipediaおよびWikimedia Foundationの非公式プロジェクトです。アプリに関する連絡は [GitHub Issues](https://github.com/Miseryy/wiki-race-tui/issues) へお願いします。

## ライセンス

このアプリのソースコードは [MIT License](LICENSE) で公開しています。Wikipediaの記事本文には、以下に記載する別のライセンスが適用されます。

## 記事の出典

記事のテキストは各言語版Wikipediaの執筆者によるもので、[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) で利用できます（追加条件が適用される場合があります）。表示中の記事の版を確認するには `s` を押してください。

## 開発について

本プロジェクトの実装には、AIコーディング支援を使用しています。アプリの実行時に生成AIは使用しません。
