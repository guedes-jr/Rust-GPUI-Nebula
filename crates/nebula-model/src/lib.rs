//! Modelo de dados do Nebula, independente de interface.
//!
//! Fase 1: a árvore de páginas e suas operações. Os blocos (sobre Loro) chegam na
//! Fase 2; a persistência fica no crate `nebula-storage`.

mod page;

pub use page::{PageId, PageMeta, PageTree, Placement, TreeError, Uuid, now_millis};
