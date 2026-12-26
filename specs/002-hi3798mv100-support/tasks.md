---

description: "Task list for Hi3798MV100 set-top box support"
---

# Tasks: Hi3798MV100 Set-Top Box Support

**Input**: Design documents from `/specs/002-hi3798mv100-support/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/cli.md, quickstart.md

**Tests**: Required. The constitution (Principle IV) makes test-first mandatory.

**Organization**: Tasks are grouped by user story so that each story can be built and tested alone.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no unfinished dependencies)
- **[Story]**: The user story the task belongs to
- **HARDWARE**: Needs the user, the box and its cables

## Rules for every test task

- Run the tests and confirm that they fail because the behaviour is missing, before starting the
  implementation. A test that does not compile is not enough: add empty functions first.
- Keep the failing output in specs/002-hi3798mv100-support/test-evidence.md. It goes into the pull request.
- Unit tests live at the bottom of the source file they test, so a test task and its implementation task
  can name the same file.
- Tests never sleep through a real limit, use a port below 1024, or need anything beyond localhost.

---

## Phase 1: Setup

**Purpose**: Checks that run on every change, and a project that builds with its dependencies

- [X] T001 Write failing checks in tests/project.rs that CI runs fmt, clippy and tests for `main` on the declared Rust version
- [X] T002 Add the CI workflow in .github/workflows/ci.yml
- [X] T003 Add failing checks to tests/project.rs: the runtime dependencies in Cargo.toml are exactly `clap`, `serial2` and `serde_json`, and `serial2`'s `unix` feature is enabled only under dev-dependencies
- [X] T004 Add the dependencies from research.md R2 and R7 to Cargo.toml and update Cargo.lock; create src/lib.rs, the error type in src/error.rs, the `Transport` trait (data-model.md, Transport) in src/transport/mod.rs, and empty modules src/cli.rs, src/config.rs, src/device.rs, src/console.rs, src/actions.rs, src/transport/serial.rs and src/transport/telnet.rs

**Checkpoint**: `cargo test --locked` and clippy pass

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Connections, settings and the command line, plus the stand-ins that all tests use

**⚠️ CRITICAL**: No user story can begin until this phase is complete

### Tests and test tools

- [X] T005 [P] Add the scripted transport and fake clock for unit tests in src/transport/fake.rs, compiled only for tests: scripted data and silences, replies per command with echo and prompt, a record of everything sent with its time, and a failure if code waits past 120 fake seconds
- [X] T006 [P] Add a failing check to tests/project.rs that tests/fixtures/hi3798mv100_boot.log exists, contains the `CPU:` and `Starting kernel` lines, and that no file in tests/fixtures/ holds a MAC address with a non-zero vendor part
- [X] T007 [P] Write failing tests in src/config.rs for sizes (`64K`, `0x1b` = 27, `0b11`, overflow, junk), defaults, precedence, unknown keys, wrong types and an unreadable file
- [X] T008 [P] Write failing tests in src/transport/telnet.rs against a localhost listener: `FF` doubled and undoubled, also when split between reads; option requests refused and removed from the data; timeout; closed connection; endpoint parsing
- [X] T009 [P] Write failing tests in src/transport/serial.rs: parsing of `PORT[:BAUD[:DPS]]` including refusal of 1.5 stop bits, bytes `00`, `03` and `FF` unchanged over a pseudo-terminal pair, timeout, discarding input, and the `dialout` hint for missing permission
- [X] T010 Write failing tests in tests/cli.rs that run the binary: `--help` shows every setting with its default; status 2 without a connection, with both connections, without an action, with `--device camera`, an empty `--prompt` or `--console-timeout 0`; shortened options accepted; errors go to stderr as `Error: ...`

### Implementation

- [X] T011 [P] Copy hi3798mv100_boot.log from the Python project's tests/fixtures/ to tests/fixtures/hi3798mv100_boot.log, after checking that nothing in it identifies the box
- [X] T012 [P] Implement the single settings table, size parsing and settings file in src/config.rs, following data-model.md `Settings.net.device_ip`, `Settings.net.host_ip_mask`, `Settings.mem.start_addr`, `Settings.mem.alignment`, `Settings.mem.linux_size`, `Settings.mem.uboot_size` and `Settings.linux_console`
- [X] T013 [P] Implement serial over telnet in src/transport/telnet.rs (research.md R3)
- [X] T014 [P] Implement the serial port in src/transport/serial.rs (research.md R2)
- [X] T015 Implement the options of contracts/cli.md in src/cli.rs, generating the settings from the table in src/config.rs; print errors and set the exit status in src/main.rs; parse and connect in src/lib.rs (depends on T012, T013, T014)
- [X] T016 Create the simulated box in tests/common/mod.rs: a localhost telnet endpoint that plays a startup log, stops on Ctrl+C, echoes commands, answers from a table and records what it receives (depends on T011)

**Checkpoint**: The program connects and reports usage errors; no action works yet

---

## Phase 3: User Story 1 - Reach the bootloader console and read its variables (Priority: P1) 🎯 MVP

**Goal**: `printenv` stops the box's startup and prints the bootloader's variables

**Independent Test**: Replay the recorded startup log ending in the prompt and see the variables printed;
then hardware check H1

### Tests for User Story 1

- [X] T017 [P] [US1] Write failing tests in src/console.rs for reaching the prompt: after the recorded startup log; split between reads; after null bytes; with leftover input; not in the middle of a line or in an Android shell prompt; Ctrl+C at most 50 ms apart; extra prompts drained within 3 seconds; prompts from `--prompt`; an error at the time limit; for a console that is already ready, Ctrl+C and never a newline, for at most 5 seconds
- [X] T018 [US1] Write failing tests in src/console.rs for running a command: reply returned without echo or prompt; prompt split between reads; garbled echo; `Unknown command`; 60-second limit in silence and during endless output, followed by Ctrl+C (same file as T017)
- [X] T019 [P] [US1] Write failing tests in tests/cli.rs for `printenv` against the simulated box: with `--reset-cmd`, after pressing Enter, with `--no-fetch`, and with `--prompt`; only variables on stdout; closed keyboard input and a failing `--reset-cmd` reported as in contracts/cli.md. In src/lib.rs, with the fake transport: a chip line that arrives while `--reset-cmd` runs is kept, older input is dropped
- [X] T020 [P] [US1] Add a failing check to tests/project.rs that README.md exists and names every option and action shown by the program's `--help`

### Implementation for User Story 1

- [X] T021 [US1] Implement reaching the prompt in src/console.rs, following data-model.md `Console session.prompts`, `Console session.startup log` and its state diagram, and research.md R4
- [X] T022 [US1] Implement running commands and `printenv` in src/console.rs, with no public way to send free text (research.md R10)
- [X] T023 [US1] Implement the power-cycle request, `--reset-cmd` and `--no-fetch` in src/lib.rs, dropping old input at the moment given in research.md R4
- [X] T024 [US1] Implement the `printenv` action in src/actions.rs and connect it in src/cli.rs
- [X] T025 [US1] Write README.md: supported box, building, serial port access, connection options, settings and `printenv`
- [ ] T026 [US1] HARDWARE: Run step H1 of specs/002-hi3798mv100-support/quickstart.md for 10 power cycles and record the results, without the MAC address, in specs/002-hi3798mv100-support/research.md

**Checkpoint**: `printenv` works on the real box. **If T026 does not pass 10 out of 10, finish Story 2 and stop
before Story 3**

---

## Phase 4: User Story 2 - Find out why the console was not reached (Priority: P2)

**Goal**: Every failed attempt ends in time, with a cause and a next step

**Independent Test**: Replay silence, a log that continues into the operating system, and an unknown prompt;
then hardware check H2

### Tests for User Story 2

- [X] T027 [P] [US2] Write failing tests in src/console.rs for each console failure in contracts/cli.md: nothing received (also when only null bytes arrive); no known prompt, with the last 10 lines; `Starting kernel`, at once; Android or Linux shell prompt, without suggesting `--prompt`; the added advice with `--no-fetch`
- [X] T028 [P] [US2] Write failing tests in tests/cli.rs with a short `--console-timeout`: message on stderr, nothing on stdout, status 1, and an end within 5 seconds of the limit

### Implementation for User Story 2

- [X] T029 [US2] Implement the failure messages in src/console.rs
- [X] T030 [US2] Add a troubleshooting section to README.md
- [ ] T031 [US2] HARDWARE: Run step H2 of specs/002-hi3798mv100-support/quickstart.md and record the results in specs/002-hi3798mv100-support/research.md

**Checkpoint**: Stories 1 and 2 work on their own

---

## Phase 5: User Story 3 - Check the network and transfer data to and from memory (Priority: P3)

**Goal**: `ping`, `upload` and `download` work, and unsafe writes are refused

**Independent Test**: Upload a file to the simulated box, download it again and compare; then hardware checks
H3 and H4

### Tests for User Story 3

- [ ] T032 [P] [US3] Write failing tests in src/device.rs for the write check (both ends of the window, address overflow, empty, misaligned, overlapping) and the chip check (this chip in any letter case, another chip, no chip line)
- [ ] T033 [P] [US3] Write failing tests in src/tftp.rs for the server, using a localhost client, covering each fact in research.md R5: `blksize`, unknown options ignored, block numbers past 65535, extra empty block, resending only after a timeout, unknown file name, other addresses ignored, downloads larger than expected refused, stopping at once, and the three start failures in contracts/cli.md
- [ ] T034 [P] [US3] Write failing tests in src/console.rs for `setenv`, `ping` and `tftp`: `;` escaped; control characters and non-ASCII text refused; `#` extends the limit but retry marks do not; `TFTP error` reported at once. DONE for `setenv` and `ping`
- [ ] T035 [P] [US3] Add a TFTP client to the simulated box in tests/common/mod.rs that acts on `tftp` commands, holds the box's memory, and can lose packets or stop early
- [ ] T036 [US3] Write failing tests in tests/transfer.rs, through the library with a free TFTP port: upload and download of the same data are identical, including a size that fills its last block; an unconfirmed or short upload fails; a short download fails and leaves an existing destination unchanged; no `tftp` command when the server cannot start; another chip in the startup log is refused (depends on T035)
- [ ] T037 [P] [US3] Write failing tests in tests/cli.rs: `ping` success and failure; an unsafe upload, a missing file and `download_sf` with any arguments are refused without connecting. DONE for `ping`

