# HiBurn Android Box

A command-line tool that talks to HiSilicon **Hi3798MV100** set-top boxes through the U-Boot console on their
serial port. It is a Rust rewrite of the Python version of HiBurn, part of the OpenHisiIpCam project.

Supported: boxes with 1 GB of RAM, eMMC and the vendor's *Fastboot 3.3.0* (a U-Boot variant, not Android's
fastboot). IP cameras are not supported.

> **Status:** `printenv` works against a simulated box. On a real box it passed 10 of 10 power cycles.
> `ping` works there too, and 5 of 5 transfers of 10 MB to its memory and back were identical. `boot` has
> started a small rescue system there over the network and over the serial line, with `--upload-addr 0x08000000`.
> [Testing on a real box](docs/testing-on-a-real-box.md) explains how to check it.

Nothing this tool does is saved on the box: a power cycle brings the original system back.

## Build

You need Linux and Rust 1.101 or newer.

```console
cargo build --release
target/release/hiburn-android-box --help
```

To use a serial port without `sudo`, join the group that owns it, then log out and back in:

```console
sudo usermod -aG dialout $USER
```

## Use

```console
hiburn-android-box --serial /dev/ttyUSB0 printenv
```

The program asks you to switch the box off and on, stops its startup and runs the action. Close other serial
programs first.

### With make

`make` lists the targets. Each action has one, which also builds the program first:

```console
make printenv
make printenv SERIAL=/dev/ttyUSB1:115200 ARGS="--verbose"
make printenv NO_FETCH=1
```

| Variable | Default | Same as |
|----------|---------|---------|
| `SERIAL` | `/dev/ttyUSB0:115200` | `--serial` |
| `TELNET` | none | `--serial-over-telnet`, used instead of `SERIAL` |
| `RESET_CMD` | none | `--reset-cmd` |
| `NO_FETCH` | none | `--no-fetch`, when set to `1` |
| `SUDO` | none | Running the program with `sudo`, when set to `1`. The build still runs as you. Don't use `sudo make`: root usually has no Rust |
| `ARGS` | none | Any other options that go before the action |
| `SRC`, `DST`, `ADDR`, `SIZE` | none | `--src`, `--dst`, `--addr` and `--size` of `upload` and `download` |
| `UIMAGE`, `ROOTFS` | none | `--uimage` and `--rootfs` of `boot` |
| `YMODEM` | none | `--ymodem` of `boot`, when set to `1` |
| `BOOT_ARGS` | none | Any other options of `boot` |

If an action fails, `make` ends with status 2, whatever the program's own status was.

### Actions

| Action | What it does |
|--------|--------------|
| `printenv` | Prints U-Boot's variables. They include the box's MAC address, so take care when sharing them |
| `ping` | Gives the box a network address until its next power cycle, then checks that it reaches this computer |
| `upload --src FILE --addr ADDR` | Copies a file to the box's memory. Needs `sudo` |
| `download --addr ADDR --size SIZE [--dst FILE]` | Copies the box's memory to a file, by default `./dump`. Needs `sudo` |
| `boot --uimage FILE --rootfs FILE` | Copies a kernel and a root filesystem to the box's memory and starts them. Needs `sudo`, except with `--ymodem` |

`download_sf` from the Python version is refused, because this box has no serial flash.

### Options

They go before the action. Exactly one of the first two is required.

| Option | Default | Meaning |
|--------|---------|---------|
| `--serial PORT[:BAUD[:DPS]]` | 115200 baud, `8N1` | Serial port. DPS is data bits, parity and stop bits |
| `--serial-over-telnet [HOST:]PORT` | host `localhost` | Serial port shared over the network |
| `--no-fetch`, `-n` | off | The box is already at its U-Boot prompt, so don't power cycle it |
| `--reset-cmd CMD` | none | Shell command that power cycles the box, instead of asking you |
| `--prompt TEXT` | none | Extra U-Boot prompt to recognise, may be repeated |
| `--console-timeout SECONDS` | `60` | Time limit for reaching the prompt |
| `--device NAME` | `hi3798mv100` | Target device, only this one is supported |
| `--config PATH`, `-C` | none | Settings file |
| `--verbose`, `-v` | off | Show the data exchanged with the box |
| `--help`, `-h` | | Show help |

Results go to stdout, everything else to stderr. The exit status is 0 for success, 1 for a failure and 2 for
wrong usage.

### Settings

They can be given as options, or in a JSON file with `--config`. Options win over the file. `printenv` needs none
of them.

| Option | Key in the file | Default |
|--------|-----------------|---------|
| `--net-device_ip` | `net.device_ip` | `192.168.10.101` |
| `--net-host_ip_mask` | `net.host_ip_mask` | `192.168.10.2/24` |
| `--mem-start_addr` | `mem.start_addr` | `0x00000000` |
| `--mem-alignment` | `mem.alignment` | `64K` |
| `--mem-linux_size` | `mem.linux_size` | `512M` |
| `--mem-uboot_size` | `mem.uboot_size` | `512K` (accepted for compatibility, not used) |
| `--linux_console` | `linux_console` | `ttyAMA0,115200` |

