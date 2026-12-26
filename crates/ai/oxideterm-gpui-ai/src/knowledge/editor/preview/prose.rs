use oxideterm_gpui_markdown::{MarkdownDocument, model::Block};
use std::sync::Arc;

pub(super) struct ParagraphEdit {
    index: usize,
    block: Block,
    delta: isize,
}
impl ParagraphEdit {
    pub(super) fn apply(self, doc: &mut MarkdownDocument) {
        let blocks = Arc::make_mut(&mut doc.blocks);
        blocks[self.index] = self.block;
        if self.delta != 0 {
            for block in &mut blocks[self.index + 1..] {
                if let Block::Located { span, .. } = block {
                    span.start = span.start.saturating_add_signed(self.delta);
                    span.end = span.end.saturating_add_signed(self.delta);
                }
            }
        }
    }
}

// Only standalone prose is independent of definitions, nesting and heading IDs.
// If a later block has nested source coordinates, leave rebasing to the parser.
pub(super) fn paragraph_edit(
    before: &str,
    after: &str,
    doc: &MarkdownDocument,
) -> Option<ParagraphEdit> {
    let first = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let delta = after.len() as isize - before.len() as isize;
    let (index, span) = doc.blocks.iter().enumerate().find_map(|(i, b)| {
        let span = b.source_span()?;
        (span.start <= first
            && first <= span.end
            && matches!(b.unlocated(), Block::Paragraph { .. }))
        .then_some((i, span))
    })?;
    if !doc.footnotes.is_empty()
        || (delta != 0
            && doc.blocks[index + 1..].iter().any(|b| {
                !matches!(
                    b.unlocated(),
                    Block::Paragraph { .. }
                        | Block::Heading { .. }
                        | Block::CodeBlock { .. }
                        | Block::HorizontalRule
                )
            }))
    {
        return None;
    }
    let end = span.end.checked_add_signed(delta)?;
    if before.get(span.end..)? != after.get(end..)? {
        return None;
    }
    let old = before.get(span.start..span.end)?;
    let new = after.get(span.start..end)?;
    let plain = |s: &str| {
        let line = s.strip_suffix('\n').unwrap_or(s);
        line.starts_with(char::is_alphanumeric)
            && line.chars().all(|c| {
                c.is_alphanumeric()
                    || matches!(c, ' ' | ',' | '.' | '。' | '，' | '!' | '?' | '？' | '！')
            })
    };
    if !plain(old) || !plain(new) || old.ends_with('\n') != new.ends_with('\n') {
        return None;
    }
    let parsed = oxideterm_gpui_markdown::parser::parse_with_source_ranges(new);
    let mut blocks = Arc::try_unwrap(parsed.blocks).ok()?;
    if blocks.len() != 1 {
        return None;
    }
    let mut block = blocks.pop()?;
    if !matches!(block.unlocated(), Block::Paragraph { .. }) {
        return None;
    }
    let Block::Located { span: location, .. } = &mut block else {
        return None;
    };
    location.start += span.start;
    location.end += span.start;
    Some(ParagraphEdit {
        index,
        block,
        delta,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paragraph_update_rebases_later_heading_and_falls_back_for_markup() {
        let source = "# Start\n\nHello\n\n## End";
        let mut doc = oxideterm_gpui_markdown::parser::parse_with_source_ranges(source);
        assert!(paragraph_edit(source, "# Start\n\n# Hello\n\n## End", &doc).is_none());
        let next = "# Start\n\nHello 世界\n\n## End";
        paragraph_edit(source, next, &doc).unwrap().apply(&mut doc);
        let span = doc.blocks[2].source_span().unwrap();
        assert_eq!(&next[span.start..span.end], "## End");
        assert!(
            matches!(doc.blocks[1].unlocated(),Block::Paragraph{inlines} if matches!(inlines.as_slice(),[oxideterm_gpui_markdown::model::Inline::Text(text)] if text=="Hello 世界"))
        );
    }
}
