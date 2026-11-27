use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::LinkError;
use crate::stream::{ByteStream, Received, StreamLink, is_timeout};

pub const DEFAULT_WIFI_HOST: &str = "192.168.0.10";
pub const DEFAULT_WIFI_PORT: u16 = 35000;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub struct TcpByteStream {
    stream: TcpStream,
}

pub type TcpLink = StreamLink<TcpByteStream>;

pub fn open_tcp(host: &str, port: u16) -> Result<TcpLink, LinkError> {
    let target = format!("{host}:{port}");
    let open_err = |reason: String| LinkError::Open {
        target: format!("tcp {target}"),
        reason,
    };
    let addrs: Vec<SocketAddr> = target
        .to_socket_addrs()
        .map_err(|e| open_err(e.to_string()))?
        .collect();
    let mut last = String::from("no address resolved");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_nodelay(true).ok();
                return Ok(StreamLink::new(
                    TcpByteStream { stream },
                    format!("Wi-Fi TCP {target}"),
                ));
            }
            Err(e) => last = format!("{addr}: {e}"),
        }
    }
    Err(open_err(last))
}

impl ByteStream for TcpByteStream {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes)?;
        self.stream.flush()
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received> {
        self.stream
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        match self.stream.read(buf) {
            Ok(0) => Ok(Received::Closed),
            Ok(n) => Ok(Received::Bytes(n)),
            Err(e) if is_timeout(&e) => Ok(Received::Nothing),
            Err(e) => Err(e),
        }
    }

    fn shutdown(&mut self) -> io::Result<()> {
        match self.stream.shutdown(Shutdown::Both) {
            Err(e) if e.kind() != io::ErrorKind::NotConnected => Err(e),
            _ => Ok(()),
        }
    }
}
