//! Lines that programs print, which can be endless.

use std::io;

use futures::{AsyncBufRead, AsyncBufReadExt};

/// The rest of a longer line is left out.
const LONGEST: usize = 16 * 1024;

/// Reads the next line into `line`, without its end and at most `LONGEST` bytes of it,
/// returning whether there was one.
pub(crate) async fn next_line(
    output: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> io::Result<bool> {
    line.clear();
    let mut has_read = false;
    loop {
        let bytes = output.fill_buf().await?;
        if bytes.is_empty() {
            return Ok(has_read);
        }
        has_read = true;
        let end = bytes.iter().position(|it| *it == b'\n');
        let part = &bytes[..end.unwrap_or(bytes.len())];
        let fits = part.len().min(LONGEST - line.len());
        line.extend_from_slice(&part[..fits]);
        let used = end.map_or(bytes.len(), |it| it + 1);
        output.consume_unpin(used);
        if end.is_some() {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod test_lines {
    use futures::{executor::block_on, io::BufReader};

    use super::{LONGEST, next_line};

    #[test]
    fn cuts_long_lines() {
        let text = format!("a\n\n{}\nlast", "b".repeat(LONGEST * 3));
        let mut output = BufReader::new(text.as_bytes());
        let mut line = Vec::new();
        let mut lengths = Vec::new();
        while block_on(next_line(&mut output, &mut line)).unwrap() {
            lengths.push(line.len());
        }
        assert_eq!(lengths, [1, 0, LONGEST, 4]);
    }
}
