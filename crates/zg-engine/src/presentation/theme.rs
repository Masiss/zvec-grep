#[derive(Clone, Copy)]
pub struct StatusTheme {
    pub color: bool,
}

impl StatusTheme {
    #[must_use]
    pub fn new(color: bool) -> Self {
        Self { color }
    }

    fn paint(self, value: &str, code: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{value}\x1b[0m")
        } else {
            value.to_owned()
        }
    }

    pub fn label(self, value: &str) -> String {
        self.paint(value, "2")
    }
    pub fn path(self, value: &str) -> String {
        self.paint(value, "36")
    }
    pub fn selected_tab(self, value: &str) -> String {
        self.paint(value, "1;36")
    }
    pub fn metadata_label(self, value: &str) -> String {
        self.paint(value, "35")
    }
    pub fn success(self, value: &str) -> String {
        self.paint(value, "32")
    }
    pub fn index_accent(self, value: &str) -> String {
        // Match the Node CLI's indexing marker, independently of terminal palettes.
        self.paint(value, "38;2;74;222;128")
    }
    pub fn warning(self, value: &str) -> String {
        self.paint(value, "33")
    }
    pub fn danger(self, value: &str) -> String {
        self.paint(value, "31")
    }
    pub fn accent(value: &str) -> String {
        value.to_owned()
    }
    pub fn muted(self, value: &str) -> String {
        self.paint(value, "2")
    }
}
