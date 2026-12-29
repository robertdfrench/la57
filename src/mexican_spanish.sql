-- Retire only automatic entries that have no other use. A spelling such
-- as sé can be shared by a removed slot and a retained one.
CREATE TEMP TABLE retired_forms AS
SELECT DISTINCT form AS id FROM conjugations WHERE person IN ('vos','vosotros');

DELETE FROM conjugations WHERE person IN ('vos','vosotros');

DELETE FROM retired_forms WHERE id IN (SELECT form FROM conjugations)
    OR id IN (SELECT child FROM links)
    OR id IN (SELECT parent FROM links WHERE role <> 'base')
    OR id IN (SELECT id FROM entries WHERE kind <> 'form'
                                     OR meaning <> '' OR note <> '' OR label <> '');

DELETE FROM links WHERE parent IN (SELECT id FROM retired_forms);
DELETE FROM entries WHERE id IN (SELECT id FROM retired_forms);
DROP TABLE retired_forms;

-- Match the original demo text exactly so custom notes are untouched.
UPDATE entries SET meaning = 'Me, te, le, nos and les indicate who receives or experiences something. Use les for ustedes.'
WHERE kind = 'grammar' AND normalized = 'indirect object pronouns'
  AND meaning = 'Me, te, le, nos, os and les indicate who receives or experiences something.';

UPDATE entries SET note = 'Literally “fried potatoes.” In Mexico, papas a la francesa also means French fries.'
WHERE kind = 'expression' AND normalized = 'papas fritas'
  AND note = 'Literally “fried potatoes.” In Spain you’ll often hear patatas fritas.';

UPDATE entries SET note = 'Feminine plural definite article. Mexican Spanish uses the definite article when talking about a whole category, such as French fries in general.'
WHERE kind = 'word' AND normalized = 'las'
  AND note = 'Feminine plural definite article. Spanish uses the definite article when talking about a whole category, such as French fries in general.';

PRAGMA user_version = 1;
