# Partial files are removed if the recipe fails
.DELETE_ON_ERROR:

VERBS=$(shell cat manifest.txt)
DB_ENTRIES=$(patsubst %,database/%.json,$(VERBS))
DRAFTS=$(patsubst %,drafts/%.json,$(VERBS))

.SECONDARY: $(DRAFTS)

.PHONY: all clean
all: $(DB_ENTRIES)

define generate
	codex exec \
		--model gpt-6-luna \
		-c 'model_reasoning_effort="low"' \
		--sandbox read-only \
		--ephemeral \
		--json \
		--output-schema "$(1)" \
		--output-last-message "$@" \
		'Your verb is "$(basename $(@F))".' \
		< "$(2)" \
		> "logs/$(basename $(@F)).jsonl"
endef

# Generation inputs are order-only so editing them leaves existing records reusable.
drafts/%se.json: | pronominal-schema.json pronominal-instructions.md logs/.dir
	$(call generate,pronominal-schema.json,pronominal-instructions.md)

drafts/%.json: | instructions.md schema.json drafts/.dir logs/.dir
	$(call generate,schema.json,instructions.md)

pronominal-schema.json: schema.json pronominal-extension.json | drafts/.dir
	jq --slurpfile extension "$(word 2,$^)" \
		'.properties += $$extension[0].properties | .required += $$extension[0].required' \
		"$<" > "$@"

pronominal-instructions.md: instructions.md pronominal.md | drafts/.dir
	cat $^ > "$@"

database/%se.json: drafts/%se.json | pronominal-schema.json validate.py database/.dir
	python3 validate.py "$<" pronominal-schema.json "$*se"
	cp "$<" "$@"
	rm -f "$<" # remove the draft after install

database/%.json: drafts/%.json | schema.json validate.py database/.dir
	python3 validate.py "$<" schema.json "$*"
	cp "$<" "$@"
	rm -f "$<" # remove the draft after install

%/.dir:
	mkdir -p $*
	touch $@

clean:
	rm -rf logs/