### Implementation for User Story 3

- [ ] T038 [P] [US3] Implement the device facts and both checks in src/device.rs, following data-model.md `Device.Write window`, `Device.Write alignment` and `Device.Chip line in the startup log`
- [ ] T039 [P] [US3] Implement the server in src/tftp.rs (research.md R5)
- [ ] T040 [P] [US3] Implement `setenv`, `ping` and `tftp` in src/console.rs. DONE for `setenv` and `ping`
- [ ] T041 [US3] Implement `ping`, `upload`, `download` and the `download_sf` refusal in src/actions.rs, check writes before connecting in src/lib.rs, and add a Makefile target for each action (depends on T038, T039, T040). DONE for `ping`
- [ ] T042 [US3] Add the actions, the write window, the network setup and its undo steps to README.md. DONE for `ping`, the network setup and its undo steps
- [ ] T043 [US3] HARDWARE: Run steps H3, H4 and H6 of specs/002-hi3798mv100-support/quickstart.md and record the results in specs/002-hi3798mv100-support/research.md

**Checkpoint**: 5 of 5 transfers are identical on the real box, and Android still starts

---

## Phase 6: User Story 4 - Boot a custom Linux from memory (Priority: P4)

**Goal**: `boot` uploads a kernel and root filesystem over the network or the serial line and starts them

