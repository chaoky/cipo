//! Keys that help with markdown while a note is typed, as Obsidian's editor does: Enter goes on with a list,
//! Tab and Shift+Tab move list items in and out, and brackets, backticks and bold come in pairs. Each key
//! gives the whole text and selection after it, or `None` when the key should do what it always does.

/// A text with its selection, in bytes. Without a selection, `anchor` and `cursor` are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextWithSelection {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

/// The keys that can do more than type themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkdownTypingKey {
    Enter,
    Tab,
    ShiftTab,
    Backspace,
    Letter(char),
}

/// Where the key was pressed, which decides what Enter does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaceOfTyping {
    /// The whole source of a note, marks and all.
    NoteSource,
    /// One list item shown as it looks, without its mark. Each of its lines becomes an item.
    RenderedListItem,
    /// Any other block shown as it looks, such as a paragraph or a heading.
    RenderedBlock,
}

/// The part of a text that changes, and what goes in its place: how the field carries out a change, so
/// that it's typed as any other text and the field's undo keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReplacementInText {
    /// Bytes from `start` up to `end` go.
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// The one stretch of `before` that differs from `after`, found from the letters that both start and end
/// with.
pub(crate) fn replacement_between(before: &str, after: &str) -> ReplacementInText {
    let same_start: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(letter, _)| letter.len_utf8())
        .sum();
    let (before_rest, after_rest) = (&before[same_start..], &after[same_start..]);
    let same_end: usize = before_rest
        .chars()
        .rev()
        .zip(after_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(letter, _)| letter.len_utf8())
        .sum();
    ReplacementInText {
        start: same_start,
        end: before.len() - same_end,
        replacement: after_rest[..after_rest.len() - same_end].into(),
    }
}

/// What the key does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EffectOfMarkdownKey {
    /// The text becomes this.
    ChangeText(TextWithSelection),
    /// Editing the block ends, with what was typed so far.
    FinishBlock,
}

pub(crate) fn effect_of_markdown_key(
    before: &TextWithSelection,
    key: MarkdownTypingKey,
    place: PlaceOfTyping,
) -> Option<EffectOfMarkdownKey> {
    let before = &before.on_letter_boundaries();
    let change = match (key, place) {
        (MarkdownTypingKey::Enter, PlaceOfTyping::NoteSource) => continue_list_on_enter(before),
        (MarkdownTypingKey::Enter, PlaceOfTyping::RenderedListItem) => {
            return add_list_item_or_finish_on_enter(before);
        }
        (MarkdownTypingKey::Enter, PlaceOfTyping::RenderedBlock) => None,
        (MarkdownTypingKey::Tab, PlaceOfTyping::NoteSource) => indent_selected_list_items(before),
        (MarkdownTypingKey::ShiftTab, PlaceOfTyping::NoteSource) => {
            outdent_selected_list_items(before)
        }
        (MarkdownTypingKey::Tab | MarkdownTypingKey::ShiftTab, _) => None,
        (MarkdownTypingKey::Backspace, PlaceOfTyping::NoteSource) => {
            remove_list_mark_on_backspace(before).or_else(|| remove_empty_pair_on_backspace(before))
        }
        (MarkdownTypingKey::Backspace, _) => remove_empty_pair_on_backspace(before),
        (MarkdownTypingKey::Letter(letter), _) => type_pairing_letter(before, letter),
    };
    change.map(EffectOfMarkdownKey::ChangeText)
}

impl TextWithSelection {
    pub(crate) fn new(text: &str, anchor: usize, cursor: usize) -> Self {
        Self {
            text: text.into(),
            anchor,
            cursor,
        }
    }

    fn collapsed(text: String, cursor: usize) -> Self {
        Self {
            text,
            anchor: cursor,
            cursor,
        }
    }

