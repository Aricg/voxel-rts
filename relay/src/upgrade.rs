//! The HTTP request that opens every connection, so that the server can share port 80 with websites
//! behind Nginx. Once it has been answered, Nginx passes everything on as it is.

use std::io::{self, Read, Write};

/// The name Nginx knows the server by. Players send it whatever address they typed, so nobody needs
/// that name in their hosts file.
pub const HOST: &str = "voxel.test";
const NAME: &str = "voxel-relay";
const LONGEST_HEAD: usize = 8 * 1024;

/// Reads up to the empty line, and nothing past it.
fn read_head(stream: &mut impl Read) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= LONGEST_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// Asks for a connection to the relay.
pub fn ask(stream: &mut (impl Read + Write)) -> io::Result<()> {
    let request =
        format!("GET / HTTP/1.1\r\nHost: {HOST}\r\nConnection: Upgrade\r\nUpgrade: {NAME}\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let head = read_head(stream)?;
    let answer = head.lines().next().unwrap_or_default();
    match answer.split(' ').nth(1) {
        Some("101") => Ok(()),
        Some("502") => Err(io::Error::other("the game server is not running")),
        _ => Err(io::Error::other("there is no game server at this address")),
    }
}

/// Answers such a request. Returns whether it was one.
pub(crate) fn answer(stream: &mut (impl Read + Write)) -> io::Result<bool> {
    let head = read_head(stream)?;
    let asks = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .any(|(k, v)| k.eq_ignore_ascii_case("upgrade") && v.trim().eq_ignore_ascii_case(NAME));
    let answer = if asks {
        format!(
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: {NAME}\r\n\r\n"
        )
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
    };
    stream.write_all(answer.as_bytes())?;
    Ok(asks)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Wire {
        incoming: &'static [u8],
        sent: Vec<u8>,
    }

    impl Read for Wire {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            self.incoming.read(to)
        }
    }

    impl Write for Wire {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.sent.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn wire(incoming: &'static str) -> Wire {
        Wire {
            incoming: incoming.as_bytes(),
            sent: Vec::new(),
        }
    }

    #[test]
    fn nothing_after_the_request_is_lost() {
        let mut w = wire("GET / HTTP/1.1\r\nhost: x\r\nupgrade: Voxel-Relay\r\n\r\nhello");
        assert!(answer(&mut w).unwrap());
        assert!(w.sent.starts_with(b"HTTP/1.1 101 "));
        assert_eq!(w.incoming, b"hello");
    }

    #[test]
    fn browsers_are_turned_away() {
        let mut w = wire("GET / HTTP/1.1\r\nHost: voxel.test\r\n\r\n");
        assert!(!answer(&mut w).unwrap());
        assert!(w.sent.starts_with(b"HTTP/1.1 404 "));
    }

    #[test]
    fn only_a_relay_will_do() {
        assert!(ask(&mut wire("HTTP/1.1 101 Switching Protocols\r\n\r\n")).is_ok());
        assert!(ask(&mut wire("HTTP/1.1 200 OK\r\n\r\n")).is_err());
        assert!(ask(&mut wire("HTTP/1.1 502 Bad Gateway\r\n\r\n")).is_err());
        assert!(ask(&mut wire("")).is_err());
    }
}
