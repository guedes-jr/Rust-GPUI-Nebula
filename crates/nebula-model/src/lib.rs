//! Modelo de dados do Nebula, independente de interface.
//!
//! - [`PageTree`]: a árvore de páginas e suas operações.
//! - [`PageDoc`]: o conteúdo de uma página, uma lista de blocos sobre Loro.
//!
//! A persistência fica no crate `nebula-storage`.

mod block;
pub mod code;
pub mod fuzzy;
pub mod markdown;
mod marks;
mod page;
pub mod templates;

pub use block::{
    Align, AssetInfo, Block, BlockId, BlockKind, DocError, DocResult, MAX_INDENT, MIN_IMAGE_WIDTH,
    PageDoc, markdown_shortcut,
};
pub use marks::{InlineShortcut, Mark, Marks, Span, covers, inline_shortcut, marks_at};

pub use page::{
    PAGE_LINK_PREFIX, PageId, PageMeta, PageTree, Placement, TreeError, Uuid, now_millis,
    page_link, parse_page_link,
};
