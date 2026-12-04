//! JSON written as System.Text.Json does it, so that a file saved by either version of the dock is the same.

/// A text in quotes. Everything outside of plain ASCII and what could matter in HTML is escaped.
pub fn text(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\u{8}' => out.push_str(r"\b"),
            '\u{c}' => out.push_str(r"\f"),
            ' '..='~' if !r#""&'+<>`"#.contains(c) => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out.push('"');
}

/// A new line inside the brackets that were opened last.
pub fn line(out: &mut String, depth: usize) {
    if !out.ends_with(['{', '[']) {
        out.push(',');
    }
    out.push_str("\r\n");
    out.push_str(&"  ".repeat(depth));
}

pub fn key(out: &mut String, name: &str, depth: usize) {
    line(out, depth);
    text(out, name);
    out.push_str(": ");
}

pub fn close(out: &mut String, bracket: char, depth: usize) {
    if !out.ends_with(['{', '[']) {
        out.push_str("\r\n");
        out.push_str(&"  ".repeat(depth));
    }
    out.push(bracket);
}
