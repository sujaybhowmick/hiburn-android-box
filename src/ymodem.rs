//! Sends one file over the serial line, made for the receiver in the box's U-Boot (`common/xyzModem.c` in its SDK).

use std::collections::VecDeque;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::transport::Transport;

const SOH: u8 = 0x01;
const STX: u8 = 0x02;
const EOT: u8 = 0x04;
const ACK: u8 = 0x06;
const NAK: u8 = 0x15;
const CAN: u8 = 0x18;
/// Asks for a start with CRC. The box also sends it instead of `NAK`.
const CRC_START: u8 = b'C';

const HEADER_SIZE: usize = 128;
const BLOCK_SIZE: usize = 1024;

const LIMIT: Duration = Duration::from_secs(60);
/// The box waits up to 2 seconds for each byte, and as long again for silence, before it answers.
const ANSWER_TIME: Duration = Duration::from_secs(5);
/// Some receivers send another start signal right after they have accepted the header.
const PAUSE_AFTER_HEADER: Duration = Duration::from_millis(50);
const END_TIME: Duration = Duration::from_secs(1);
const STALE_TIME: Duration = Duration::from_millis(1);

enum Answer {
    Accepted,
    /// The byte tells whether CRC is wanted.
    Repeat(u8),
    Silence,
}

struct Link<'a> {
    transport: &'a mut dyn Transport,
    clock: &'a dyn Fn() -> Duration,
    received: VecDeque<u8>,
    /// Moves on with every accepted packet
    deadline: Duration,
}

/// `received` is what has arrived already, and `progress` gets the number of accepted bytes. Returns what has arrived
/// after the end, which is the start of the box's report.
pub fn send(
    transport: &mut dyn Transport,
    clock: &dyn Fn() -> Duration,
    received: Vec<u8>,
    data: &[u8],
    progress: &mut dyn FnMut(usize),
) -> Result<Vec<u8>> {
    let mut link = Link {
        deadline: clock() + LIMIT,
        transport,
        clock,
        received: received.into(),
    };
    let mut with_crc = loop {
        if let Answer::Repeat(signal) = link.answer(ANSWER_TIME)? {
            break signal == CRC_START;
        }
        link.check_limit()?;
    };

    let mut header = format!("hiburn\0{}\0", data.len()).into_bytes();
    header.resize(HEADER_SIZE, 0);
    loop {
        match link.exchange(&packet(0, &header, with_crc))? {
            Answer::Accepted => break,
            Answer::Repeat(signal) => with_crc = signal == CRC_START,
            Answer::Silence => {}
        }
    }
    while link.byte(PAUSE_AFTER_HEADER)?.is_some() {}

    for (index, part) in data.chunks(BLOCK_SIZE).enumerate() {
        let mut block = part.to_vec();
        block.resize(BLOCK_SIZE, 0);
        link.drop_stale_answers()?;
        link.deliver(&packet((index + 1) as u8, &block, with_crc))?;
        progress(index * BLOCK_SIZE + part.len());
    }

    link.drop_stale_answers()?;
    link.deliver(&[EOT])?;
    link.close(with_crc)?;
    Ok(link.received.into())
}

fn packet(number: u8, data: &[u8], with_crc: bool) -> Vec<u8> {
    let start = if data.len() == BLOCK_SIZE { STX } else { SOH };
    let mut packet = vec![start, number, !number];
    packet.extend_from_slice(data);
    if with_crc {
        packet.extend(crc16(data).to_be_bytes());
    } else {
        packet.push(data.iter().fold(0, |sum, byte| sum.wrapping_add(*byte)));
    }
    packet
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte) << 8, |crc, _| {
            let shifted = crc << 1;
            if crc & 0x8000 == 0 {
                shifted
            } else {
                shifted ^ 0x1021
            }
        })
    })
}

