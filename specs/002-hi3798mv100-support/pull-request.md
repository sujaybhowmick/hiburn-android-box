# feat: Hi3798MV100 set-top box support

Closes #2

A Rust rewrite of HiBurn's support for Hi3798MV100 boxes (1 GB RAM, eMMC, Fastboot 3.3.0): `printenv`, `ping`, `upload`,
`download` and `boot`, over a local serial port or one shared over the network. Each action also has a `make` target.

- [Specification](spec.md), [plan](plan.md), [command-line contract](contracts/cli.md)
- [Differences from the Python version](../../README.md#differences-from-the-python-version)

## Device safety (Principle I)

This change affects device safety, because it writes to the box's memory. **Nothing here writes to persistent storage.**

- The only commands sent are `printenv`, `setenv`, `ping`, `tftp`, `loady` and `bootm`. The test
  `only_harmless_commands_are_sent` runs every action and fails on any other command. It was seen failing with `saveenv`.
- Memory writes are limited to `0x01000000` up to `0x3E000000`, away from the running bootloader. This is checked before
  connecting to the box.
- Another chip in the startup log is refused before a write. With `--no-fetch` there is no log to check.
- A transfer counts only if every byte has arrived. A failed upload stops `boot` before the kernel is started.
- The Linux that `boot` starts can write to the eMMC. This program can't prevent that, and the README says so.

## Test-first evidence (Principle IV)

The failing output from before each implementation is in [test-evidence.md](test-evidence.md). The tests need no box, no
root and no network.

## Results on the real box

Device: Hi3798MV100, 1 GB RAM, 8 GB eMMC, Fastboot 3.3.0. Details are in [research.md](research.md#hardware-results).

| Check | Result |
|-------|--------|
| `printenv` after a power cycle | 10 of 10 |
| Receive wire disconnected, and `--no-fetch` with Linux running | Explained as expected |
| `ping` | Passed |
| 10 MB to the box and back | 5 of 5 identical |
| `boot` over the network | Passed once |
| `boot --ymodem` | Passed once |
| Installed system afterwards | Starts up to its login prompt |

The first attempts showed that the box can lose a typed character. Commands are now compared with their echo before Enter
is sent, and typed again if needed.

## Not covered

- `boot` was tried with `--upload-addr 0x08000000` only. The default address is untested on the box.
- `boot` was tried with one kernel (4.4.35) and a small BusyBox system. That kernel ignores the `--bootargs-ip` options.
- The box had Debian installed in place of Android, so "the original system still starts" was checked with Debian.
- Other Hi3798 variants and other Fastboot versions.
