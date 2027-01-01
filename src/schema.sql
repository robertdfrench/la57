PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS entries (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    normalized TEXT NOT NULL,
    sense TEXT NOT NULL DEFAULT '',
    label TEXT NOT NULL DEFAULT '',
    meaning TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT '',
    UNIQUE(kind,normalized,sense)
);
CREATE TABLE IF NOT EXISTS links (
    parent INTEGER NOT NULL REFERENCES entries,
    child INTEGER NOT NULL REFERENCES entries,
    role TEXT NOT NULL CHECK(role IN ('part','grammar','base')),
    position INTEGER NOT NULL,
    PRIMARY KEY(parent,role,position),
    CHECK(parent <> child)
);
CREATE INDEX IF NOT EXISTS backlinks ON links(child,role,parent);
CREATE TABLE IF NOT EXISTS conjugations (
    verb INTEGER NOT NULL REFERENCES entries,
    form INTEGER NOT NULL REFERENCES entries,
    tense TEXT NOT NULL,
    person TEXT NOT NULL,
    PRIMARY KEY(verb,tense,person)
);
CREATE INDEX IF NOT EXISTS slots ON conjugations(form);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY,
    provider TEXT NOT NULL CHECK(provider IN ('local','codex','model')),
    title TEXT,
    body TEXT,
    label TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','completed','failed')),
    processed INTEGER NOT NULL DEFAULT 0,
    total INTEGER NOT NULL DEFAULT 0,
    entry_id INTEGER REFERENCES entries,
    created INTEGER,
    error TEXT,
    route TEXT,
    split INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS import_status ON imports(status,id);

