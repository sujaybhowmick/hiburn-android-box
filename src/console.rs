//! The U-Boot console.

use std::net::Ipv4Addr;
use std::time::Duration;

use crate::device;
use crate::error::{Error, Result};
use crate::transport::Transport;
use crate::ymodem;

/// Time since some fixed moment
pub type Clock = Box<dyn Fn() -> Duration>;

const PROMPT: &str = "fastboot#";
const CTRL_C: &[u8] = b"\x03";
/// With `bootdelay=0` U-Boot checks for Ctrl+C only once, so one has to be waiting already.
const CTRL_C_INTERVAL: Duration = Duration::from_millis(40);
const DRAIN_QUIET_TIME: Duration = Duration::from_millis(300);
const DRAIN_MAX_TIME: Duration = Duration::from_secs(3);
const READY_LIMIT: Duration = Duration::from_secs(5);
const TYPE_ATTEMPTS: usize = 3;
const ECHO_LIMIT: Duration = Duration::from_secs(5);
const ECHO_QUIET_TIME: Duration = Duration::from_secs(1);
const REPLY_LIMIT: Duration = Duration::from_secs(60);
/// A kernel that has printed nothing for this long is left alone.
const KERNEL_QUIET_TIME: Duration = Duration::from_secs(5);
/// `tftp` prints it for every 64 blocks. Its marks for repeated attempts are different.
const PROGRESS: u8 = b'#';
const SHOWN_LINES: usize = 10;

pub struct Console {
    transport: Box<dyn Transport>,
    clock: Clock,
    prompts: Vec<String>,
    verbose: bool,
    startup_log: Vec<String>,
    /// Received, but not a complete line yet. The prompt never is.
    pending: Vec<u8>,
}

