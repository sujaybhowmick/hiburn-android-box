# Testing on a real Hi3798MV100 box

This guide covers what is built so far: reading U-Boot's variables with `printenv`, and the explanations when the
box can't be reached (tasks T026 and T031). It takes about 30 minutes.

Nothing here writes to the box's storage. After any step, a power cycle starts the installed system
as before: Android, or Linux if you have set the box up that way.

## You need

- The box and its power supply, with a way to switch the power off and on (pulling the plug is fine)
- A USB serial adapter connected to the box's serial pins
- This repository, Linux and Rust 1.101 or newer

## 1. Check the wiring

With the box **off**:

| Adapter | Box |
|---------|-----|
| GND | GND |
| RX | TX |
| TX | RX |
| VCC | **not connected** |

The adapter's signal voltage has to match the box's serial pins, usually 3.3 V. Check this before connecting a new
adapter: a 5 V one can damage the box.

## 2. Check the serial port

```console
ls -l /dev/ttyUSB*
id -nG
```

- The first command shows the port, normally `/dev/ttyUSB0`. If yours differs, add for example
  `SERIAL=/dev/ttyUSB1:115200` to every `make` command below.
- The second has to include `dialout`. If it doesn't, run `sudo usermod -aG dialout $USER`, then log out and back in.
  Until then you can add `SUDO=1` to every `make printenv` command. Don't use `sudo make`: root usually has no
  Rust, so the build fails.

Close picocom, minicom and any other program that uses the port.

## 3. Build and check without the box

```console
make check
make build
```

Both have to end without errors.

## 4. First run

```console
make printenv
```

1. The program says `Switch the box's power OFF, then press Enter.` Do that.
2. It says `Now switch the box's power ON.` Do that **only after this message**, and within a few seconds: the
   60-second limit is already running.
3. A list of variables such as `bootdelay=0` appears, within 30 seconds of switching on.

The box now waits at its U-Boot prompt, so its system doesn't start and the screen may stay blank. That is expected.

