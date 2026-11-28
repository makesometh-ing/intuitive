//! The pop-over with the Path, Name and Value fields for adding and editing a secret.
//!
//! Enter saves the pop-over, so a newline can't be typed. The Value field shows a newline as
//! `\n` and a backslash as `\\`.

/// The index of the Path field.
pub const PATH: usize = 0;
/// The index of the Name field.
pub const NAME: usize = 1;
/// The index of the Value field.
pub const VALUE: usize = 2;
/// The labels of the fields, in order.
pub const LABELS: [&str; 3] = ["Path", "Name", "Value"];

/// The state of the add or edit pop-over.
pub struct Form {
    /// The ID of the edited secret. `None` for a new secret.
    pub target: Option<String>,
    /// The text of the Path, Name and Value fields. The Value field text is escaped.
    pub fields: [String; 3],
    /// The focused field.
    pub field: usize,
    /// The cursor position in the focused field, in characters.
    pub caret: usize,
    /// The field with an error, and the error.
    pub error: Option<(usize, String)>,
}

impl Form {
    /// Creates a pop-over for `target`, with the cursor at the end of the Name field.
    pub fn new(target: Option<String>, path: &str, name: &str, value: &str) -> Self {
        let mut form = Self {
            target,
            fields: [path.to_owned(), name.to_owned(), escape(value)],
            field: NAME,
            caret: 0,
            error: None,
        };
        form.caret = form.fields[NAME].chars().count();
        form
    }

    /// Moves the focus by `step` fields. The focus stops at the first and the last field.
    pub fn focus(&mut self, step: isize) {
        self.field = self.field.saturating_add_signed(step).min(VALUE);
        self.caret = self.fields[self.field].chars().count();
    }

    /// Moves the cursor by `step` characters in the focused field.
    pub fn move_caret(&mut self, step: isize) {
        let len = self.fields[self.field].chars().count();
        self.caret = self.caret.saturating_add_signed(step).min(len);
    }

    /// Inserts pasted `text` at the cursor. Backslashes and newlines are escaped in the Value
    /// field. Newlines are removed in the other fields.
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = if self.field == VALUE {
            escape(&text)
        } else {
            text.replace('\n', "")
        };
        self.insert(&text);
    }

    /// Inserts typed `text` at the cursor.
    pub fn insert(&mut self, text: &str) {
        let field = &mut self.fields[self.field];
        let at = byte_index(field, self.caret);
        field.insert_str(at, text);
        self.caret += text.chars().count();
    }

    /// Deletes the character before the cursor.
    pub fn backspace(&mut self) {
        if self.caret > 0 {
            let field = &mut self.fields[self.field];
            let at = byte_index(field, self.caret - 1);
            field.remove(at);
            self.caret -= 1;
        }
    }

    /// Returns the value with the escapes of the Value field replaced.
    pub fn value(&self) -> String {
        unescape(&self.fields[VALUE])
    }
}

fn byte_index(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// Returns `value` with each backslash written as `\\` and each newline written as `\n`.
pub fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\n', "\\n")
}

/// Returns `text` with `\n` replaced by a newline and `\\` replaced by a backslash. Every other
/// backslash is kept.
pub fn unescape(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('n')) => {
                chars.next();
                value.push('\n');
            }
            ('\\', Some('\\')) => {
                chars.next();
                value.push('\\');
            }
            _ => value.push(c),
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{escape, unescape};

    #[test]
    fn an_escaped_value_is_unescaped_to_the_same_value() {
        for value in ["", "a\nb", "C:\\path\\n", "\\", "end\\", "x\\\\n\n"] {
            assert_eq!(unescape(&escape(value)), value);
        }
        assert_eq!(unescape("a\\tb\\"), "a\\tb\\");
    }
}
