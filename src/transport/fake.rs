//! A scripted device on a fake clock, so that tests never wait for real.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use super::Transport;
use crate::error::Result;

/// At 115200 baud
const BYTE_TIME: Duration = Duration::from_micros(87);
/// Code that waits longer than this has no working limit
const MAX_TIME: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub enum Item {
    Data(Vec<u8>),
    Silence(Duration),
    /// Data that repeats forever, with one second between
    Endless(Vec<u8>),
}

pub fn data(bytes: impl AsRef<[u8]>) -> Item {
    Item::Data(bytes.as_ref().to_vec())
}

pub fn silence(millis: u64) -> Item {
    Item::Silence(Duration::from_millis(millis))
}

pub fn endless(bytes: impl AsRef<[u8]>) -> Item {
    Item::Endless(bytes.as_ref().to_vec())
}

#[derive(Default)]
struct State {
    now: Duration,
    script: VecDeque<Item>,
    replies: Vec<(String, Vec<Item>)>,
    on_ctrl_c: Vec<u8>,
    typed: Vec<u8>,
    lost: u32,
    sent: Vec<(Duration, Vec<u8>)>,
}

/// Clones share the same state, so a test can keep one and look at what happened.
#[derive(Clone, Default)]
pub struct Fake(Rc<RefCell<State>>);

impl Fake {
    pub fn new(script: impl IntoIterator<Item = Item>) -> Self {
        let fake = Self::default();
        fake.push(script);
        fake
    }

    pub fn push(&self, items: impl IntoIterator<Item = Item>) {
        self.0.borrow_mut().script.extend(items);
    }

    /// The first characters of this many commands get lost on the way.
    pub fn losing(self, count: u32) -> Self {
        self.0.borrow_mut().lost = count;
        self
    }

    /// The echo is added automatically, the prompt is not. Without any reply, nothing is echoed.
    pub fn reply(self, command: &str, items: impl IntoIterator<Item = Item>) -> Self {
        let reply = (command.to_owned(), items.into_iter().collect());
        self.0.borrow_mut().replies.push(reply);
        self
    }

    pub fn on_ctrl_c(self, answer: &str) -> Self {
        self.0.borrow_mut().on_ctrl_c = answer.into();
        self
    }

    pub fn now(&self) -> Duration {
        self.0.borrow().now
    }

    pub fn clock(&self) -> Box<dyn Fn() -> Duration> {
        let fake = self.clone();
        Box::new(move || fake.now())
    }

    pub fn sent(&self) -> Vec<(Duration, Vec<u8>)> {
        self.0.borrow().sent.clone()
    }

    pub fn sent_bytes(&self) -> Vec<u8> {
        self.sent().into_iter().flat_map(|(_, data)| data).collect()
    }
}

impl State {
    fn press_enter(&mut self, line: &[u8]) {
        let reply = self
            .replies
            .iter()
            .find(|(expected, _)| expected.as_bytes() == line)
            .map(|(_, items)| items.clone());
        if let Some(items) = reply {
            self.script.push_back(data("\r\n"));
            self.script.extend(items);
        }
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        assert!(self.now <= MAX_TIME, "still waiting after {MAX_TIME:?}");
    }
}

impl Transport for Fake {
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let mut state = self.0.borrow_mut();
        let mut left = timeout.max(Duration::from_millis(1));
        loop {
            match state.script.pop_front() {
                None => {
                    state.pass(left);
                    return Ok(0);
                }
                Some(Item::Silence(time)) if time > left => {
                    state.script.push_front(Item::Silence(time - left));
                    state.pass(left);
                    return Ok(0);
                }
                Some(Item::Silence(time)) => {
                    state.pass(time);
                    left -= time;
                }
                Some(Item::Data(bytes)) => {
                    let count = bytes.len().min(buf.len());
                    buf[..count].copy_from_slice(&bytes[..count]);
                    if count < bytes.len() {
                        state.script.push_front(data(&bytes[count..]));
                    }
                    state.pass(BYTE_TIME * count as u32);
                    return Ok(count);
                }
                Some(Item::Endless(bytes)) => {
                    state.script.push_front(Item::Endless(bytes.clone()));
                    state.script.push_front(silence(1000));
                    state.script.push_front(Item::Data(bytes));
                }
            }
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        let mut state = self.0.borrow_mut();
        let now = state.now;
        state.sent.push((now, bytes.to_vec()));
        if bytes == b"\x03" && !state.on_ctrl_c.is_empty() {
            let answer = state.on_ctrl_c.clone();
            state.script.push_back(Item::Data(answer));
        }
        for &byte in bytes {
            match byte {
                b'\n' => {
                    let line = std::mem::take(&mut state.typed);
                    state.press_enter(&line);
                }
                0x03 => state.typed.clear(),
                _ if state.typed.is_empty() && state.lost > 0 && !state.replies.is_empty() => {
                    state.lost -= 1;
                    state.typed.push(0); // not shown, but makes the line a different one
                }
                _ => {
                    state.typed.push(byte);
                    if !state.replies.is_empty() {
                        state.script.push_back(data([byte]));
                    }
                }
            }
        }
        Ok(())
    }

    fn discard_input(&mut self) -> Result<()> {
        let mut state = self.0.borrow_mut();
        while matches!(state.script.front(), Some(Item::Data(_))) {
            state.script.pop_front();
        }
        Ok(())
    }
}
