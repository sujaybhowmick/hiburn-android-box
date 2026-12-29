# Research: Hi3798MV100 Set-Top Box Support

**Date**: 2026-12-27 | **Spec**: [spec.md](./spec.md)

## Evidence

- **BOX**: results from the real box, recorded in the Python project's `specs/002-hi3798mv100-support/research.md`.
- **PY**: the Python source, which produced those results.
- **SDK**: public HiSTBLinux V100R005C00SPC041B020 bootloader source,
  [glinuz/hi3798mv100](https://github.com/glinuz/hi3798mv100), under `source/boot/fastboot`. The box runs
  a different (Android) SDK build, so this is strong evidence, not proof.
- **PROBE**: a throwaway Rust 1.101 project that built the chosen crates and tried them.

## R1. Structure: synchronous, one thread plus one

- **Decision**: Blocking code. The main thread reads the console; a second thread serves TFTP during a
  transfer (`std::thread::scope`).
- **Rationale**: Only two things ever happen at once.
- **Alternatives considered**: Tokio. Rejected: many more dependencies, no benefit here.

## R2. Serial port: `serial2`

- **Decision**: `serial2`, with its `unix` feature for tests only.
- **Rationale**: The standard library cannot configure a serial port. PROBE: a 40 ms read timeout works,
  bytes `00`, `03` and `FF` pass unchanged, and the test feature provides a pseudo-terminal pair. It
  brings in only `libc` and `cfg-if`.
- **Alternatives considered**: `serialport`: larger, MPL licence, port listing that is not needed.
  Calling `libc` directly: unsafe code for no gain.
- **Limit**: 1 or 2 stop bits. Python's syntax also allows 1.5; that is refused with a message.

## R3. Serial over the network

- **Decision**: `TcpStream` plus a small telnet layer: `FF` is doubled when sent and undoubled when
  received, and requests to change telnet options are refused.
- **Rationale**: PY uses `telnetlib`, so a raw TCP connection would break servers that negotiate. YMODEM
  sends `FF` bytes, which must survive.
- **Alternatives considered**: A telnet crate. Rejected: another dependency for a few dozen lines.

## R4. Reaching the console

- **Decision**: Keep PY's method. Send Ctrl+C after every read with a 40 ms timeout; join partial reads;
  drop leading null bytes; match prompts only at the start of a line; then read until it is quiet for
  300 ms, for at most 3 seconds.
- **Rationale**: BOX: works with `bootdelay=0`, where a Ctrl+C must already be waiting.
- **Built-in prompts**: `fastboot#` only. PY's others belong to cameras; `--prompt` covers other boards.
- **Change from PY**: Old input is dropped *before* the reset command or right after the user presses
  Enter, not after. PY drops it after `--reset-cmd` ends, which can lose the line naming the chip
  (FR-010). The time limit still starts when the command ends.
- **`--no-fetch`**: Ctrl+C, then at most 5 seconds. A newline is unsafe, because U-Boot repeats its last
  command on an empty line.

## R5. TFTP: a small server of our own

- **Decision**: Write it on `UdpSocket`. It serves named files from memory, only to the device's
  address, and receives a download into memory up to the expected size.
- **Rationale**: HiBurn has to know that the port is open before it sends a command, name the cause if it
  is not, and stop at once afterwards. It usually runs as root, so serving a folder is best avoided.
- **Alternatives considered**: `tftpd`: serves a folder and notices a stop request only once a second.
  `async-tftp`: needs an async runtime.
- **Facts from SDK `net/tftp.c`** that the server must respect:
  - The box asks for `blksize` 1468 and `timeout` 5. Answer `blksize` and ignore the rest.
  - The name is limited to 128 characters, so use short fixed names, not paths.
  - Block numbers wrap from 65535 to 0. The box treats block 0 the same way.
  - A file that fills its last block needs an extra empty block, in both directions.
  - Resend only after a timeout, never because a duplicate arrived. The box answers every duplicate
    acknowledgement by sending again.
  - After an error reply the box starts again forever, and after about 165 seconds without an answer it
    **reboots**. HiBurn's 60-second limit ends the attempt first.
- **Found while implementing, also in SDK sources**:
  - Never repeat the reply to the options. In a download, a second one makes the box send acknowledgements instead
    of data. If the first one is lost, the box asks again after 5 seconds.
  - `tftp ADDR NAME 0` **writes** to memory: `cmd_net.c` takes a size of 0 as "no size". Numbers are cut to 32
    bits, so `0x100000000` does the same. Such downloads are refused.
  - `Retry count exceeded` also ends the attempt at once, as `TFTP error` does.
- **One port**: the server answers from port 69 itself, not from a new port as RFC 1350 describes. The box takes the
  port from the first reply. `curl`, an independent client, transferred 5 MB both ways.
- **Success**: upload: `Bytes transferred = N` with N equal to the file size (BOX). Download: the server
  holds exactly `--size` bytes. The file is written beside its destination and renamed when complete.

## R6. YMODEM: our own sender, corrected

- **Decision**: Write it against the transport trait: 1024-byte blocks, CRC-16, or a checksum if the
  receiver asks for one.
- **Rationale**: The one YMODEM crate found is at version 0.1.1, and this bootloader has quirks. PY's
  sender was never tried on this box and has these problems against SDK `common/xyzModem.c`:
  - It can wait forever for the start signal or for the end to be acknowledged (breaks FR-017).
  - It never sends the closing empty header, so the box has to time out.
- **Facts the sender must respect**:
  - While data flows, the box asks for a repeat with `C`, not only with `NAK`.
  - Other receivers send `C` right after accepting the header, so ignore one there, for 50 ms.
  - The end is acknowledged twice. Then the closing header is expected.
  - The box waits up to 2 seconds for each byte, so wait 5 seconds before repeating a block.
  - The length in the header trims the padding, so nothing is written past the end of the file.
  - Three `CAN` bytes cancel. Ctrl+C does not.
- **Found while testing**: the box's report can arrive together with its last answer, so the sender hands back what it
  has read too much. Otherwise a complete upload looks unconfirmed.
- **Success**: `## Total Size = ... = N Bytes` with N equal to the file size.
- **Duration**: at 115200 baud, about 11 KB per second, so 10 MB takes about 15 minutes. Show progress.

## R7. Command line and settings

- **Decision**: `clap` without its default features and without derive macros, and `serde_json` for the
  settings file. One table lists each setting's name, default, parser and help text. It produces the
  command-line options, the help and the accepted file keys.
- **Rationale**: Principle II asks for a single description. PROBE: names such as `--net-device_ip` work,
  and `infer_long_args` accepts shortened options as Python's parser does (SC-005). The settings file is
  JSON in PY, so existing files keep working.
- **Alternatives considered**: `lexopt` or `pico-args`: help text would be written by hand and could go
  stale. A home-made JSON reader: more code than the rest of the settings.
- **Precedence**: defaults, then file, then command line. An unknown key in the file is an error.

## R8. Memory layout

- **Decision**: Same values as PY; see [data-model.md](./data-model.md).
- **Rationale**: BOX: `getinfo ddrfree` gave `0x01000000`, and uploads worked. The top 32 MB is left alone
  because the bootloader allocates downwards from there (`0x3ED48000` in the startup log).

## R9. Booting

- **Decision**: As PY, but without camera flash settings, and with host name `hi3798mv100` instead of
  `camera1`. If the prompt returns after `bootm`, report failure.
- **Rationale**: PY reports success even when the kernel was refused, which contradicts FR-016's intent.
- **Limit**: The load address inside the kernel image is not checked, as in PY. A wrong one gives a failed
  boot, which a power cycle undoes. The box's own kernel uses `0x02000000`.
- **When `boot` ends**: the kernel counts as started once `Starting kernel` appears and the prompt doesn't return. The
  output is shown until it pauses for 5 seconds, for 60 seconds at most.
- **Size**: Linux copies the root filesystem while it starts, so the image has to be much smaller than the box's
  memory. The 512 MB image that is installed on the eMMC can't be used this way.
- **`vmalloc=500M`** in the box's `bootargs_1G` is added to the arguments by the bootloader, which ignores the `mem=`
  there if `bootargs` has one. The kernel could still use all 512 MB directly (`lowmem: 512 MB`), so the default place just
  below 512 MB works.
- **`ip=`** only has an effect if the kernel has IP autoconfiguration (`CONFIG_IP_PNP`). The box's 4.4.35 kernel contains
  none of its messages, and kept its built-in host name on the box, so it ignores the argument.
- A cpio archive with `/init` works as the root filesystem too. The kernel then runs `/init` and ignores
  `root=/dev/ram0`.

## R10. Making eMMC writes impossible

- **Decision**: The client offers only `printenv`, `setenv`, `ping`, `tftp`, `loady` and `bootm`, with no
  public way to send free text. Values containing control characters or non-ASCII text are refused, and
  `;` is escaped as in PY. A test runs every action and checks each command sent against that list.
- **Rationale**: FR-012. A line break inside a host name would otherwise start a second command.

### Lost characters

- **Found on the box (2026-12-27)**: after a successful interruption the box received `rintenv` instead of
  `printenv`.
- **Decision**: For every command, send the text without Enter, compare the echo, then send Enter. If it differs,
  send Ctrl+C and type it again, 3 times at most. PY does this only for `mmc write`, without retrying.
- **Rationale**: A garbled command never runs, so retrying is safe. The cause is not proven. In SDK
  `common/console.c`, `ctrlc()` reads and drops any waiting character that isn't Ctrl+C; noise on the line
  would look the same.

## R11. Tests without hardware

- **Decision**: Three levels.
  1. Unit tests with a scripted transport and a fake clock, so 60-second limits take no real time.
  2. The real binary against a simulated box on localhost, through `--serial-over-telnet`.
  3. Library runs with TFTP on a free port, as port 69 needs root.
- **Fixture**: Reuse PY's `hi3798mv100_boot.log`. Its MAC address is already replaced by zeros.

## R12. CI

- **Decision**: GitHub Actions on pull requests and pushes to `main`: `cargo fmt --check`,
  `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, on Rust 1.101.
- **Rationale**: The constitution requires CI, and testing on the declared version proves the claim.

## R13. Differences from the Python version (FR-014)

To be listed in the README:

| Topic | Python | Here |
|-------|--------|------|
| Default device | camera | `hi3798mv100`, the only one |
| Built-in prompts | cameras and this box | this box |
| Actions | also `upload_y`, eMMC actions, `boot --root`, `boot --env` | not included |
| No action given | connects, then does nothing | usage error |
| Sizes such as `0x1b` | the final `b` is read as "bytes", giving 1 | 27 |
| Kernel refused by `bootm` | exits with success | exits with failure |
| Default host name for Linux | `camera1` | `hi3798mv100` |
| Empty files | sent | refused, as the box cannot confirm them |

## Hardware results

**2026-12-27, H1, attempt before the retry was added: failed.** The startup was interrupted and the prompt
reached, but the box received `rintenv` (see R10). Fixed since; not counted below.

**2026-12-27, H1: 10 of 10 power cycles passed**, in a row, with the retry in place. Each run ended within the
60-second limit. The user confirmed the 30-second
limit from power-on (SC-001), without exact times. The number of `Garbled` lines was not recorded.

- `bootdelay=0`, as expected: the Ctrl+C has to be waiting already.
- The box is **not** set to start Android. Its `bootcmd` loads a kernel from the `fastplaybak` partition, and its
  root filesystem is on `system`, which is what Python's `autostart` sets up. For H2 and H6, "Android" therefore
  means the Linux that is installed.
- `verify=n` and `signature_check` are still set (relevant to Story 4).

**2026-12-27, H3, `ping` only: passed** once, after a power cycle. The box reached this computer at the default
addresses.

**2026-12-27, H3, transfers: passed.** 5 of 5 rounds of uploading 10 MB to `0x02000000` and downloading it again were
identical, with the server answering from port 69 itself.

**2026-12-27, H4: passed** without the box: an upload to `0x00C00000` is refused before the connection is opened.

**2026-12-27, H6 after the transfers: passed.** The installed Debian 13 starts from the eMMC up to its login prompt.

**2026-12-27, H5, first half: passed** once, as reported by the user. The box's own 4.4.35 kernel (10.7 MB) started with
a 1.4 MB BusyBox cpio archive as its root filesystem, reached its shell, and `boot` ended normally. The suggested command
used the network and `--upload-addr 0x08000000`.

**2026-12-27, H5 at the default address: passed** once, over the network. The kernel went to `0x1f460000` and the archive
to `0x1fea0000`. The kernel unpacked the archive from there and reached the shell.

**2026-12-27, H5, second half: passed** once, as reported by the user. `boot --ymodem` sent the same kernel (10740379
bytes) and archive (1384960 bytes) over the serial line at 115200 baud, and the system reached its shell. So R6 fits the
box's own bootloader build.

**2026-12-27, H6 after `boot`: passed**, as reported by the user. The installed Debian 13 starts up to its login prompt,
and its Ethernet link comes up. Its root filesystem is on the eMMC (`findmnt /`: `/dev/mmcblk0p17`). The swap
file fails to activate, as it did before `boot` was used.

**2026-12-27, H2: passed**, as reported by the user: no data with the receive wire disconnected, and the installed
system running with `--no-fetch`, were both explained as expected. The system still starts normally.

## Still to confirm on the box

| Item | Settled by | If it differs |
|------|------------|---------------|
| How often characters get lost (`Garbled` with `--verbose`) | H1 | Look for the cause, if it is more than occasional |