CREATE TABLE IF NOT EXISTS english_terms (
    id INTEGER PRIMARY KEY,
    text TEXT NOT NULL,
    normalized TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS translations (
    english_id INTEGER NOT NULL REFERENCES english_terms ON DELETE CASCADE,
    entry_id INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    PRIMARY KEY(english_id,entry_id)
);
CREATE INDEX IF NOT EXISTS entry_translations ON translations(entry_id,english_id);

-- Retain validated batches only until their import commits.
CREATE TABLE IF NOT EXISTS import_batches (
    job_id INTEGER NOT NULL REFERENCES imports ON DELETE CASCADE,
    first_sentence INTEGER NOT NULL,
    analysis TEXT NOT NULL,
    PRIMARY KEY(job_id,first_sentence)
);

-- Aggregate counters only, including failed attempts and retries.
CREATE TABLE IF NOT EXISTS import_metrics (
    job_id INTEGER NOT NULL REFERENCES imports ON DELETE CASCADE,
    batch INTEGER NOT NULL,
    requests INTEGER NOT NULL,
    searches INTEGER NOT NULL,
    details INTEGER NOT NULL,
    misses INTEGER NOT NULL,
    web INTEGER NOT NULL,
    mcp_ms REAL NOT NULL,
    seconds REAL NOT NULL,
    output INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS metrics_by_job ON import_metrics(job_id,batch);

-- Each concurrent Codex pass and any fallback have separate usage totals.
-- NULL means unknown, including turns interrupted before usage was reported.
CREATE TABLE IF NOT EXISTS import_turns (
    job_id INTEGER NOT NULL REFERENCES imports ON DELETE CASCADE,
    batch INTEGER NOT NULL,
    model TEXT,
    input INTEGER,
    cached INTEGER,
    output INTEGER,
    estimated_credits REAL
);
CREATE INDEX IF NOT EXISTS turns_by_job ON import_turns(job_id,batch);

CREATE TABLE IF NOT EXISTS grammar_aliases (
    alias TEXT PRIMARY KEY,
    entry_id INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS grammar_usage (
    parent INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    rule INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    note TEXT NOT NULL,
    PRIMARY KEY(parent,rule)
);
CREATE TABLE IF NOT EXISTS conjugation_review (
    verb INTEGER NOT NULL,
    tense TEXT NOT NULL,
    person TEXT NOT NULL,
    PRIMARY KEY(verb,tense,person),
    FOREIGN KEY(verb,tense,person) REFERENCES conjugations ON DELETE CASCADE
);

-- Only record a successful analysis after committing the entire graph.
CREATE TABLE IF NOT EXISTS analyzed_sentences (
    sentence INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    route TEXT NOT NULL,
    PRIMARY KEY(sentence,route)
);

-- Editorial choices outlive automatic reclassification. A NULL canonical
-- override follows morphology, zero keeps a sense separate.
CREATE TABLE IF NOT EXISTS learning (
    id INTEGER PRIMARY KEY REFERENCES entries ON DELETE CASCADE,
    class TEXT NOT NULL DEFAULT '',
    inferred INTEGER REFERENCES entries,
    canonical INTEGER,
    merged INTEGER REFERENCES entries,
    family INTEGER GENERATED ALWAYS AS
        (coalesce(merged,nullif(coalesce(canonical,inferred),0))) STORED,
    construction TEXT NOT NULL DEFAULT '',
    pattern TEXT,
    local TEXT NOT NULL DEFAULT '{}',
    machine TEXT,
    overrides TEXT NOT NULL DEFAULT '{}',
    notes TEXT NOT NULL DEFAULT '',
    revision INTEGER NOT NULL DEFAULT 0,
    CHECK (family IS NULL OR family<>id)
);
CREATE INDEX IF NOT EXISTS learning_family ON learning(family);
CREATE TABLE IF NOT EXISTS reviews (
    id INTEGER PRIMARY KEY,
    entry INTEGER NOT NULL REFERENCES entries,
    reviewer TEXT NOT NULL,
    changed TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    previous TEXT NOT NULL,
    current TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS entry_reviews ON reviews(entry,id);
CREATE TABLE IF NOT EXISTS assessments (
    entry INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    task TEXT NOT NULL,
    version TEXT NOT NULL,
    input TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'queued',
    model TEXT, answer TEXT, error TEXT, usage TEXT,
    updated TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(entry,task,version,input)
);
CREATE INDEX IF NOT EXISTS assessment_queue ON assessments(state,task);
CREATE TABLE IF NOT EXISTS corpus (
    id INTEGER PRIMARY KEY REFERENCES entries ON DELETE CASCADE,
    occurrences INTEGER NOT NULL,
    sentences INTEGER NOT NULL,
    documents INTEGER NOT NULL,
    expressions INTEGER NOT NULL,
    constituents INTEGER NOT NULL,
    words INTEGER NOT NULL
);
CREATE VIEW IF NOT EXISTS learning_values AS
    WITH effective AS (
        SELECT id,class,family,merged,kind='expression' AS expression,
            (kind IN ('word','verb') AND class='') AS included,
            CASE WHEN kind IN ('word','verb') AND class='' THEN '{}'
                 WHEN kind='expression' THEN json_patch('{}',json_object('nonobvious',
                   coalesce(json_extract(overrides,'$.nonobvious'),json_extract(machine,'$.nonobvious'),json_extract(local,'$.nonobvious'))))
                 ELSE json_patch(coalesce(machine,local),overrides) END AS ratings
        FROM learning JOIN entries USING(id))
    SELECT *, CASE WHEN included THEN 100
        WHEN expression THEN json_extract(ratings,'$.nonobvious')
        ELSE CAST(round((30*json_extract(ratings,'$.reuse')
        +25*json_extract(ratings,'$.nonobvious')
        +20*json_extract(ratings,'$.production')
        +15*json_extract(ratings,'$.frequency')
        +10*json_extract(ratings,'$.grammar'))/100.0) AS INTEGER) END AS score
    FROM effective;

CREATE TRIGGER IF NOT EXISTS invalidate_assessment AFTER UPDATE OF text,meaning ON entries
WHEN old.text<>new.text OR old.meaning<>new.meaning
BEGIN
    UPDATE learning SET machine=NULL WHERE id=new.id;
END;

-- Byte ranges in the original UTF-8 sentence. Replacements are suggestions only.
CREATE TABLE IF NOT EXISTS source_issues (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sentence INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    start_byte INTEGER NOT NULL CHECK(start_byte >= 0),
    end_byte INTEGER NOT NULL CHECK(end_byte > start_byte),
    reason TEXT NOT NULL CHECK(length(trim(reason)) > 0),
    correction TEXT NOT NULL DEFAULT '',
    automatic INTEGER NOT NULL DEFAULT 0,
    UNIQUE(sentence,start_byte)
);

-- Frozen answer challenges. A single web worker appends the result to the
-- disputed entry's notes, independently of grading and learning values.
CREATE TABLE IF NOT EXISTS answer_disputes (
    attempt TEXT PRIMARY KEY,
    entry INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    input TEXT NOT NULL,
    created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    judgment TEXT,
    error TEXT
);

CREATE INDEX IF NOT EXISTS pending_disputes ON answer_disputes(entry) WHERE judgment IS NULL;

-- Practice wording is scoped to a single sentence and scheduling key.
-- Keep the source snapshot so later library edits can invalidate a correction.
CREATE TABLE IF NOT EXISTS repaso_edits (
    key TEXT NOT NULL,
    sentence INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    original TEXT NOT NULL,
    updated TEXT NOT NULL,
    PRIMARY KEY(key,sentence)
);

-- A dispute can have a model judgment and still need a human decision.
CREATE TABLE IF NOT EXISTS repaso_escalations (
    attempt TEXT PRIMARY KEY REFERENCES answer_disputes ON DELETE CASCADE,
    resolved TEXT
);

-- A human decision applies only to this entry in this sentence. A null
-- prompt explicitly excludes the example. Keep the wording for validation.
CREATE TABLE IF NOT EXISTS repaso_human_reviews (
    sentence INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    entry INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    front TEXT NOT NULL,
    translation TEXT NOT NULL,
    target TEXT NOT NULL,
    start_byte INTEGER NOT NULL,
    prompt INTEGER REFERENCES english_terms(id),
    answer TEXT NOT NULL,
    reviewed TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(sentence,entry)
);
CREATE INDEX IF NOT EXISTS repaso_human_prompts ON repaso_human_reviews(prompt);

-- One model attempt per current sentence/entry snapshot. A null prompt
-- leaves the item in the human inbox. Never count it as an exclusion.
CREATE TABLE IF NOT EXISTS repaso_model_reviews (
    sentence INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    entry INTEGER NOT NULL REFERENCES entries ON DELETE CASCADE,
    input TEXT NOT NULL,
    model TEXT NOT NULL,
    explanation TEXT NOT NULL,
    prompt INTEGER REFERENCES english_terms(id),
    answer TEXT NOT NULL,
    reviewed TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(sentence,entry)
);
CREATE INDEX IF NOT EXISTS repaso_model_prompts ON repaso_model_reviews(prompt);
