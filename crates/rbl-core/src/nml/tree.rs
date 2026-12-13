//! An NML document as a tree of elements, read and written the way Traktor
//! writes it.
//!
//! Traktor writes every element as `<TAG a="v">…</TAG>` followed by a line
//! break (CRLF on Windows), never self-closing, and escapes attribute
//! values with `&amp;`, `&lt;`, `&quot;`, `&#xA;` and `&#xD;`, leaving `>` and `'` raw and
//! non-ASCII text as UTF-8 [OBS: a `collection.nml` Traktor Pro 4 wrote].
//! Writing a tree read from such a file gives the file back byte for byte
//! once [`Element::write`]'s line feeds take the file's own line ending
//! (`merge` does that), which is what lets a merge leave everything it does
//! not own alone.

use crate::xml::{tags, Tag};

/// The XML declaration Traktor starts a collection with.
pub const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\n";

/// Elements nested deeper than this make [`parse`] give up: no collection
/// comes near it, and it bounds the recursion of writing and dropping a tree.
const MAX_DEPTH: usize = 256;

/// One element; NML holds no text worth keeping, so text and comments are dropped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    /// Unescaped, in document order.
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), attributes: Vec::new(), children: Vec::new() }
    }

    /// An attribute's value by its exact name.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// Replaces an attribute's value where it stands, or appends it.
    pub fn set_attr(&mut self, name: &str, value: &str) {
        if let Some((_, old)) = self.attributes.iter_mut().find(|(key, _)| key == name) {
            value.clone_into(old);
        } else {
            self.attributes.push((name.to_owned(), value.to_owned()));
        }
    }

    pub fn remove_attr(&mut self, name: &str) {
        self.attributes.retain(|(key, _)| key != name);
    }

    /// The first child with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    /// The first child with this name, to change.
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.children.iter_mut().find(|child| child.name == name)
    }

    /// Every child with this name, in order.
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// `<NAME k="v">children</NAME>` and a line feed, never self-closing.
    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attributes {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            escape_attr(value, out);
            out.push('"');
        }
        out.push('>');
        for child in &self.children {
            child.write(out);
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push_str(">\n");
    }
}

/// The first top-level element, built from [`crate::xml::tags`] with a
/// stack. Elements left open close at the end; a closing tag that matches
/// nothing open is ignored. `None` when there is no element, or when the
/// nesting is deeper than any collection's.
pub fn parse(text: &str) -> Option<Element> {
    parse_with_close(text).map(|(root, _)| root)
}

/// [`parse`], and whether the first top-level element's own closing tag was
/// read. A file cut short leaves it open: the tree then holds only what came
/// before the cut.
pub fn parse_with_close(text: &str) -> Option<(Element, bool)> {
    let mut stack: Vec<Element> = Vec::new();
    for tag in tags(text) {
        match tag {
            Tag::Open { name, attributes, closed } => {
                let element = Element { name, attributes, children: Vec::new() };
                if closed {
                    let Some(parent) = stack.last_mut() else { return Some((element, true)) };
                    parent.children.push(element);
                } else {
                    if stack.len() >= MAX_DEPTH {
                        return None;
                    }
                    stack.push(element);
                }
            }
            Tag::Close { name } => {
                if !stack.iter().any(|open| open.name == name) {
                    continue;
                }
                while let Some(element) = stack.pop() {
                    let matched = element.name == name;
                    // The root is popped only by its own name: `name` is open
                    // somewhere on the stack, so the loop stops at it at the latest.
                    let Some(parent) = stack.last_mut() else { return Some((element, true)) };
                    parent.children.push(element);
                    if matched {
                        break;
                    }
                }
            }
        }
    }
    let mut root = stack.pop()?;
    while let Some(mut parent) = stack.pop() {
        parent.children.push(root);
        root = parent;
    }
    Some((root, false))
}

