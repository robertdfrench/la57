.PHONY: restart logs

# Build first so a compiler error leaves the current server running.
# macOS has no setsid command. Start a new session before exec so the
# daemon outlives the calling terminal and keeps the same PID.
restart:
	cargo build --bin base --target-dir target
	@set -eu; \
	port="$${BASE_PORT:-4317}"; \
	url="http://127.0.0.1:$$port"; \
	bin="$$PWD/target/debug/base"; \
	mkdir -p data; touch data/server.log; chmod 600 data/server.log; \
	listener() { lsof -nP -t -iTCP@127.0.0.1:"$$port" -sTCP:LISTEN || true; }; \
	old=$$(listener); \
	if [ -n "$$old" ]; then \
		cmd=$$(ps -ww -p "$$old" -o args=); \
		case "$$cmd" in \
			target/debug/base|./target/debug/base) \
				lsof -a -p "$$old" -d cwd -Fn | grep -Fxq "n$$PWD" && cmd="$$bin" ;; \
		esac; \
		if [ "$$cmd" != "$$bin" ]; then \
			echo "Port $$port is occupied by another process (PID $$old)." >&2; exit 1; \
		fi; \
		echo "Stopping Base (PID $$old)"; \
		kill -TERM "$$old"; \
		for i in $$(seq 1 50); do \
			kill -0 "$$old" 2>/dev/null || break; \
			sleep 0.1; \
		done; \
		if kill -0 "$$old" 2>/dev/null; then echo "Base failed to stop." >&2; exit 1; fi; \
	fi; \
	python3 -c 'import os, sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])' "$$bin" </dev/null >>data/server.log 2>&1 & pid=$$!; \
	for i in $$(seq 1 50); do \
		kill -0 "$$pid" 2>/dev/null || break; \
		if curl --noproxy '*' -fs --max-time 1 "$$url/api/config" >/dev/null && [ "$$(listener)" = "$$pid" ]; then \
			echo "Base is ready at $$url (PID $$pid). Follow activity with make logs"; exit 0; \
		fi; \
		sleep 0.1; \
	done; \
	echo "Base failed to start. See data/server.log" >&2; \
	tail -n 10 data/server.log >&2; exit 1


logs:
	@mkdir -p data
	@touch data/server.log
	@tail -n 40 -F data/server.log | grep --line-buffered -v '^\[[^]]*\] GET /'

.PHONY: dictionary
dictionary:
	python3 scripts/build_dictionary.py
