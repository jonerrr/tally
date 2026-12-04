CREATE TABLE IF NOT EXISTS state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    device_id TEXT,
    catalog_origin TEXT,
    catalog_imported INTEGER NOT NULL DEFAULT 0,
    guide_revision TEXT,
    guide_updated_at INTEGER,
    guide_refresh_failed INTEGER NOT NULL DEFAULT 0,
    guide_has_programmes INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS source_channels (
    id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    group_key TEXT NOT NULL,
    tvg_id TEXT NOT NULL,
    logo TEXT,
    stream_url TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS source_channels_position ON source_channels (position);

CREATE TABLE IF NOT EXISTS guide_channels (
    guide_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    id_key TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS guide_channels_name_key ON guide_channels (name_key);

CREATE TABLE IF NOT EXISTS guide_programmes (
    guide_id TEXT NOT NULL,
    start INTEGER NOT NULL,
    stop INTEGER NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY (guide_id, start, stop)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS unpublished_channels (
    position INTEGER NOT NULL,
    channel_id TEXT PRIMARY KEY,
    number TEXT NOT NULL UNIQUE,
    name_override TEXT,
    original_name TEXT NOT NULL,
    guide_override TEXT,
    category TEXT,
    event_slot INTEGER NOT NULL DEFAULT 0
);
