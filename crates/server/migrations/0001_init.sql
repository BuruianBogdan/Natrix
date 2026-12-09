-- Dispozitivele: identitate anonimă, fără conturi.
-- Ținem doar HASH-ul token-ului: dacă baza de date scapă, token-urile nu pot fi folosite.
CREATE TABLE devices (
    id           TEXT PRIMARY KEY,          -- public (îl văd ceilalți membri)
    token_hash   TEXT NOT NULL UNIQUE,      -- BLAKE3(token), hex
    name         TEXT NOT NULL,
    created_at   INTEGER NOT NULL,          -- ms de la epoch
    last_seen_at INTEGER NOT NULL
);

-- Istoricul camerelor. Starea LIVE (membri, host) stă doar în memorie.
CREATE TABLE rooms (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    code       TEXT NOT NULL,               -- poate fi refolosit după ce camera se închide
    created_by TEXT NOT NULL REFERENCES devices(id),
    created_at INTEGER NOT NULL,
    closed_at  INTEGER
);

CREATE INDEX rooms_code ON rooms(code);
