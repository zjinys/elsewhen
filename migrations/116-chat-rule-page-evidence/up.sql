CREATE TABLE chat_rule_page_evidence (
    hit_id TEXT NOT NULL REFERENCES chat_rule_hits(id) ON DELETE CASCADE,
    start_char INTEGER NOT NULL CHECK(start_char >= 0),
    end_char INTEGER NOT NULL CHECK(end_char >= start_char),
    answer_end_char INTEGER NOT NULL CHECK(answer_end_char >= 0),
    applicable INTEGER NOT NULL CHECK(applicable IN (0,1)),
    confidence REAL CHECK(confidence BETWEEN 0 AND 1),
    PRIMARY KEY(hit_id,start_char)
);
