//! Edição dos blocos: inserir, mudar tipo e propriedades, indentar, quebrar,
//! juntar, apagar e mover (com os filhos).

use super::*;

impl PageDoc {
    // Edição

    /// Insere um bloco na posição `index` (no fim, se passar do tamanho).
    pub fn insert_block(
        &mut self,
        index: usize,
        kind: BlockKind,
        indent: u8,
        text: &str,
    ) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, kind, indent, text)?;
        self.commit();
        Ok(id)
    }

    /// Insere um bloco logo depois de `after`.
    pub fn insert_after(
        &mut self,
        after: BlockId,
        kind: BlockKind,
        text: &str,
    ) -> DocResult<BlockId> {
        let (index, _) = self.map_of(after)?;
        let source = self.block(after);
        let indent = source.as_ref().map_or(0, |block| block.indent);
        let index = index.min(self.len());
        let id = self.insert_raw(index + 1, kind, indent, text)?;
        Self::write_slot(&self.map_of(id)?.1, source.and_then(|block| block.column))?;
        self.commit();
        Ok(id)
    }

    /// Troca o texto do bloco por `new`, aplicando só o trecho que mudou (bom
    /// para o CRDT e para o histórico de desfazer).
    pub fn set_text(&mut self, id: BlockId, new: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        let old = text.to_string();
        if old == new {
            return Ok(());
        }
        let (start, old_end, new_end) = changed_range(&old, new);
        if old_end > start {
            text.delete_utf8(start, old_end - start)?;
        }
        if new_end > start {
            text.insert_utf8(start, &new[start..new_end])?;
        }
        self.commit();
        Ok(())
    }

    pub fn set_kind(&mut self, id: BlockId, kind: BlockKind) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("kind", kind.as_str())?;
        if matches!(kind, BlockKind::Divider | BlockKind::Toc) {
            Self::text_of(&map)?.delete_utf8(0, Self::text_of(&map)?.len_utf8())?;
        }
        self.commit();
        Ok(())
    }

    pub fn set_checked(&mut self, id: BlockId, checked: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("checked", checked)?;
        self.commit();
        Ok(())
    }

    /// Bloco de imagem (ou de anexo) para `asset`, na posição `index`.
    pub fn insert_asset(
        &mut self,
        index: usize,
        kind: BlockKind,
        asset: &AssetInfo,
    ) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, kind, 0, "")?;
        let (_, map) = self.map_of(id)?;
        Self::write_asset(&map, asset)?;
        self.commit();
        Ok(id)
    }

    pub(super) fn write_asset(map: &LoroMap, asset: &AssetInfo) -> DocResult<()> {
        map.insert("asset", asset.id.as_str())?;
        map.insert("file_name", asset.name.as_str())?;
        map.insert("file_size", asset.size as i64)?;
        if let Some((width, height)) = asset.dimensions {
            map.insert("img_w", width as i64)?;
            map.insert("img_h", height as i64)?;
        }
        Ok(())
    }

    /// Largura da imagem como fração da coluna.
    pub fn set_image_width(&mut self, id: BlockId, width: f32) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("width", width.clamp(MIN_IMAGE_WIDTH, 1.) as f64)?;
        self.commit();
        Ok(())
    }

    /// Nome de arquivo de um bloco de código (vazio tira).
    pub fn set_filename(&mut self, id: BlockId, filename: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("filename", filename.trim())?;
        self.commit();
        Ok(())
    }

    /// Alinhamento de uma imagem.
    pub fn set_align(&mut self, id: BlockId, align: Align) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("align", align.as_str())?;
        self.commit();
        Ok(())
    }

    /// Tipo de um destaque.
    pub fn set_tone(&mut self, id: BlockId, tone: Tone) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("tone", tone.as_str())?;
        self.commit();
        Ok(())
    }

    /// Tamanho de título de um toggle: 1 a 3, ou 0 para o texto comum.
    pub fn set_toggle_level(&mut self, id: BlockId, level: u8) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("level", level.min(3) as i64)?;
        self.commit();
        Ok(())
    }

    /// Recolhe ou expande um toggle.
    pub fn set_collapsed(&mut self, id: BlockId, collapsed: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("collapsed", collapsed)?;
        self.commit();
        Ok(())
    }

    /// Blocos escondidos por um toggle recolhido acima deles, por índice.
    pub fn hidden_blocks(blocks: &[Block]) -> Vec<bool> {
        let mut hidden = Vec::with_capacity(blocks.len());
        let mut below: Option<(u8, Option<ColumnSlot>)> = None;
        for block in blocks {
            if let Some((level, column)) = below {
                if block.indent > level && block.column == column {
                    hidden.push(true);
                    continue;
                }
                below = None;
            }
            if block.kind == BlockKind::Toggle && block.collapsed {
                below = Some((block.indent, block.column));
            }
            hidden.push(false);
        }
        hidden
    }

    pub fn set_wrap(&mut self, id: BlockId, wrap: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("wrap", wrap)?;
        self.commit();
        Ok(())
    }

    pub fn set_lang(&mut self, id: BlockId, lang: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("lang", lang)?;
        self.commit();
        Ok(())
    }

    /// Indenta (`delta > 0`) ou desindenta. Um bloco fica no máximo um nível
    /// abaixo do anterior; o primeiro bloco não indenta. Devolve se mudou.
    pub fn indent(&mut self, id: BlockId, delta: i8) -> DocResult<bool> {
        let (index, map) = self.map_of(id)?;
        let current = self.block(id).map_or(0, |block| block.indent);
        let limit = if index == 0 {
            0
        } else {
            let column = self.block(id).and_then(|block| block.column);
            self.map_at(index - 1)
                .and_then(|map| Self::read(&map))
                .filter(|previous| previous.column == column)
                .map_or(0, |previous| (previous.indent + 1).min(MAX_INDENT))
        };
        let wanted = (current as i16 + delta as i16).clamp(0, limit.max(current) as i16) as u8;
        let wanted = if delta > 0 { wanted.min(limit) } else { wanted };
        if wanted == current {
            return Ok(false);
        }
        map.insert("indent", wanted as i64)?;
        self.commit();
        Ok(true)
    }

    /// Quebra o bloco em `at` (offset UTF-8): o texto depois do cursor vai para
    /// um bloco novo logo abaixo, do tipo [`BlockKind::next_kind`]. Quebrar no
    /// início de um bloco com texto empurra o bloco para baixo e deixa um vazio
    /// do mesmo tipo em cima. Devolve o id do bloco que fica com o cursor.
    pub fn split(&mut self, id: BlockId, at: usize) -> DocResult<BlockId> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let (index, map) = self.map_of(id)?;
        let at = floor_char_boundary(&block.text, at);

        if at == 0 && !block.text.is_empty() {
            let id = self.insert_raw(index, block.kind, block.indent, "")?;
            Self::write_slot(&self.map_of(id)?.1, block.column)?;
            if block.kind == BlockKind::Todo {
                // O bloco vazio de cima não herda o "feito".
                self.map_of(id)?.1.insert("checked", false)?;
            }
            self.commit();
            // O cursor continua no bloco original, agora uma linha abaixo.
            return Ok(block.id);
        }

        let tail = block.text[at..].to_string();
        let tail_spans = marks::slice(&block.spans, at..block.text.len());
        if !tail.is_empty() {
            Self::text_of(&map)?.delete_utf8(at, tail.len())?;
        }
        let kind = block.kind.next_kind();
        let new = self.insert_raw(index + 1, kind, block.indent, &tail)?;
        let (_, new_map) = self.map_of(new)?;
        Self::write_slot(&new_map, block.column)?;
        Self::apply_spans(&Self::text_of(&new_map)?, &tail_spans, 0)?;
        if block.kind == BlockKind::Code {
            // Enter dentro de código é quebra de linha; quem chama decide.
        }
        self.commit();
        Ok(new)
    }

    /// Junta o bloco ao anterior (Backspace no início). Divisórias antes dele
    /// são apagadas. Devolve o bloco que ficou com o texto e o offset onde o
    /// cursor deve ir, ou `None` se é o primeiro bloco.
    pub fn merge_with_previous(&mut self, id: BlockId) -> DocResult<Option<(BlockId, usize)>> {
        let (index, map) = self.map_of(id)?;
        if index == 0 {
            return Ok(None);
        }
        let previous_map = self.map_at(index - 1).ok_or(DocError::BlockNotFound(id))?;
        let previous = Self::read(&previous_map).ok_or(DocError::BlockNotFound(id))?;
        let current = Self::read(&map).ok_or(DocError::BlockNotFound(id))?;
        if previous.column != current.column {
            // O bloco de cima é de outra coluna: não junta. Vazio, o bloco some
            // (e com ele a coluna, se era o único).
            if !current.text.is_empty() || !current.kind.has_text() {
                return Ok(None);
            }
            self.list().delete(index, 1)?;
            self.normalize_columns()?;
            self.commit();
            return Ok(Some((previous.id, previous.text.len())));
        }
        if previous.kind.has_asset() {
            // Imagens e anexos não recebem o texto (nem somem com Backspace).
            return Ok(None);
        }
        if !previous.kind.has_text() {
            // Uma divisória não recebe texto: some, e o cursor fica onde está.
            self.list().delete(index - 1, 1)?;
            self.normalize_columns()?;
            self.commit();
            return Ok(Some((id, 0)));
        }

        let source = Self::text_of(&map)?;
        let text = source.to_string();
        let spans = marks::read_spans(&source);
        let target = Self::text_of(&previous_map)?;
        let offset = target.len_utf8();
        if !text.is_empty() {
            target.insert_utf8(offset, &text)?;
            // O texto colado herdaria marcas que crescem (como o negrito no fim
            // do bloco de cima): limpa e reaplica as dele.
            let joined = target.to_string();
            Self::clear_marks(&target, &joined, offset..offset + text.len())?;
            Self::apply_spans(&target, &spans, offset)?;
        }
        self.list().delete(index, 1)?;
        self.normalize_columns()?;
        self.commit();
        Ok(Some((previous.id, offset)))
    }

    /// Apaga o bloco. Uma página sempre tem pelo menos um bloco: apagar o
    /// último deixa um parágrafo vazio.
    pub fn delete(&mut self, id: BlockId) -> DocResult<()> {
        let (index, _) = self.map_of(id)?;
        self.list().delete(index, 1)?;
        if self.list().is_empty() {
            self.insert_raw(0, BlockKind::Paragraph, 0, "")?;
        }
        self.normalize_columns()?;
        self.commit();
        Ok(())
    }

    /// Move o bloco para a posição `to` (índice final na lista).
    pub fn move_block(&mut self, id: BlockId, to: usize) -> DocResult<()> {
        let (from, _) = self.map_of(id)?;
        let to = to.min(self.len() - 1);
        if from != to {
            self.list().mov(from, to)?;
            self.normalize_columns()?;
            self.commit();
        }
        Ok(())
    }

    /// O bloco e os que vêm logo abaixo com indentação maior (os filhos dele),
    /// como faixa de índices.
    pub fn subtree(&self, id: BlockId) -> Option<std::ops::Range<usize>> {
        let blocks = self.blocks();
        let start = blocks.iter().position(|block| block.id == id)?;
        let indent = blocks[start].indent;
        let column = blocks[start].column;
        let end = blocks[start + 1..]
            .iter()
            .position(|block| block.indent <= indent || block.column != column)
            .map_or(blocks.len(), |offset| start + 1 + offset);
        Some(start..end)
    }

    /// Move o bloco, com os filhos, para antes ou depois de `anchor` (arrastar).
    /// Antes: fica no nível de `anchor`. Depois: logo abaixo da linha de
    /// `anchor`, no nível do primeiro filho dele se tiver filhos. Devolve se
    /// algo mudou; soltar dentro de si mesmo não faz nada.
    pub fn move_with_children(
        &mut self,
        id: BlockId,
        anchor: BlockId,
        after: bool,
    ) -> DocResult<bool> {
        let blocks = self.blocks();
        let moving = self.subtree(id).ok_or(DocError::BlockNotFound(id))?;
        let anchor_index = self
            .index_of(anchor)
            .ok_or(DocError::BlockNotFound(anchor))?;
        if moving.contains(&anchor_index) {
            return Ok(false);
        }
        let anchor_block = &blocks[anchor_index];
        let new_indent = match blocks.get(anchor_index + 1) {
            Some(next)
                if after
                    && next.indent > anchor_block.indent
                    && next.column == anchor_block.column =>
            {
                next.indent
            }
            _ => anchor_block.indent,
        };
        // Soltar ao lado de um bloco de uma coluna põe o grupo nela.
        let slot = anchor_block.column;

        // Ordem desejada: tira o grupo e põe junto da âncora.
        let group: Vec<BlockId> = blocks[moving.clone()]
            .iter()
            .map(|block| block.id)
            .collect();
        let mut order: Vec<BlockId> = blocks
            .iter()
            .map(|block| block.id)
            .filter(|block| !group.contains(block))
            .collect();
        let at = order
            .iter()
            .position(|block| *block == anchor)
            .expect("âncora fora do grupo")
            + usize::from(after);
        order.splice(at..at, group.iter().copied());

        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let delta = new_indent as i16 - blocks[moving.start].indent as i16;
        let same_slot = blocks[moving.clone()]
            .iter()
            .all(|block| block.column == slot);
        if order == current && delta == 0 && same_slot {
            return Ok(false);
        }

        self.reorder(&current, &order)?;
        for block in &blocks[moving] {
            let (_, map) = self.map_of(block.id)?;
            if delta != 0 {
                let indent = (block.indent as i16 + delta).clamp(0, MAX_INDENT as i16);
                map.insert("indent", indent as i64)?;
            }
            if block.column != slot {
                Self::write_slot(&map, slot)?;
            }
        }
        self.normalize_columns()?;
        self.commit();
        Ok(true)
    }
}
