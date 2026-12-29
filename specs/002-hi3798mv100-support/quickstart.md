# Quickstart: Validating Hi3798MV100 Support

Options and messages are in [contracts/cli.md](./contracts/cli.md).

## Without hardware

```console
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Expected: no warnings and all tests pass, with no box, root or network.

## On the box

Record results in the pull request, **without the MAC address** that `printenv` shows. Close any other
serial program first. Your user must be in the `dialout` group.

```console
cargo build --release
H="target/release/hiburn-android-box --serial /dev/ttyUSB0:115200"
```

### H1. Reach the console (Story 1)

```console
time $H printenv
```

Repeat for 10 power cycles. Expected: variables printed every time, within 30 seconds of power-on.

### H2. Failures (Story 2)

1. Disconnect the adapter's receive wire and run `$H printenv`. Expected: "nothing received" after 60 to
   65 seconds, and status 1.
2. Reconnect it, let Android start, and run `$H --no-fetch printenv`. Expected: told that the box is not
   in its bootloader.

### H3. Network and transfers (Story 3)

Connect the box to the computer and set up the port (replace `eth0`). The box drops the link between
commands, so NetworkManager must leave the port alone:

```console
sudo nmcli device set eth0 managed no
sudo ip link set eth0 up
sudo ip addr replace 192.168.10.2/24 dev eth0
```

If port 69 is in use, stop the other TFTP server, for example `sudo systemctl stop tftpd-hpa`.

```console
head -c 10M /dev/urandom > /tmp/t.bin
$H ping
sudo $H --no-fetch upload --src /tmp/t.bin --addr 0x02000000
sudo $H --no-fetch download --dst /tmp/t.out --addr 0x02000000 --size 10M
cmp /tmp/t.bin /tmp/t.out && echo identical
```

Expected: `Network is fine`, then `identical`. Repeat the last three commands until done 5 times.

### H4. Unsafe upload is refused (Story 3)

```console
$H --no-fetch upload --src /tmp/t.bin --addr 0x00C00000
```

Expected: refused at once, with nothing sent.

### H5. Boot (Story 4, needs compatible images)

```console
sudo $H boot --uimage uImage --rootfs rootfs.img
$H boot --ymodem --uimage uImage --rootfs rootfs.img
```

Expected: kernel output both times. The second takes about 15 minutes per 10 MB.

### H6. The installed system is untouched

Power cycle without HiBurn. Expected: the installed system starts normally.

## Undo the network setup

```console
sudo ip addr del 192.168.10.2/24 dev eth0
sudo nmcli device set eth0 managed yes
```
