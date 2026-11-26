//! X11 forwarding, as Tabby's `x11` option and OpenSSH's `-X`: the server gets a random fake
//! cookie; X clients on the server connect back through `x11` channels, and the fake cookie in
//! their setup packet is replaced with the local display's real one before reaching it.

use std::path::{Path, PathBuf};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The only X11 authentication protocol forwarded, as OpenSSH.
pub const PROTOCOL: &str = "MIT-MAGIC-COOKIE-1";

/// Where the local X server listens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum X11Target {
    Unix(PathBuf),
    Tcp(String, u16),
}

/// The local display the server's X clients reach.
#[derive(Clone, Debug)]
pub struct X11Display {
    pub target: X11Target,
    pub screen: u32,
    /// The local cookie from the Xauthority file, `None` when the display needs none.
    pub cookie: Option<Vec<u8>>,
    /// The cookie the server sees instead of the real one.
    pub fake_cookie: [u8; 16],
}

impl X11Display {
    /// The display in `DISPLAY` with its Xauthority cookie, or `None` without a display.
    #[must_use]
    pub fn local() -> Option<Self> {
        let display = std::env::var("DISPLAY").ok()?;
        let (target, number, screen) = parse_display(&display)?;
        let authority = std::env::var_os("XAUTHORITY")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".Xauthority")));
        let cookie = authority
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| cookie_for(&bytes, number));
        Some(Self {
            target,
            screen,
            cookie,
            fake_cookie: random_cookie(getrandom::fill)?,
        })
    }

    /// The fake cookie as the hex text the `x11-req` request carries.
    #[must_use]
    pub fn fake_hex(&self) -> String {
        use std::fmt::Write;
        self.fake_cookie
            .iter()
            .fold(String::with_capacity(32), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            })
    }
}

/// 16 random bytes from `fill`, the operating system's generator. Without randomness the fake
/// cookie would be predictable, so X11 forwarding is refused instead.
fn random_cookie(fill: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>) -> Option<[u8; 16]> {
    let mut cookie = [0u8; 16];
    match fill(&mut cookie) {
        Ok(()) => Some(cookie),
        Err(error) => {
            tracing::warn!(%error, "no randomness for the X11 cookie, X11 forwarding is off");
            None
        }
    }
}

/// Reads `DISPLAY`: `:0`, `:0.1`, `unix:0`, `host:10.0` or a socket path. Returns the target,
/// the display number and the screen.
#[must_use]
pub fn parse_display(display: &str) -> Option<(X11Target, u32, u32)> {
    if display.starts_with('/') {
        // macOS launchd sockets end in ":0".
        let number = display.rsplit(':').next()?.parse().ok()?;
        return Some((X11Target::Unix(PathBuf::from(display)), number, 0));
    }
    let (host, rest) = display.rsplit_once(':')?;
    let (number, screen) = match rest.split_once('.') {
        Some((number, screen)) => (number.parse().ok()?, screen.parse().ok()?),
        None => (rest.parse().ok()?, 0),
    };
    let target = if host.is_empty() || host == "unix" {
        X11Target::Unix(PathBuf::from(format!("/tmp/.X11-unix/X{number}")))
    } else {
        X11Target::Tcp(host.to_owned(), u16::try_from(6000 + number).ok()?)
    };
    Some((target, number, screen))
}

/// The `MIT-MAGIC-COOKIE-1` of display `number` in an Xauthority file.
#[must_use]
pub fn cookie_for(bytes: &[u8], number: u32) -> Option<Vec<u8>> {
    let mut at = 0;
    let field = |at: &mut usize| -> Option<Vec<u8>> {
        let len = usize::from(u16::from_be_bytes([*bytes.get(*at)?, *bytes.get(*at + 1)?]));
        let value = bytes.get(*at + 2..*at + 2 + len)?.to_vec();
        *at += 2 + len;
        Some(value)
    };
    let wanted = number.to_string().into_bytes();
    while at + 2 <= bytes.len() {
        at += 2; // family
        let _address = field(&mut at)?;
        let display = field(&mut at)?;
        let name = field(&mut at)?;
        let data = field(&mut at)?;
        if display == wanted && name == PROTOCOL.as_bytes() {
            return Some(data);
        }
    }
    None
}

const fn padded(len: usize) -> usize {
    len.div_ceil(4) * 4
}