If it fails, go to [When something fails](#when-something-fails) before you continue.

## 5. Read again without a power cycle

Leave the box on and run:

```console
make printenv NO_FETCH=1
```

Expected: the same variables within a few seconds, without being asked to do anything.

## 6. Ten power cycles (T026)

This runs step 4 ten times and keeps the results in a private folder. Follow the messages each time, and note any
run that takes more than 30 seconds from switching on:

```console
mkdir -p -m 700 ~/box-test
for i in $(seq 10); do
  if make printenv > ~/box-test/run$i.txt && grep -q '^bootdelay=' ~/box-test/run$i.txt
  then echo "run $i: PASS"
  else echo "run $i: FAIL"
  fi
done | tee ~/box-test/summary.txt
```

Passed if all 10 runs say `PASS`, each within 30 seconds. Don't repeat a failed run to replace its result: even one
failure matters, because it means that Ctrl+C is sometimes missed.

## 7. No data from the box (T031, part 1)

1. Switch the box off and disconnect the wire at the adapter's **RX** pin.
2. Run `time make printenv` and follow the messages.

Expected, 60 to 65 seconds after you press Enter:

```text
Error: Nothing received from the box in 60 seconds.
Check its power, the wiring, the serial port and the baud rate.
```

`make` adds a line ending in `Error 1`. Then switch the box off and connect the wire again.

## 8. The installed system is running (T031, part 2)

1. Switch the box on and wait until Android or Linux has started completely.
2. Run:

```console
make printenv NO_FETCH=1
```

Expected within about 5 seconds:

```text
Error: The box is running Android or Linux, not U-Boot.
Power cycle it when the program asks for that.
The box isn't ready for commands. Retry without --no-fetch.
```

## 9. The installed system still works

Switch the box off and on without running the program. Android or Linux has to start normally.

## 10. Network (first part of T043)

Connect the box to this computer with a network cable and set up the port as in [the README](../README.md#network). Then
run:

```console
make ping
```

Expected after the power cycle: `Network is fine`. Then, with the box still on, run `make ping NO_FETCH=1`. Expected: the
same, without a power cycle.

## 11. Transfers (T043)

Keep the cable connected and leave the box at its prompt from step 10. This copies 10 MB of random data to the box's
memory and back, five times:

```console
mkdir -p -m 700 ~/box-test
head -c 10M /dev/urandom > ~/box-test/t.bin
for i in $(seq 5); do
  if make upload SUDO=1 NO_FETCH=1 SRC=$HOME/box-test/t.bin ADDR=0x02000000 &&
     make download SUDO=1 NO_FETCH=1 ADDR=0x02000000 SIZE=10M DST=$HOME/box-test/t$i.out &&
     cmp ~/box-test/t.bin ~/box-test/t$i.out
  then echo "transfer $i: IDENTICAL"
  else echo "transfer $i: FAIL"
  fi
done
```

Passed if all five say `IDENTICAL`. Then check that an unsafe address is refused at once, with nothing sent to the box:

```console
make upload NO_FETCH=1 SRC=$HOME/box-test/t.bin ADDR=0x00C00000
```

Expected: `Refused to write`, with the safe addresses. Finally switch the box off and on without the program. Its
system has to start normally.

## 12. Report the results

Copy this and fill it in:

```text
Date:
Step 4  first run:                 pass / fail
Step 5  without a power cycle:     pass / fail
Step 6  ten power cycles (T026):   __ of 10, slowest about __ seconds
Step 7  no data (T031):            pass / fail, after __ seconds
Step 8  system running (T031):     pass / fail
Step 9  system still starts:       yes / no
Step 10 ping:                      pass / fail
Step 11 transfers (T043):          __ of 5 identical
        unsafe address refused:    yes / no
        system still starts:       yes / no
Notes:
```

**The variables contain the box's MAC address, and this repository is public.** Don't paste them anywhere. To look
for something in a run without the lines that hold the address:

```console
grep -viE '([0-9a-f]{2}[:-]){5}[0-9a-f]{2}' ~/box-test/run1.txt
```

When you are done, delete the saved runs: `rm -r ~/box-test`

## When something fails

Repeat the command with `ARGS="--verbose"` to see everything the box sends. Lines from the box start with `<<`,
commands to it with `>>`. This output can contain the MAC address too.

| What you see | Likely cause and what to try |
|--------------|------------------------------|
| `cargo not found` | You used `sudo make`. Use `make printenv SUDO=1` |
| `Can't open serial port` | Wrong port, adapter unplugged, or missing `dialout` group: see step 2 |
| `Nothing received` in step 4 | RX and TX swapped, GND missing, box not switched on, or another program using the port |
| Unreadable characters with `--verbose` | Wrong baud rate or a loose GND wire. This box uses 115200 |
| `Startup was not interrupted` | Ctrl+C was missed or doesn't reach the box: check the wire from the adapter's TX to the box's RX, then retry. Count it as a failure in step 6 |
| `No known U-Boot prompt appeared` | If the last line shown is a prompt other than `fastboot#`, add `ARGS="--prompt 'THAT PROMPT'"` and report it |
| `Nothing received` in step 8 | The system's serial console may be turned off. Report it, it isn't dangerous |
| `The box can't reach` | Check the cable, and with `ip -br addr` that this computer has `192.168.10.2` on that port |
| `Can't start the TFTP server` | The message names the cause: add `SUDO=1`, stop another TFTP server, or give this computer the address |
| `made no progress` or `Retry count exceeded` | If `make ping` works, a firewall on this computer probably blocks UDP port 69 |
| `The box received a garbled command` | It failed 3 times in a row, so the line is noisy: use shorter wires and check GND. A single garbled command is typed again automatically and shows as `Garbled` with `--verbose` |

If interruption never works, stop and report it. Transfers and booting depend on it, so they aren't started until
step 6 passes 10 out of 10.
