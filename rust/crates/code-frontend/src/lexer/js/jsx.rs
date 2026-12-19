use super::Lexer;

type TagHead = (Option<(usize, usize)>, bool, usize);

impl<'a> Lexer<'a> {
    pub(super) fn scan_jsx_element(&self, start: usize) -> Option<usize> {
        let b = self.bytes();
        let (root_name, self_closing, mut p) = self.scan_jsx_tag_head(start)?;
        if self_closing {
            return Some(p);
        }
        let mut stack = vec![root_name];
        while p < b.len() {
            match b[p] {
                b'{' => {
                    p = self.scan_jsx_braced(p)?;
                }
                b'<' => {
                    if b.get(p + 1) == Some(&b'/') {
                        let mut q = p + 2;
                        while q < b.len() && b[q].is_ascii_whitespace() {
                            q += 1;
                        }
                        if b.get(q) == Some(&b'>') {
                            let top = stack.pop()?;
                            if top.is_some() {
                                return None;
                            }
                            p = q + 1;
                            if stack.is_empty() {
                                return Some(p);
                            }
                            continue;
                        }
                        let name_start = q;
                        while q < b.len() && self.is_jsx_tag_byte(b[q]) {
                            q += 1;
                        }
                        let name_end = q;
                        if name_end == name_start {
                            p += 1;
                            continue;
                        }
                        while q < b.len() && b[q].is_ascii_whitespace() {
                            q += 1;
                        }
                        if b.get(q) != Some(&b'>') {
                            return None;
                        }
                        let top = stack.pop()?;
                        let matches = top.is_some_and(|(open_start, open_end)| {
                            b.get(open_start..open_end) == b.get(name_start..name_end)
                        });
                        if !matches {
                            return None;
                        }
                        p = q + 1;
                        if stack.is_empty() {
                            return Some(p);
                        }
                    } else if let Some((name, self_closing, end)) = self.scan_jsx_tag_head(p) {
                        p = end;
                        if !self_closing {
                            stack.push(name);
                        }
                    } else if b.get(p + 1).is_some_and(|next| {
                        *next == b'>'
                            || *next == b'_'
                            || *next == b'$'
                            || next.is_ascii_alphabetic()
                    }) {
                        return None;
                    } else {
                        p += 1;
                    }
                }
                _ => p += 1,
            }
        }
        None
    }

    fn scan_jsx_tag_head(&self, start: usize) -> Option<TagHead> {
        let b = self.bytes();
        if b.get(start) != Some(&b'<') {
            return None;
        }
        let mut p = start + 1;
        if p >= b.len() {
            return None;
        }
        if b[p] == b'>' {
            return Some((None, false, p + 1));
        }
        if b[p] == b'/' || b[p].is_ascii_whitespace() {
            return None;
        }
        let name_start = p;
        while p < b.len() && self.is_jsx_tag_byte(b[p]) {
            p += 1;
        }
        if p == name_start {
            return None;
        }
        let name = (name_start, p);
        loop {
            if p >= b.len() {
                return None;
            }
            if b[p] == b'/' && b.get(p + 1) == Some(&b'>') {
                return Some((Some(name), true, p + 2));
            }
            if b[p] == b'>' {
                return Some((Some(name), false, p + 1));
            }
            if b[p] == b'{' {
                p = self.scan_jsx_braced(p)?;
                continue;
            }
            if b[p] == b'\'' || b[p] == b'"' {
                let quote = b[p];
                p += 1;
                while p < b.len() {
                    if b[p] == b'\\' {
                        p = (p + 2).min(b.len());
                    } else if b[p] == quote {
                        p += 1;
                        break;
                    } else {
                        p += 1;
                    }
                }
                continue;
            }
            p += 1;
        }
    }

