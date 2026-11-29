# Partial files are removed if the recipe fails
.DELETE_ON_ERROR:

# Keep building independent entries and report a failed batch if any fail.
MAKEFLAGS += -k

VERBS=$(shell cat manifest.txt)
DB_ENTRIES=$(patsubst %,database/%.json,$(VERBS))
DRAFTS=$(patsubst %,drafts/%.json,$(VERBS))
REVIEW_MODEL ?= gpt-6-sol

.SECONDARY: $(DRAFTS)

.PHONY: all clean trim
all: $(DB_ENTRIES)

define generate
	codex exec \
		--model gpt-6-luna \
		-c 'model_reasoning_effort="low"' \
		-c 'mcp_servers.starcrash.enabled=false' \
		--sandbox read-only \
		--ephemeral \
		--json \
		--output-schema "$(1)" \
		--output-last-message "$@" \
		'Your verb is "$(basename $(@F))".' \
		< "$(2)" \
		> "logs/$(basename $(@F)).jsonl"
endef

define review
	rm -f "logs/$(@F:.json=.review.json)"
	codex exec \
		--model "$(REVIEW_MODEL)" \
		-c 'model_reasoning_effort="medium"' \
		-c 'mcp_servers.starcrash.enabled=false' \
		--sandbox read-only \
		--ephemeral \
		--json \
		--output-schema review-schema.json \
		--output-last-message "logs/$(@F:.json=.review.json)" \
		"$$(cat review.md)" < "$<" \
		> "logs/$(@F:.json=.review.jsonl)"
	@jq -es 'length == 1 and (.[0] | type == "object" and keys == ["approved", "reason"] and .approved == true and (.reason | type == "string" and test("\\S")))' \
		"logs/$(@F:.json=.review.json)" > /dev/null || { \
		printf '%s\n' '$<: review did not approve this draft. See logs/$(@F:.json=.review.json) and logs/$(@F:.json=.review.jsonl).' >&2; \
		exit 1; \
	}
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

database/%se.json: drafts/%se.json | pronominal-schema.json validate.py review.md review-schema.json logs/.dir database/.dir
	python3 validate.py "$<" pronominal-schema.json "$*se"
	$(review)
	cp "$<" "$@"
	rm -f "$<" # remove the draft after install

database/%.json: drafts/%.json | schema.json validate.py review.md review-schema.json logs/.dir database/.dir
	python3 validate.py "$<" schema.json "$*"
	$(review)
	cp "$<" "$@"
	rm -f "$<" # remove the draft after install

%/.dir:
	mkdir -p $*
	touch $@

clean:
	rm -rf logs/

trim: manifest.txt
	python3 trim.py