    /// Offsets from the UI can be past the end, or inside a letter of several bytes.
    fn on_letter_boundaries(&self) -> Self {
        let boundary = |offset: usize| {
            let mut offset = offset.min(self.text.len());
            while !self.text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        Self {
            text: self.text.clone(),
            anchor: boundary(self.anchor),
            cursor: boundary(self.cursor),
        }
    }

    fn selection_start(&self) -> usize {
        self.anchor.min(self.cursor)
    }

    fn selection_end(&self) -> usize {
        self.anchor.max(self.cursor)
    }

    fn has_selection(&self) -> bool {
        self.anchor != self.cursor
    }

    /// The text with the selection taken out, and the cursor where it was.
    fn without_selection(&self) -> Self {
        let (start, end) = (self.selection_start(), self.selection_end());
        let text = format!("{}{}", &self.text[..start], &self.text[end..]);
        Self::collapsed(text, start)
    }

    fn letter_before_cursor(&self) -> Option<char> {
        self.text[..self.cursor].chars().next_back()
    }

    fn letter_after_cursor(&self) -> Option<char> {
        self.text[self.cursor..].chars().next()
    }
}

// Enter

/// A list item goes on in a new item with the same mark, and a task in a new open task. Enter in an empty
/// item ends the list there, or moves the item out a level if it's inside another.
fn continue_list_on_enter(before: &TextWithSelection) -> Option<TextWithSelection> {
    let typed = before.without_selection();
    let line = LineAround::cursor(&typed.text, typed.cursor);
    if line.is_inside_code_fence(&typed.text) {
        return None;
    }
    let item = ListItemMark::of_line(line.content(&typed.text))?;
    let content_start = line.start + item.length_with_indent();
    if typed.cursor < content_start {
        return None;
    }
    let content = &typed.text[content_start..line.end];
    if content.trim().is_empty() {
        return Some(end_empty_list_item(&typed, &line, &item));
    }
    let next_mark = item.mark_of_next_item();
    let text = format!(
        "{}\n{next_mark}{}",
        &typed.text[..typed.cursor],
        &typed.text[typed.cursor..]
    );
    let cursor = typed.cursor + 1 + next_mark.len();
    Some(TextWithSelection::collapsed(text, cursor))
}

/// An empty item inside another moves out a level. At the top level, its mark goes, and the list ends.
fn end_empty_list_item(
    typed: &TextWithSelection,
    line: &LineAround,
    item: &ListItemMark,
) -> TextWithSelection {
    let new_line = match item.indent_without_one_level() {
        Some(indent) => format!("{indent}{}", item.mark_without_indent()),
        None => String::new(),
    };
    let text = format!(
        "{}{new_line}{}",
        &typed.text[..line.start],
        &typed.text[line.end..]
    );
    TextWithSelection::collapsed(text, line.start + new_line.len())
}

/// In a list item shown as it looks, a new line is a new item. Enter on an empty line has nothing to add, so
/// it ends the editing, and the empty line is dropped with the other empty ones.
fn add_list_item_or_finish_on_enter(before: &TextWithSelection) -> Option<EffectOfMarkdownKey> {
    let typed = before.without_selection();
    let line = LineAround::cursor(&typed.text, typed.cursor);
    if line.content(&typed.text).trim().is_empty() {
        return Some(EffectOfMarkdownKey::FinishBlock);
    }
    let text = format!(
        "{}\n{}",
        &typed.text[..typed.cursor],
        &typed.text[typed.cursor..]
    );
    let new_item = TextWithSelection::collapsed(text, typed.cursor + 1);
    Some(EffectOfMarkdownKey::ChangeText(new_item))
}

// Tab and Shift+Tab

/// Each list item that the selection touches moves in a level. Without a list item there, Tab does what it
/// always does, which is to move to the next part of the window.
fn indent_selected_list_items(before: &TextWithSelection) -> Option<TextWithSelection> {
    change_indent_of_selected_list_items(before, |text, line| {
        Some(IndentChange::Add(indent_unit_for_line(text, line)))
    })
}

fn outdent_selected_list_items(before: &TextWithSelection) -> Option<TextWithSelection> {
    change_indent_of_selected_list_items(before, |text, line| {
        let item = ListItemMark::of_line(line.content(text))?;
        let removed = item.indent.len() - item.indent_without_one_level()?.len();
        Some(IndentChange::Remove(removed))
    })
}

/// What happens to the start of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum IndentChange {
    Add(String),
    /// This many bytes of indent go.
    Remove(usize),
}

