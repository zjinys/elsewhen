ALTER TABLE sync_member_keys ADD COLUMN source_proof BLOB;
UPDATE sync_member_keys SET source_proof=(SELECT signed_roster FROM sync_authority WHERE singleton=1);