impl Console {
    pub fn new(
        transport: Box<dyn Transport>,
        clock: Clock,
        extra_prompts: &[String],
        verbose: bool,
    ) -> Self {
        let mut prompts = vec![PROMPT.to_owned()];
        prompts.extend_from_slice(extra_prompts);
        Self {
            transport,
            clock,
            prompts,
            verbose,
            startup_log: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Lines received while waiting for the prompt
    pub fn startup_log(&self) -> &[String] {
        &self.startup_log
    }

    pub fn discard_input(&mut self) -> Result<()> {
        self.pending.clear();
        self.transport.discard_input()
    }

    /// Keeps sending Ctrl+C while the box starts, until the prompt appears.
    pub fn interrupt_startup(&mut self, limit: Duration) -> Result<()> {
        self.reach_prompt(limit, "")
    }

    /// For a box that is at its prompt already. An empty line must not be used to find out, because U-Boot
    /// repeats its last command then.
    pub fn expect_prompt(&mut self, limit: Duration) -> Result<()> {
        let advice = "\nThe box isn't ready for commands. Retry without --no-fetch.";
        self.reach_prompt(limit.min(READY_LIMIT), advice)
    }

    fn reach_prompt(&mut self, limit: Duration, advice: &str) -> Result<()> {
        self.trace("Sending Ctrl+C until the prompt appears");
        let deadline = self.now() + limit;
        let mut next_ctrl_c = self.now();
        loop {
            if self.now() >= next_ctrl_c {
                next_ctrl_c = self.now() + CTRL_C_INTERVAL;
                self.transport.write_all(CTRL_C)?;
            }
            self.receive(next_ctrl_c.saturating_sub(self.now()))?;
            while let Some(line) = self.take_line() {
                if self.starts_with_prompt(&line) {
                    return self.drain();
                }
                let has_started = line.starts_with("Starting kernel");
                self.startup_log.push(line);
                if has_started {
                    return Err(Error::new(format!(
                        "Startup was not interrupted: the operating system is starting.\n\
                         Power cycle the box and retry.{advice}"
                    )));
                }
            }
            if self.starts_with_prompt(&self.partial_line()) {
                return self.drain();
            }
            if self.now() >= deadline {
                return Err(Error::new(self.explain_missing_prompt(limit) + advice));
            }
        }
    }

    fn explain_missing_prompt(&self, limit: Duration) -> String {
        let seconds = limit.as_secs_f64();
        let mut lines = self.startup_log.clone();
        lines.push(self.partial_line());
        let lines = last_lines(&lines);
        if lines.is_empty() {
            return format!(
                "Nothing received from the box in {seconds} seconds.\n\
                 Check its power, the wiring, the serial port and the baud rate."
            );
        }
        if lines
            .iter()
            .any(|line| has_shell_prompt(line) || has_login_prompt(line))
        {
            return "The box is running Android or Linux, not U-Boot.\n\
                    Power cycle it when the program asks for that."
                .to_owned();
        }
        format!(
            "No known U-Boot prompt appeared in {seconds} seconds.{}\n\
             If the last one is your box's prompt, pass it with --prompt.",
            format_lines(&lines)
        )
    }

    /// Drops the additional prompts caused by repeated Ctrl+C.
    fn drain(&mut self) -> Result<()> {
        let deadline = self.now() + DRAIN_MAX_TIME;
        while self.now() < deadline && self.receive(DRAIN_QUIET_TIME)? {}
        self.pending.clear();
        self.trace("The prompt is ready");
        Ok(())
    }

    pub fn printenv(&mut self) -> Result<Vec<String>> {
        self.run("printenv")
    }

    /// Sets a variable until the next power cycle.
    pub fn setenv(&mut self, name: &str, value: &str) -> Result<()> {
        check_value(name, value)?;
        let value = value.replace(';', "\\;");
        self.run(&format!("setenv {name} {value}")).map(drop)
    }

    /// Fails unless the host answers the box.
    pub fn ping(&mut self, host: Ipv4Addr) -> Result<()> {
        let reply = self.run(&format!("ping {host}"))?;
        let alive = format!("host {host} is alive");
        if reply.iter().any(|line| line.trim() == alive) {
            return Ok(());
        }
        Err(Error::new(format!(
            "The box can't reach {host}.{}\n\
             Check the network cable, and that this computer has the address {host} on that port.",
            format_lines(&last_lines(&reply))
        )))
    }

    /// Copies a file from the TFTP server to the box's memory. The caller has to check the address.
    pub fn tftp_upload(&mut self, addr: u64, name: &str) -> Result<Vec<String>> {
        self.run_transfer(&format!("tftp {addr:#x} {name}"))
    }

    /// Copies the box's memory to a file on the TFTP server.
    pub fn tftp_download(&mut self, addr: u64, name: &str, size: u64) -> Result<Vec<String>> {
        device::check_reads(addr, size)?; // U-Boot would write instead, if the size were 0
        self.run_transfer(&format!("tftp {addr:#x} {name} {size:#x}"))
    }

    /// Copies `data` to the box's memory over the serial line. The caller has to check the address.
    pub fn loady(
        &mut self,
        addr: u64,
        data: &[u8],
        progress: &mut dyn FnMut(usize),
    ) -> Result<Vec<String>> {
        let command = &format!("loady {addr:#x}");
        self.send_command(command)?;
        let deadline = self.now() + REPLY_LIMIT;
        // The line has to be complete, because its address may contain the letter that asks for the first packet
        while let Some(line) = self.next_line(deadline)? {
            check_known(&line)?;
            if line.starts_with("## Ready") {
                let received = std::mem::take(&mut self.pending);
                self.pending =
                    ymodem::send(&mut *self.transport, &*self.clock, received, data, progress)?;
                return self.read_reply(command, false);
            }
        }
        let problem = format!("didn't begin in {} seconds.", REPLY_LIMIT.as_secs());
        self.stop_command(command, &problem, &[])
    }

    /// Starts a kernel, and passes its output to `show` until it pauses.
    pub fn bootm(&mut self, addr: u64, show: &mut dyn FnMut(&str)) -> Result<()> {
        self.bootm_without_waiting(addr)?;
        let deadline = self.now() + REPLY_LIMIT;
        let mut lines = Vec::new();
        let mut is_started = false;
        let mut is_first = true;
        loop {
            while let Some(line) = self.take_line() {
                // The echo of Enter
                if std::mem::take(&mut is_first) && line.is_empty() {
                    continue;
                }
                if self.is_prompt(&line) {
                    return Err(not_started(&lines));
                }
                show(&line);
                is_started |= line.contains("Starting kernel");
                lines.push(line);
            }
            let partial = self.partial_line();
            if self.is_prompt(&partial) {
                return Err(not_started(&lines));
            }
            let left = deadline.saturating_sub(self.now());
            let has_ended = left.is_zero() || !self.receive(left.min(KERNEL_QUIET_TIME))?;
            if has_ended && is_started {
                if !partial.is_empty() {
                    show(&partial);
                }
                return Ok(());
            }
            if left.is_zero() {
                return Err(not_started(&lines));
            }
        }
    }

    pub fn bootm_without_waiting(&mut self, addr: u64) -> Result<()> {
        self.send_command(&format!("bootm {addr:#x}"))
    }

    /// The next complete line, or nothing after the deadline
    fn next_line(&mut self, deadline: Duration) -> Result<Option<String>> {
        loop {
            if let Some(line) = self.take_line() {
                return Ok(Some(line));
            }
            if self.now() >= deadline {
                return Ok(None);
            }
            self.receive(deadline - self.now())?;
        }
    }

    fn send_command(&mut self, command: &str) -> Result<()> {
        self.type_command(command)?;
        self.transport.write_all(b"\n")
    }

    fn run_transfer(&mut self, command: &str) -> Result<Vec<String>> {
        self.send_command(command)?;
        self.read_reply(command, true)
    }

    /// Runs a command and returns its output. Not public, so that nothing outside can send commands that
    /// write to the box's storage.
    fn run(&mut self, command: &str) -> Result<Vec<String>> {
        self.send_command(command)?;
        self.read_reply(command, false)
    }

    /// Types a command without running it, and checks its echo. The box sometimes loses a character, so a
    /// garbled command is cleared and typed again.
    fn type_command(&mut self, command: &str) -> Result<()> {
        let mut echo = String::new();
        for _ in 0..TYPE_ATTEMPTS {
            self.trace(&format!(">> {command}"));
            self.transport.write_all(command.as_bytes())?;
            let deadline = self.now() + ECHO_LIMIT;
            loop {
                echo = self.typed_text();
                if echo == command {
                    self.pending.clear();
                    return Ok(());
                }
                if self.now() >= deadline || !self.receive(ECHO_QUIET_TIME)? {
                    break;
                }
            }
            self.trace(&format!("Garbled, the box received: {echo}"));
            self.transport.write_all(CTRL_C)?;
            self.drain()?;
        }
        Err(Error::new(format!(
            "The box received a garbled command {TYPE_ATTEMPTS} times. It was not run.\n  \
             sent:     {command}\n  received: {echo}"
        )))
    }

    /// What follows the prompt, if there is one, on the line that isn't complete yet
    fn typed_text(&self) -> String {
        let start = self.pending.iter().rposition(|byte| *byte == b'\n');
        let line = clean(&self.pending[start.map_or(0, |end| end + 1)..]);
        self.prompts
            .iter()
            .find_map(|prompt| line.strip_prefix(prompt))
            .unwrap_or(&line)
            .trim_start()
            .to_owned()
    }

    /// The time limit of a transfer counts from its last sign of progress.
    fn read_reply(&mut self, command: &str, is_transfer: bool) -> Result<Vec<String>> {
        let mut deadline = self.now() + REPLY_LIMIT;
        let mut reply = Vec::new();
        let mut is_first = true;
        loop {
            while let Some(line) = self.take_line() {
                // The echo of Enter
                if std::mem::take(&mut is_first) && line.is_empty() {
                    continue;
                }
                if self.is_prompt(&line) {
                    return Ok(reply);
                }
                check_known(&line)?;
                let has_failed = is_transfer && has_transfer_failed(&line);
                reply.push(line);
                if has_failed {
                    return self.stop_command(command, "failed.", &reply);
                }
            }
            if self.is_prompt(&self.partial_line()) {
                self.pending.clear();
                return Ok(reply);
            }
            if self.now() >= deadline {
                reply.push(self.partial_line());
                let limit = REPLY_LIMIT.as_secs();
                let problem = if is_transfer {
                    format!(
                        "made no progress in {limit} seconds. Check the network with the ping action. \
                         If that works, a firewall may be blocking UDP port 69 on this computer."
                    )
                } else {
                    format!("didn't finish in {limit} seconds.")
                };
                return self.stop_command(command, &problem, &reply);
            }
            let received = self.pending.len();
            self.receive(deadline - self.now())?;
            if is_transfer && self.pending[received..].contains(&PROGRESS) {
                deadline = self.now() + REPLY_LIMIT;
            }
        }
    }

    /// Leaves the box at its prompt.
    fn stop_command<T>(&mut self, command: &str, problem: &str, reply: &[String]) -> Result<T> {
        self.transport.write_all(CTRL_C)?;
        Err(Error::new(format!(
            "U-Boot's command '{command}' {problem}{}",
            format_lines(&last_lines(reply))
        )))
    }

    /// Waits for more input. Returns whether any has arrived.
    fn receive(&mut self, timeout: Duration) -> Result<bool> {
        let mut buf = [0; 64];
        let count = self.transport.read(&mut buf, timeout)?;
        self.pending.extend_from_slice(&buf[..count]);
        Ok(count > 0)
    }

    fn take_line(&mut self) -> Option<String> {
        let end = self.pending.iter().position(|byte| *byte == b'\n')?;
        let line: Vec<u8> = self.pending.drain(..=end).collect();
        let line = clean(&line);
        self.trace(&format!("<< {line}"));
        Some(line)
    }

    fn partial_line(&self) -> String {
        clean(&self.pending)
    }

    fn starts_with_prompt(&self, line: &str) -> bool {
        self.prompts.iter().any(|prompt| line.starts_with(prompt))
    }

    fn is_prompt(&self, line: &str) -> bool {
        self.prompts.iter().any(|prompt| line.trim() == prompt)
    }

    fn now(&self) -> Duration {
        (self.clock)()
    }

    fn trace(&self, text: &str) {
        if self.verbose {
            eprintln!("{text}");
        }
    }
}

fn check_known(line: &str) -> Result<()> {
    if line.starts_with("Unknown command '") {
        return Err(Error::new(format!(
            "The box's U-Boot can't do this: {line}"
        )));
    }
    Ok(())
}

fn not_started(lines: &[String]) -> Error {
    let lines = format_lines(&last_lines(lines));
    Error::new(format!("The kernel did not start.{lines}"))
}

/// Refuses what could start a second command, or can't be typed.
pub fn check_value(name: &str, value: &str) -> Result<()> {
    if value.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        return Ok(());
    }
    Err(Error::new(format!(
        "The value for U-Boot's variable '{name}' has characters that can't be sent: {value:?}."
    )))
}

/// U-Boot would start the transfer again after these, and restart the box in the end.
fn has_transfer_failed(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("TFTP error:") || line.starts_with("Retry count exceeded")
}

/// Without line endings, and without the null bytes that appear when the power is switched on
fn clean(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_start_matches(['\0', '\r'])
        .trim_end_matches(['\r', '\n'])
        .to_owned()
}

/// The last lines that aren't blank
fn last_lines(lines: &[String]) -> Vec<&str> {
    let mut lines: Vec<_> = lines
        .iter()
        .map(|line| line.trim_end())
        .filter(|line| !line.is_empty())
        .collect();
    lines.split_off(lines.len().saturating_sub(SHOWN_LINES))
}

/// Ready to be added to a message
fn format_lines(lines: &[&str]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    format!("\nLast lines received:\n  {}", lines.join("\n  "))
}

/// Recognises `box login:`, also with a name typed after it.
fn has_login_prompt(line: &str) -> bool {
    let mut words = line.split_whitespace();
    words.next().is_some_and(|host| host != "last") && words.next() == Some("login:")
}

/// Recognises prompts such as `130|root@Hi3798MV100:/ #`, also after the `^C` that a shell shows.
fn has_shell_prompt(line: &str) -> bool {
    let is_name = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    line.match_indices('@').any(|(at, _)| {
        let before = line[..at].trim_end_matches(is_name);
        let user = &line[before.len()..at];
        let has_user = match before.chars().last() {
            None | Some('|') => !user.is_empty(),
            Some('^') => user.len() > 1 && user.starts_with('C'),
            _ => false,
        };
        let after = &line[at + 1..];
        let path = after.trim_start_matches(is_name);
        let has_host = path.len() < after.len();
        let Some(path) = path.strip_prefix(':') else {
            return false;
        };
        let (path, rest) = path.split_once(' ').unwrap_or((path, ""));
        let has_end = path.contains(['#', '$']) || rest.trim_start().starts_with(['#', '$']);
        has_user && has_host && has_end
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::fake::{Fake, Item, data, endless, silence};

    const LIMIT: Duration = Duration::from_secs(60);
    const PROMPT: &str = "fastboot# ";
    const LOG: &str = include_str!("../tests/fixtures/hi3798mv100_boot.log");

    fn console(fake: &Fake) -> Console {
        console_with(fake, &[])
    }

    fn console_with(fake: &Fake, prompts: &[&str]) -> Console {
        let prompts: Vec<_> = prompts.iter().map(|p| p.to_string()).collect();
        Console::new(Box::new(fake.clone()), fake.clock(), &prompts, false)
    }

    /// Startup output up to the moment when Ctrl+C is accepted
    fn startup() -> Item {
        let end = LOG.find("Press Ctrl+C").unwrap();
        let line_end = end + LOG[end..].find('\n').unwrap() + 1;
        data(LOG[..line_end].replace('\n', "\r\n"))
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn prompt_after_the_recorded_startup() {
        let fake = Fake::new([silence(3000), startup(), data(PROMPT)]);
        let mut console = console(&fake);
        console.interrupt_startup(LIMIT).unwrap();
        assert!(fake.now() < seconds(5));
        let cpu = "CPU:           Hi3798Mv100 ".to_owned();
        assert!(console.startup_log().contains(&cpu));
    }

    #[test]
    fn prompt_variants() {
        for (name, script) in [
            ("split", vec![data("fast"), silence(100), data("boot# ")]),
            ("nulls", vec![data("\0\0\0fastboot# ")]),
            (
                "null, then prompt",
                vec![data("\0"), silence(500), data(PROMPT)],
            ),
            ("leftover input", vec![data("fastboot# \x03reset\r\n")]),
            (
                "unreadable bytes",
                vec![data(b"\xff\xfe\x80\r\nfastboot# ")],
            ),
        ] {
            let fake = Fake::new(script);
            let result = console(&fake).interrupt_startup(LIMIT);
            assert_eq!(result, Ok(()), "{name}");
            assert!(fake.now() < seconds(2), "{name}");
        }
    }

    #[test]
    fn lookalikes_are_not_prompts() {
        for text in [
            "Starting fastboot# now\r\n",
            "root@Hi3798MV100:/ # ",
            "hisilicon # ",
        ] {
            let fake = Fake::new([data(text)]);
            assert!(console(&fake).interrupt_startup(LIMIT).is_err(), "{text}");
            assert!(fake.now() >= LIMIT, "{text}");
        }
    }

    #[test]
    fn waiting_ends_with_the_limit() {
        for script in [vec![], vec![endless("noise\r\n")]] {
            let fake = Fake::new(script);
            assert!(console(&fake).interrupt_startup(seconds(7)).is_err());
            assert!(fake.now() >= seconds(7) && fake.now() < seconds(9));
        }
    }

    #[test]
    fn ctrl_c_is_always_waiting() {
        let fake = Fake::new([silence(1000), startup(), silence(333), data(PROMPT)]);
        console(&fake).interrupt_startup(LIMIT).unwrap();
        let mut last = Duration::ZERO;
        for (time, bytes) in fake.sent() {
            assert_eq!(bytes, b"\x03");
            let gap = time - last;
            assert!(gap <= Duration::from_millis(50), "{gap:?} at {time:?}");
            assert!(
                time == last || gap >= Duration::from_millis(30),
                "{gap:?} floods"
            );
            last = time;
        }
        assert!(last > Duration::from_millis(1400));
    }

    #[test]
    fn extra_prompts_do_not_reach_the_next_command() {
        let fake = Fake::new([data(PROMPT)])
            .on_ctrl_c("<INTERRUPT>\r\nfastboot# ")
            .reply("printenv", [data("bootdelay=0\r\n"), data(PROMPT)]);
        let mut console = console(&fake);
        console.interrupt_startup(LIMIT).unwrap();
        assert_eq!(console.printenv().unwrap(), ["bootdelay=0"]);
    }

    #[test]
    fn draining_ends_after_3_seconds() {
        let noise = (0..100).flat_map(|_| [data("noise\r\n"), silence(100)]);
        let fake = Fake::new([data(PROMPT)].into_iter().chain(noise));
        console(&fake).interrupt_startup(LIMIT).unwrap();
        assert!(fake.now() >= seconds(3) && fake.now() < seconds(4));
    }

    #[test]
    fn additional_prompts() {
        for (prompts, prompt, ok) in [
            (vec!["myboard>"], "myboard> ", true),
            (vec!["a$", "myboard>"], "myboard> ", true),
            (vec!["myboard>"], PROMPT, true),
            (vec!["myboard>"], "other> ", false),
        ] {
            let fake = Fake::new([data(prompt)]);
            let result = console_with(&fake, &prompts).interrupt_startup(LIMIT);
            assert_eq!(result.is_ok(), ok, "{prompts:?} {prompt}");
        }
    }

    #[test]
    fn console_that_is_already_ready() {
        let fake = Fake::default().on_ctrl_c("<INTERRUPT>\r\nfastboot# ");
        console(&fake).expect_prompt(LIMIT).unwrap();
        // U-Boot repeats its last command when it receives an empty line
        assert!(fake.sent_bytes().iter().all(|byte| *byte == 0x03));

        let fake = Fake::default();
        assert!(console(&fake).expect_prompt(LIMIT).is_err());
        assert!(fake.now() >= seconds(5) && fake.now() < seconds(6));

        let fake = Fake::default();
        assert!(console(&fake).expect_prompt(seconds(2)).is_err());
        assert!(fake.now() < seconds(3), "a shorter limit is respected");
    }

    #[test]
    fn reply_has_neither_echo_nor_prompt() {
        for (name, items) in [
            ("whole", vec![data("a=1\r\n\r\nb=2\r\nfastboot# ")]),
            (
                "split",
                vec![
                    data("a=1\r"),
                    silence(700),
                    data("\n\r\nb=2\r\nfast"),
                    silence(700),
                    data("boot# "),
                ],
            ),
        ] {
            let fake = Fake::default().reply("printenv", items);
            let reply = console(&fake).printenv().unwrap();
            assert_eq!(reply, ["a=1", "", "b=2"], "{name}");
            assert_eq!(fake.sent_bytes(), b"printenv\n");
            assert!(fake.now() < seconds(3));
        }
    }

    #[test]
    fn commands_in_a_row() {
        let fake = Fake::default().reply("printenv", [data("a=1\r\nfastboot# ")]);
        let mut console = console(&fake);
        for _ in 0..3 {
            assert_eq!(console.printenv().unwrap(), ["a=1"]);
        }
    }

    #[test]
    fn garbled_command_is_typed_again() {
        // Seen on the real box: it received "rintenv"
        let fake = Fake::default()
            .on_ctrl_c("<INTERRUPT>\r\nfastboot# ")
            .reply("printenv", [data("a=1\r\nfastboot# ")])
            .losing(2);
        assert_eq!(console(&fake).printenv().unwrap(), ["a=1"]);
        let sent = fake.sent_bytes();
        assert_eq!(sent, b"printenv\x03printenv\x03printenv\n");
        assert!(fake.now() < seconds(5));
    }

    #[test]
    fn garbled_command_is_never_run() {
        for fake in [
            Fake::default() // loses a character every time
                .on_ctrl_c("<INTERRUPT>\r\nfastboot# ")
                .reply("printenv", [data("a=1\r\nfastboot# ")])
                .losing(99),
            Fake::default(), // no echo at all
        ] {
            let message = console(&fake).printenv().unwrap_err().to_string();
            assert!(message.contains("garbled"), "{message}");
            assert!(message.contains("printenv"), "{message}");
            assert!(!fake.sent_bytes().contains(&b'\n'));
            assert!(fake.now() < seconds(10));
        }
    }

    #[test]
    fn unknown_command() {
        let answer = "Unknown command 'printenv' - try 'help'\r\nfastboot# ";
        let fake = Fake::default().reply("printenv", [data(answer)]);
        let message = console(&fake).printenv().unwrap_err().to_string();
        assert!(message.contains("Unknown command 'printenv'"), "{message}");
    }

    #[test]
    fn stuck_command_is_stopped() {
        for items in [vec![], vec![data("last words\r\n"), endless("T ")]] {
            let fake = Fake::default().reply("printenv", items.clone());
            let message = console(&fake).printenv().unwrap_err().to_string();
            assert!(message.contains("printenv"), "{message}");
            assert_eq!(message.contains("last words"), !items.is_empty());
            assert!(fake.now() >= LIMIT && fake.now() < seconds(63));
            assert_eq!(fake.sent().last().unwrap().1, b"\x03");
        }
    }

    #[test]
    fn setenv_escapes_and_checks_values() {
        let fake = Fake::default().reply("setenv bootargs a=1\\;b c", [data(PROMPT)]);
        console(&fake).setenv("bootargs", "a=1;b c").unwrap();
        assert_eq!(fake.sent_bytes(), b"setenv bootargs a=1\\;b c\n");

        for value in ["a\nreset", "a\rreset", "\x03", "\t", "\x7f", "caf\u{e9}"] {
            let fake = Fake::default();
            let message = console(&fake).setenv("x", value).unwrap_err().to_string();
            assert!(message.contains("x"), "{message}");
            assert!(fake.sent_bytes().is_empty(), "{value:?} was sent");
        }
    }

    #[test]
    fn ping_answers() {
        let host = Ipv4Addr::new(192, 168, 10, 2);
        let ping = |answer: &str| {
            let fake = Fake::default().reply("ping 192.168.10.2", [data(answer), data(PROMPT)]);
            console(&fake).ping(host)
        };
        let device = "Using eth0 device\r\n";
        ping(&format!("{device}host 192.168.10.2 is alive\r\n")).unwrap();
        ping("host 192.168.10.2 is alive\r\n\r\n").unwrap();
        for answer in [
            "ping failed; host 192.168.10.2 is not alive\r\n",
            "host 192.168.10.20 is alive\r\n",
            "*** ERROR: `ethaddr' not set\r\n",
            "",
        ] {
            let message = ping(answer).unwrap_err().to_string();
            assert!(message.contains("192.168.10.2"), "{message}");
            assert!(message.contains("cable"), "{message}");
            assert!(message.contains(answer.trim_end()), "{message}");
        }
    }

    const UPLOAD: &str = "tftp 0x2000000 file";

    #[test]
    fn transfers() {
        let done = "Downloading: *\x08#\r\ndone\r\nBytes transferred = 5 (5 hex)\r\n";
        let fake = Fake::default().reply(UPLOAD, [data(done), data(PROMPT)]);
        let reply = console(&fake).tftp_upload(0x0200_0000, "file").unwrap();
        assert_eq!(reply.last().unwrap(), "Bytes transferred = 5 (5 hex)");

        let fake = Fake::default().reply("tftp 0x2000000 file 0x1f", [data(PROMPT)]);
        let mut console = console(&fake);
        console.tftp_download(0x0200_0000, "file", 0x1F).unwrap();
        let count = fake.sent_bytes().len();
        // Would make U-Boot write to its memory
        assert!(console.tftp_download(0x0200_0000, "file", 0).is_err());
        assert_eq!(fake.sent_bytes().len(), count);
    }

    #[test]
    fn progress_extends_the_limit_of_a_transfer() {
        let progress = (0..3).flat_map(|_| [silence(35_000), data("#")]);
        let end = [data("\r\ndone\r\n"), data(PROMPT)];
        let fake = Fake::default().reply(UPLOAD, progress.chain(end));
        console(&fake).tftp_upload(0x0200_0000, "file").unwrap();

        // Marks of repeated attempts aren't progress
        for mark in ["T ", "%"] {
            let fake = Fake::default().reply(UPLOAD, [data("#"), endless(mark)]);
            let result = console(&fake).tftp_upload(0x0200_0000, "file");
            let message = result.unwrap_err().to_string();
            assert!(message.contains("no progress"), "{message}");
            assert!(message.contains("ping"), "{message}");
            assert!(fake.now() >= LIMIT && fake.now() < seconds(63));
            assert_eq!(fake.sent().last().unwrap().1, b"\x03");
        }
    }

    #[test]
    fn failed_transfer_ends_at_once() {
        // U-Boot would start again, and restart the box in the end
        for text in [
            "TFTP error: 'Disk full' (3)",
            "Retry count exceeded; starting again",
        ] {
            let output = format!("Downloading: *\x08#\r\n{text}\r\n");
            let fake = Fake::default().reply(UPLOAD, [data(output), endless("#")]);
            let result = console(&fake).tftp_upload(0x0200_0000, "file");
            let message = result.unwrap_err().to_string();
            assert!(message.contains(text), "{message}");
            assert!(fake.now() < seconds(3));
            assert_eq!(fake.sent().last().unwrap().1, b"\x03");
        }
    }

    const BOOTM: &str = "bootm 0x2000000";
    const KERNEL: &str = "\r\nStarting kernel ...\r\n\r\n[    0.0] Linux version 4\r\n";

    fn bootm(items: Vec<Item>) -> (Result<()>, Vec<String>, Fake) {
        let fake = Fake::default().reply(BOOTM, items);
        let mut shown = Vec::new();
        let result = console(&fake).bootm(0x0200_0000, &mut |line| shown.push(line.to_owned()));
        (result, shown, fake)
    }

    #[test]
    fn started_kernel() {
        let (result, shown, fake) = bootm(vec![data("## Booting\r\n"), data(KERNEL), data("half")]);
        assert_eq!(result, Ok(()));
        assert_eq!(shown[0], "## Booting");
        assert_eq!(
            shown[shown.len() - 2..],
            ["[    0.0] Linux version 4", "half"]
        );
        assert!(fake.now() >= seconds(5) && fake.now() < seconds(8));

        // A kernel that never stops talking
        let (result, _, fake) = bootm(vec![data(KERNEL), endless("[    1.0] more\r\n")]);
        assert_eq!(result, Ok(()));
        assert!(fake.now() >= LIMIT && fake.now() < seconds(63));
        assert!(!fake.sent_bytes().contains(&0x03), "it could reach Linux");
    }

    #[test]
    fn refused_kernel() {
        let answer = "Wrong Image Format for bootm command\r\nERROR: can't get kernel image!\r\n";
        let (result, _, fake) = bootm(vec![data(answer), data(PROMPT)]);
        let message = result.unwrap_err().to_string();
        assert!(message.contains("did not start"), "{message}");
        assert!(message.contains("Wrong Image Format"), "{message}");
        assert!(fake.now() < seconds(3));

        for items in [vec![], vec![data("Loading\r\n")]] {
            let (result, _, fake) = bootm(items);
            let message = result.unwrap_err().to_string();
            assert!(message.contains("did not start"), "{message}");
            assert!(fake.now() >= LIMIT && fake.now() < seconds(63));
        }
    }

    #[test]
    fn start_without_waiting() {
        let fake = Fake::default().reply(BOOTM, [data(KERNEL)]);
        let mut console = console(&fake);
        console.bootm_without_waiting(0x0200_0000).unwrap();
        assert_eq!(fake.sent_bytes(), b"bootm 0x2000000\n");
        assert!(fake.now() < seconds(1));
    }

    #[test]
    fn loady_that_does_not_begin() {
        let answer = "Unknown command 'loady' - try 'help'\r\nfastboot# ";
        for (items, expected) in [
            (vec![data(answer)], "Unknown command 'loady'"),
            (vec![], "60 seconds"),
        ] {
            let fake = Fake::default().reply("loady 0x2000000", items);
            let result = console(&fake).loady(0x0200_0000, b"x", &mut |_| {});
            let message = result.unwrap_err().to_string();
            assert!(message.contains(expected), "{message}");
            assert!(fake.now() < seconds(63));
        }
    }

    fn failure(fake: &Fake) -> String {
        let result = console(fake).interrupt_startup(LIMIT);
        result.unwrap_err().to_string()
    }

    #[test]
    fn nothing_received() {
        for script in [vec![], vec![data("\0\0"), silence(100), data("\0")]] {
            let message = failure(&Fake::new(script)).to_lowercase();
            for expected in ["nothing received", "60 seconds", "power", "wiring", "baud"] {
                assert!(message.contains(expected), "{message}");
            }
            assert!(!message.contains("--prompt"), "{message}");
        }
    }

    #[test]
    fn unknown_prompt_shows_the_last_lines() {
        let lines: String = (1..=15).map(|i| format!("line {i}.\r\n\r\n")).collect();
        let message = failure(&Fake::new([data(lines), data("myboard> ")]));
        assert!(message.contains("--prompt"), "{message}");
        assert!(message.contains("\n  myboard>\n"), "{message}");
        assert!(message.contains("line 7."), "{message}");
        assert!(!message.contains("line 6."), "10 lines at most: {message}");
        assert!(!message.to_lowercase().contains("nothing received"));
    }

    #[test]
    fn starting_kernel_ends_the_attempt_at_once() {
        let log = LOG.replace('\n', "\r\n");
        let fake = Fake::new([data(log), endless("[    1.0] kernel\r\n")]);
        let message = failure(&fake);
        assert!(message.contains("not interrupted"), "{message}");
        assert!(message.contains("ower cycle"), "{message}");
        assert!(fake.now() < seconds(2));
    }

    #[test]
    fn running_operating_system_is_recognised() {
        for text in [
            "root@Hi3798MV100:/ # ",
            "^C\r\n130|root@Hi3798MV100:/ # ",
            "^C130|root@Hi3798MV100:/ # ",
            "shell@box:/ $ ",
            "user@box:~/work$ ",
            "\r\nDebian GNU/Linux 13 box ttyAMA0\r\n\r\nbox login: ",
            "box login: root\r\nPassword: ",
            "root@Hi3798MV100:/ # \r\nrtk_btusb: noise\r\n",
        ] {
            let message = failure(&Fake::new([data(text)]));
            assert!(message.contains("Android or Linux"), "{text}: {message}");
            assert!(message.contains("ower cycle"), "{message}");
            assert!(!message.contains("--prompt"), "{message}");
        }
        for text in [
            "mail user@box: hello\r\n",
            "@:#\r\n",
            "a@b #\r\n",
            "last login: never\r\n",
        ] {
            let message = failure(&Fake::new([data(text)]));
            assert!(!message.contains("Android or Linux"), "{text}: {message}");
        }
    }

    #[test]
    fn console_that_is_not_ready_has_advice() {
        for (script, cause) in [
            (vec![], "othing received"),
            (vec![data("root@Hi3798MV100:/ # ")], "Android or Linux"),
            (vec![data("other> ")], "--prompt"),
        ] {
            let fake = Fake::new(script);
            let message = console(&fake).expect_prompt(LIMIT).unwrap_err().to_string();
            assert!(message.contains(cause), "{message}");
            assert!(message.contains("without --no-fetch"), "{message}");
            assert!(fake.sent_bytes().iter().all(|byte| *byte == 0x03));
        }
    }
}
