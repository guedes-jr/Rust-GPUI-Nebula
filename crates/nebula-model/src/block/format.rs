//! Formatação inline (marcas do Loro) e links.

use super::*;

impl PageDoc {
    // Formatação

    /// Reaplica `spans` em `text`, deslocados `offset` bytes.
    pub(super) fn apply_spans(text: &LoroText, spans: &[Span], offset: usize) -> DocResult<()> {
        for span in spans {
            let range = span.range.start + offset..span.range.end + offset;
            for mark in Mark::ALL {
                if span.marks.has(mark) {
                    text.mark_utf8(range.clone(), mark.key(), true)?;
                }
            }
            if let Some(url) = &span.marks.link {
                text.mark_utf8(range.clone(), marks::LINK_KEY, url.as_str())?;
            }
        }
        Ok(())
    }

    /// Aplica `spans` ao texto do bloco, deslocados `offset` bytes (para colar
    /// texto formatado no meio de um bloco).
    pub fn add_spans(&mut self, id: BlockId, spans: &[Span], offset: usize) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        Self::apply_spans(&Self::text_of(&map)?, spans, offset)?;
        self.commit();
        Ok(())
    }

    /// Tira todas as marcas de `range`.
    pub(super) fn clear_marks(
        text: &LoroText,
        content: &str,
        range: std::ops::Range<usize>,
    ) -> DocResult<()> {
        let spans = marks::read_spans(text);
        for mark in Mark::ALL {
            if spans.iter().any(|span| span.marks.has(mark)) {
                Self::unmark(text, content, range.clone(), mark.key())?;
            }
        }
        if spans.iter().any(|span| span.marks.link.is_some()) {
            Self::unmark(text, content, range, marks::LINK_KEY)?;
        }
        Ok(())
    }

    /// `range` em fronteiras de caractere e dentro do texto, ou `None` se vazio.
    pub(super) fn clamp_range(
        text: &str,
        range: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        let start = floor_char_boundary(text, range.start);
        let end = floor_char_boundary(text, range.end.max(range.start));
        (start < end).then_some(start..end)
    }

    pub(super) fn unmark(
        text: &LoroText,
        content: &str,
        range: std::ops::Range<usize>,
        key: &str,
    ) -> DocResult<()> {
        // O Loro só desmarca em posições Unicode.
        let start = content[..range.start].chars().count();
        let end = start + content[range].chars().count();
        text.unmark(start..end, key)?;
        Ok(())
    }

    /// Liga a marca em `range` ou, se o trecho todo já a tem, desliga.
    /// Devolve se a marca ficou ligada.
    pub fn toggle_mark(
        &mut self,
        id: BlockId,
        range: std::ops::Range<usize>,
        mark: Mark,
    ) -> DocResult<bool> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let Some(range) = Self::clamp_range(&block.text, range) else {
            return Ok(false);
        };
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        let on = !marks::covers(&block.spans, &range, |marks| marks.has(mark));
        if on {
            text.mark_utf8(range, mark.key(), true)?;
        } else {
            Self::unmark(&text, &block.text, range, mark.key())?;
        }
        self.commit();
        Ok(on)
    }

    /// Liga `range` a `url`, ou tira o link com `None`.
    pub fn set_link(
        &mut self,
        id: BlockId,
        range: std::ops::Range<usize>,
        url: Option<&str>,
    ) -> DocResult<()> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let Some(range) = Self::clamp_range(&block.text, range) else {
            return Ok(());
        };
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        match url.map(str::trim).filter(|url| !url.is_empty()) {
            Some(url) => text.mark_utf8(range, marks::LINK_KEY, url)?,
            None => Self::unmark(&text, &block.text, range, marks::LINK_KEY)?,
        }
        self.commit();
        Ok(())
    }

    /// Acrescenta no fim um parágrafo `prefix` + `label`, com `label` como
    /// link para `url` (por exemplo "Continua em " + link para a página).
    pub fn push_link_paragraph(
        &mut self,
        prefix: &str,
        label: &str,
        url: &str,
    ) -> DocResult<BlockId> {
        let text = format!("{prefix}{label}");
        let id = self.insert_block(self.len(), BlockKind::Paragraph, 0, &text)?;
        self.set_link(id, prefix.len()..text.len(), Some(url))?;
        Ok(id)
    }
}
