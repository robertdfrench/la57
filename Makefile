.PHONY: install verbs

install: verbs
	cargo install --path .

verbs:
	$(MAKE) -C verbs all

clean:
	make -C verbs clean
