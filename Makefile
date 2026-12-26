# Runs the program and the project's checks. `make` lists the targets.
#
# The connection and other options are variables, for example:
#   make printenv SERIAL=/dev/ttyUSB1:115200 ARGS="--verbose"

CARGO ?= cargo
BIN ?= target/release/hiburn-android-box

# Serial port, or TELNET=[HOST:]PORT for one that is shared over the network
SERIAL ?= /dev/ttyUSB0:115200
TELNET ?=
# Shell command that power cycles the box, instead of asking you to do it
RESET_CMD ?=
# 1 if the box is already at its U-Boot prompt
NO_FETCH ?=
# 1 to run the program with sudo. The build still runs as you
SUDO ?=
# Any other options that go before the action
ARGS ?=

# Read by the shell, so quotes and spaces in them survive
export SERIAL TELNET RESET_CMD

HIBURN = $(if $(filter-out 0,$(SUDO)),sudo) "$(BIN)" $(if $(TELNET),--serial-over-telnet "$$TELNET",--serial "$$SERIAL") \
	$(if $(RESET_CMD),--reset-cmd "$$RESET_CMD") $(if $(filter-out 0,$(NO_FETCH)),--no-fetch) $(ARGS)

# Otherwise "Entering directory" gets into the output when another make or `make -C` runs this one
MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help
.PHONY: help printenv ping build test check clean

help: ## List the targets
	@grep -hE '^[a-z_]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "} {printf "  make %-10s %s\n", $$1, $$2}'
	@echo
	@echo "Variables: SERIAL ($(SERIAL)), TELNET, RESET_CMD, NO_FETCH=1, SUDO=1, ARGS"

# --- Actions ---

printenv: build ## Print U-Boot's variables
	@$(HIBURN) printenv

ping: build ## Check the network between the box and this computer
	@$(HIBURN) ping

# --- Development ---

build: ## Build the program
	@command -v "$(CARGO)" >/dev/null || { \
		echo "$(CARGO) not found. If you used 'sudo make', run it as yourself: make printenv SUDO=1" >&2; exit 1; }
	@$(CARGO) build --release --locked --quiet

test: ## Run the tests
	$(CARGO) test --locked

check: ## Run everything that CI runs
	$(CARGO) fmt --check
	$(CARGO) clippy --all-targets --locked -- -D warnings
	$(CARGO) test --locked

clean: ## Remove build outputs
	$(CARGO) clean
