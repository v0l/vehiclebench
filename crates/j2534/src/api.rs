use std::ffi::{CStr, c_char, c_ulong, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::error::J2534Error;
use crate::ffi::{self, PassThruMsg, SByteArray, SConfig, SConfigList};

struct Api {
    open: ffi::OpenFn,
    close: ffi::CloseFn,
    connect: ffi::ConnectFn,
    disconnect: ffi::DisconnectFn,
    read_msgs: ffi::ReadMsgsFn,
    write_msgs: ffi::WriteMsgsFn,
    start_filter: ffi::StartMsgFilterFn,
    stop_filter: ffi::StopMsgFilterFn,
    ioctl: ffi::IoctlFn,
    read_version: ffi::ReadVersionFn,
    last_error: ffi::GetLastErrorFn,
    _lib: libloading::Library,
}

#[derive(Clone)]
pub struct Library {
    api: Arc<Api>,
    path: PathBuf,
    name: String,
}

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Library({})", self.path.display())
    }
}

unsafe fn symbol<T: Copy>(
    lib: &libloading::Library,
    path: &Path,
    name: &'static str,
) -> Result<T, J2534Error> {
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0);
    match unsafe { lib.get::<T>(&bytes) } {
        Ok(s) => Ok(*s),
        Err(_) => Err(J2534Error::NotPassThru {
            path: path.to_path_buf(),
            symbol: name,
        }),
    }
}

