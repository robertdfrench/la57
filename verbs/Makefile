# Partial files are removed if the recipe fails
.DELETE_ON_ERROR:


TARGETS=$(patsubst %,database/%.json,$(shell cat manifest.txt))

.PHONY: all validate clean
all: $(TARGETS)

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
drafts/%se.json: | drafts/.pronominal-schema.json drafts/.pronominal-instructions.md logs/.dir
	$(call generate,drafts/.pronominal-schema.json,drafts/.pronominal-instructions.md)

drafts/%.json: | instructions.md schema.json drafts/.dir logs/.dir
	$(call generate,schema.json,instructions.md)

drafts/.pronominal-schema.json: schema.json pronominal_schema.py | drafts/.dir
	python3 pronominal_schema.py "$<" "$@"

drafts/.pronominal-instructions.md: instructions.md pronominal.md | drafts/.dir
	cat $^ > "$@"

database/%se.json: drafts/%se.json | drafts/.pronominal-schema.json validate.py database/.dir
	python3 validate.py "$<" drafts/.pronominal-schema.json "$*se"
	cp "$<" "$@"

database/%.json: drafts/%.json | schema.json validate.py database/.dir
	python3 validate.py "$<" schema.json "$*"
	cp "$<" "$@"

validate: drafts/.pronominal-schema.json
	@status=0; for file in $(TARGETS); do \
		verb=$${file##*/}; verb=$${verb%.json}; \
		case "$$verb" in *se) schema="$<";; *) schema=schema.json;; esac; \
		python3 validate.py "$$file" "$$schema" "$$verb" || status=1; \
	done; exit "$$status"

%/.dir:
	mkdir -p $*
	touch $@

clean:
	rm -rf logs/