impl Link<'_> {
    /// Sends a packet until it is accepted.
    fn deliver(&mut self, packet: &[u8]) -> Result<()> {
        while !matches!(self.exchange(packet)?, Answer::Accepted) {}
        Ok(())
    }

    fn exchange(&mut self, packet: &[u8]) -> Result<Answer> {
        self.check_limit()?;
        self.transport.write_all(packet)?;
        let answer = self.answer(ANSWER_TIME)?;
        if matches!(answer, Answer::Accepted) {
            self.deadline = (self.clock)() + LIMIT;
        }
        Ok(answer)
    }

    /// The box expects an empty header, which means that no other file follows. Other receivers may not ask for it.
    fn close(&mut self, with_crc: bool) -> Result<()> {
        while let Some(byte) = self.byte(END_TIME)? {
            if byte == CRC_START || byte == NAK {
                let packet = packet(0, &[0; HEADER_SIZE], with_crc);
                self.transport.write_all(&packet)?;
                // Only the acknowledgement is dropped, because the box's report follows it
                if let Some(byte) = self.byte(ANSWER_TIME)?
                    && byte != ACK
                {
                    self.received.push_front(byte);
                }
                break;
            }
        }
        Ok(())
    }

    fn answer(&mut self, timeout: Duration) -> Result<Answer> {
        let end = (self.clock)() + timeout;
        let mut cancels = 0;
        loop {
            let left = end.saturating_sub((self.clock)());
            match self.byte(left)? {
                Some(ACK) => return Ok(Answer::Accepted),
                Some(signal @ (CRC_START | NAK)) => return Ok(Answer::Repeat(signal)),
                Some(CAN) => {
                    cancels += 1;
                    if cancels == 2 {
                        return Err(Error::new(
                            "The box cancelled the transfer.\nCheck the wiring, power cycle the box and retry.",
                        ));
                    }
                }
                Some(_) => cancels = 0,
                None if (self.clock)() >= end => return Ok(Answer::Silence),
                None => {}
            }
        }
    }

    fn byte(&mut self, timeout: Duration) -> Result<Option<u8>> {
        if self.received.is_empty() {
            let mut buf = [0; 64];
            let count = self.transport.read(&mut buf, timeout)?;
            self.received.extend(&buf[..count]);
        }
        Ok(self.received.pop_front())
    }

    /// A late answer to the last packet must not count for the next one.
    fn drop_stale_answers(&mut self) -> Result<()> {
        while self.byte(STALE_TIME)?.is_some() {}
        Ok(())
    }

    fn check_limit(&mut self) -> Result<()> {
        if (self.clock)() < self.deadline {
            return Ok(());
        }
        self.transport.write_all(&[CAN; 3])?; // Ctrl+C has no effect here
        Err(Error::new(format!(
            "The box has accepted nothing for {} seconds, so the transfer was cancelled.\n\
             Check the wire from the adapter's TX to the box's RX, power cycle the box and retry.",
            LIMIT.as_secs()
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use super::*;

    const ACK_ACK_C: &[u8] = b"\x06\x06C";

    /// A receiver whose answers are given, one for each packet. After those, it accepts everything.
    #[derive(Default)]
    struct State {
        now: Duration,
        input: VecDeque<u8>,
        answers: VecDeque<&'static [u8]>,
        is_silent: bool,
        sent: Vec<(Duration, Vec<u8>)>,
    }

    #[derive(Clone, Default)]
    struct Receiver(Rc<RefCell<State>>);

    impl Receiver {
        fn new(start: &[u8], answers: &[&'static [u8]]) -> Self {
            let receiver = Self::default();
            receiver.0.borrow_mut().input.extend(start);
            receiver.0.borrow_mut().answers.extend(answers);
            receiver
        }

        fn silent(self) -> Self {
            self.0.borrow_mut().is_silent = true;
            self
        }

        fn send(&self, data: &[u8]) -> Result<Vec<u8>> {
            let clock = || self.0.borrow().now;
            send(&mut self.clone(), &clock, Vec::new(), data, &mut |_| {})
        }

        fn packets(&self) -> Vec<Vec<u8>> {
            let state = self.0.borrow();
            state.sent.iter().map(|(_, data)| data.clone()).collect()
        }

        fn now(&self) -> Duration {
            self.0.borrow().now
        }
    }

    impl Transport for Receiver {
        fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
            let mut state = self.0.borrow_mut();
            match state.input.pop_front() {
                Some(byte) => {
                    buf[0] = byte;
                    Ok(1)
                }
                None => {
                    state.now += timeout.max(Duration::from_millis(1));
                    assert!(state.now < Duration::from_secs(300), "still waiting");
                    Ok(0)
                }
            }
        }

        fn write_all(&mut self, data: &[u8]) -> Result<()> {
            let mut state = self.0.borrow_mut();
            let now = state.now;
            state.sent.push((now, data.to_vec()));
            let answer = match (state.answers.pop_front(), data) {
                (Some(answer), _) => answer,
                (None, _) if state.is_silent => b"",
                (None, [EOT]) => ACK_ACK_C,
                (None, _) => b"\x06",
            };
            state.input.extend(answer);
            Ok(())
        }

        fn discard_input(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn pattern(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn crc_is_the_one_of_xmodem() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }

    #[test]
    fn whole_file_with_crc() {
        let data = pattern(1024 + 3);
        let receiver = Receiver::new(b"C", &[]);
        receiver.send(&data).unwrap();
        let packets = receiver.packets();
        assert_eq!(packets.len(), 5);

        let header = &packets[0];
        assert_eq!((header.len(), &header[..3]), (133, &[SOH, 0, 255][..]));
        assert_eq!(&header[3..15], b"hiburn\x001027\0");
        assert_eq!(header[131..], crc16(&header[3..131]).to_be_bytes());

        assert_eq!(packets[1].len(), 1029);
        assert_eq!(packets[1][..3], [STX, 1, 254]);
        assert_eq!(packets[1][3..1027], data[..1024]);
        assert_eq!(packets[1][1027..], crc16(&data[..1024]).to_be_bytes());
        assert_eq!(
            packets[2][..6],
            [STX, 2, 253, data[1024], data[1025], data[1026]]
        );
        assert!(packets[2][6..1027].iter().all(|byte| *byte == 0));

        assert_eq!(packets[3], [EOT]);
        assert_eq!(packets[4], [&[SOH, 0, 255][..], &[0; 130]].concat());
    }

    #[test]
    fn checksum_when_the_receiver_wants_it() {
        let receiver = Receiver::new(b"\x15", &[]);
        receiver.send(&[200, 100]).unwrap();
        let packets = receiver.packets();
        assert_eq!(packets[0].len(), 132);
        assert_eq!(packets[1].len(), 1028);
        assert_eq!(packets[1].last(), Some(&44));
        // Changes its mind before it accepts the header
        let receiver = Receiver::new(b"C", &[b"\x15"]);
        receiver.send(b"x").unwrap();
        let lengths: Vec<_> = receiver.packets().iter().map(Vec::len).collect();
        assert_eq!(lengths, [133, 132, 1028, 1, 132]);
    }

    #[test]
    fn block_numbers_wrap() {
        let receiver = Receiver::new(b"C", &[]);
        receiver.send(&pattern(1024 * 258)).unwrap();
        let packets = receiver.packets();
        assert_eq!(packets[255][1..3], [255, 0]);
        assert_eq!(packets[256][1..3], [0, 255]);
        assert_eq!(packets[257][1..3], [1, 254]);
        assert_eq!(packets[259], [EOT], "no empty block after a full one");
    }

    #[test]
    fn blocks_are_repeated_on_request_and_after_silence() {
        for answer in [&b"C"[..], b"\x15", b"", b"noise\x15"] {
            let receiver = Receiver::new(b"C", &[b"\x06", answer]);
            receiver.send(b"data").unwrap();
            let packets = receiver.packets();
            assert_eq!(packets[1], packets[2], "{answer:?}");
            assert_eq!(packets.len(), 5);
        }
        let receiver = Receiver::new(b"C", &[b"\x06", b"\x06", b"\x15"]);
        receiver.send(b"data").unwrap();
        assert_eq!(receiver.packets()[2..4], [[EOT], [EOT]]);
    }

    #[test]
    fn start_signal_after_the_header_is_ignored() {
        let receiver = Receiver::new(b"C", &[b"\x06C"]);
        receiver.send(b"data").unwrap();
        assert_eq!(receiver.packets().len(), 4, "the block was sent once");
    }

    #[test]
    fn a_late_answer_does_not_count_for_the_next_block() {
        // Two answers to the first block, then the second block has to be repeated
        let receiver = Receiver::new(b"C", &[b"\x06", b"\x06\x06", b"\x15"]);
        receiver.send(&pattern(2000)).unwrap();
        let numbers: Vec<_> = receiver.packets()[1..4].iter().map(|p| p[1]).collect();
        assert_eq!(numbers, [1, 2, 2]);
    }

    #[test]
    fn end_may_be_acknowledged_once_without_a_closing_header() {
        let receiver = Receiver::new(b"C", &[b"\x06", b"\x06", b"\x06"]);
        receiver.send(b"data").unwrap();
        assert_eq!(receiver.packets().len(), 3);
        assert!(receiver.now() < Duration::from_secs(5));
    }

    #[test]
    fn report_after_the_end_is_returned() {
        for (end, close) in [
            (&b"\x06\x06C"[..], &b"\x06## Total"[..]),
            (b"\x06\x06C", b"## Total"),
        ] {
            let receiver = Receiver::new(b"C", &[b"\x06", b"\x06", end, close]);
            let mut report = receiver.send(b"data").unwrap();
            report.extend(&receiver.0.borrow().input); // not read yet
            assert_eq!(report, b"## Total");
        }
    }

    #[test]
    fn receiver_can_cancel() {
        let receiver = Receiver::new(b"C", &[b"\x06", b"\x18\x18\x18"]);
        let message = receiver.send(b"data").unwrap_err().to_string();
        assert!(message.contains("cancelled"), "{message}");
        assert!(message.contains("Check the wiring"), "{message}");
        assert_eq!(receiver.packets().len(), 2);
        // One of them is noise
        Receiver::new(b"C", &[b"\x18\x06"]).send(b"data").unwrap();
    }

    #[test]
    fn silence_ends_after_a_minute() {
        for (start, answers) in [
            (&b""[..], vec![]),
            (b"C", vec![]),
            (b"C", vec![&b"\x06"[..], b"\x06"]),
        ] {
            let receiver = Receiver::new(start, &answers).silent();
            let message = receiver.send(&pattern(5000)).unwrap_err().to_string();
            assert!(message.contains("60 seconds"), "{message}");
            assert!(receiver.now() >= Duration::from_secs(60));
            assert!(receiver.now() < Duration::from_secs(70));
            assert_eq!(receiver.packets().last().unwrap(), &[CAN; 3]);
        }
    }

    #[test]
    fn progress_counts_accepted_bytes() {
        let receiver = Receiver::new(b"", &[b"\x06", b"\x15"]);
        let clock = || receiver.0.borrow().now;
        let mut seen = Vec::new();
        let start = b"C".to_vec(); // received together with the text before it
        send(
            &mut receiver.clone(),
            &clock,
            start,
            &[7; 1500],
            &mut |count| seen.push(count),
        )
        .unwrap();
        assert_eq!(seen, [1024, 1500]);
    }
}
