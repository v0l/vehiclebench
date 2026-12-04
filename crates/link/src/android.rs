use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use jni::objects::{JByteArray, JObject, JString};
use jni::refs::Global;
use jni::{Env, JavaVM, jni_sig, jni_str};

use crate::LinkError;
use crate::ble_layout::{ChosenLayout, GattService};
use crate::devices::{
    BluetoothState, BtDevice, UsbDeviceInfo, parse_bt_devices, parse_usb_devices, pick_ble,
};
use crate::packet::{GattIo, Packet, PacketIo, PacketLink, gatt_link, parse_services, rfcomm_link};
use crate::usb_serial::{
    BulkIn, UsbIo, UsbSerialLink, chip_for, unknown_chip_reason, usb_serial_link,
};

static ACTIVITY: AtomicUsize = AtomicUsize::new(0);

pub fn set_activity(raw: *mut c_void) {
    ACTIVITY.store(raw as usize, Ordering::Release);
}

fn words(e: jni::errors::Error) -> String {
    match e {
        jni::errors::Error::CaughtJavaException { msg, name, .. } if msg.is_empty() => name,
        jni::errors::Error::CaughtJavaException { msg, .. } => msg,
        other => other.to_string(),
    }
}

fn vm() -> Result<JavaVM, String> {
    let ctx = ndk_context::android_context();
    if ctx.vm().is_null() {
        return Err("no Java VM yet".into());
    }
    Ok(unsafe { JavaVM::from_raw(ctx.vm().cast()) })
}

fn with_env<R>(
    f: impl for<'j> FnOnce(&mut Env<'j>) -> jni::errors::Result<R>,
) -> Result<R, String> {
    vm()?
        .attach_current_thread(|env: &mut Env<'_>| f(env))
        .map_err(words)
}

fn with_activity<R>(
    f: impl for<'j> FnOnce(&mut Env<'j>, &JObject<'j>) -> jni::errors::Result<R>,
) -> Result<R, String> {
    let raw = ACTIVITY.load(Ordering::Acquire) as jni::sys::jobject;
    if raw.is_null() {
        return Err("no Android activity yet".into());
    }
    with_env(|env| {
        let activity = unsafe { JObject::from_raw(env, raw) };
        f(env, &activity)
    })
}

fn text<'j>(env: &mut Env<'j>, value: JObject<'j>) -> jni::errors::Result<String> {
    if value.is_null() {
        return Ok(String::new());
    }
    env.cast_local::<JString>(value)?.try_to_string(env)
}

fn call_text(method: &'static str) -> Result<String, String> {
    with_activity(|env, activity| {
        let name = jni::strings::JNIString::from(method);
        let v = env
            .call_method(activity, &name, jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        text(env, v)
    })
}

pub fn extra(key: &str) -> String {
    with_activity(|env, activity| {
        let k = env.new_string(key)?;
        let v = env
            .call_method(
                activity,
                jni_str!("extra"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[(&k).into()],
            )?
            .l()?;
        text(env, v)
    })
    .unwrap_or_default()
}

pub fn tone(ms: u32) -> bool {
    with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("tone"),
            jni_sig!("(I)Z"),
            &[(ms as i32).into()],
        )?
        .z()
    })
    .unwrap_or(false)
}

pub fn bluetooth_state() -> BluetoothState {
    call_text("bluetoothState")
        .map(|s| BluetoothState::from_code(&s))
        .unwrap_or(BluetoothState::NoAdapter)
}

pub fn ask_bluetooth() -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("askBluetooth"), jni_sig!("()V"), &[])?;
        Ok(())
    })
}

pub fn ask_file() -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("askFile"), jni_sig!("()V"), &[])?;
        Ok(())
    })
}

pub fn take_picked() -> String {
    call_text("takePicked").unwrap_or_default()
}

pub fn import_dir() -> Result<String, String> {
    call_text("importDir")
}

pub fn bonded_devices() -> Result<Vec<BtDevice>, String> {
    call_text("bondedDevices").map(|t| parse_bt_devices(&t))
}

