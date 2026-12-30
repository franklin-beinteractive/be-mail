//! The little formatting a draft body may have: `**bold**`, bullets and
//! numbered lists.
//!
//! Not full Markdown on purpose. The text comes from an AI that reads mail
//! written by strangers, so everything is escaped and only the tags made here
//! exist: no links with a hidden target, no images, no HTML. Anything else
//! (`#`, `_`, `>`) stays the character it is.

const SPACER: &str = "<div><br></div>";
/// The blank lines are ours, so lists and items bring no margin of their own.
const NO_MARGIN: &str = r#"style="margin-top:0;margin-bottom:0""#;

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Text to HTML in the shape of the compose window: a `<div>` per paragraph
/// and an empty one for each blank line between them.
pub fn to_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut lists: Vec<List> = Vec::new();
    let mut blank = false;

    for line in text.trim().lines() {
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        let indent = indent_of(line);
        if let Some((start, content)) = list_item(line) {
            end_paragraph(&mut out, &mut paragraph);
            // A blank line between two items does not end the list; before a
            // new list it is an empty line.
            let continues = lists.first().is_some_and(|l| indent >= l.indent + 2 || l.start.is_some() == start.is_some());
            if !continues {
                close_lists(&mut out, &mut lists, 0);
                if blank && !out.is_empty() {
                    out.push_str(SPACER);
                }
            }
            add_item(&mut out, &mut lists, List { indent, start }, content);
        } else if !lists.is_empty() && indent >= 2 {
            // Indented text below an item belongs to that item.
            out.push_str(if blank { "<br><br>" } else { "<br>" });
            out.push_str(&inline(line));
        } else {
            close_lists(&mut out, &mut lists, 0);
            if blank {
                end_paragraph(&mut out, &mut paragraph);
                if !out.is_empty() {
                    out.push_str(SPACER);
                }
            }
            paragraph.push(inline(line));
        }
        blank = false;
    }
    end_paragraph(&mut out, &mut paragraph);
    close_lists(&mut out, &mut lists, 0);
    if !out.is_empty() {
        // Room for the signature.
        out.push_str(SPACER);
    }
    out
}

fn end_paragraph(out: &mut String, lines: &mut Vec<String>) {
    if !lines.is_empty() {
        out.push_str(&format!("<div>{}</div>", lines.join("<br>")));
        lines.clear();
    }
}

/// An open list; its last `<li>` is still open too.
struct List {
    indent: usize,
    /// First number of a numbered list; `None` for bullets.
    start: Option<u32>,
}

impl List {
    fn open(&self) -> String {
        match self.start {
            None => format!("<ul {NO_MARGIN}>"),
            Some(1) => format!("<ol {NO_MARGIN}>"),
            Some(n) => format!(r#"<ol start="{n}" {NO_MARGIN}>"#),
        }
    }

    fn close(&self) -> &'static str {
        if self.start.is_some() { "</li></ol>" } else { "</li></ul>" }
    }
}

fn close_lists(out: &mut String, lists: &mut Vec<List>, keep: usize) {
    while lists.len() > keep {
        if let Some(list) = lists.pop() {
            out.push_str(list.close());
        }
    }
}

fn add_item(out: &mut String, lists: &mut Vec<List>, item: List, content: &str) {
    while lists.len() > 1 && lists.last().is_some_and(|l| item.indent < l.indent) {
        close_lists(out, lists, lists.len() - 1);
    }
    let same_list = match lists.last() {
        Some(l) if item.indent < l.indent + 2 => {
            let same_kind = l.start.is_some() == item.start.is_some();
            if !same_kind {
                close_lists(out, lists, lists.len() - 1);
            }
            same_kind
        }
        _ => false,
    };
    if same_list {
        out.push_str("</li>");
    } else {
        out.push_str(&item.open());
        lists.push(item);
    }
    // On the item as well: Outlook gives each one its own margin otherwise.
    out.push_str(&format!("<li {NO_MARGIN}>"));
    out.push_str(&inline(content));
}

/// Width of the white space a line starts with; a tab counts as four.
fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// "- text", "* text", "• text", "1. text" or "1) text": the number, if any,
/// and the text.
fn list_item(line: &str) -> Option<(Option<u32>, &str)> {
    let (marker, content) = line.trim().split_once([' ', '\t'])?;
    if matches!(marker, "-" | "*" | "•") {
        return Some((None, content));
    }
    let digits = marker.strip_suffix(['.', ')'])?;
    // Three digits at most: "2026. " is a year, not an item.
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((Some(digits.parse().ok()?), content))
}

