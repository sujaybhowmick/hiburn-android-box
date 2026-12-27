//! Facts about the Hi3798MV100 box, and what is safe to do with it.

use std::ops::Range;

use crate::error::{Error, Result};

pub const NAME: &str = "hi3798mv100";
const CHIP: &str = "Hi3798MV100";
/// U-Boot runs below it, and allocates its buffers above it.
const WRITE_WINDOW: Range<u64> = 0x0100_0000..0x3E00_0000;
/// A line of the processor's cache
const WRITE_ALIGNMENT: u64 = 64;
const ADDRESS_SPACE: u64 = 1 << 32;

pub struct Write<'a> {
    pub name: &'a str,
    pub start: u64,
    pub size: u64,
}

/// Refuses writes that aren't safe, whatever the settings say.
pub fn check_writes(writes: &[Write]) -> Result<()> {
    for Write { name, start, size } in writes {
        let refused = format!("Refused to write {name} ({size} bytes) at {start:#010x}");
        let is_inside = *start >= WRITE_WINDOW.start
            && start
                .checked_add(*size)
                .is_some_and(|end| end <= WRITE_WINDOW.end);
        let problem = if *size == 0 {
            "it is empty".to_owned()
        } else if !is_inside {
            let Range { start, end } = WRITE_WINDOW;
            format!("only addresses from {start:#010x} up to {end:#010x} are safe")
        } else if start % WRITE_ALIGNMENT != 0 {
            format!("the address must be a multiple of {WRITE_ALIGNMENT}")
        } else {
            continue;
        };
        return Err(Error::new(format!("{refused}: {problem}.")));
    }

    let mut ordered: Vec<_> = writes.iter().collect();
    ordered.sort_by_key(|write| write.start);
    for pair in ordered.windows(2) {
        let (first, second) = (pair[0], pair[1]);
        if first.start + first.size > second.start {
            return Err(Error::new(format!(
                "Refused to write: {} at {:#010x} and {} at {:#010x} overlap.",
                first.name, first.start, second.name, second.start
            )));
        }
    }
    Ok(())
}

/// Reading is safe everywhere, but U-Boot keeps only 32 bits of each number, and takes a size of 0 as a request
/// to write.
pub fn check_reads(start: u64, size: u64) -> Result<()> {
    let is_inside = start
        .checked_add(size)
        .is_some_and(|end| end <= ADDRESS_SPACE);
    if size == 0 || size >= ADDRESS_SPACE || !is_inside {
        return Err(Error::new(format!(
            "Can't read {size} bytes at {start:#010x}: the size must be above 0, and the end within 4 GB."
        )));
    }
    Ok(())
}

/// Refuses another chip. A log that names none is accepted.
pub fn check_chip(startup_log: &[String]) -> Result<()> {
    let found = startup_log.iter().find_map(|line| {
        let mut words = line.split_whitespace();
        let is_chip_line = words.next()?.eq_ignore_ascii_case("CPU:");
        words.next().filter(|_| is_chip_line)
    });
    match found {
        Some(chip) if !chip.eq_ignore_ascii_case(CHIP) => Err(Error::new(format!(
            "This box has the chip {chip}, but only {CHIP} is supported. Nothing was written."
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(ranges: &[(u64, u64)]) -> String {
        let names = ["first.img", "second.img"];
        let writes: Vec<_> = ranges
            .iter()
            .zip(names)
            .map(|(&(start, size), name)| Write { name, start, size })
            .collect();
        match check_writes(&writes) {
            Ok(()) => String::new(),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn safe_writes() {
        for ranges in [
            vec![(0x0100_0000, 1)],
            vec![(0x3DFF_FFC0, 64)],
            vec![(0x0100_0000, 0x3D00_0000)],
            vec![(0x0200_0040, 64), (0x0200_0000, 64)],
        ] {
            assert_eq!(check(&ranges), "", "{ranges:x?}");
        }
    }

    #[test]
    fn unsafe_writes() {
        for (start, size) in [
            (0, 64),
            (0x00C0_0000, 64), // the running bootloader
            (0x00FF_FFC0, 65),
            (0x3DFF_FFC0, 65),
            (0x3E00_0000, 1),
            (0x8200_0000, 64),
            (u64::MAX - 63, 64),
            (0x0100_0000, u64::MAX),
        ] {
            let message = check(&[(start, size)]);
            for expected in ["first.img", "0x01000000", "0x3e000000"] {
                assert!(message.contains(expected), "{start:#x}: {message}");
            }
            assert!(message.contains(&format!("{start:#010x}")), "{message}");
        }
        assert!(check(&[(0x0200_0000, 0)]).contains("empty"));
        for start in [0x0200_0001, 0x0200_0020] {
            assert!(check(&[(start, 64)]).contains("multiple of 64"));
        }
        for ranges in [
            [(0x0200_0000, 65), (0x0200_0040, 64)],
            [(0x0200_0040, 64), (0x0200_0000, 65)],
            [(0x0200_0000, 64), (0x0200_0000, 64)],
        ] {
            let message = check(&ranges);
            assert!(message.contains("overlap"), "{message}");
            assert!(message.contains("first.img") && message.contains("second.img"));
        }
    }

    #[test]
    fn reads() {
        for (start, size) in [(0, 1), (0x00C0_0000, 64), (0xFFFF_FFFF, 1)] {
            assert_eq!(check_reads(start, size), Ok(()));
        }
        // U-Boot takes a size of 0, also after dropping the upper bits, as a request to write
        for (start, size) in [(0, 0), (0, 1 << 32), (1 << 32, 1), (1, u64::MAX)] {
            assert!(check_reads(start, size).is_err(), "{start:#x} {size:#x}");
        }
    }

    #[test]
    fn chips() {
        let check = |lines: &[&str]| {
            let log: Vec<_> = lines.iter().map(|line| line.to_string()).collect();
            check_chip(&log)
        };
        for lines in [
            vec!["System startup", "CPU:           Hi3798Mv100 "],
            vec!["cpu: HI3798MV100"],
            vec!["Fastboot 3.3.0"],
            vec!["CPU:"],
            vec![],
        ] {
            assert_eq!(check(&lines), Ok(()), "{lines:?}");
        }
        let message = check(&["CPU:   Hi3798Cv200 (x)"]).unwrap_err().to_string();
        assert!(message.contains("Hi3798Cv200"), "{message}");
        assert!(message.contains("only Hi3798MV100"), "{message}");
        assert!(check(&["CPU: Hi3798Mv1000"]).is_err());
    }
}