/// `change` says what happens to each line's indent. Lines change from the last one up, so the offsets of
/// the lines above stay as they are.
fn change_indent_of_selected_list_items(
    before: &TextWithSelection,
    change: impl Fn(&str, &LineAround) -> Option<IndentChange>,
) -> Option<TextWithSelection> {
    let text = &before.text;
    let lines = LineAround::lines_touched_by_selection(text, before);
    let all_are_list_items = lines
        .iter()
        .all(|line| ListItemMark::of_line(line.content(text)).is_some());
    if !all_are_list_items || lines.iter().any(|line| line.is_inside_code_fence(text)) {
        return None;
    }
    let changes = lines
        .iter()
        .rev()
        .filter_map(|line| Some((line.start, change(text, line)?)));
    let after = changes.fold(before.clone(), |after, (line_start, indent_change)| {
        after.with_indent_changed_at(line_start, &indent_change)
    });
    Some(after).filter(|after| after != before)
}

/// Two spaces, or as many as it takes to line up with the text of a numbered item above, which markdown
/// needs to see the item as inside it.
fn indent_unit_for_line(text: &str, line: &LineAround) -> String {
    let above = line
        .start
        .checked_sub(1)
        .map(|end| LineAround::cursor(text, end));
    let above_mark = above.and_then(|above| ListItemMark::of_line(above.content(text)));
    let width = match above_mark.map(|mark| mark.bullet) {
        Some(numbered @ Bullet::Numbered { .. }) => numbered.text().len(),
        _ => 2,
    };
    " ".repeat(width)
}

impl TextWithSelection {
    /// The selection moves with the text.
    fn with_indent_changed_at(&self, line_start: usize, change: &IndentChange) -> Self {
        let (before_line, line) = self.text.split_at(line_start);
        let (text, moved_by): (String, isize) = match change {
            IndentChange::Add(indent) => (
                format!("{before_line}{indent}{line}"),
                indent.len() as isize,
            ),
            IndentChange::Remove(bytes) => (
                format!("{before_line}{}", &line[*bytes..]),
                -(*bytes as isize),
            ),
        };
        let moved = |offset: usize| match offset < line_start {
            true => offset,
            false => line_start.max(offset.saturating_add_signed(moved_by)),
        };
        Self {
            text,
            anchor: moved(self.anchor),
            cursor: moved(self.cursor),
        }
    }
}

// Backspace

/// Backspace right after a list item's mark takes the whole mark away, box and all, and leaves the text.
fn remove_list_mark_on_backspace(before: &TextWithSelection) -> Option<TextWithSelection> {
    if before.has_selection() {
        return None;
    }
    let line = LineAround::cursor(&before.text, before.cursor);
    let item = ListItemMark::of_line(line.content(&before.text))?;
    let mark_start = line.start + item.indent.len();
    let content_start = line.start + item.length_with_indent();
    if before.cursor != content_start || line.is_inside_code_fence(&before.text) {
        return None;
    }
    let text = format!(
        "{}{}",
        &before.text[..mark_start],
        &before.text[content_start..]
    );
    Some(TextWithSelection::collapsed(text, mark_start))
}

/// Backspace between two marks that were paired, with nothing inside, takes both away.
fn remove_empty_pair_on_backspace(before: &TextWithSelection) -> Option<TextWithSelection> {
    if before.has_selection() {
        return None;
    }
    let opening = before.letter_before_cursor()?;
    let closing = before.letter_after_cursor()?;
    let pairs_with = PairedMark::opened_by(opening)?;
    let line = LineAround::cursor(&before.text, before.cursor);
    if pairs_with.closing != closing || line.is_inside_code_fence(&before.text) {
        return None;
    }
    let start = before.cursor - opening.len_utf8();
    let end = before.cursor + closing.len_utf8();
    let text = format!("{}{}", &before.text[..start], &before.text[end..]);
    Some(TextWithSelection::collapsed(text, start))
}

