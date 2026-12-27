// SPDX-License-Identifier: GPL-3.0-only

//! HTML written so that a word stays a word: what comes from a machine, a file name or an error
//! goes in by [`Html::text`] or as an attribute's value, which escape it, and markup only by the
//! names of elements in this program.

use qvirt_web_text::escape;

#[derive(Default)]
pub struct Html(String);

impl Html {
    /// An element with what `inner` writes in it. An attribute with an empty value is written
    /// without one, as `disabled` is.
    pub fn tag(&mut self, name: &'static str, attributes: &[(&'static str, &str)], inner: impl FnOnce(&mut Self)) -> &mut Self {
        self.open(name, attributes);
        inner(self);
        self.0.push_str("</");
        self.0.push_str(name);
        self.0.push('>');
        self
    }

    /// An element without content: `img`, or a shape of a drawing.
    pub fn void(&mut self, name: &'static str, attributes: &[(&'static str, &str)]) -> &mut Self {
        self.open(name, attributes);
        self
    }

    /// An element of words alone.
    pub fn words(&mut self, name: &'static str, attributes: &[(&'static str, &str)], text: &str) -> &mut Self {
        self.tag(name, attributes, |html| {
            html.text(text);
        })
    }

    pub fn text(&mut self, text: &str) -> &mut Self {
        self.0.push_str(&escape(text));
        self
    }

    pub fn finish(self) -> String {
        self.0
    }

    fn open(&mut self, name: &str, attributes: &[(&str, &str)]) {
        self.0.push('<');
        self.0.push_str(name);
        for (name, value) in attributes {
            self.0.push(' ');
            self.0.push_str(name);
            if !value.is_empty() {
                self.0.push_str("=\"");
                self.0.push_str(&escape(value));
                self.0.push('"');
            }
        }
        self.0.push('>');
    }
}

#[cfg(test)]
mod tests {
    use super::Html;

    #[test]
    fn words_cannot_become_markup() {
        let mut html = Html::default();
        html.tag("a", &[("title", "\"><script>"), ("disabled", "")], |html| {
            html.text("<b>&");
        });
        html.void("img", &[("alt", "")]);
        assert_eq!(html.finish(), "<a title=\"&quot;&gt;&lt;script&gt;\" disabled>&lt;b&gt;&amp;</a><img alt>");
    }
}