/// Relays one X client: checks the fake cookie in its setup packet, puts the real one in its
/// place, then copies both ways. A wrong cookie closes the channel, as OpenSSH.
///
/// # Errors
/// When the packet is malformed, the cookie does not match, or a side fails.
pub async fn relay<C, L>(mut channel: C, mut local: L, display: &X11Display) -> std::io::Result<()>
where
    C: AsyncRead + AsyncWrite + Unpin,
    L: AsyncRead + AsyncWrite + Unpin,
{
    let invalid =
        |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_owned());
    let mut header = [0u8; 12];
    channel.read_exact(&mut header).await?;
    let big = match header[0] {
        b'B' => true,
        b'l' => false,
        _ => return Err(invalid("not an X11 setup packet")),
    };
    let read16 = |pair: [u8; 2]| {
        usize::from(if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        })
    };
    let (name_len, data_len) = (
        read16([header[6], header[7]]),
        read16([header[8], header[9]]),
    );
    let mut auth = vec![0u8; padded(name_len) + padded(data_len)];
    channel.read_exact(&mut auth).await?;
    let name = &auth[..name_len];
    let data = &auth[padded(name_len)..padded(name_len) + data_len];
    if name != PROTOCOL.as_bytes() || data != display.fake_cookie {
        return Err(invalid("the X11 cookie does not match"));
    }
    let (name, data): (&[u8], &[u8]) = match &display.cookie {
        Some(cookie) => (PROTOCOL.as_bytes(), cookie),
        None => (&[], &[]),
    };
    let write16 = |value: usize| -> std::io::Result<[u8; 2]> {
        let value = u16::try_from(value).map_err(|_| invalid("cookie too long"))?;
        Ok(if big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        })
    };
    let mut setup = header.to_vec();
    setup[6..8].copy_from_slice(&write16(name.len())?);
    setup[8..10].copy_from_slice(&write16(data.len())?);
    setup.extend_from_slice(name);
    setup.resize(12 + padded(name.len()), 0);
    setup.extend_from_slice(data);
    setup.resize(12 + padded(name.len()) + padded(data.len()), 0);
    local.write_all(&setup).await?;
    tokio::io::copy_bidirectional(&mut channel, &mut local).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::assert_is_empty)]
    use super::*;

    #[test]
    fn displays_follow_xlib_syntax() {
        let unix = |n: u32| X11Target::Unix(PathBuf::from(format!("/tmp/.X11-unix/X{n}")));
        assert_eq!(parse_display(":0"), Some((unix(0), 0, 0)));
        assert_eq!(parse_display(":1.2"), Some((unix(1), 1, 2)));
        assert_eq!(parse_display("unix:3"), Some((unix(3), 3, 0)));
        assert_eq!(
            parse_display("localhost:10.0"),
            Some((X11Target::Tcp("localhost".to_owned(), 6010), 10, 0))
        );
        assert_eq!(parse_display("wayland"), None);
    }

    fn entry(display: &str, name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = vec![1, 0]; // family: local
        for field in [
            b"host".as_slice(),
            display.as_bytes(),
            name.as_bytes(),
            data,
        ] {
            out.extend_from_slice(&u16::try_from(field.len()).unwrap().to_be_bytes());
            out.extend_from_slice(field);
        }
        out
    }

    #[test]
    fn cookie_is_read_for_the_right_display() {
        let mut file = entry("1", PROTOCOL, &[1; 16]);
        file.extend(entry("0", "XDM-AUTHORIZATION-1", &[2; 8]));
        file.extend(entry("0", PROTOCOL, &[3; 16]));
        assert_eq!(cookie_for(&file, 0), Some(vec![3; 16]));
        assert_eq!(cookie_for(&file, 1), Some(vec![1; 16]));
        assert_eq!(cookie_for(&file, 2), None);
        assert_eq!(cookie_for(&file[..5], 0), None);
    }

    #[test]
    fn no_randomness_means_no_x11_forwarding() {
        assert_eq!(random_cookie(|_| Err(getrandom::Error::UNSUPPORTED)), None);
        let filled = random_cookie(|bytes| {
            bytes.fill(5);
            Ok(())
        });
        assert_eq!(filled, Some([5; 16]));
    }

    #[test]
    fn wrong_cookie_never_reaches_the_display() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let display = X11Display {
                target: X11Target::Tcp("unused".to_owned(), 0),
                screen: 0,
                cookie: Some(vec![7; 16]),
                fake_cookie: [9; 16],
            };
            let (mut client, channel) = tokio::io::duplex(256);
            let (local, mut x_server) = tokio::io::duplex(256);
            let mut setup = vec![b'l', 0, 11, 0, 0, 0, 18, 0, 16, 0, 0, 0];
            setup.extend_from_slice(b"MIT-MAGIC-COOKIE-1\0\0");
            setup.extend_from_slice(&[1; 16]);
            client.write_all(&setup).await.unwrap();
            assert!(relay(channel, local, &display).await.is_err());
            drop(client);
            let mut seen = Vec::new();
            x_server.read_to_end(&mut seen).await.unwrap();
            assert!(seen.is_empty());
        });
    }
}
