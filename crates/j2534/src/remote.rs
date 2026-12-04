use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::api::{Channel, Device, Library, Message, Version};
use crate::error::J2534Error;
use crate::registry::pe_bits;

pub const HELPER_FILE: &str = if cfg!(windows) {
    "j2534-helper.exe"
} else {
    "j2534-helper"
};
pub const HELPER_ENV: &str = "VEHICLEBENCH_J2534_HELPER";
pub const TOKEN_ENV: &str = "VEHICLEBENCH_J2534_HELPER_TOKEN";
const CONNECT_WAIT: Duration = Duration::from_secs(15);

#[derive(Serialize, Deserialize, Debug)]
pub enum Request {
    Load {
        path: PathBuf,
        name: String,
    },
    Open {
        device_name: Option<String>,
    },
    Close {
        device: u32,
    },
    Version {
        device: u32,
    },
    Battery {
        device: u32,
    },
    Connect {
        device: u32,
        protocol: u32,
        flags: u32,
        baud: u32,
    },
    Disconnect {
        channel: u32,
    },
    Write {
        channel: u32,
        messages: Vec<Message>,
        timeout_ms: u64,
    },
    Read {
        channel: u32,
        max: usize,
        timeout_ms: u64,
    },
    StartFilter {
        channel: u32,
        kind: u32,
        mask: Message,
        pattern: Message,
        flow_control: Option<Message>,
    },
    StopFilter {
        channel: u32,
        filter: u32,
    },
    SetConfig {
        channel: u32,
        params: Vec<(u32, u32)>,
    },
    GetConfig {
        channel: u32,
        param: u32,
    },
    ClearRx {
        channel: u32,
    },
    FastInit {
        channel: u32,
        request: Message,
    },
    FiveBaudInit {
        channel: u32,
        address: u8,
    },
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Response {
    Done,
    Id(u32),
    Count(usize),
    Value(u32),
    Version(Version),
    Messages(Vec<Message>),
    Message(Message),
    Bytes(Vec<u8>),
    Failed(WireError),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum WireError {
    Status {
        device: String,
        function: String,
        code: i32,
        last_error: String,
    },
    Device {
        device: String,
        reason: String,
    },
    Load {
        path: PathBuf,
        reason: String,
    },
    Missing {
        path: PathBuf,
        reason: String,
    },
    NotPassThru {
        path: PathBuf,
        symbol: String,
    },
}

const FUNCTIONS: &[&str] = &[
    "PassThruOpen",
    "PassThruClose",
    "PassThruConnect",
    "PassThruDisconnect",
    "PassThruReadMsgs",
    "PassThruWriteMsgs",
    "PassThruStartMsgFilter",
    "PassThruStopMsgFilter",
    "PassThruReadVersion",
    "PassThruIoctl READ_VBATT",
    "PassThruIoctl SET_CONFIG",
    "PassThruIoctl GET_CONFIG",
    "PassThruIoctl CLEAR_RX_BUFFER",
    "PassThruIoctl FAST_INIT",
    "PassThruIoctl FIVE_BAUD_INIT",
];

fn static_name(name: &str) -> &'static str {
    FUNCTIONS
        .iter()
        .find(|f| **f == name)
        .copied()
        .unwrap_or("PassThru call")
}

impl From<J2534Error> for WireError {
    fn from(e: J2534Error) -> Self {
        match e {
            J2534Error::Status {
                device,
                function,
                code,
                last_error,
            } => WireError::Status {
                device,
                function: function.to_string(),
                code,
                last_error,
            },
            J2534Error::Device { device, reason } => WireError::Device { device, reason },
            J2534Error::Load { path, reason } => WireError::Load { path, reason },
            J2534Error::Missing { path, reason } => WireError::Missing { path, reason },
            J2534Error::NotPassThru { path, symbol } => WireError::NotPassThru {
                path,
                symbol: symbol.to_string(),
            },
            other => WireError::Device {
                device: "J2534 helper".into(),
                reason: other.to_string(),
            },
        }
    }
}

impl From<WireError> for J2534Error {
    fn from(e: WireError) -> Self {
        match e {
            WireError::Status {
                device,
                function,
                code,
                last_error,
            } => J2534Error::Status {
                device,
                function: static_name(&function),
                code,
                last_error,
            },
            WireError::Device { device, reason } => J2534Error::Device { device, reason },
            WireError::Load { path, reason } => J2534Error::Load { path, reason },
            WireError::Missing { path, reason } => J2534Error::Missing { path, reason },
            WireError::NotPassThru { path, symbol } => J2534Error::NotPassThru {
                path,
                symbol: static_name(&symbol),
            },
        }
    }
}

pub fn helper_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(HELPER_ENV) {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join(HELPER_FILE), dir.join("..").join(HELPER_FILE)]
        .into_iter()
        .find(|p| p.exists() && pe_bits(p) == Some(32))
}

