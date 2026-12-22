.PHONY: install verbs trim

run: install
	srmeeseeks

install: verbs
	cargo install --locked --path .

verbs:
	$(MAKE) -C verbs all

trim:
	$(MAKE) -C verbs trim

clean:
	make -C verbs clean
