//! O schema do workspace, em migrações aplicadas em ordem.

/// Migrações em ordem. A posição + 1 é a versão em `PRAGMA user_version`.
pub(crate) const MIGRATIONS: &[&str] = &[
    // 1: árvore de páginas.
    "CREATE TABLE pages (
        id         BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
        parent     BLOB REFERENCES pages(id) DEFERRABLE INITIALLY DEFERRED,
        position   INTEGER NOT NULL,
        title      TEXT NOT NULL DEFAULT '',
        icon       TEXT,
        favorite   INTEGER NOT NULL DEFAULT 0,
        trashed    INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX pages_by_parent ON pages(parent, position);",
    // 2: configurações e estado da sessão (abas abertas etc.).
    "CREATE TABLE settings (
        key   TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) WITHOUT ROWID;",
    // 3: conteúdo das páginas (snapshot Loro) e o texto puro, para a busca.
    "CREATE TABLE page_content (
        page_id    BLOB PRIMARY KEY NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        snapshot   BLOB NOT NULL,
        plain_text TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL
    ) WITHOUT ROWID;",
    // 4: busca (FTS5, sem acentos), links entre páginas e capa. Triggers
    // mantêm o índice igual a pages e page_content.
    "CREATE VIRTUAL TABLE page_search USING fts5(
        page_id UNINDEXED, title, body,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    INSERT INTO page_search (page_id, title, body)
        SELECT p.id, p.title, COALESCE(c.plain_text, '')
        FROM pages p LEFT JOIN page_content c ON c.page_id = p.id;
    CREATE TRIGGER pages_search_insert AFTER INSERT ON pages BEGIN
        INSERT INTO page_search (page_id, title, body) VALUES (new.id, new.title, '');
    END;
    CREATE TRIGGER pages_search_title AFTER UPDATE OF title ON pages BEGIN
        UPDATE page_search SET title = new.title WHERE page_id = new.id;
    END;
    CREATE TRIGGER pages_search_delete AFTER DELETE ON pages BEGIN
        DELETE FROM page_search WHERE page_id = old.id;
    END;
    CREATE TRIGGER content_search_insert AFTER INSERT ON page_content BEGIN
        UPDATE page_search SET body = new.plain_text WHERE page_id = new.page_id;
    END;
    CREATE TRIGGER content_search_update AFTER UPDATE OF plain_text ON page_content BEGIN
        UPDATE page_search SET body = new.plain_text WHERE page_id = new.page_id;
    END;
    CREATE TABLE page_links (
        source BLOB NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        target BLOB NOT NULL,
        PRIMARY KEY (source, target)
    ) WITHOUT ROWID;
    CREATE INDEX page_links_by_target ON page_links(target);
    ALTER TABLE pages ADD COLUMN cover TEXT;",
    // 5: busca por trechos (trigramas, sem acentos nem maiúsculas). Acha
    // pedaços de palavras e de código que a busca por palavras não acha:
    // `Store` em `AssetStore`, `snake_case`, `::new`, `--release`. Mantida
    // pelos mesmos eventos da busca da migração 4.
    "CREATE VIRTUAL TABLE page_search_trigram USING fts5(
        page_id UNINDEXED, title, body,
        tokenize = 'trigram remove_diacritics 1'
    );
    INSERT INTO page_search_trigram (page_id, title, body)
        SELECT page_id, title, body FROM page_search;
    CREATE TRIGGER pages_trigram_insert AFTER INSERT ON pages BEGIN
        INSERT INTO page_search_trigram (page_id, title, body) VALUES (new.id, new.title, '');
    END;
    CREATE TRIGGER pages_trigram_title AFTER UPDATE OF title ON pages BEGIN
        UPDATE page_search_trigram SET title = new.title WHERE page_id = new.id;
    END;
    CREATE TRIGGER pages_trigram_delete AFTER DELETE ON pages BEGIN
        DELETE FROM page_search_trigram WHERE page_id = old.id;
    END;
    CREATE TRIGGER content_trigram_insert AFTER INSERT ON page_content BEGIN
        UPDATE page_search_trigram SET body = new.plain_text WHERE page_id = new.page_id;
    END;
    CREATE TRIGGER content_trigram_update AFTER UPDATE OF plain_text ON page_content BEGIN
        UPDATE page_search_trigram SET body = new.plain_text WHERE page_id = new.page_id;
    END;",
    // 6: histórico das páginas (cada versão são poucos bytes: aponta para um
    // ponto do histórico que já está no snapshot), o estado da sincronização,
    // as páginas excluídas (para excluir nos outros dispositivos) e as cópias
    // compartilhadas.
    "CREATE TABLE page_versions (
        page_id    BLOB NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        saved_at   INTEGER NOT NULL,
        reason     TEXT NOT NULL DEFAULT '',
        version    BLOB NOT NULL,
        PRIMARY KEY (page_id, saved_at)
    ) WITHOUT ROWID;
    CREATE TABLE page_sync (
        page_id   BLOB PRIMARY KEY NOT NULL,
        remote_id TEXT NOT NULL,
        checksum  TEXT NOT NULL,
        local     TEXT NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE deleted_pages (
        page_id    BLOB PRIMARY KEY NOT NULL,
        deleted_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE page_shares (
        page_id   BLOB PRIMARY KEY NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        file_id   TEXT NOT NULL,
        link      TEXT NOT NULL,
        audience  TEXT NOT NULL,
        shared_at INTEGER NOT NULL
    ) WITHOUT ROWID;",
];