pub fn ble_scan(scan: Duration) -> Result<Vec<BtDevice>, String> {
    let ms = millis(scan);
    with_activity(|env, activity| {
        let v = env
            .call_method(
                activity,
                jni_str!("bleScan"),
                jni_sig!("(I)Ljava/lang/String;"),
                &[ms.into()],
            )?
            .l()?;
        text(env, v)
    })
    .map(|t| parse_bt_devices(&t))
}

pub fn usb_devices() -> Result<Vec<UsbDeviceInfo>, String> {
    call_text("usbDevices").map(|t| parse_usb_devices(&t))
}

pub fn ask_usb(name: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let n = env.new_string(name)?;
        env.call_method(
            activity,
            jni_str!("askUsb"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[(&n).into()],
        )?;
        Ok(())
    })
}

fn millis(d: Duration) -> i32 {
    d.as_millis().clamp(1, i32::MAX as u128) as i32
}

fn open_port(
    method: &'static str,
    sig: &'static str,
    arg: &str,
    ms: Option<i32>,
) -> Result<Global<JObject<'static>>, String> {
    with_activity(|env, activity| {
        let a = env.new_string(arg)?;
        let name = jni::strings::JNIString::from(method);
        let sig = jni::signature::RuntimeMethodSignature::from_str(sig)?;
        let obj = match ms {
            Some(ms) => env.call_method(
                activity,
                &name,
                sig.method_signature(),
                &[(&a).into(), ms.into()],
            )?,
            None => env.call_method(activity, &name, sig.method_signature(), &[(&a).into()])?,
        }
        .l()?;
        env.new_global_ref(&obj)
    })
}

fn io_err(e: String) -> io::Error {
    io::Error::other(e)
}

pub struct JavaPort(Global<JObject<'static>>);

impl PacketIo for JavaPort {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        let obj = &self.0;
        with_env(|env| {
            let b = env.byte_array_from_slice(bytes)?;
            env.call_method(
                obj.as_obj(),
                jni_str!("write"),
                jni_sig!("([B)V"),
                &[(&b).into()],
            )?;
            Ok(())
        })
        .map_err(io_err)
    }

    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet> {
        let obj = &self.0;
        let ms = millis(wait);
        with_env(|env| {
            let got = env
                .call_method(
                    obj.as_obj(),
                    jni_str!("read"),
                    jni_sig!("(I)[B"),
                    &[ms.into()],
                )?
                .l()?;
            if got.is_null() {
                return Ok(Packet::Closed);
            }
            let array = env.cast_local::<JByteArray>(got)?;
            let bytes = env.convert_byte_array(&array)?;
            Ok(if bytes.is_empty() {
                Packet::Nothing
            } else {
                Packet::Bytes(bytes)
            })
        })
        .map_err(io_err)
    }

    fn close(&mut self) -> io::Result<()> {
        let obj = &self.0;
        with_env(|env| {
            env.call_method(obj.as_obj(), jni_str!("close"), jni_sig!("()V"), &[])?;
            Ok(())
        })
        .map_err(io_err)
    }
}