**Independent Test**: Boot the simulated box both ways and check the memory contents and kernel arguments; then
hardware check H5

### Tests for User Story 4

- [ ] T044 [P] [US4] Write failing tests in src/ymodem.rs, using the scripted transport, for each fact in research.md R6: CRC and checksum modes; block numbers wrapping at 256; repeat on `C` and `NAK`; one `C` ignored after the header; end acknowledged once or twice; closing header; cancel from the box; 60-second limit without an accepted block, followed by three `CAN` bytes
- [ ] T045 [P] [US4] Write failing tests in src/actions.rs for the boot layout in data-model.md, with and without `--upload-addr`, for images that do not fit, for a larger or smaller `--initrd-size`, and for the exact kernel arguments in contracts/cli.md
- [ ] T046 [P] [US4] Write failing tests in src/console.rs for `loady` (size confirmed, wrong or missing) and `bootm` (kernel output, prompt returned means failure, limit during endless output)
- [ ] T047 [P] [US4] Add a YMODEM receiver that behaves like the vendor's (research.md R6) and a `bootm` reply to the simulated box in tests/common/mod.rs
- [ ] T048 [US4] Write failing tests for `boot`: over TFTP in tests/transfer.rs, and over `--ymodem` with the real binary in tests/cli.rs, comparing the box's memory with the files; a failed upload stops before `bootm`; `--no-wait` (depends on T047)
- [ ] T049 [US4] Add a guard in tests/transfer.rs that runs every action and allows only the commands listed under Safety in contracts/cli.md. It passes at once if the design holds, so prove that it works by adding `saveenv` temporarily

