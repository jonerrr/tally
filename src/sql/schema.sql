CREATE TABLE IF NOT EXISTS state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    device_id TEXT,
    catalog_imported INTEGER NOT NULL DEFAULT 0,
    guide_revision TEXT,
    guide_has_programmes INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS source_channels (
    id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL,
    name_key TEXT NOT NULL,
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

CREATE TABLE IF NOT EXISTS unpublished_groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    pool_slots INTEGER,
    filter_mode TEXT CHECK (filter_mode IN ('include', 'exclude')),
    rules TEXT,
    deduplicate INTEGER CHECK (deduplicate IN (0, 1)),
    start_number INTEGER NOT NULL UNIQUE CHECK (start_number >= 1),
    CHECK ((pool_slots IS NULL AND filter_mode IS NULL AND rules IS NULL AND deduplicate IS NULL) OR
           (pool_slots IS NOT NULL AND pool_slots BETWEEN 1 AND 256 AND filter_mode IS NOT NULL AND rules IS NOT NULL AND deduplicate IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS unpublished_entries (
    channel_id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES unpublished_groups(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name_override TEXT,
    original_name TEXT NOT NULL,
    guide_override TEXT,
    category TEXT
);

CREATE INDEX IF NOT EXISTS unpublished_entries_group_position
    ON unpublished_entries (group_id, position);
