# Implementation Plan: Hi3798MV100 Set-Top Box Support

**Branch**: `002-hi3798mv100-support` | **Date**: 2026-12-27 | **Spec**: [spec.md](./spec.md)

**Note**: This template is filled in by the `/speckit-plan` command; its definition describes the execution workflow.

## Summary

Port the part of Python HiBurn that serves the Hi3798MV100 box: reach the Fastboot console, explain
failures, check the network, transfer to and from RAM, and boot Linux from RAM. IP cameras are left out.

The result is one synchronous Rust program with a small library behind it. A console client talks to
the device through a transport trait, so tests replay recorded output on a fake clock. TFTP, YMODEM and
the telnet layer are written here on top of the standard library. The reasons are in
[research.md](./research.md).

## Technical Context

**Language/Version**: Rust, edition 2024, `rust-version = "1.101"`

**Primary Dependencies**: `serial2` (serial port), `clap` (command line), `serde_json` (settings file)

**Storage**: N/A. Reads image files; writes only the file named by `download --dst`

**Testing**: `cargo test`, with no extra test crates. Fake transport and clock for unit tests; a
simulated box over TCP for running the real binary; a pseudo-terminal for the serial port

**Target Platform**: GNU/Linux hosts; the device is Hi3798MV100 with Fastboot 3.3.0

**Project Type**: Command-line tool (one package: library plus binary `hiburn-android-box`)

**Performance Goals**: Console within 30 seconds of power-on. While waiting, Ctrl+C at most 50 ms apart

**Constraints**: Never writes to the eMMC. Every wait has a limit. The automated tests need no hardware,
root or network beyond localhost

**Scale/Scope**: 5 working actions and 1 refusal; about 1500 lines of source, excluding tests

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Before research | After design |
|-----------|-----------------|--------------|
| I. Device Safety First | PASS: RAM only (FR-012); writes checked first (FR-009) | PASS: the client has no method that can write to storage, and a test checks every command sent (research R10) |
| II. CLI-First Automation | PASS | PASS: `--reset-cmd` replaces the prompt; one options table feeds the arguments, help and settings file (R7) |
| III. Transport & Protocol Abstraction | PASS | PASS: `Transport` trait; YMODEM uses only the trait; TFTP does not know about the console; actions use only the client |
| IV. Test-First (NON-NEGOTIABLE) | PASS: tasks must put failing tests first | PASS: the hardware steps are in the spec and [quickstart.md](./quickstart.md) before any code |
| V. Simplicity & Minimal Dependencies | PASS | PASS: 3 direct dependencies, justified in R2, R6 and R7; 12 crates in total |
| Technical Constraints | PASS: `rust-version` is declared | PASS: defaults can be overridden; `boot --ymodem` needs no root |
| Workflow | PASS: issue #2, matching branch | PASS, with one gap: CI does not exist yet, so this feature adds it before the first merge |

No violations, so Complexity Tracking is empty.

## Project Structure

### Documentation (this feature)

```text
specs/002-hi3798mv100-support/
├── spec.md
├── plan.md              # This file
├── research.md          # Decisions and evidence
├── data-model.md        # In-memory structures, rules and states
├── quickstart.md        # Validation without and with the box
├── contracts/cli.md     # Options, actions, messages, exit codes
├── checklists/requirements.md
└── tasks.md             # Created by /speckit-tasks
```

### Source Code (repository root)

```text
src/
├── main.rs              # Calls the library, prints the error, sets the exit code
├── lib.rs               # Order of a run: parse, check, connect, reach console, act
├── error.rs             # Error type with a user-facing message
├── cli.rs               # clap commands, built partly from the options table
├── config.rs            # Options table, settings file, precedence, size parsing
├── device.rs            # Hi3798MV100 facts, write checks, chip recognition
├── transport/
│   ├── mod.rs           # Transport trait
│   ├── fake.rs          # Scripted transport and clock, compiled only for tests
│   ├── serial.rs        # serial2
│   └── telnet.rs        # TCP with telnet escaping
├── console.rs           # U-Boot client: reach the prompt, run commands, read replies
├── tftp.rs              # Server for files held in memory
├── ymodem.rs            # Sender
└── actions.rs           # printenv, ping, download, upload, boot, download_sf refusal

tests/
├── common/mod.rs        # Simulated box: scripted console over TCP, TFTP client, YMODEM receiver
├── cli.rs               # Runs the real binary against the simulated box
├── transfer.rs          # Library runs that need a TFTP port other than 69
├── project.rs           # Checks on Cargo.toml, CI and README
└── fixtures/hi3798mv100_boot.log

.github/workflows/ci.yml # fmt, clippy, tests on the declared Rust version
Makefile                 # A target for each action, plus build, test and check
README.md
```

Unit tests, with the fake transport and clock, live beside the code they test.

**Structure Decision**: One package. The library exists so integration tests can choose the TFTP port:
U-Boot always uses port 69, so the program itself has no option for it.

## Delivery order

Each step leaves something usable and can be its own pull request, all from this spec.

1. Foundation: CI, error type, options, transports, simulated box.
2. Story 1 (`printenv`), then hardware check H1. **If the box cannot be interrupted reliably, stop here
   and finish Story 2 only.**
3. Story 2: failure messages.
4. Story 3: network, `upload`, `download`; hardware checks H2 to H4.
5. Story 4: `boot` over TFTP and YMODEM; hardware check H5, when images are available.

## Complexity Tracking

No constitution violations to justify.
