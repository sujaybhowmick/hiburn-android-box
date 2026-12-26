# HiBurn Android Box Constitution

HiBurn Android Box is a Rust command-line tool that automates deploying custom firmware (Kernel &
RootFS images) onto HiSilicon-based devices via the U-Boot console. It is a rewrite of the Python 3
implementation of HiBurn, part of the OpenHisiIpCam project.

## Core Principles

### I. Device Safety First (Non-Destructive by Default)

- Default actions MUST only write to the device's RAM; persistent storage (SPI/NAND flash, eMMC)
  MUST remain untouched unless the user explicitly opts in.
- Any action that writes, erases, or otherwise modifies persistent storage MUST be a separate,
  clearly named action, MUST require an explicit flag or confirmation, and MUST document its risk
  in its `--help` text and the README.
- Reading from persistent storage (e.g., flash dumps) is permitted without confirmation.
- Memory addresses and sizes supplied to the device MUST be validated (alignment, overlap with
  U-Boot/Linux regions) before commands are sent.

**Rationale**: A failed RAM boot is recovered by a power cycle; a corrupted flash can brick a
device. Keeping the device recoverable is the tool's most important guarantee.

### II. CLI-First Automation

- All functionality MUST be reachable from the command line with no interactive steps beyond an
  optional manual power-reset prompt (which `--reset-cmd` MUST be able to replace).
- Every action and option MUST be self-documented via `--help`; defaults MUST be shown.
- Human-readable progress goes to stdout/logging; errors MUST go to stderr and produce a
  non-zero exit code so the tool composes in scripts and CI.
- Configuration options MUST be declared in a single config description and exposed uniformly as
  CLI arguments.

**Rationale**: The tool exists to remove repetitive manual work; anything that cannot be scripted
defeats that purpose.

### III. Transport & Protocol Abstraction

- Device communication (serial, serial-over-telnet, and future transports) MUST sit behind a
  common read/write interface consumed by the U-Boot client.
- Data-transfer protocols (TFTP, YMODEM) MUST be implemented or wrapped as independent modules
  that do not depend on a concrete transport.
- Actions MUST interact with the device only through the U-Boot client, never by writing raw bytes
  to a transport directly.

**Rationale**: Lab setups vary (USB-serial, network serial servers, root vs. non-root TFTP);
clean boundaries let new transports and protocols be added without touching actions.

### IV. Test-First & Hardware-Independent Testing (NON-NEGOTIABLE)

- All feature work and bug fixes MUST follow a Red-Green-Refactor cycle:
  1. **Red**: Write the tests for the intended behaviour first. Run them and confirm they
     **fail**, and that they fail for the expected reason (missing behaviour), not because of a
     broken test.
  2. **Green**: Only then write the minimum implementation needed to make those tests pass.
  3. **Refactor**: Clean up with all tests still passing.
- Implementation code MUST NOT be written for behaviour that has no failing test yet. A test that
  passes the first time it runs, before any implementation, does not count as a "Red" step: fix
  the test until it fails.
- Bug fixes MUST start with a regression test that reproduces the bug and fails.
- Protocol and parsing logic (YMODEM framing, U-Boot response parsing, size/address utilities)
  MUST have automated tests that run without physical hardware, using fakes for transports.
- Packaging, configuration and tooling changes follow the same cycle with executable checks, for
  example an automated test or scripted command that asserts a dependency builds, a binary target
  exists, or a lock file is current.
- For behaviour that can only be verified on real hardware, the manual test procedure (steps,
  expected result, device/SoC) MUST be written in the spec or PR *before* implementation, and its
  result recorded after.
- Task lists (`tasks.md`) MUST order each story's test tasks before its implementation tasks.

**Rationale**: Writing a failing test first proves the test actually detects the missing
behaviour and pins down the requirement before code exists. Hardware is not available in CI and
is slow to iterate on, and most defects live in pure logic that is cheap to test.

### V. Simplicity & Minimal Dependencies

- Prefer the Rust standard library; third-party runtime dependencies MUST be justified and kept
  to the minimum needed (currently serial access and TFTP serving).
- All dependencies MUST be declared in the project's packaging metadata and be installable with a
  single, reproducible command.
- Avoid speculative abstractions (YAGNI); code SHOULD remain small enough that users can read and
  adapt it for their device.

**Rationale**: Users are embedded developers who frequently patch the tool for their own boards;
a small, readable codebase with few dependencies is a feature.

## Technical Constraints

- Language: Rust; the edition and the minimum supported Rust version (`rust-version`) MUST be
  declared in `Cargo.toml`, and all code MUST compile on that version.
- Target platforms: GNU/Linux hosts; other hosts are best-effort.
- Target devices: HiSilicon SoCs booting via U-Boot; SoC-specific defaults (memory layout,
  console) MUST be overridable via CLI options rather than hard-coded.
- Privileged operations (e.g., binding TFTP port 69) MUST NOT be assumed; the tool MUST offer or
  document a non-root alternative (e.g., YMODEM over serial, `authbind`).
- External commands run via `--reset-cmd` execute with the user's privileges; the tool MUST NOT
  elevate privileges itself.

## Development Workflow & Quality Gates

- Changes land via pull requests against `main`; CI MUST pass (syntax/lint checks and the
  hardware-independent test suite) before merge.
- Each PR MUST state whether it affects device safety (Principle I); any change touching
  persistent-storage writes requires explicit reviewer sign-off.
- Each PR MUST show test-first evidence (Principle IV). Either the failing tests are committed
  before the implementation commit(s), or the PR description includes the failing test output from
  before the implementation. Reviewers MUST reject implementation that arrives without
  corresponding tests.
- User-visible changes to actions, options, or installation MUST update the README in the same PR.
- Feature work SHOULD follow the Spec Kit flow (`/speckit-specify` → `/speckit-plan` →
  `/speckit-tasks` → `/speckit-implement`), with the plan's Constitution Check gated on
  Principles I–V.
- Every spec MUST have a GitHub issue, created before the spec. The spec directory MUST be named
  `specs/<issue-number>-<short-name>`, with the issue number zero-padded to at least three digits
  and the short name in lowercase kebab-case. For example, issue #12 for eMMC backup becomes
  `specs/012-emmc-backup`. Spec numbers MUST NOT be assigned from a separate sequence, so gaps
  between them are expected.
- Each spec MUST be implemented on its own branch, created from `main` before implementation
  starts and named exactly like the spec directory, for example `012-emmc-backup`. Implementation
  commits MUST NOT be made directly on `main`.

**Rationale**: One shared identifier lets anyone go from an issue to its spec, branch and pull
request, and back, without a lookup table.

## Governance

- This constitution supersedes conflicting practices and documentation in the repository.
- Amendments are made by PR that updates this file, includes a Sync Impact Report, and explains
  the rationale; maintainers approve amendments like any other PR.
- Versioning follows semantic versioning: MAJOR for removing or redefining a principle, MINOR for
  adding a principle/section or materially expanding guidance, PATCH for clarifications.
- Reviewers MUST verify compliance with the Core Principles; any justified deviation MUST be
  recorded in the plan's Complexity Tracking section.

**Version**: 1.1.0 | **Ratified**: 2026-12-27 | **Last Amended**: 2026-12-27
