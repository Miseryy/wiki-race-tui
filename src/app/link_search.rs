use ratatui::widgets::ListState;

/// 本文の表示範囲を候補にし、表示行から記事のリンク一覧への対応を保持する。
#[derive(Default)]
pub struct LinkSearch {
    query: String,
    visible: Vec<usize>,
    matches: Vec<usize>,
    before_edit: Option<(String, Option<usize>)>,
}

impl LinkSearch {
    /// Escで検索語と一覧の選択位置を復元できるようにする。
    pub(super) fn begin(&mut self, selection: &ListState) {
        self.before_edit = Some((self.query.clone(), self.selected_link(selection)));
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
            self.restore_selection(selection, previous_selection);
        }
    }

    /// 表示範囲が変わったときも、引き続き見える選択リンクは維持する。
    pub fn set_visible(
        &mut self,
        links: &[String],
        visible: Vec<usize>,
        selection: &mut ListState,
    ) {
        if self.visible != visible {
            let previous = self.selected_link(selection);
            self.visible = visible;
            self.refresh(links);
            self.restore_selection(selection, previous);
        }
    }

    /// 大文字・小文字を区別せず、現在見えているリンクから部分一致を集める。
    pub(super) fn refresh(&mut self, links: &[String]) {
        let query = self.query.trim().to_lowercase();
        self.matches = self
            .visible
            .iter()
            .copied()
            .filter(|&index| query.is_empty() || links[index].to_lowercase().contains(&query))
            .collect();
    }

    /// 絞り込みが適用されているかを返す。
    pub fn is_filtered(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// 左ペインに表示中のリンク数。
    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    /// 絞り込み後の表示件数を返す。
    pub fn count(&self) -> usize {
        self.matches.len()
    }

    /// 表示上の行番号から元のリンク名を参照する。
    pub fn link_at<'a>(&self, links: &'a [String], row: usize) -> Option<&'a str> {
        links.get(*self.matches.get(row)?).map(String::as_str)
    }

    /// リスト上の位置に対応する記事内リンクを返す。
    fn selected_link(&self, selection: &ListState) -> Option<usize> {
        self.matches.get(selection.selected()?).copied()
    }

    /// 同じリンクを選び直すか、候補の先頭に戻す。
    fn restore_selection(&self, selection: &mut ListState, previous: Option<usize>) {
        let row = previous.and_then(|index| self.matches.iter().position(|&item| item == index));
        *selection = ListState::default()
            .with_selected(row.or_else(|| (!self.matches.is_empty()).then_some(0)));
    }
}