impl Library {
    pub fn load(path: impl AsRef<Path>, name: impl Into<String>) -> Result<Self, J2534Error> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Err(J2534Error::Missing {
                reason: "the file does not exist".into(),
                path,
            });
        }
        if let Some(reason) = crate::registry::bits_problem(&path, crate::registry::PROCESS_BITS) {
            return Err(J2534Error::Load { path, reason });
        }
        let lib = unsafe { libloading::Library::new(&path) }.map_err(|e| J2534Error::Load {
            path: path.clone(),
            reason: e.to_string(),
        })?;
        let api = unsafe {
            Api {
                open: symbol(&lib, &path, "PassThruOpen")?,
                close: symbol(&lib, &path, "PassThruClose")?,
                connect: symbol(&lib, &path, "PassThruConnect")?,
                disconnect: symbol(&lib, &path, "PassThruDisconnect")?,
                read_msgs: symbol(&lib, &path, "PassThruReadMsgs")?,
                write_msgs: symbol(&lib, &path, "PassThruWriteMsgs")?,
                start_filter: symbol(&lib, &path, "PassThruStartMsgFilter")?,
                stop_filter: symbol(&lib, &path, "PassThruStopMsgFilter")?,
                ioctl: symbol(&lib, &path, "PassThruIoctl")?,
                read_version: symbol(&lib, &path, "PassThruReadVersion")?,
                last_error: symbol(&lib, &path, "PassThruGetLastError")?,
                _lib: lib,
            }
        };
        Ok(Library {
            api: Arc::new(api),
            path,
            name: name.into(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn last_error(&self) -> String {
        let mut buf = [0 as c_char; 256];
        let r = unsafe { (self.api.last_error)(buf.as_mut_ptr()) };
        if r != ffi::STATUS_NOERROR {
            return String::new();
        }
        buf[255] = 0;
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    fn check(&self, function: &'static str, code: i32) -> Result<(), J2534Error> {
        if code == ffi::STATUS_NOERROR {
            return Ok(());
        }
        Err(J2534Error::Status {
            device: self.name.clone(),
            function,
            code,
            last_error: self.last_error(),
        })
    }

    pub fn open(&self, device_name: Option<&str>) -> Result<Device, J2534Error> {
        let name = device_name.map(|n| {
            let mut b = n.as_bytes().to_vec();
            b.push(0);
            b
        });
        let ptr = name
            .as_ref()
            .map_or(std::ptr::null(), |b| b.as_ptr().cast::<c_void>());
        let mut id: c_ulong = 0;
        let r = unsafe { (self.api.open)(ptr, &mut id) };
        self.check("PassThruOpen", r)?;
        Ok(Device {
            inner: Arc::new(DeviceInner {
                library: self.clone(),
                id,
            }),
        })
    }
}

struct DeviceInner {
    library: Library,
    id: c_ulong,
}

impl Drop for DeviceInner {
    fn drop(&mut self) {
        unsafe { (self.library.api.close)(self.id) };
    }
}

#[derive(Clone)]
pub struct Device {
    inner: Arc<DeviceInner>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Version {
    pub firmware: String,
    pub dll: String,
    pub api: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Message {
    pub protocol: u32,
    pub rx_status: u32,
    pub tx_flags: u32,
    pub timestamp: u32,
    pub data: Vec<u8>,
}

impl Message {
    pub fn new(protocol: u32, tx_flags: u32, data: &[u8]) -> Self {
        Message {
            protocol,
            tx_flags,
            data: data.to_vec(),
            ..Message::default()
        }
    }

    fn raw(&self) -> Result<PassThruMsg, String> {
        if self.data.len() > ffi::DATA_LEN {
            return Err(format!(
                "a {} byte message is longer than the {} bytes J2534 carries",
                self.data.len(),
                ffi::DATA_LEN
            ));
        }
        let mut m = PassThruMsg {
            protocol_id: self.protocol.into(),
            rx_status: self.rx_status.into(),
            tx_flags: self.tx_flags.into(),
            timestamp: self.timestamp.into(),
            data_size: self.data.len() as c_ulong,
            ..PassThruMsg::default()
        };
        m.data[..self.data.len()].copy_from_slice(&self.data);
        Ok(m)
    }

    fn from_raw(m: &PassThruMsg) -> Self {
        Message {
            protocol: m.protocol_id as u32,
            rx_status: m.rx_status as u32,
            tx_flags: m.tx_flags as u32,
            timestamp: m.timestamp as u32,
            data: m.bytes().to_vec(),
        }
    }

    pub fn is_indication(&self) -> bool {
        self.rx_status & (ffi::TX_MSG_TYPE | ffi::START_OF_MESSAGE | ffi::TX_DONE) != 0
    }
}

fn c_text(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

impl Device {
    pub fn library(&self) -> &Library {
        &self.inner.library
    }

    pub fn name(&self) -> &str {
        self.inner.library.name()
    }

    fn check(&self, function: &'static str, code: i32) -> Result<(), J2534Error> {
        self.inner.library.check(function, code)
    }

    pub fn version(&self) -> Result<Version, J2534Error> {
        let mut fw = [0 as c_char; 256];
        let mut dll = [0 as c_char; 256];
        let mut api = [0 as c_char; 256];
        let r = unsafe {
            (self.inner.library.api.read_version)(
                self.inner.id,
                fw.as_mut_ptr(),
                dll.as_mut_ptr(),
                api.as_mut_ptr(),
            )
        };
        self.check("PassThruReadVersion", r)?;
        Ok(Version {
            firmware: c_text(&fw),
            dll: c_text(&dll),
            api: c_text(&api),
        })
    }

    pub fn battery_millivolts(&self) -> Result<u32, J2534Error> {
        let mut mv: c_ulong = 0;
        let r = unsafe {
            (self.inner.library.api.ioctl)(
                self.inner.id,
                ffi::READ_VBATT.into(),
                std::ptr::null(),
                (&mut mv as *mut c_ulong).cast::<c_void>(),
            )
        };
        self.check("PassThruIoctl READ_VBATT", r)?;
        Ok(mv as u32)
    }

    pub fn connect(&self, protocol: u32, flags: u32, baud: u32) -> Result<Channel, J2534Error> {
        let mut id: c_ulong = 0;
        let r = unsafe {
            (self.inner.library.api.connect)(
                self.inner.id,
                protocol.into(),
                flags.into(),
                baud.into(),
                &mut id,
            )
        };
        self.check("PassThruConnect", r)?;
        Ok(Channel {
            device: self.clone(),
            id,
            protocol,
            baud,
        })
    }
}

pub struct Channel {
    device: Device,
    id: c_ulong,
    protocol: u32,
    baud: u32,
}

impl Drop for Channel {
    fn drop(&mut self) {
        unsafe { (self.device.inner.library.api.disconnect)(self.id) };
    }
}

fn ms(d: Duration) -> c_ulong {
    d.as_millis().min(u128::from(u32::MAX)) as c_ulong
}

impl Channel {
    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn protocol(&self) -> u32 {
        self.protocol
    }

    pub fn baud(&self) -> u32 {
        self.baud
    }

    fn api(&self) -> &Api {
        &self.device.inner.library.api
    }

    fn check(&self, function: &'static str, code: i32) -> Result<(), J2534Error> {
        self.device.check(function, code)
    }

    fn bad(&self, reason: String) -> J2534Error {
        J2534Error::Device {
            device: self.device.name().to_string(),
            reason,
        }
    }

    pub fn write(&mut self, messages: &[Message], timeout: Duration) -> Result<usize, J2534Error> {
        let raw: Vec<PassThruMsg> = messages
            .iter()
            .map(Message::raw)
            .collect::<Result<_, _>>()
            .map_err(|e| self.bad(e))?;
        let mut count = raw.len() as c_ulong;
        let r = unsafe { (self.api().write_msgs)(self.id, raw.as_ptr(), &mut count, ms(timeout)) };
        self.check("PassThruWriteMsgs", r)?;
        Ok(count as usize)
    }

    pub fn read(&mut self, max: usize, timeout: Duration) -> Result<Vec<Message>, J2534Error> {
        let mut raw = vec![PassThruMsg::default(); max.max(1)];
        let mut count = raw.len() as c_ulong;
        let r =
            unsafe { (self.api().read_msgs)(self.id, raw.as_mut_ptr(), &mut count, ms(timeout)) };
        let got = (count as usize).min(raw.len());
        match r {
            ffi::STATUS_NOERROR => {}
            ffi::ERR_BUFFER_EMPTY | ffi::ERR_TIMEOUT => {}
            _ => self.check("PassThruReadMsgs", r)?,
        }
        Ok(raw[..got].iter().map(Message::from_raw).collect())
    }

    pub fn start_filter(
        &mut self,
        kind: u32,
        mask: &Message,
        pattern: &Message,
        flow_control: Option<&Message>,
    ) -> Result<u32, J2534Error> {
        let mask = mask.raw().map_err(|e| self.bad(e))?;
        let pattern = pattern.raw().map_err(|e| self.bad(e))?;
        let fc = flow_control
            .map(Message::raw)
            .transpose()
            .map_err(|e| self.bad(e))?;
        let fc_ptr = fc.as_ref().map_or(std::ptr::null(), |m| m as *const _);
        let mut id: c_ulong = 0;
        let r = unsafe {
            (self.api().start_filter)(self.id, kind.into(), &mask, &pattern, fc_ptr, &mut id)
        };
        self.check("PassThruStartMsgFilter", r)?;
        Ok(id as u32)
    }

    pub fn stop_filter(&mut self, filter: u32) -> Result<(), J2534Error> {
        let r = unsafe { (self.api().stop_filter)(self.id, filter.into()) };
        self.check("PassThruStopMsgFilter", r)
    }

    fn ioctl(
        &mut self,
        name: &'static str,
        id: u32,
        input: *const c_void,
        output: *mut c_void,
    ) -> Result<(), J2534Error> {
        let r = unsafe { (self.api().ioctl)(self.id, id.into(), input, output) };
        self.check(name, r)
    }

    pub fn set_config(&mut self, params: &[(u32, u32)]) -> Result<(), J2534Error> {
        let mut items: Vec<SConfig> = params
            .iter()
            .map(|(p, v)| SConfig {
                parameter: (*p).into(),
                value: (*v).into(),
            })
            .collect();
        let list = SConfigList {
            num_of_params: items.len() as c_ulong,
            config_ptr: items.as_mut_ptr(),
        };
        self.ioctl(
            "PassThruIoctl SET_CONFIG",
            ffi::SET_CONFIG,
            (&list as *const SConfigList).cast(),
            std::ptr::null_mut(),
        )
    }

    pub fn get_config(&mut self, param: u32) -> Result<u32, J2534Error> {
        let mut item = SConfig {
            parameter: param.into(),
            value: 0,
        };
        let list = SConfigList {
            num_of_params: 1,
            config_ptr: &mut item,
        };
        self.ioctl(
            "PassThruIoctl GET_CONFIG",
            ffi::GET_CONFIG,
            (&list as *const SConfigList).cast(),
            std::ptr::null_mut(),
        )?;
        Ok(item.value as u32)
    }

    pub fn clear_rx(&mut self) -> Result<(), J2534Error> {
        self.ioctl(
            "PassThruIoctl CLEAR_RX_BUFFER",
            ffi::CLEAR_RX_BUFFER,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    }

    pub fn fast_init(&mut self, request: &Message) -> Result<Message, J2534Error> {
        let input = request.raw().map_err(|e| self.bad(e))?;
        let mut output = PassThruMsg::default();
        self.ioctl(
            "PassThruIoctl FAST_INIT",
            ffi::FAST_INIT,
            (&input as *const PassThruMsg).cast(),
            (&mut output as *mut PassThruMsg).cast(),
        )?;
        Ok(Message::from_raw(&output))
    }

    pub fn five_baud_init(&mut self, address: u8) -> Result<Vec<u8>, J2534Error> {
        let mut addr = [address];
        let input = SByteArray {
            num_of_bytes: 1,
            byte_ptr: addr.as_mut_ptr(),
        };
        let mut keys = [0u8; 2];
        let mut output = SByteArray {
            num_of_bytes: keys.len() as c_ulong,
            byte_ptr: keys.as_mut_ptr(),
        };
        self.ioctl(
            "PassThruIoctl FIVE_BAUD_INIT",
            ffi::FIVE_BAUD_INIT,
            (&input as *const SByteArray).cast(),
            (&mut output as *mut SByteArray).cast(),
        )?;
        let n = (output.num_of_bytes as usize).min(keys.len());
        Ok(keys[..n].to_vec())
    }
}