```json
{"net": {"device_ip": "192.168.10.101"}, "mem": {"linux_size": "512M"}}
```

## Network

`ping`, `upload`, `download`, and `boot` without `--ymodem` need a network cable from the box to this computer, directly
or through a switch, and this computer needs the address from `--net-host_ip_mask`. Replace `eth0` with your port. The box drops the link between commands, so
NetworkManager has to leave the port alone. **This disconnects whatever else uses that port:**

```console
sudo nmcli device set eth0 managed no
sudo ip link set eth0 up
sudo ip addr replace 192.168.10.2/24 dev eth0
```

To undo it:

```console
sudo ip addr del 192.168.10.2/24 dev eth0
sudo nmcli device set eth0 managed yes
```

### Transfers

```console
make upload SUDO=1 SRC=image.bin ADDR=0x02000000
make download SUDO=1 NO_FETCH=1 ADDR=0x02000000 SIZE=10M DST=copy.bin
```

- The data goes to the box's **memory** only, so it is gone after a power cycle.
- `upload` accepts only addresses from `0x01000000` up to `0x3E000000` that are a multiple of 64. The bootloader itself
  uses the memory outside that range. Settings can't change this.
- `upload` refuses another chip than Hi3798MV100, if the startup log names one. With `--no-fetch` there is no log to
  check.
- `sudo` is needed because U-Boot expects a TFTP server on port 69. The program runs its own during the transfer, which
  offers only that one file, and only to the box. Stop any other TFTP server first. A firewall has to let the box reach
  UDP port 69.
- A transfer counts as successful only if every byte has arrived. An incomplete download isn't saved.

### Boot

```console
make boot SUDO=1 UIMAGE=uImage ROOTFS=rootfs.img
make boot YMODEM=1 UIMAGE=uImage ROOTFS=rootfs.img BOOT_ARGS="--upload-addr 0x08000000"
```

Both files must be made for the Hi3798MV100: a kernel in uImage form, and a root filesystem that Linux can run from
memory. It has to be much smaller than the box's 1 GB, because Linux copies it while starting. Nothing is written to the
eMMC by this program, but the Linux that you start could do so. A power cycle brings the installed system back.

| Option | Default | Meaning |
|--------|---------|---------|
| `--upload-addr ADDR` | top of `--mem-linux_size` | Where to put the kernel, followed by the root filesystem |
| `--initrd-size SIZE` | size of the file | Memory for the root filesystem |
| `--ymodem` | off | Use the serial line. Needs no network and no `sudo`, but about 15 minutes for 10 MB |
| `--no-wait` | off | End right after the start command, without showing the kernel's output |
| `--bootargs-ip VALUE` | built from the next four | Whole value of the kernel's `ip=` argument |
| `--bootargs-ip-gw IP` | this computer | Gateway |
| `--bootargs-ip-hostname NAME` | `hi3798mv100` | Host name |
| `--bootargs-ip-dns1 IP` | this computer | First DNS server |
| `--bootargs-ip-dns2 IP` | none | Second DNS server |

- The kernel's output is shown until it pauses for 5 seconds. Open the serial port with another program, such as picocom,
  to go on.
- The `--bootargs-ip` options only work if the kernel can set up the network itself (`CONFIG_IP_PNP`). The 4.4.35 kernel
  of the tested box can't, so set the address after the start, for example with `ip`.
- The address in the kernel file, to which U-Boot copies it, isn't checked. A wrong one can make the start fail, which a
  power cycle undoes.

## If the prompt isn't reached

The program gives up after `--console-timeout` seconds and says what it saw:

| Message | What to do |
|---------|------------|
| Nothing received | Check the box's power, the wiring (the adapter's RX goes to the box's TX), the port and the baud rate |
| No known U-Boot prompt appeared | If the last line shown is your box's prompt, pass it with `--prompt`. Unreadable text means a wrong baud rate |
| Startup was not interrupted | Power cycle the box and retry. If it always happens, the box may have interruption disabled |
| The box is running Android or Linux | Don't use `--no-fetch`; switch the box off and on when asked |

Add `--verbose` to see everything that the box sends.

## Differences from the Python version

Commands for this box keep working with only the program's name changed, if they use the actions and options above.
These things differ:

| Topic | Python version | Here |
|-------|----------------|------|
| Default device | A camera | `hi3798mv100`, the only one |
| Built-in prompts | Those of cameras and this box | Those of this box |
| Actions | Also `upload_y`, the actions for the eMMC, `boot --root` and `boot --env` | Not included |
| No action given | Connects, then does nothing | Refused as wrong usage |
| Sizes such as `0x1b` | The final `b` is read as "bytes", which gives 1 | 27 |
| `boot`, if the box refuses the kernel | Ends with success | Ends with a failure |
| Default of `--bootargs-ip-hostname` | `camera1` | `hi3798mv100` |
| Empty files | Sent | Refused, because the box can't confirm them |

## Develop

```console
make check
```

This runs the same formatting check, lints and tests as CI.

The tests need no box, no root and no network. Rules for changes are in
[the constitution](.specify/memory/constitution.md), and plans are in [specs](specs).
