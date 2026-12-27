# Data Model: Hi3798MV100 Set-Top Box Support

Nothing is stored between runs. These are in-memory structures.

## Settings (`config.rs`)

| Option | Key in settings file | Default |
|--------|----------------------|---------|
| `--net-device_ip` | `net.device_ip` | `192.168.10.101` |
| `--net-host_ip_mask` | `net.host_ip_mask` | `192.168.10.2/24` |
| `--mem-start_addr` | `mem.start_addr` | `0x00000000` |
| `--mem-alignment` | `mem.alignment` | `64K` |
| `--mem-linux_size` | `mem.linux_size` | `512M` |
| `--mem-uboot_size` | `mem.uboot_size` | `512K` (accepted, unused, as in Python) |
| `--linux_console` | `linux_console` | `ttyAMA0,115200` |

- Precedence: defaults < settings file < command line.
- Sizes: decimal, `0x`, `0o` or `0b`, with an optional `B`, `K`, `M` or `G`. After `0x`, a final `b` is a
  digit. Overflow is an error.
- `mem.alignment` must be above 0. The network prefix must be 0 to 32.

## Device (`device.rs`)

Constants, because there is one device and FR-009 says that settings must not weaken the check.

| Fact | Value |
|------|-------|
| Name | `hi3798mv100` |
| Write window | `0x01000000` to `0x3E000000`, end exclusive |
| Write alignment | 64 bytes |
| Chip line in the startup log | `CPU:` followed by the chip name, ignoring case |

**Write check**, for all ranges of an action, before connecting:

- The range is not empty, starts at a multiple of 64 and lies inside the window.
- Ranges do not overlap.
- For the root filesystem, use the larger of the file size and `--initrd-size`.

**Read check** for `download`: the size is above 0, and the size and the end of the range fit into 32 bits. U-Boot
would write to memory instead of reading it if the size were 0.

**Chip check** for `upload` and `boot`: if the startup log names a chip other than Hi3798MV100, refuse.
If no chip is named, or with `--no-fetch`, continue.

## Transport (`transport/`)

| Operation | Meaning |
|-----------|---------|
| read with timeout | Bytes received, or none when the time is up. A closed connection is an error |
| write all | Send bytes unchanged from the caller's point of view |
| discard input | Drop what has been received but not read |

## Console session (`console.rs`)

| Field | Meaning |
|-------|---------|
| transport, clock | The clock is replaceable for tests |
| prompts | `fastboot#` plus any given with `--prompt` |
| startup log | Lines received while waiting; used for messages and the chip check |

```text
WAITING --prompt at line start--> DRAINING --quiet 300 ms, or 3 s--> READY
WAITING --"Starting kernel"-----> FAILED: operating system started (at once)
WAITING --limit, no data--------> FAILED: nothing received
WAITING --limit, shell prompt---> FAILED: Android or Linux is running
WAITING --limit, other data-----> FAILED: no known prompt, last 10 lines shown

READY --typed, echo equal--> Enter sent --> RUNNING --prompt--> READY
READY --typed, echo differs--> Ctrl+C sent --> READY, or FAILED after 3 times
RUNNING --"Unknown command"-------------------> FAILED
RUNNING --60 s, or 60 s without progress------> Ctrl+C sent --> FAILED
```

Progress means a `#` during TFTP, or an accepted block during YMODEM. Retry marks do not count.

## Transfers

| Transfer | Confirmed when |
|----------|----------------|
| Upload over TFTP | the box reports `Bytes transferred = N`, N being the file size |
| Upload over YMODEM | the box reports `Total Size ... = N Bytes`, N being the file size |
| Download over TFTP | exactly `--size` bytes arrived; only then is the file created |

Files are read into memory once, so the size that was checked is the size that is sent.

## Boot layout

Without `--upload-addr`, with addresses rounded down to `mem.alignment`:

- root filesystem = `mem.start_addr` + `mem.linux_size` - its size
- kernel = root filesystem address - kernel size

With `--upload-addr`, rounded up: the kernel goes there and the root filesystem follows it.
