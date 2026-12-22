MAKEFLAGS += -k
VERBS ?= $(shell cat manifest.txt)
PARTS := conjugations gerundo participle indicative.present indicative.preterite \
         indicative.imperfect indicative.future indicative.conditional \
         subjunctive.present subjunctive.imperfect
GENERATOR := target/debug/verbgen
BATCH ?= default

.PHONY: audit all tool discover test clean trim force
.PRECIOUS: database/%.json
all: $(addprefix generate-,$(VERBS))

tool:
	cargo build --quiet --locked --target-dir target

generate-%: tool
	@$(GENERATOR) build "$*"

database/%.json: force tool
	@$(GENERATOR) build "$*"

discover: tool
	@$(GENERATOR) discover "$(BATCH)"

audit: tool
	@$(GENERATOR) audit

test:
	cargo test --locked

clean:
	rm -rf logs/

trim:
	sh trim.sh $(PARTS)
