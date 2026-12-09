use ratatui::widgets::ListState;

/// 記事内リンクの絞り込み。結果には元のリンク一覧での位置を保持する。
#[derive(Default)]
pub struct LinkSearch {
    query: String,
    matches: Option<Vec<usize>>,
    before_edit: Option<(String, ListState)>,
}

impl LinkSearch {
    /// Escで検索語と一覧の選択位置を復元できるようにする。
    pub(super) fn begin(&mut self, selection: ListState) {
        self.before_edit = Some((self.query.clone(), selection));
    }

    /// 入力中に限り、右ペインに表示する検索語を返す。
    pub fn input(&self) -> Option<&str> {
        self.before_edit.as_ref().map(|_| self.query.as_str())
    }

    /// 入力中の検索語を編集する。
    pub(super) fn input_mut(&mut self) -> Option<&mut String> {
        self.before_edit.as_ref().map(|_| &mut self.query)
    }

    /// 現在の絞り込みを確定する。
    pub(super) fn confirm(&mut self) {
        self.before_edit = None;
    }

    /// 編集前の絞り込みと選択位置に戻す。
    pub(super) fn cancel(&mut self, links: &[String], selection: &mut ListState) {
        if let Some((query, previous_selection)) = self.before_edit.take() {
            self.query = query;
            self.refresh(links);
            *selection = previous_selection;
        }
    }

    /// 大文字・小文字を区別せず、元の記事内リンクの順で部分一致を集める。
    pub(super) fn refresh(&mut self, links: &[String]) {
        let query = self.query.trim().to_lowercase();
        self.matches = (!query.is_empty()).then(|| {
            links
                .iter()
                .enumerate()
                .filter_map(|(index, title)| title.to_lowercase().contains(&query).then_some(index))
                .collect()
        });
    }

    /// 絞り込みが適用されているかを返す。
    pub fn is_filtered(&self) -> bool {
        self.matches.is_some()
    }

    /// 絞り込み後の表示件数を返す。
    pub fn count(&self, total: usize) -> usize {
        self.matches.as_ref().map_or(total, Vec::len)
    }

    /// 表示上の行番号から元のリンク名を参照する。
    pub fn link_at<'a>(&self, links: &'a [String], row: usize) -> Option<&'a str> {
        let index = match &self.matches {
            Some(matches) => *matches.get(row)?,
            None => row,
        };
        links.get(index).map(String::as_str)
    }
}
