.DELETE_ON_ERROR:
MAKEFLAGS += -k

VERBS := $(shell cat manifest.txt)
PARTS := conjugations \
		gerundo \
		participle \
		indicative.present \
		indicative.preterite \
		indicative.imperfect \
		indicative.future \
		indicative.conditional \
		subjunctive.present \
		subjunctive.imperfect
STEMS := $(foreach verb,$(VERBS),$(addprefix $(verb)/,$(PARTS)))
GENERATION_MODEL ?= gpt-6-luna
REVIEW_MODEL ?= gpt-6-sol
CODEX = codex exec -c 'mcp_servers.starcrash.enabled=false' --sandbox read-only --ephemeral --json

.PHONY: all clean trim
all: $(addprefix database/,$(addsuffix .json,$(STEMS)))

# Keep generated intermediates and verdicts for inspection.
.SECONDARY: $(foreach suffix,.context.json .schema.json .md .json .review.md .approved.json,\
              $(addprefix drafts/,$(addsuffix $(suffix),$(STEMS)))) \
            $(foreach suffix,.raw.json .schema-check.json .table-check.json .review.json .approval.json,\
              $(addprefix logs/,$(addsuffix $(suffix),$(STEMS))))

# Migrated parts already exist and have no approval artifacts to rebuild from.
MIGRATED := $(filter-out $(patsubst drafts/%.approved.json,database/%.json,$(wildcard drafts/*/*.approved.json)),\
                         $(wildcard database/*/*.json))
ifneq ($(strip $(MIGRATED)),)
$(MIGRATED): ;
endif

drafts/%.schema.json: schema.json pronominal-extension.json parts.jq
	@mkdir -p "$(@D)"
	jq -e -L . \
		--arg verb "$(notdir $(@D))" \
		--arg part "$(patsubst %.schema.json,%,$(@F))" \
		--slurpfile extension pronominal-extension.json \
		'include "parts"; part_schema($$verb; $$part; $$extension[0])' "$<" > "$@"

# Every exercise context depends on its verb's approved conjugation table.
define context_rule
drafts/%/$(1).context.json: database/%/conjugations.json parts.jq
	@mkdir -p "$$(@D)"
	jq -e -L . --arg part "$(1)" 'include "parts"; {english, forms: answers($$$$part)}' "$$<" > "$$@"
endef
$(foreach part,$(filter-out conjugations,$(PARTS)),$(eval $(call context_rule,$(part))))

drafts/%/conjugations.md: prompts/conjugations.md
	@mkdir -p "$(@D)"
	sed -e 's|@VERB@|$(notdir $(@D))|g' "$<" > "$@"

drafts/%.md: prompts/examples.md drafts/%.context.json
	@mkdir -p "$(@D)"
	sed \
		-e 's|@VERB@|$(notdir $(@D))|g' \
		-e 's|@PART@|$(basename $(@F))|g' \
		"$<" > "$@"

logs/%.raw.json: drafts/%.md drafts/%.schema.json
	@mkdir -p "$(@D)"
	$(CODEX) \
		--model "$(GENERATION_MODEL)" \
		-c 'model_reasoning_effort="low"' \
		--output-schema "drafts/$*.schema.json" \
		--output-last-message "$@" \
		- < "$<" > "logs/$*.generate.jsonl" 2>&1

logs/%.schema-check.json: logs/%.raw.json drafts/%.schema.json parts.jq
	jq -es -L . \
		--slurpfile schema "drafts/$*.schema.json" \
		'include "parts"; one | check($$schema[0]; $$schema[0]["$$defs"]; "root")' \
		"$<" > "$@" 2> "logs/$*.schema-check.log"

logs/%/conjugations.table-check.json: logs/%/conjugations.schema-check.json parts.jq
	jq -e -L . \
		--arg verb "$*" \
		'include "parts"; check_table($$verb)' \
		"$<" > "$@" 2> "logs/$*/conjugations.table-check.log"

logs/%.table-check.json: logs/%.schema-check.json drafts/%.context.json parts.jq
	jq -e -L . \
		--slurpfile context "drafts/$*.context.json" \
		'include "parts"; blank_examples($$context[0].forms)' \
		"$<" > "$@" 2> "logs/$*.table-check.log"

drafts/%.json: logs/%.table-check.json
	@mkdir -p "$(@D)"
	cp "$<" "$@"

drafts/%/conjugations.review.md: review.md prompts/review-conjugations.md drafts/%/conjugations.json
	sed \
		-e 's|@VERB@|$(notdir $(@D))|g' \
		review.md prompts/review-conjugations.md > "$@"

drafts/%.review.md: review.md prompts/review-examples.md drafts/%.json drafts/%.context.json
	sed \
		-e 's|@VERB@|$(notdir $(@D))|g' \
		-e 's|@PART@|$(*F)|g' \
		review.md prompts/review-examples.md > "$@"

logs/%.review.json: drafts/%.review.md review-schema.json
	@mkdir -p "$(@D)"
	$(CODEX) \
		--model "$(REVIEW_MODEL)" \
		-c 'model_reasoning_effort="medium"' \
		--output-schema review-schema.json \
		--output-last-message "$@" \
		- < "$<" > "logs/$*.review.jsonl" 2>&1

logs/%.approval.json: logs/%.review.json parts.jq
	jq -es -L . \
		'include "parts"; one | check_approval' \
		"$<" > "$@"

drafts/%.approved.json: drafts/%.json logs/%.approval.json
	cp "$<" "$@"

define install_rule
database/%/$(1).json: drafts/%/$(1).approved.json
	@mkdir -p "$$(@D)"
	cp "$$<" "$$@"
endef
$(foreach part,$(PARTS),$(eval $(call install_rule,$(part))))

clean:
	rm -rf logs/

trim: manifest.txt
	sh trim.sh $(PARTS)