pub fn needs_helper(library_bits: Option<u32>, process_bits: u32) -> bool {
    library_bits == Some(32) && process_bits == 64
}

pub fn helper_missing_reason() -> String {
    format!(
        "this is a 32 bit library and vehiclebench is a 64 bit program, so it needs the 32 bit helper process, but {HELPER_FILE} was not found beside vehiclebench (reinstall, or set {HELPER_ENV} to the path of the 32 bit build, target i686-pc-windows-msvc)"
    )
}

pub struct Remote {
    conn: Mutex<Conn>,
    child: Mutex<Child>,
    label: String,
}

struct Conn {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

fn fail(label: &str, reason: impl std::fmt::Display) -> J2534Error {
    J2534Error::Device {
        device: label.to_string(),
        reason: format!("the 32 bit helper process: {reason}"),
    }
}

fn token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}{:x}", std::process::id(), nanos)
}

impl Remote {
    pub fn start(helper: &Path, label: &str) -> Result<Remote, J2534Error> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| fail(label, e))?;
        listener.set_nonblocking(true).map_err(|e| fail(label, e))?;
        let port = listener.local_addr().map_err(|e| fail(label, e))?.port();
        let token = token();
        let mut child = Command::new(helper)
            .arg("--connect")
            .arg(port.to_string())
            .env(TOKEN_ENV, &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| fail(label, format!("could not start {}: {e}", helper.display())))?;
        let started = Instant::now();
        let stream = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => {
                    let _ = child.kill();
                    return Err(fail(label, e));
                }
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(fail(label, format!("exited at start ({status})")));
            }
            if started.elapsed() > CONNECT_WAIT {
                let _ = child.kill();
                return Err(fail(label, "did not connect in time"));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        stream.set_nonblocking(false).map_err(|e| fail(label, e))?;
        let _ = stream.set_nodelay(true);
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| fail(label, e))?);
        let mut first = String::new();
        reader.read_line(&mut first).map_err(|e| fail(label, e))?;
        if first.trim() != token {
            let _ = child.kill();
            return Err(fail(label, "answered with the wrong token"));
        }
        Ok(Remote {
            conn: Mutex::new(Conn {
                reader,
                writer: stream,
            }),
            child: Mutex::new(child),
            label: label.to_string(),
        })
    }

    pub fn call(&self, request: Request) -> Result<Response, J2534Error> {
        let mut line = serde_json::to_string(&request).map_err(|e| fail(&self.label, e))?;
        line.push('\n');
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.writer
            .write_all(line.as_bytes())
            .map_err(|e| fail(&self.label, format!("connection lost: {e}")))?;
        let mut reply = String::new();
        let n = conn
            .reader
            .read_line(&mut reply)
            .map_err(|e| fail(&self.label, format!("connection lost: {e}")))?;
        if n == 0 {
            return Err(fail(&self.label, "stopped unexpectedly"));
        }
        match serde_json::from_str::<Response>(&reply).map_err(|e| fail(&self.label, e))? {
            Response::Failed(e) => Err(e.into()),
            other => Ok(other),
        }
    }

    pub fn id(&self, request: Request) -> Result<u32, J2534Error> {
        match self.call(request)? {
            Response::Id(id) => Ok(id),
            other => Err(self.unexpected(other)),
        }
    }

    pub fn value(&self, request: Request) -> Result<u32, J2534Error> {
        match self.call(request)? {
            Response::Value(v) => Ok(v),
            other => Err(self.unexpected(other)),
        }
    }

    pub fn done(&self, request: Request) -> Result<(), J2534Error> {
        match self.call(request)? {
            Response::Done => Ok(()),
            other => Err(self.unexpected(other)),
        }
    }

    pub fn unexpected(&self, other: Response) -> J2534Error {
        fail(&self.label, format!("sent an unexpected answer {other:?}"))
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Ok(conn) = self.conn.get_mut() {
            let _ = conn.writer.shutdown(std::net::Shutdown::Both);
        }
        let child = self.child.get_mut().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + Duration::from_millis(1000);
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[derive(Default)]
struct State {
    library: Option<Library>,
    devices: HashMap<u32, Device>,
    channels: HashMap<u32, Channel>,
    next: u32,
}

fn bad(reason: &str) -> J2534Error {
    J2534Error::Device {
        device: "J2534 helper".into(),
        reason: reason.into(),
    }
}

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

impl State {
    fn handle(&mut self, request: Request) -> Result<Response, J2534Error> {
        match request {
            Request::Load { path, name } => {
                self.library = Some(Library::load_native(path, name)?);
                Ok(Response::Done)
            }
            Request::Open { device_name } => {
                let lib = self
                    .library
                    .as_ref()
                    .ok_or_else(|| bad("no library loaded"))?;
                let device = lib.open(device_name.as_deref())?;
                self.next += 1;
                self.devices.insert(self.next, device);
                Ok(Response::Id(self.next))
            }
            Request::Close { device } => {
                self.devices.remove(&device);
                Ok(Response::Done)
            }
            Request::Version { device } => Ok(Response::Version(self.device(device)?.version()?)),
            Request::Battery { device } => {
                Ok(Response::Value(self.device(device)?.battery_millivolts()?))
            }
            Request::Connect {
                device,
                protocol,
                flags,
                baud,
            } => {
                let channel = self.device(device)?.connect(protocol, flags, baud)?;
                self.next += 1;
                self.channels.insert(self.next, channel);
                Ok(Response::Id(self.next))
            }
            Request::Disconnect { channel } => {
                self.channels.remove(&channel);
                Ok(Response::Done)
            }
            Request::Write {
                channel,
                messages,
                timeout_ms,
            } => Ok(Response::Count(
                self.channel(channel)?
                    .write(&messages, millis(timeout_ms))?,
            )),
            Request::Read {
                channel,
                max,
                timeout_ms,
            } => Ok(Response::Messages(
                self.channel(channel)?.read(max, millis(timeout_ms))?,
            )),
            Request::StartFilter {
                channel,
                kind,
                mask,
                pattern,
                flow_control,
            } => Ok(Response::Value(self.channel(channel)?.start_filter(
                kind,
                &mask,
                &pattern,
                flow_control.as_ref(),
            )?)),
            Request::StopFilter { channel, filter } => {
                self.channel(channel)?.stop_filter(filter)?;
                Ok(Response::Done)
            }
            Request::SetConfig { channel, params } => {
                self.channel(channel)?.set_config(&params)?;
                Ok(Response::Done)
            }
            Request::GetConfig { channel, param } => {
                Ok(Response::Value(self.channel(channel)?.get_config(param)?))
            }
            Request::ClearRx { channel } => {
                self.channel(channel)?.clear_rx()?;
                Ok(Response::Done)
            }
            Request::FastInit { channel, request } => Ok(Response::Message(
                self.channel(channel)?.fast_init(&request)?,
            )),
            Request::FiveBaudInit { channel, address } => Ok(Response::Bytes(
                self.channel(channel)?.five_baud_init(address)?,
            )),
        }
    }

    fn device(&self, id: u32) -> Result<&Device, J2534Error> {
        self.devices.get(&id).ok_or_else(|| bad("unknown device"))
    }

    fn channel(&mut self, id: u32) -> Result<&mut Channel, J2534Error> {
        self.channels
            .get_mut(&id)
            .ok_or_else(|| bad("unknown channel"))
    }
}

pub fn serve(stream: TcpStream, token: &str) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    writeln!(writer, "{token}")?;
    let mut reader = BufReader::new(stream);
    let mut state = State::default();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(request) => state
                .handle(request)
                .unwrap_or_else(|e| Response::Failed(e.into())),
            Err(e) => Response::Failed(WireError::Device {
                device: "J2534 helper".into(),
                reason: format!("unreadable request: {e}"),
            }),
        };
        let mut out = serde_json::to_string(&response).map_err(std::io::Error::other)?;
        out.push('\n');
        writer.write_all(out.as_bytes())?;
    }
}

pub fn helper_main(args: &[String]) -> i32 {
    let port = args
        .windows(2)
        .find(|w| w[0] == "--connect")
        .and_then(|w| w[1].parse::<u16>().ok());
    let token = std::env::var(TOKEN_ENV).unwrap_or_default();
    let Some(port) = port else {
        eprintln!("usage: {HELPER_FILE} --connect PORT (started by vehiclebench)");
        return 2;
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = match TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("could not connect to vehiclebench on {addr}: {e}");
            return 1;
        }
    };
    let _ = stream.set_nodelay(true);
    match serve(stream, &token) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
