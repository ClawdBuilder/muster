/// Rows stay semantic until the renderer knows the available width.
#[derive(Default)]
pub(super) struct Sheet {
    pub title: String,
    pub rows: Vec<Row>,
    pub keys: &'static str,
}

pub(super) enum Row {
    Pair(String, String),
    Text(String),
    Risk(String),
    Choice(String, bool),
    Swatches,
}

impl Sheet {
    pub(super) fn new(title: String, keys: &'static str) -> Self {
        Self { title, keys, rows: vec![] }
    }

    pub(super) fn pair(&mut self, label: &str, value: impl Into<String>) {
        self.rows.push(Row::Pair(label.into(), value.into()));
    }

    pub(super) fn text(&mut self, s: impl Into<String>) {
        self.rows.push(Row::Text(s.into()));
    }

    pub(super) fn warn(&mut self, s: impl Into<String>) {
        self.rows.push(Row::Risk(s.into()));
    }
}