/// An attribute value escaped as Traktor writes it: `&`, `<`, `"`, line
/// feed, carriage return and tab. Characters XML 1.0 forbids (C0 controls
/// other than tab, line feed and carriage return, U+FFFE and U+FFFF) are
/// dropped, since no reader would take the document with them.
pub fn escape_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            '\t' => out.push_str("&#x9;"),
            '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn written(element: &Element) -> String {
        let mut out = String::new();
        element.write(&mut out);
        out
    }

    #[test]
    fn the_tree_keeps_unknown_elements_and_attributes_in_order() {
        let text = "<?xml version=\"1.0\" ?>\n<NML VERSION=\"20\" ZED=\"1\" ALPHA=\"2\"><HEAD A=\"1\"></HEAD>\n\
                    <WHATEVER X=\"y\"><INNER></INNER>\n</WHATEVER>\n<EMPTY/></NML>\n";
        let root = parse(text).unwrap();
        assert_eq!(root.name, "NML");
        let names: Vec<&str> = root.attributes.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(names, ["VERSION", "ZED", "ALPHA"]);
        let children: Vec<&str> = root.children.iter().map(|child| child.name.as_str()).collect();
        assert_eq!(children, ["HEAD", "WHATEVER", "EMPTY"]);
        assert_eq!(root.child("WHATEVER").unwrap().child("INNER").map(|inner| inner.name.as_str()), Some("INNER"));
        // Written back in Traktor's layout: never self-closing, a line feed after each element.
        assert_eq!(
            written(&root),
            "<NML VERSION=\"20\" ZED=\"1\" ALPHA=\"2\"><HEAD A=\"1\"></HEAD>\n<WHATEVER X=\"y\"><INNER></INNER>\n</WHATEVER>\n\
             <EMPTY></EMPTY>\n</NML>\n"
        );
        // A file already in that layout comes back byte for byte.
        let canonical = written(&root);
        assert_eq!(written(&parse(&canonical).unwrap()), canonical);
    }

    #[test]
    fn unclosed_elements_close_at_the_end_and_stray_closing_tags_are_ignored() {
        let root = parse("<A><B></C><D></D>").unwrap();
        assert_eq!(written(&root), "<A><B><D></D>\n</B>\n</A>\n");
        assert_eq!(parse("no element here"), None);
        let deep = "<a>".repeat(MAX_DEPTH + 1);
        assert_eq!(parse(&deep), None);
    }

    #[test]
    fn a_root_left_open_is_reported_as_cut_short() {
        assert!(!parse_with_close("<A><B></B>").unwrap().1);
        assert!(!parse_with_close("<A><B></C><D></D>").unwrap().1);
        let (root, closed) = parse_with_close("<A><B><C></A>").unwrap();
        assert!(closed, "the root's own closing tag closes what is still open in it");
        assert_eq!(written(&root), "<A><B><C></C>\n</B>\n</A>\n");
        assert!(parse_with_close("<A/>").unwrap().1);
    }

    #[test]
    fn attribute_values_escape_as_traktor_writes_them() {
        let mut out = String::new();
        escape_attr("Beyoncé & Jay-Z — \"Crazy\" <Live> 'x'\nline\r\ttab", &mut out);
        assert_eq!(out, "Beyoncé &amp; Jay-Z — &quot;Crazy&quot; &lt;Live> 'x'&#xA;line&#xD;&#x9;tab");
        let mut element = Element::new("INFO");
        element.set_attr("COMMENT", "line one\nline two");
        let text = written(&element);
        assert_eq!(text, "<INFO COMMENT=\"line one&#xA;line two\"></INFO>\n");
        assert_eq!(parse(&text).unwrap().attr("COMMENT"), Some("line one\nline two"));
    }

    #[test]
    fn characters_xml_forbids_are_dropped() {
        let mut out = String::new();
        escape_attr("a\u{0}b\u{1}c\u{1F}d\u{FFFE}e\u{FFFF}f", &mut out);
        assert_eq!(out, "abcdef");
    }

    #[test]
    fn attributes_are_replaced_in_place_appended_and_removed() {
        let mut element = Element::new("ENTRY");
        element.set_attr("A", "1");
        element.set_attr("B", "2");
        element.set_attr("A", "3");
        assert_eq!(element.attributes, [("A".to_owned(), "3".to_owned()), ("B".to_owned(), "2".to_owned())]);
        element.remove_attr("A");
        assert_eq!(element.attr("A"), None);
        assert_eq!(element.attr("B"), Some("2"));
    }
}
