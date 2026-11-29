.PHONY: install verbs trim

install: verbs
	cargo install --path .

verbs:
	$(MAKE) -C verbs all

trim:
	$(MAKE) -C verbs trim

clean:
	make -C verbs clean
