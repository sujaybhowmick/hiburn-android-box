# Feature Specification: Hi3798MV100 Set-Top Box Support

**Feature Branch**: `002-hi3798mv100-support`

**Issue**: [#2](https://github.com/sujaybhowmick/hiburn-android-box/issues/2)

**Created**: 2026-12-27

**Status**: Draft

**Input**: User description: "clone the spec from hiburn/specs/002-hi3798mv100-support and work on it"

## Background

The Python version of HiBurn was built for HiSilicon IP cameras and later gained support for a set-top
box: chip Hi3798MV100, 1 GB RAM, 8 GB eMMC, HiSilicon's Android firmware, and the Fastboot 3.3.0
bootloader (a U-Boot variant, not Android's fastboot). This project rewrites HiBurn, and this feature
brings over that box support.

This spec is adapted from the Python project's spec 002. Two things differ:

- The rewrite has no features yet, so behaviour that the original took for granted is stated here.
- Facts that the original still had to confirm on the box are now known (see Assumptions).

## Clarifications

### Session 2026-12-27

- Q: Can the actions be run with `make`? → A: Yes. Include a Makefile with a target for each action that is implemented.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Reach the bootloader console and read its variables (Priority: P1)

A developer with a Hi3798MV100 box on a serial adapter runs HiBurn's `printenv` action, power cycles
the box when asked, and sees the bootloader's environment variables.

**Why this priority**: Every other action depends on reaching the console. It is useful alone and
changes nothing on the box.

**Independent Test**: Replay a recorded Hi3798MV100 startup log ending in its console prompt and
confirm that the variables are printed. Repeat once on the real box.

**Acceptance Scenarios**:

1. **Given** a powered-off box, **When** the user runs `printenv` and powers it on, **Then** HiBurn
   stops the normal startup, prints the variables and exits successfully.
2. **Given** a box already at its console prompt, **When** the user runs `printenv` with the option to
   skip the power cycle, **Then** the variables are printed without a restart.
3. **Given** a bootloader whose prompt HiBurn does not know, **When** the user supplies the prompt as
   an option, **Then** HiBurn recognises it without any change to its source.
4. **Given** a command that controls the box's power, **When** the user supplies it as an option,
   **Then** HiBurn runs it instead of asking, and needs no keyboard input.

---

### User Story 2 - Find out why the console was not reached (Priority: P2)

When HiBurn cannot reach the console, it stops after a limited wait and tells the developer what it
saw, so they can tell a wiring fault from an unknown prompt or a missed startup interruption.

**Why this priority**: Without it, a fault looks like an endless silent wait. A clear failure also
makes it practical to support boards that have not been tried before.

**Independent Test**: Replay a silent connection, a log that continues into the operating system, and
a log ending at an unknown prompt. Each ends within the time limit with a fitting message.

**Acceptance Scenarios**:

1. **Given** no data arrives, **When** the time limit passes, **Then** HiBurn reports that nothing was
   received, suggests checking power and wiring, and exits with a failure status.
2. **Given** data arrives but no known prompt appears, **When** the time limit passes, **Then** HiBurn
   shows the last lines received, explains how to supply a prompt, and exits with a failure status.
3. **Given** the box starts its operating system, **When** HiBurn sees this in the startup log,
   **Then** it stops at once, says that startup was not interrupted, and suggests a power cycle.
4. **Given** Android is already running, **When** the user skips the power cycle, **Then** HiBurn says
   that the box is not in its bootloader and sends no bootloader commands to the Android shell.

---

### User Story 3 - Check the network and transfer data to and from memory (Priority: P3)

A developer checks the network link and copies data to or from the box's memory, using defaults that
suit this box.

**Why this priority**: Transfers are HiBurn's main purpose, but need Story 1 first.

**Independent Test**: On the real box, run the network check, upload a file to a safe address,
download it again and confirm that the two files are identical.

**Acceptance Scenarios**:

1. **Given** a network connection, **When** the user runs the network check, **Then** HiBurn reports
   whether the box can reach the host.
2. **Given** a valid address, **When** the user uploads a file and downloads the same range, **Then**
   the contents are identical.
3. **Given** a range outside the box's memory or overlapping the running bootloader, **When** the user
   requests an upload, **Then** HiBurn refuses before sending anything to memory.
4. **Given** the computer cannot offer files to the box, for example because another program is using
   the port or permission is missing, **When** the user starts a transfer, **Then** HiBurn names the
   cause and remedy, and does not ask the box to start the transfer.

---

### User Story 4 - Boot a custom Linux from memory (Priority: P4)

A developer supplies a kernel and root filesystem built for Hi3798MV100 and boots them from memory,
leaving the installed system untouched.

**Why this priority**: It completes the workflow, but relies on all earlier stories and on the user
having compatible images.

**Independent Test**: Boot known-compatible images on the real box, see kernel output on the serial
console, then power cycle and confirm that the installed system still starts.

**Acceptance Scenarios**:

1. **Given** compatible images, **When** the user runs `boot`, **Then** the kernel starts with settings
   suited to this box and no camera-specific flash layout.
2. **Given** a box booted this way, **When** it is power cycled, **Then** the original system starts.
3. **Given** images that do not fit in the available memory, **When** the user runs `boot`, **Then**
   HiBurn refuses before uploading anything.
4. **Given** a user without administrator rights or a network connection, **When** they run `boot` with
   the option to transfer over serial, **Then** the images are uploaded that way and the kernel starts.

### Edge Cases

- Null or unreadable bytes at power-on must not be mistaken for a prompt or stop the attempt.
- The box may allow no waiting time for interruption, so the interrupting input must already be there
  when the bootloader checks for it.
- A command may print retry messages forever; that MUST NOT count as progress.
- The prompt may arrive in pieces, without a line ending, or with leftover input after it.
- Text resembling a prompt in the middle of a startup line, or an Android shell prompt, must not count
  as the bootloader prompt.
- The box may lose a typed character. An incomplete command must never be run.
- If startup interruption is disabled on the box, HiBurn must fail clearly, not try to bypass it.
- If the bootloader lacks a command that an action needs, HiBurn must report this, not claim success.
- If camera serial-flash reading (`download_sf`) is requested, HiBurn must explain that it does not
  apply to this eMMC-only box.

## Requirements *(mandatory)*

### Functional Requirements

Numbers FR-001 to FR-017 match the Python project's spec 002. FR-006, FR-007, FR-010, FR-013 and FR-014
are changed because this feature does not include cameras. FR-009 also covers downloads. FR-018 to FR-022
are new.

- **FR-001**: HiBurn MUST recognise the console prompt of the Hi3798MV100 Fastboot 3.3.0 bootloader.
- **FR-002**: HiBurn MUST interrupt this box's normal startup using the input its bootloader accepts,
  when the bootloader permits interruption.
- **FR-003**: Users MUST be able to supply additional console prompts as an option.
- **FR-004**: Waiting for the console MUST end after a time limit, 60 seconds by default, that the
  user can change.
- **FR-005**: When the console is not reached, HiBurn MUST distinguish "nothing received", "data
  received but no known prompt" and "the operating system started". It MUST show the last lines
  received in the second case, and exit with a failure status in every case.
- **FR-006**: HiBurn MUST use memory, console and boot defaults for Hi3798MV100 unless told otherwise.
  Users MUST be able to override each default individually and to name the device explicitly.
- **FR-007**: Every action in this feature MUST work on this box without naming the device.
- **FR-008**: The network check, memory upload and memory download MUST work on this box.
- **FR-009**: HiBurn MUST refuse memory writes that fall outside the box's memory, overlap the running
  bootloader, overlap each other or start at a misaligned address, before sending any data. Overriding
  the defaults MUST NOT weaken this check. It MUST also refuse a download whose size is 0, or whose size
  or end does not fit into 32 bits, because the bootloader could then write to memory instead of reading it.
- **FR-010**: If the startup log identifies a chip other than Hi3798MV100, HiBurn MUST refuse `upload`
  and `boot`, and name the chip it found.
- **FR-011**: `boot` MUST support user-supplied kernel and root filesystem images on this box, without
  passing camera-specific flash settings to the kernel.
- **FR-012**: No action in this feature may write to or erase the eMMC, including saving bootloader
  variables permanently.
- **FR-013**: `download_sf` MUST be refused with an explanation that the box has no serial flash.
- **FR-014**: Actions and options in this feature MUST keep the names and meanings they have in the
  Python version, so that existing commands for this box keep working. Any difference MUST be listed
  in the README.
- **FR-015**: The help text and README MUST cover the supported box, the options and their defaults,
  the actions, and the network setup that transfers need.
- **FR-016**: A transfer MUST be reported as failed, with a failure status, unless the whole file is
  confirmed to have arrived. An incomplete download MUST NOT be saved, and `boot` MUST stop.
- **FR-017**: No bootloader command may be waited for indefinitely: ordinary commands end after 60
  seconds, and transfers after 60 seconds without progress.
- **FR-018**: Users MUST be able to connect through a local serial port or a serial port shared over
  the network.
- **FR-019**: Users MUST be able to skip the power cycle, supply a command that performs it, supply
  settings in a file, and ask for detailed output. Options on the command line take precedence over
  the file, which takes precedence over the defaults.
- **FR-020**: Reading variables, and booting with the serial transfer option, MUST NOT require
  administrator rights beyond access to the serial port.
- **FR-021**: Users MUST be able to run every implemented action with `make <action>`, choosing the
  connection and passing any other option. Running `make` alone MUST list the targets. Targets for
  actions that are not implemented yet MUST NOT be offered.
- **FR-022**: HiBurn MUST compare each command with the box's echo before running it. A command that
  arrived damaged MUST NOT be run. It MUST be typed again, and reported as a failure after 3 attempts.

### Key Entities

- **Device profile**: The box's memory range, reserved bootloader area, kernel console and boot
  settings. Hi3798MV100 is the only profile in this feature.
- **Console prompt**: The text showing that the bootloader is ready for a command; built in or
  supplied by the user.
- **Startup log**: The box's output from power-on, used to identify the chip and explain failures.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On the real box, `printenv` succeeds in 10 out of 10 power cycles, within 30 seconds of
  power being applied.
- **SC-002**: Every failed attempt to reach the console ends within 5 seconds of the time limit and
  gives a cause and a next step.
- **SC-003**: A 10 MB file uploaded to the box and downloaded again is identical in 5 out of 5 tries.
- **SC-004**: After all supported actions have been tried, the system installed on the box still starts
  following a power cycle.
- **SC-005**: Every Python-version command for this box that uses only the actions and options in this
  feature works here with nothing changed but the program's name.

## Assumptions

- The stories are ordered so that Story 1 can be delivered alone.
- **Out of scope**: IP camera support; writing to, reading or backing up the eMMC; starting Linux from
  a USB disk or the eMMC; flashing Android images; supplying kernel or root filesystem images; and
  bypassing locked or secured startup. The unfinished `upload_y` action is not carried over.
- Leaving out IP cameras was decided by the user on 2026-12-27. This box is therefore the default
  device; the Python version defaults to a camera.
- Other Hi3798 variants and Fastboot versions may work but are not verified here.
- The user has the box, a serial adapter and a network cable for the hardware checks.
- The box's recorded startup log and variables contain its MAC address, and this repository is public.
  Identifying values MUST be replaced before any recording is committed.
- **Known limit**: `bootm` copies the kernel to the load address stored in the uImage file. HiBurn does
  not check that address, so FR-009 does not cover it. A wrong one can make the start fail, which a power
  cycle undoes. The README says so.

### Known facts about the box

Confirmed on the real box with the Python version (its spec 002, `research.md`):

- 115200 baud is correct. The prompt is `fastboot# `, and Ctrl+C stops startup.
- The box allows no waiting time for interruption (`bootdelay=0`).
- Free memory starts at `0x01000000`. The bootloader runs at `0x00C00000`.
- The network check works, and a 10 MB upload and download were identical 5 times out of 5.
- Android still started after `printenv`, `ping`, `upload` and `download`.

### Settled on the box with this version

- **Reliability of interruption**: `printenv` succeeded in 10 of 10 power cycles (SC-001).
- **Booting with an uploaded root filesystem**: the box's own 4.4.35 kernel started with a small root
  filesystem in memory, sent over the network and over the serial line.

### Hardware verification procedure

Device: Hi3798MV100, 1 GB RAM, 8 GB eMMC, Fastboot 3.3.0. The Python version's results do not count
for the rewrite, so every step is repeated. Record results in the pull request.

1. Run `printenv` through 10 power cycles. Expected: variables printed every time, each within 30
   seconds (SC-001).
2. Disconnect the adapter's receive wire and run `printenv`. Expected: "nothing received" failure
   within 65 seconds.
3. Run the network check, then upload and download a 10 MB file 5 times. Expected: identical files.
4. Request an upload to `0x00C00000`. Expected: refused, with nothing sent to memory.
5. Boot compatible images, if available. Expected: kernel output on the serial console.
6. Power cycle without HiBurn. Expected: the installed system starts normally.