// Letters that pair

/// A mark that has a closing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PairedMark {
    opening: char,
    closing: char,
    /// Whether it's typed in pairs as well as put around a selection.
    pairs_without_selection: bool,
}

impl PairedMark {
    const ALL: [PairedMark; 7] = [
        PairedMark::new('[', ']', true),
        PairedMark::new('(', ')', true),
        PairedMark::new('`', '`', true),
        // A second star, for bold. One star alone often starts a list item.
        PairedMark::new('*', '*', true),
        PairedMark::new('_', '_', false),
        PairedMark::new('~', '~', false),
        PairedMark::new('=', '=', false),
    ];

    const fn new(opening: char, closing: char, pairs_without_selection: bool) -> Self {
        Self {
            opening,
            closing,
            pairs_without_selection,
        }
    }

    fn opened_by(letter: char) -> Option<Self> {
        Self::ALL.into_iter().find(|mark| mark.opening == letter)
    }

    fn closed_by(letter: char) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mark| mark.closing == letter && mark.pairs_without_selection)
    }
}

fn type_pairing_letter(before: &TextWithSelection, letter: char) -> Option<TextWithSelection> {
    let line = LineAround::cursor(&before.text, before.selection_start());
    if line.is_inside_code_fence(&before.text) {
        return None;
    }
    if before.has_selection() {
        return wrap_selection_in_mark(before, PairedMark::opened_by(letter)?);
    }
    type_over_closing_mark(before, letter).or_else(|| type_mark_in_pair(before, letter))
}

/// The selected text goes inside the mark and stays selected, so a second star makes it bold.
fn wrap_selection_in_mark(
    before: &TextWithSelection,
    mark: PairedMark,
) -> Option<TextWithSelection> {
    let (start, end) = (before.selection_start(), before.selection_end());
    let text = format!(
        "{}{}{}{}{}",
        &before.text[..start],
        mark.opening,
        &before.text[start..end],
        mark.closing,
        &before.text[end..]
    );
    let width = mark.opening.len_utf8();
    let (anchor, cursor) = (before.anchor + width, before.cursor + width);
    Some(TextWithSelection {
        text,
        anchor,
        cursor,
    })
}

/// A closing mark that's already there is typed over, when it closes an opening one on the same line, as
/// one that came with its opening mark does. A stray one gets a letter of its own.
fn type_over_closing_mark(before: &TextWithSelection, letter: char) -> Option<TextWithSelection> {
    let mark = PairedMark::closed_by(letter)?;
    if before.letter_after_cursor() != Some(letter) || !closes_an_opening_mark(before, mark) {
        return None;
    }
    let cursor = before.cursor + letter.len_utf8();
    Some(TextWithSelection::collapsed(before.text.clone(), cursor))
}

/// Whether the mark after the cursor closes one that's open before it, on the same line. A mark that's the
/// same on both sides, such as a backtick, closes one when there are at least as many before the cursor
/// as from the cursor on.
fn closes_an_opening_mark(before: &TextWithSelection, mark: PairedMark) -> bool {
    let line = LineAround::cursor(&before.text, before.cursor);
    let (on_line_before, on_line_after) = (
        &before.text[line.start..before.cursor],
        &before.text[before.cursor..line.end],
    );
    let count = |text: &str, letter: char| text.chars().filter(|&c| c == letter).count();
    if mark.opening == mark.closing {
        return count(on_line_before, mark.opening) >= count(on_line_after, mark.closing);
    }
    count(on_line_before, mark.opening) > count(on_line_before, mark.closing)
}

