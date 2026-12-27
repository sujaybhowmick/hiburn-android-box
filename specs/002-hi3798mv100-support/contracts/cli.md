# CLI Contract: Hi3798MV100 Set-Top Box Support

```text
hiburn-android-box [OPTIONS] (--serial V | --serial-over-telnet V) ACTION [ACTION OPTIONS]
```

Options that apply to every action come before the action. Long options may be shortened while they stay
unambiguous.

## Options before the action

| Option | Default | Meaning |
|--------|---------|---------|
| `--serial PORT[:BAUD[:DPS]]` | baud `115200`, DPS `8N1` | Local serial port |
| `--serial-over-telnet [HOST:]PORT` | host `localhost` | Serial port shared over the network |
| `--no-fetch`, `-n` | off | The console is already at its prompt; skip the power cycle |
| `--reset-cmd CMD` | none | Shell command that power cycles the box, instead of asking |
| `--prompt TEXT` | none | Extra console prompt; repeatable; must not be empty |
| `--console-timeout SECONDS` | `60` | Limit on waiting for the console; above 0 |
| `--device NAME` | `hi3798mv100` | The only accepted value |
| `--config PATH`, `-C` | none | Settings file (JSON) |
| `--verbose`, `-v` | off | Show the data exchanged with the box |
| `--net-*`, `--mem-*`, `--linux_console` | see [data-model.md](../data-model.md) | Settings |

Exactly one of `--serial` and `--serial-over-telnet` is required.

## Actions

| Action | Options | Result |
|--------|---------|--------|
| `printenv` | none | Prints the bootloader's variables |
| `ping` | none | Prints `Network is fine`, or fails |
| `upload` | `--src FILE --addr ADDR` | Copies a file to RAM over TFTP |
| `download` | `--addr ADDR --size SIZE [--dst FILE]`, default `./dump` | Copies RAM to a file over TFTP |
| `boot` | see below | Uploads a kernel and root filesystem to RAM and starts them |
| `download_sf` | any | Always refused: this box has eMMC, no serial flash |

`boot` options:

| Option | Default | Meaning |
|--------|---------|---------|
| `--uimage FILE` | required | Kernel in uImage form |
| `--rootfs FILE` | required | Root filesystem image |
| `--upload-addr ADDR` | top of Linux memory | Where to start uploading |
| `--initrd-size SIZE` | size of the file | Memory for the root filesystem |
| `--ymodem` | off | Send over the serial line; needs neither root nor a network |
| `--no-wait` | off | Exit right after the start command |
| `--bootargs-ip VALUE` | built from the options below | Whole `ip=` value |
| `--bootargs-ip-gw IP` | host address | Gateway |
| `--bootargs-ip-hostname NAME` | `hi3798mv100` | Host name |
| `--bootargs-ip-dns1 IP` | host address | First DNS server |
| `--bootargs-ip-dns2 IP` | empty | Second DNS server |

The kernel receives, in this order:

```text
mem=<bytes> console=<console> ip=<device>:<host>:<gw>:<mask>:<name>::off:<dns1>:<dns2>: root=/dev/ram0 ro initrd=<address>,<size>
```

## Make targets

`make <action>` runs each implemented action, and `make` lists them. Variables: `SERIAL`
(`/dev/ttyUSB0:115200`), `TELNET`, `RESET_CMD`, `NO_FETCH=1`, `SUDO=1` to run only the program as root, and `ARGS` for any other option before the
action. `SRC`, `DST`, `ADDR` and `SIZE` are the options of the transfers. `UIMAGE`,
`ROOTFS`, `YMODEM=1` and `BOOT_ARGS` (any others) are those of `boot`. `download_sf` has no target. `make` itself exits with 2 on any failure.

## Output and exit status

- Results go to stdout. Progress, the power-cycle request and `-v` output go to stderr, so
  `printenv > file` is clean.
- Errors go to stderr as `Error: <message>`.

| Status | Meaning |
|--------|---------|
| 0 | Success |
| 1 | The action failed or was refused |
| 2 | Wrong usage |

## Failures (status 1)

| Cause | Message must include |
|-------|----------------------|
| Nothing received | "nothing received"; check power, wiring, port and baud rate |
| No known prompt | last 10 lines received; how to use `--prompt` |
| Operating system started | that startup was not interrupted; power cycle and retry |
| Android or Linux shell or login prompt seen | that the box is not in its bootloader; power cycle. Must not suggest `--prompt` |
| `--no-fetch` without a prompt | the above, and retry without `--no-fetch` |
| Keyboard input closed while asking for a power cycle | use `--reset-cmd` or `--no-fetch` |
| `--reset-cmd` fails | the command and its exit status |
| Serial port can't be opened | the port and reason; for missing permission, the `dialout` group |
| Serial port or its network connection fails during an action | what was lost |
| Startup log names another chip (`upload`, `boot`) | the chip found, and that only Hi3798MV100 is supported |
| Unsafe write | the file, its range and the allowed window, required multiple or overlap |
| Unsafe download size (0, or beyond 4 GB) | the range and what is allowed |
| `--src` or `--dst` isn't a regular file, or the folder is missing | the path |
| TFTP server can't start | port in use, address missing or no permission, with the remedy. No `tftp` command is sent |
| `ping` gets no answer | the address, what the box printed, and to check the cable and this computer's address |
| Upload not confirmed | the file, its size and what the box received |
| Download incomplete | received and expected sizes. The destination is not created or changed |
| `TFTP error` from the box | the error itself, reported at once |
| No reply for 60 seconds, or no progress for 60 seconds | the command and the last lines received |
| `Unknown command` | the command's name |
| Command garbled 3 times | what was sent and received, and that it was not run |
| YMODEM: nothing accepted for 60 seconds, or cancelled by the box | that the transfer was cancelled, and what to check |
| Images don't fit, or `--initrd-size 0` | the sizes and `--mem-linux_size`, or the option |
| Prompt returns after `bootm`, or `Starting kernel` doesn't appear in 60 seconds | that the kernel did not start, and the last lines received |

Unsafe transfers, unreadable files, a TFTP server that can't start and `download_sf` are reported before connecting
to the box.

With `--no-fetch` there is no startup log, so the chip cannot be checked. The help text says so.

## Safety

The only commands sent are `printenv`, `setenv`, `ping`, `tftp`, `loady` and `bootm`. Nothing is saved
permanently on the box.
