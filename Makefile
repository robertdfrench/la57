.PHONY: run install verbs trim clean audit

run: install
	la57

install:
	cargo install --locked --path .

verbs:
	$(MAKE) -C verbs all

audit:
	$(MAKE) -C verbs audit

trim:
	$(MAKE) -C verbs trim

clean:
	make -C verbs clean