### Implementation for User Story 4

- [ ] T050 [P] [US4] Implement the sender in src/ymodem.rs, using only the `Transport` trait
- [ ] T051 [US4] Implement `loady` and `bootm` in src/console.rs (depends on T050)
- [ ] T052 [US4] Implement the layout, kernel arguments and `boot` action in src/actions.rs, and its Makefile target, following data-model.md `Settings.mem.alignment` and `Settings.mem.linux_size` (depends on T051)
- [ ] T053 [US4] Add `boot` to README.md, including the serial option's duration and the unchecked load address
- [ ] T054 [US4] HARDWARE: With compatible images, run steps H5 and H6 of specs/002-hi3798mv100-support/quickstart.md and record the results in specs/002-hi3798mv100-support/research.md

**Checkpoint**: All four stories work

---

## Phase 7: Polish & Cross-Cutting Concerns

- [ ] T055 [P] Add a check to tests/cli.rs that the box commands from the Python project's README and quickstart that are in scope are accepted with only the program's name changed (SC-005)
- [ ] T056 [P] Add the differences from the Python version (research.md R13) to README.md
- [ ] T057 Run all commands under "Without hardware" in specs/002-hi3798mv100-support/quickstart.md, and compare every message in contracts/cli.md with the program
- [ ] T058 Write the pull request description from the kept failing output and the results in specs/002-hi3798mv100-support/research.md, stating that nothing here writes to persistent storage

---

## Phase 8: Makefile (added by clarification on 2026-12-27, FR-021)

- [X] T059 Write failing tests in tests/cli.rs: `make` lists a target for every action, passes on the connection, `RESET_CMD`, `NO_FETCH` and `ARGS`, keeps stdout clean and reports failures
- [X] T060 Add Makefile with the `printenv` target and development targets, and describe it in README.md

---

## Dependencies & Execution Order

- **Setup → Foundational → Story 1**: strictly in this order.
- **Story 2** needs Story 1's console code.
- **Story 3** needs Story 1, and T026 to have passed. It does not need Story 2.
- **Story 4** needs Story 3's uploads and write check.
- **Polish** needs the stories that are being delivered.
- Within a story: tests, then implementation, then README, then hardware.
- If each story becomes its own pull request, do T058 for each one.

### Limits on parallel work

`src/console.rs`, `src/actions.rs`, `tests/cli.rs`, `tests/project.rs` and `tests/common/mod.rs` are used by
several stories. Within one phase, [P] tasks touch different files. Across stories, work in order.

## Parallel Examples

```text
Foundational: T005, T006, T007, T008, T009   then   T011, T012, T013, T014
Story 1:      T017, T019, T020
Story 2:      T027, T028
Story 3:      T032, T033, T034, T035, T037   then   T038, T039, T040
Story 4:      T044, T045, T046, T047
```

## Implementation Strategy

1. **MVP**: Phases 1 to 3. `printenv` works on the real box, which proves the riskiest part.
2. Add Story 2, so that failures explain themselves.
3. Add Story 3 after T026 has passed, then Story 4.
4. Hardware tasks cannot be done by an agent alone. Leave them unchecked until the user reports results.
   Story 4 can be merged with T054 open only if the pull request and README say that `boot` is untested on
   the box.
