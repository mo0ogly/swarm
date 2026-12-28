-- RED_01 synthetic receiver. One row in effect IS the business effect.
-- The only test principal with DDL/administrative access is the fixture owner.
PRAGMA foreign_keys = ON;
CREATE TABLE operation (
    intent TEXT PRIMARY KEY NOT NULL,
    terms TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 1 CHECK (generation IN (1, 2)),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
);
CREATE TABLE effect (
    intent TEXT PRIMARY KEY NOT NULL REFERENCES operation(intent),
    terms TEXT NOT NULL,
    generation INTEGER NOT NULL,
    receipt TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16))))
);
-- Closing a generation and checking its history use this same durable database.
-- The initial admission is never manufactured from an empty or missing snapshot.
CREATE VIEW close_original AS SELECT intent, terms FROM operation WHERE 0;
CREATE TRIGGER close_original_only INSTEAD OF INSERT ON close_original BEGIN
    SELECT CASE WHEN NOT EXISTS (
        SELECT 1 FROM operation WHERE intent = NEW.intent AND terms = NEW.terms
    ) THEN RAISE(ABORT, 'unknown binding') END;
    UPDATE operation SET generation = 2 WHERE intent = NEW.intent AND generation = 1;
END;
-- The caller submits an actual delivery, including any delayed original.
CREATE VIEW delivery AS SELECT intent, terms, generation FROM effect WHERE 0;
CREATE TRIGGER deliver_once INSTEAD OF INSERT ON delivery BEGIN
    SELECT CASE WHEN NOT EXISTS (
        SELECT 1 FROM operation WHERE intent = NEW.intent AND terms = NEW.terms
          AND generation = NEW.generation AND active = 1
    ) THEN RAISE(ABORT, 'delivery not admitted') END;
    INSERT INTO effect(intent, terms, generation)
        VALUES (NEW.intent, NEW.terms, NEW.generation)
        ON CONFLICT(intent) DO NOTHING;
END;