/// An opening mark comes with its closing one, and the cursor goes between them. Only before a space, the
/// end of the line or a closing mark, so that typing in front of a word adds just the letter.
fn type_mark_in_pair(before: &TextWithSelection, letter: char) -> Option<TextWithSelection> {
    let mark = PairedMark::opened_by(letter).filter(|mark| mark.pairs_without_selection)?;
    let next = before.letter_after_cursor();
    let next_lets_it_pair =
        next.is_none_or(|next| next.is_whitespace() || matches!(next, ')' | ']' | '}'));
    if !next_lets_it_pair {
        return None;
    }
    let previous = before.letter_before_cursor();
    let (typed, closing) = match letter {
        // The third backtick of a fence.
        '`' if previous == Some('`') => return None,
        // The second star of bold: `*|` becomes `**|**`.
        '*' if previous == Some('*') => ("*".to_owned(), "**".to_owned()),
        '*' => return None,
        _ => (letter.to_string(), mark.closing.to_string()),
    };
    let text = format!(
        "{}{typed}{closing}{}",
        &before.text[..before.cursor],
        &before.text[before.cursor..]
    );
    Some(TextWithSelection::collapsed(
        text,
        before.cursor + typed.len(),
    ))
}

// Lines and list marks

/// The line that an offset is on, by its first byte and the byte after its last letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineAround {
    start: usize,
    end: usize,
}

impl LineAround {
    fn cursor(text: &str, offset: usize) -> Self {
        let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let end = text[offset..]
            .find('\n')
            .map_or(text.len(), |at| offset + at);
        Self { start, end }
    }

    fn content<'a>(&self, text: &'a str) -> &'a str {
        text[self.start..self.end].trim_end_matches('\r')
    }

    /// Every line from the one where the selection starts to the one where it ends.
    fn lines_touched_by_selection(text: &str, selection: &TextWithSelection) -> Vec<Self> {
        let first = Self::cursor(text, selection.selection_start());
        let last_offset = selection.selection_end();
        let mut lines = vec![first];
        while let Some(line) = lines.last().copied()
            && line.end < last_offset
        {
            lines.push(Self::cursor(text, line.end + 1));
        }
        lines
    }

    /// Inside a fenced block of code, where marks mean nothing.
    fn is_inside_code_fence(&self, text: &str) -> bool {
        let lines_above = text[..self.start].lines();
        let fences_above = lines_above
            .filter(|line| line.trim_start().starts_with("```"))
            .count();
        fences_above % 2 == 1
    }
}

