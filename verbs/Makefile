# Partial files are removed if the recipe fails
.DELETE_ON_ERROR:


TARGETS=$(patsubst %,database/%.json,$(shell cat manifest.txt))

all: $(TARGETS)

drafts/%.json: instructions.md schema.json | drafts/.dir logs/.dir
	codex exec \
		--model gpt-6-luna \
		-c 'model_reasoning_effort="low"' \
		--sandbox read-only \
		--ephemeral \
		--json \
		--output-schema schema.json \
		--output-last-message "$@" \
		'Your verb is "$*".' < instructions.md \
		> logs/$*.jsonl 

database/%.json: drafts/%.json schema.json | database/.dir
	python3 validate.py "$<" schema.json "$*"
	cp "$<" "$@"

%/.dir:
	mkdir -p $*
	touch $@

clean:
	rm -rf logs/