    fn is_jsx_tag_byte(&self, byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'.' | b'-' | b':')
    }

    fn scan_jsx_braced(&self, start: usize) -> Option<usize> {
        let b = self.bytes();
        if b.get(start) != Some(&b'{') {
            return None;
        }
        let mut p = start + 1;
        let mut depth = 1usize;
        let mut can_regex = true;
        while p < b.len() {
            let byte = b[p];
            if byte.is_ascii_whitespace() {
                p += 1;
                continue;
            }
            match byte {
                b'\'' | b'"' => {
                    let q = byte;
                    p += 1;
                    while p < b.len() {
                        if b[p] == b'\\' {
                            p = (p + 2).min(b.len());
                        } else if b[p] == q {
                            p += 1;
                            break;
                        } else if b[p] == b'\n' || b[p] == b'\r' {
                            break;
                        } else {
                            p += 1;
                        }
                    }
                    can_regex = false;
                }
                b'`' => {
                    let mut nested = Lexer {
                        source: self.source,
                        offset: p,
                        can_start_regex: false,
                        can_start_jsx: false,
                        prev_equals: false,
                    };
                    p = nested.scan_template(p);
                    can_regex = false;
                }
                b'/' if b.get(p + 1) == Some(&b'/') => {
                    p += 2;
                    while p < b.len() && b[p] != b'\n' {
                        p += 1;
                    }
                }
                b'/' if b.get(p + 1) == Some(&b'*') => {
                    p += 2;
                    while p + 1 < b.len() && !(b[p] == b'*' && b[p + 1] == b'/') {
                        p += 1;
                    }
                    p = (p + 2).min(b.len());
                }
                b'/' if can_regex && b.get(p.wrapping_sub(1)) != Some(&b'<') => {
                    if let Some(end) = Self::scan_regex_at(b, p) {
                        p = end;
                        can_regex = false;
                    } else {
                        p += 1;
                        can_regex = true;
                    }
                }
                b'/' => {
                    p += 1;
                    can_regex = true;
                }
                b'{' => {
                    depth += 1;
                    p += 1;
                    can_regex = true;
                }
                b'}' => {
                    depth -= 1;
                    p += 1;
                    if depth == 0 {
                        return Some(p);
                    }
                    can_regex = false;
                }
                b'<' if can_regex
                    && b.get(p + 1).is_some_and(|next| {
                        *next == b'>'
                            || *next == b'_'
                            || *next == b'$'
                            || next.is_ascii_alphabetic()
                    }) =>
                {
                    p = self.scan_jsx_element(p)?;
                    can_regex = false;
                }
                b'(' | b'[' | b',' | b';' | b':' | b'=' | b'!' | b'?' | b'&' | b'|' | b'+'
                | b'-' | b'*' | b'%' | b'^' | b'~' | b'@' | b'>' => {
                    p += 1;
                    can_regex = true;
                }
                b'<' => {
                    p += 1;
                    can_regex = true;
                }
                b')' | b']' | b'.' => {
                    p += 1;
                    can_regex = false;
                }
                b'\\' => {
                    p = (p + 2).min(b.len());
                    can_regex = true;
                }
                _ if byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' => {
                    let word_start = p;
                    p += 1;
                    while p < b.len()
                        && (b[p].is_ascii_alphanumeric() || b[p] == b'_' || b[p] == b'$')
                    {
                        p += 1;
                    }
                    let word = std::str::from_utf8(&b[word_start..p]).unwrap_or("");
                    can_regex = matches!(
                        word,
                        "return"
                            | "case"
                            | "throw"
                            | "typeof"
                            | "void"
                            | "delete"
                            | "in"
                            | "of"
                            | "new"
                            | "yield"
                            | "await"
                            | "else"
                            | "do"
                            | "instanceof"
                    );
                }
                _ if byte.is_ascii_digit() => {
                    p += 1;
                    while p < b.len()
                        && (b[p].is_ascii_alphanumeric() || b[p] == b'_' || b[p] == b'.')
                    {
                        p += 1;
                    }
                    can_regex = false;
                }
                _ => {
                    p += 1;
                    can_regex = false;
                }
            }
        }
        None
    }
}
