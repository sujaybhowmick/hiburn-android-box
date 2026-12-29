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
# Options of upload and download. Not taken from the environment
SRC =
DST =
ADDR =
SIZE =
# Options of boot. BOOT_ARGS are any others, YMODEM=1 uses the serial line
UIMAGE =
ROOTFS =
YMODEM =
BOOT_ARGS =

# Read by the shell, so quotes and spaces in them survive
export SERIAL TELNET RESET_CMD SRC DST ADDR SIZE UIMAGE ROOTFS

HIBURN = $(if $(filter-out 0,$(SUDO)),sudo) "$(BIN)" $(if $(TELNET),--serial-over-telnet "$$TELNET",--serial "$$SERIAL") \
	$(if $(RESET_CMD),--reset-cmd "$$RESET_CMD") $(if $(filter-out 0,$(NO_FETCH)),--no-fetch) $(ARGS)

# Otherwise "Entering directory" gets into the output when another make or `make -C` runs this one
MAKEFLAGS += --no-print-directory

.DEFAULT_GOAL := help
.PHONY: help printenv ping upload download boot build test check clean

help: ## List the targets
	@grep -hE '^[a-z_]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "} {printf "  make %-10s %s\n", $$1, $$2}'
	@echo
	@echo "Variables: SERIAL ($(SERIAL)), TELNET, RESET_CMD, NO_FETCH=1, SUDO=1, ARGS"
	@echo "For upload and download: SRC, ADDR, SIZE, DST (./dump). They also need SUDO=1"
	@echo "For boot: UIMAGE, ROOTFS, YMODEM=1 or SUDO=1, BOOT_ARGS"

# --- Actions ---

printenv: build ## Print U-Boot's variables
	@$(HIBURN) printenv

ping: build ## Check the network between the box and this computer
	@$(HIBURN) ping

upload: build ## Copy the file SRC to the box's memory at ADDR
	@$(HIBURN) upload $(if $(SRC),--src "$$SRC") $(if $(ADDR),--addr "$$ADDR")

download: build ## Copy SIZE bytes of the box's memory at ADDR to the file DST
	@$(HIBURN) download $(if $(ADDR),--addr "$$ADDR") $(if $(SIZE),--size "$$SIZE") $(if $(DST),--dst "$$DST")

boot: build ## Start the kernel UIMAGE with the root filesystem ROOTFS from memory
	@$(HIBURN) boot $(if $(UIMAGE),--uimage "$$UIMAGE") $(if $(ROOTFS),--rootfs "$$ROOTFS") \
		$(if $(filter-out 0,$(YMODEM)),--ymodem) $(BOOT_ARGS)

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