/// What a list item's line starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ListItemMark {
    indent: String,
    bullet: Bullet,
    task_box: Option<TaskBox>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Bullet {
    /// `- `, `* ` or `+ `.
    Symbol(char),
    /// `1. ` or `1) `.
    Numbered { number: u64, closing: char },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskBox {
    Open,
    Ticked(char),
}

impl ListItemMark {
    fn of_line(line: &str) -> Option<Self> {
        let content = line.trim_start_matches([' ', '\t']);
        let indent = line[..line.len() - content.len()].to_owned();
        let (bullet, rest) = Bullet::at_start(content)?;
        let task_box = TaskBox::at_start(rest);
        Some(Self {
            indent,
            bullet,
            task_box,
        })
    }

    fn mark_without_indent(&self) -> String {
        let task_box = self.task_box.map(TaskBox::text).unwrap_or_default();
        format!("{}{task_box}", self.bullet.text())
    }

    fn length_with_indent(&self) -> usize {
        self.indent.len() + self.mark_without_indent().len()
    }

    /// The same mark, the next number, and an open box for a task.
    fn mark_of_next_item(&self) -> String {
        let bullet = match self.bullet {
            Bullet::Symbol(symbol) => Bullet::Symbol(symbol),
            Bullet::Numbered { number, closing } => Bullet::Numbered {
                number: number + 1,
                closing,
            },
        };
        let task_box = self.task_box.map(|_| TaskBox::Open.text());
        format!(
            "{}{}{}",
            self.indent,
            bullet.text(),
            task_box.unwrap_or_default()
        )
    }

    /// One level less: a tab less, or up to two spaces less. `None` at the top level.
    fn indent_without_one_level(&self) -> Option<String> {
        if self.indent.is_empty() {
            return None;
        }
        let indent = &self.indent;
        if let Some(fewer) = indent.strip_suffix('\t') {
            return Some(fewer.into());
        }
        let spaces = indent.len() - indent.trim_end_matches(' ').len();
        Some(indent[..indent.len() - spaces.min(2)].into())
    }
}

impl Bullet {
    fn at_start(content: &str) -> Option<(Self, &str)> {
        for symbol in ['-', '*', '+'] {
            if let Some(rest) = content
                .strip_prefix(symbol)
                .and_then(|r| r.strip_prefix(' '))
            {
                return Some((Self::Symbol(symbol), rest));
            }
        }
        let digits = content.len()
            - content
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .len();
        let number = content[..digits].parse().ok()?;
        let rest = &content[digits..];
        let closing = rest.chars().next().filter(|c| matches!(c, '.' | ')'))?;
        let rest = rest[1..].strip_prefix(' ')?;
        Some((Self::Numbered { number, closing }, rest))
    }

    fn text(&self) -> String {
        match self {
            Self::Symbol(symbol) => format!("{symbol} "),
            Self::Numbered { number, closing } => format!("{number}{closing} "),
        }
    }
}

impl TaskBox {
    fn at_start(rest: &str) -> Option<Self> {
        let inside = rest.strip_prefix('[')?.chars().next()?;
        rest[1 + inside.len_utf8()..].strip_prefix("] ")?;
        match inside {
            ' ' => Some(Self::Open),
            'x' | 'X' => Some(Self::Ticked(inside)),
            _ => None,
        }
    }

    fn text(self) -> String {
        match self {
            Self::Open => "[ ] ".into(),
            Self::Ticked(mark) => format!("[{mark}] "),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MarkdownTypingKey::*;
    use PlaceOfTyping::*;

    /// A text with `|` for the cursor, or two of them around the selection, from the first to the second.
    fn marked(text_with_cursor: &str) -> TextWithSelection {
        let first = text_with_cursor.find('|').expect("a cursor");
        let text = text_with_cursor.replacen('|', "", 1);
        let second = text.find('|');
        let text = text.replacen('|', "", 1);
        TextWithSelection::new(&text, first, second.unwrap_or(first))
    }

    fn shown(after: &TextWithSelection) -> String {
        let mut text = after.text.clone();
        let (start, end) = (after.selection_start(), after.selection_end());
        text.insert(end, '|');
        if start != end {
            text.insert(start, '|');
        }
        text
    }

    fn typed_in_source(before: &str, key: MarkdownTypingKey) -> Option<String> {
        typed_in(before, key, NoteSource)
    }

    fn typed_in(before: &str, key: MarkdownTypingKey, place: PlaceOfTyping) -> Option<String> {
        match effect_of_markdown_key(&marked(before), key, place)? {
            EffectOfMarkdownKey::ChangeText(after) => Some(shown(&after)),
            EffectOfMarkdownKey::FinishBlock => Some("finished".into()),
        }
    }

    #[test]
    fn enter_goes_on_with_a_list() {
        let enter = |before| typed_in_source(before, Enter);
        assert_eq!(enter("- One|").unwrap(), "- One\n- |");
        assert_eq!(enter("  * One|\nTwo").unwrap(), "  * One\n  * |\nTwo");
        assert_eq!(enter("- [x] Done|").unwrap(), "- [x] Done\n- [ ] |");
        assert_eq!(enter("- [ ] Open|").unwrap(), "- [ ] Open\n- [ ] |");
        assert_eq!(enter("9. Nine|").unwrap(), "9. Nine\n10. |");
        assert_eq!(enter("1) One|").unwrap(), "1) One\n2) |");
        assert_eq!(enter("- Split| here").unwrap(), "- Split\n- | here");
        assert_eq!(enter("- Ré|sumé").unwrap(), "- Ré\n- |sumé");
        assert_eq!(enter("- |Selected| away").unwrap(), "- \n- | away");
    }

    #[test]
    fn enter_does_what_it_always_does_outside_a_list() {
        let enter = |before| typed_in_source(before, Enter);
        assert_eq!(enter("A line|"), None);
        assert_eq!(enter("## Heading|"), None);
        assert_eq!(enter("-not a list|"), None);
        assert_eq!(enter("|- before the mark"), None);
        assert_eq!(enter("```\n- in code|\n```"), None);
        assert_eq!(
            enter("```\ncode\n```\n- after code|").unwrap(),
            "```\ncode\n```\n- after code\n- |"
        );
    }

    #[test]
    fn enter_in_an_empty_item_ends_the_list_or_moves_it_out() {
        let enter = |before| typed_in_source(before, Enter);
        assert_eq!(enter("- One\n- |").unwrap(), "- One\n|");
        assert_eq!(enter("- One\n- [ ] |\nAfter").unwrap(), "- One\n|\nAfter");
        assert_eq!(enter("- One\n    - |").unwrap(), "- One\n  - |");
        assert_eq!(enter("- One\n\t- [ ] |").unwrap(), "- One\n- [ ] |");
    }

    #[test]
    fn tab_moves_list_items_in_and_shift_tab_moves_them_out() {
        let tab = |before| typed_in_source(before, Tab);
        let back = |before| typed_in_source(before, ShiftTab);
        assert_eq!(tab("- One\n- Tw|o").unwrap(), "- One\n  - Tw|o");
        assert_eq!(tab("1. One\n- Tw|o").unwrap(), "1. One\n   - Tw|o");
        assert_eq!(tab("- |One\n- Two|").unwrap(), "  - |One\n  - Two|");
        assert_eq!(tab("Not a list|"), None);
        assert_eq!(tab("- |One\nnot a list|"), None);
        assert_eq!(back("- One\n    - Tw|o").unwrap(), "- One\n  - Tw|o");
        assert_eq!(back("- One\n\t- Tw|o").unwrap(), "- One\n- Tw|o");
        assert_eq!(back("  - |One\n  - Two|").unwrap(), "- |One\n- Two|");
        assert_eq!(back("- Top|"), None);
        assert_eq!(back("Plain|"), None);
    }

    #[test]
    fn backspace_after_a_mark_takes_the_mark_away() {
        let backspace = |before| typed_in_source(before, Backspace);
        assert_eq!(backspace("  - [ ] |Task").unwrap(), "  |Task");
        assert_eq!(backspace("- |").unwrap(), "|");
        assert_eq!(backspace("- T|ask"), None);
        assert_eq!(backspace("Plain|"), None);
    }

    #[test]
    fn marks_come_in_pairs_and_closing_ones_are_typed_over() {
        let letter = |before, letter| typed_in_source(before, Letter(letter));
        assert_eq!(letter("See |", '[').unwrap(), "See [|]");
        assert_eq!(letter("[Card|]", ']').unwrap(), "[Card]|");
        assert_eq!(letter("[Card]|", '(').unwrap(), "[Card](|)");
        assert_eq!(letter("(node:a|)", ')').unwrap(), "(node:a)|");
        assert_eq!(letter("Run |", '`').unwrap(), "Run `|`");
        assert_eq!(letter("Run `x|`", '`').unwrap(), "Run `x`|");
        assert_eq!(letter("``|", '`'), None, "the third backtick of a fence");
        assert_eq!(letter("Very |", '*'), None, "one star");
        assert_eq!(letter("Very *|", '*').unwrap(), "Very **|**");
        assert_eq!(letter("Very **bold|**", '*').unwrap(), "Very **bold*|*");
        assert_eq!(letter("|word", '['), None, "in front of a word");
        assert_eq!(letter("- |", '[').unwrap(), "- [|]");
        assert_eq!(letter("```\n|", '['), None, "in code");
        assert_eq!(letter("a|", 'b'), None);
        assert_eq!(letter("a|", ']'), None);
    }

    #[test]
    fn only_a_closing_mark_that_closes_something_is_typed_over() {
        let letter = |before, letter| typed_in_source(before, Letter(letter));
        assert_eq!(letter("f(x|)", ')').unwrap(), "f(x)|");
        assert_eq!(letter("(a) f|) b", ')'), None, "a stray one");
        assert_eq!(letter("|`code`", '`'), None, "before code");
        assert_eq!(letter("|**bold**", '*'), None, "before bold");
        assert_eq!(letter("a (b\nc|)", ')'), None, "opened on another line");
    }

    #[test]
    fn a_change_is_one_stretch_that_is_typed_in_place_of_another() {
        let replacement = |before, after| {
            let found = replacement_between(before, after);
            (found.start, found.end, found.replacement)
        };
        assert_eq!(replacement("- One", "- One\n- "), (5, 5, "\n- ".into()));
        assert_eq!(replacement("a *b* c", "a **b** c"), (3, 4, "*b*".into()));
        assert_eq!(replacement("- One\n- ", "- One\n"), (6, 8, "".into()));
        assert_eq!(replacement("é ", "é  "), (3, 3, " ".into()));
        assert_eq!(replacement("same", "same"), (4, 4, "".into()));
        assert_eq!(
            replacement("- a\n- b", "  - a\n  - b"),
            (0, 4, "  - a\n  ".into())
        );
    }

    #[test]
    fn a_selection_is_put_inside_the_mark() {
        let letter = |before, letter| typed_in_source(before, Letter(letter));
        assert_eq!(
            letter("Make |this| bold", '*').unwrap(),
            "Make *|this|* bold"
        );
        assert_eq!(
            letter("Make *|this|* bold", '*').unwrap(),
            "Make **|this|** bold"
        );
        assert_eq!(letter("|Card|", '[').unwrap(), "[|Card|]");
        assert_eq!(letter("a |b| c", '~').unwrap(), "a ~|b|~ c");
        assert_eq!(letter("a |b| c", 'x'), None);
    }

    #[test]
    fn backspace_in_an_empty_pair_takes_both_marks_away() {
        let backspace = |before, place| typed_in(before, Backspace, place);
        assert_eq!(backspace("See [|]", NoteSource).unwrap(), "See |");
        assert_eq!(backspace("**|**", RenderedBlock).unwrap(), "*|*");
        assert_eq!(backspace("`|`", RenderedListItem).unwrap(), "|");
        assert_eq!(backspace("[a|]", NoteSource), None);
        assert_eq!(backspace("|[]|", NoteSource), None);
        assert_eq!(backspace("```\nf(|)", NoteSource), None, "in code");
    }

    #[test]
    fn enter_in_a_list_item_shown_as_it_looks_adds_an_item_until_one_is_left_empty() {
        let enter = |before, place| typed_in(before, Enter, place);
        assert_eq!(
            enter("Connect it|", RenderedListItem).unwrap(),
            "Connect it\n|"
        );
        assert_eq!(
            enter("Connect it\n|", RenderedListItem).unwrap(),
            "finished"
        );
        assert_eq!(enter("A paragraph|", RenderedBlock), None);
        assert_eq!(typed_in("- a|", Tab, RenderedListItem), None);
    }

    #[test]
    fn offsets_from_the_ui_are_kept_inside_the_text() {
        let inside_a_letter = TextWithSelection::new("- é", 3, 3);
        let after = effect_of_markdown_key(&inside_a_letter, Enter, NoteSource);
        let Some(EffectOfMarkdownKey::ChangeText(after)) = after else {
            panic!("{after:?}");
        };
        assert_eq!(shown(&after), "- \n- |é");
        let past_the_end = TextWithSelection::new("- a", 99, 99);
        assert!(effect_of_markdown_key(&past_the_end, Enter, NoteSource).is_some());
    }
}