impl GattIo for JavaPort {
    fn services(&mut self) -> io::Result<Vec<GattService>> {
        let obj = &self.0;
        let listing = with_env(|env| {
            let v = env
                .call_method(
                    obj.as_obj(),
                    jni_str!("services"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            text(env, v)
        })
        .map_err(io_err)?;
        parse_services(&listing).map_err(io_err)
    }

    fn start(&mut self, layout: &ChosenLayout) -> io::Result<()> {
        let obj = &self.0;
        with_env(|env| {
            let s = env.new_string(layout.service.to_string())?;
            let n = env.new_string(layout.notify.to_string())?;
            let w = env.new_string(layout.write.to_string())?;
            env.call_method(
                obj.as_obj(),
                jni_str!("start"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    (&s).into(),
                    (&n).into(),
                    (&w).into(),
                    layout.write_with_response.into(),
                ],
            )?;
            Ok(())
        })
        .map_err(io_err)
    }
}

pub struct JavaUsb {
    obj: Global<JObject<'static>>,
    iface: u16,
    max_packet: usize,
}

impl JavaUsb {
    fn new(obj: Global<JObject<'static>>) -> Result<Self, String> {
        let (iface, max_packet) = with_env(|env| {
            let i = env
                .call_method(obj.as_obj(), jni_str!("iface"), jni_sig!("()I"), &[])?
                .i()?;
            let m = env
                .call_method(obj.as_obj(), jni_str!("maxPacket"), jni_sig!("()I"), &[])?
                .i()?;
            Ok((i, m))
        })?;
        Ok(JavaUsb {
            obj,
            iface: iface.max(0) as u16,
            max_packet: m_or(max_packet),
        })
    }

    fn control(
        &mut self,
        (request_type, request, value, index): (u8, u8, u16, u16),
        data: &[u8],
        len: usize,
        timeout: Duration,
    ) -> io::Result<Vec<u8>> {
        let obj = &self.obj;
        let ms = millis(timeout);
        with_env(|env| {
            let d = env.byte_array_from_slice(data)?;
            let got = env
                .call_method(
                    obj.as_obj(),
                    jni_str!("control"),
                    jni_sig!("(IIII[BII)[B"),
                    &[
                        (request_type as i32).into(),
                        (request as i32).into(),
                        (value as i32).into(),
                        (index as i32).into(),
                        (&d).into(),
                        (len as i32).into(),
                        ms.into(),
                    ],
                )?
                .l()?;
            if got.is_null() {
                return Ok(Vec::new());
            }
            let array = env.cast_local::<JByteArray>(got)?;
            env.convert_byte_array(&array)
        })
        .map_err(io_err)
    }
}

fn m_or(max_packet: i32) -> usize {
    if max_packet > 0 {
        max_packet as usize
    } else {
        64
    }
}

impl UsbIo for JavaUsb {
    fn control_out(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
        timeout: Duration,
    ) -> io::Result<()> {
        self.control(
            (request_type, request, value, index),
            data,
            data.len(),
            timeout,
        )
        .map(|_| ())
    }

    fn control_in(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        len: usize,
        timeout: Duration,
    ) -> io::Result<Vec<u8>> {
        self.control((request_type, request, value, index), &[], len, timeout)
    }

    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> io::Result<()> {
        let obj = &self.obj;
        let ms = millis(timeout);
        with_env(|env| {
            let d = env.byte_array_from_slice(data)?;
            env.call_method(
                obj.as_obj(),
                jni_str!("bulkOut"),
                jni_sig!("([BI)V"),
                &[(&d).into(), ms.into()],
            )?;
            Ok(())
        })
        .map_err(io_err)
    }

    fn bulk_in(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<BulkIn> {
        let obj = &self.obj;
        let ms = millis(timeout);
        let max = buf.len().min(i32::MAX as usize) as i32;
        let got = with_env(|env| {
            let got = env
                .call_method(
                    obj.as_obj(),
                    jni_str!("bulkIn"),
                    jni_sig!("(II)[B"),
                    &[max.into(), ms.into()],
                )?
                .l()?;
            if got.is_null() {
                return Ok(None);
            }
            let array = env.cast_local::<JByteArray>(got)?;
            env.convert_byte_array(&array).map(Some)
        })
        .map_err(io_err)?;
        match got {
            None => Ok(BulkIn::Gone),
            Some(bytes) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(BulkIn::Bytes(n))
            }
        }
    }

    fn interface(&self) -> u16 {
        self.iface
    }

    fn max_packet(&self) -> usize {
        self.max_packet
    }

    fn close(&mut self) -> io::Result<()> {
        let obj = &self.obj;
        with_env(|env| {
            env.call_method(obj.as_obj(), jni_str!("close"), jni_sig!("()V"), &[])?;
            Ok(())
        })
        .map_err(io_err)
    }
}

pub type AndroidRfcommLink = PacketLink<JavaPort>;
pub type AndroidBleLink = PacketLink<JavaPort>;
pub type AndroidUsbLink = UsbSerialLink<JavaUsb>;

fn open_err(target: String, reason: String) -> LinkError {
    LinkError::Open { target, reason }
}

fn permission_reason(state: BluetoothState) -> Option<&'static str> {
    match state {
        BluetoothState::Denied => Some(
            "Vehiclebench may not use Bluetooth yet. Tap allow Bluetooth and accept Nearby devices",
        ),
        _ => None,
    }
}

pub fn open_rfcomm(address: &str) -> Result<AndroidRfcommLink, LinkError> {
    let target = format!("Bluetooth classic {address}");
    let state = bluetooth_state();
    if let Some(reason) = permission_reason(state).filter(|_| !is_fake(address)) {
        return Err(open_err(target, reason.into()));
    }
    let port = open_port(
        "openRfcomm",
        "(Ljava/lang/String;)Lio/v0l/vehiclebench/Port;",
        address,
        None,
    )
    .map_err(|reason| open_err(target.clone(), reason))?;
    Ok(rfcomm_link(JavaPort(port), address))
}

fn is_fake(address: &str) -> bool {
    address.starts_with("DB:00:00:00:00:")
}

pub fn open_ble(wanted: &str, scan: Duration) -> Result<AndroidBleLink, LinkError> {
    let target = format!("ble {wanted}");
    let address = if crate::devices::is_bt_address(wanted) {
        wanted.to_string()
    } else {
        let seen = ble_scan(scan).map_err(|r| open_err(target.clone(), r))?;
        pick_ble(wanted, &seen, scan).map_err(|r| open_err(target.clone(), r))?
    };
    if let Some(reason) = permission_reason(bluetooth_state()).filter(|_| !is_fake(&address)) {
        return Err(open_err(target, reason.into()));
    }
    let port = open_port(
        "openGatt",
        "(Ljava/lang/String;I)Lio/v0l/vehiclebench/GattPort;",
        &address,
        Some(10_000),
    )
    .map_err(|reason| open_err(target.clone(), reason))?;
    gatt_link(JavaPort(port), &address)
}

pub fn open_usb_io(name: &str) -> Result<JavaUsb, LinkError> {
    let target = format!("USB {name}");
    let list = usb_devices().map_err(|r| open_err(target.clone(), r))?;
    let Some(dev) = list.iter().find(|d| d.name == name) else {
        return Err(open_err(
            target,
            "the USB adapter is not plugged in any more; plug it in and pick it again".into(),
        ));
    };
    if !dev.allowed {
        ask_usb(name).ok();
        return Err(open_err(
            target,
            "Vehiclebench may not use this USB device yet. Accept the prompt, then connect again"
                .into(),
        ));
    }
    let obj = open_port(
        "openUsb",
        "(Ljava/lang/String;)Lio/v0l/vehiclebench/UsbPort;",
        name,
        None,
    )
    .map_err(|r| open_err(target.clone(), r))?;
    JavaUsb::new(obj).map_err(|r| open_err(target, r))
}

pub fn open_usb(name: &str, baud: u32) -> Result<AndroidUsbLink, LinkError> {
    let target = format!("USB {name}");
    let list = usb_devices().map_err(|r| open_err(target.clone(), r))?;
    let Some(dev) = list.iter().find(|d| d.name == name) else {
        return Err(open_err(
            target,
            "the USB adapter is not plugged in any more; plug it in and pick it again".into(),
        ));
    };
    let Some(chip) = chip_for(dev.vid, dev.pid, dev.cdc) else {
        return Err(open_err(target, unknown_chip_reason(dev.vid, dev.pid)));
    };
    if !dev.allowed {
        ask_usb(name).ok();
        return Err(open_err(
            target,
            "Vehiclebench may not use this USB device yet. Accept the prompt, then connect again"
                .into(),
        ));
    }
    let obj = open_port(
        "openUsb",
        "(Ljava/lang/String;)Lio/v0l/vehiclebench/UsbPort;",
        name,
        None,
    )
    .map_err(|r| open_err(target.clone(), r))?;
    let io = JavaUsb::new(obj).map_err(|r| open_err(target.clone(), r))?;
    let label = if dev.product.is_empty() {
        name
    } else {
        dev.product.as_str()
    };
    usb_serial_link(io, chip, baud, label).map_err(|e| open_err(target, e.to_string()))
}