/// One line, escaped, with `**bold**` made bold.
fn inline(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line.trim();
    let mut before = None;
    while let Some(open) = rest.find("**") {
        let (head, tail) = (&rest[..open], &rest[open + 2..]);
        let previous = head.chars().last().or(before);
        out.push_str(&escape(head));
        match bold_end(tail).filter(|_| !previous.is_some_and(char::is_alphanumeric)) {
            Some(end) => {
                out.push_str(&format!("<b>{}</b>", escape(&tail[..end])));
                rest = &tail[end + 2..];
            }
            None => {
                out.push_str("**");
                rest = tail;
            }
        }
        before = Some('*');
    }
    out.push_str(&escape(rest));
    out
}

/// Where the bold text that starts here ends. Like Markdown, no space just
/// inside the stars, so "2 ** 3 ** 4" stays as it is.
fn bold_end(text: &str) -> Option<usize> {
    let end = text.find("**")?;
    let (inner, after) = (&text[..end], &text[end + 2..]);
    let tight = !inner.is_empty() && inner.trim() == inner;
    (tight && !after.starts_with(char::is_alphanumeric)).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the parts that are the same everywhere.
    fn html(text: &str) -> String {
        let html = to_html(text).replace(r#" style="margin-top:0;margin-bottom:0""#, "");
        html.strip_suffix(SPACER).unwrap_or(&html).replace(SPACER, "|")
    }

    #[test]
    fn plain_text_keeps_its_paragraphs_and_line_breaks() {
        assert_eq!(html("Hoi,\r\n\r\nregel 1\nregel 2\n\n\n\nGroet"), "<div>Hoi,</div>|<div>regel 1<br>regel 2</div>|<div>Groet</div>");
        assert_eq!(to_html("  \n "), "");
    }

    #[test]
    fn lists_next_to_text() {
        assert_eq!(html("Vragen:\n- a\n- b\n\nGroet"), "<div>Vragen:</div><ul><li>a</li><li>b</li></ul>|<div>Groet</div>");
        assert_eq!(html("Hoi\n\n* a\nna"), "<div>Hoi</div>|<ul><li>a</li></ul><div>na</div>");
    }

    #[test]
    fn numbering_survives_blank_lines_and_goes_on_after_a_heading() {
        assert_eq!(html("1. a\n\n2. b"), "<ol><li>a</li><li>b</li></ol>");
        assert_eq!(
            html("**Amanda**\n1. a\n2. b\n\n**Thijs**\n3) c"),
            r#"<div><b>Amanda</b></div><ol><li>a</li><li>b</li></ol>|<div><b>Thijs</b></div><ol start="3"><li>c</li></ol>"#
        );
    }

    #[test]
    fn nested_items_and_text_below_an_item() {
        assert_eq!(
            html("1. a\n   - x\n   - y\n     - z\n2. b\n   meer\n\n   nog"),
            "<ol><li>a<ul><li>x</li><li>y<ul><li>z</li></ul></li></ul></li><li>b<br>meer<br><br>nog</li></ol>"
        );
        assert_eq!(html("- a\n1. b"), "<ul><li>a</li></ul><ol><li>b</li></ol>");
        assert_eq!(html("- a\n  - b\n  1. c\n- d"), "<ul><li>a<ul><li>b</li></ul><ol><li>c</li></ol></li><li>d</li></ul>");
    }

    #[test]
    fn what_is_not_a_list_stays_text() {
        for text in ["-5 graden", "2026. Een jaar", "1.5 uur", "-", "a - b", "# kop", "snake_case_naam"] {
            assert_eq!(html(text), format!("<div>{text}</div>"));
        }
    }

    #[test]
    fn bold_needs_a_pair_of_stars_around_words() {
        assert_eq!(inline("**Let op**: dit is **nu** klaar"), "<b>Let op</b>: dit is <b>nu</b> klaar");
        assert_eq!(inline("(**é**)"), "(<b>é</b>)");
        for text in ["2 ** 3 ** 4", "a**b**c", "**open", "****", "** x **"] {
            assert_eq!(inline(text), text);
        }
    }

    #[test]
    fn no_other_tag_gets_through() {
        assert_eq!(
            html("- **<img src=x>**\n- [bank](https://x.nl) \"&\""),
            "<ul><li><b>&lt;img src=x&gt;</b></li><li>[bank](https://x.nl) &quot;&amp;&quot;</li></ul>"
        );
    }
}
