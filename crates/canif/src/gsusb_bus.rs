use std::collections::VecDeque;
use std::time::{Duration, Instant};

use isotp::{CanBus, CanFrame, TransportError};

use crate::gsusb::*;
use crate::slcan_codec::Frame;

const SAMPLE_POINT: u32 = 87;

pub trait GsIo: Send {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String>;
    fn control_in(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, String>;
    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String>;
    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String>;
    fn describe(&self) -> String;
    fn close(&mut self) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GsUsbConfig {
    pub bitrate: u32,
    pub data_bitrate: Option<u32>,
    pub listen_only: bool,
    pub loopback: bool,
}

impl Default for GsUsbConfig {
    fn default() -> Self {
        GsUsbConfig {
            bitrate: 500_000,
            data_bitrate: None,
            listen_only: false,
            loopback: false,
        }
    }
}

pub struct GsUsbBus<I: GsIo> {
    io: I,
    config: GsUsbConfig,
    device: DeviceConfig,
    constants: BitTimingConst,
    fd_mode: bool,
    next_echo: u32,
    frames: VecDeque<Frame>,
    errors: u32,
}

fn adapter(e: String) -> TransportError {
    TransportError::Adapter(e)
}

fn io_step<T>(what: &str, r: Result<T, String>) -> Result<T, TransportError> {
    r.map_err(|e| TransportError::Adapter(format!("{what}: {e}")))
}

impl<I: GsIo> GsUsbBus<I> {
    pub fn open(mut io: I, config: GsUsbConfig) -> Result<Self, TransportError> {
        io_step(
            "host format",
            io.control_out(REQ_HOST_FORMAT, 1, &HOST_FORMAT_MAGIC.to_le_bytes()),
        )?;
        let raw = io_step("device config", io.control_in(REQ_DEVICE_CONFIG, 1, 12))?;
        let device = parse_device_config(&raw).map_err(adapter)?;
        let raw = io_step("bit timing constants", io.control_in(REQ_BT_CONST, 0, 40))?;
        let constants = parse_bt_const(&raw).map_err(adapter)?;
        if config.listen_only && constants.features & FEATURE_LISTEN_ONLY == 0 {
            return Err(TransportError::Unsupported(
                "this gs_usb device has no listen only mode".into(),
            ));
        }
        if config.loopback && constants.features & FEATURE_LOOP_BACK == 0 {
            return Err(TransportError::Unsupported(
                "this gs_usb device has no loopback mode".into(),
            ));
        }
        let fd_mode = config.data_bitrate.is_some();
        if fd_mode && constants.features & FEATURE_FD == 0 {
            return Err(TransportError::Unsupported(
                "this gs_usb device does not offer CAN FD".into(),
            ));
        }
        let timing = constants
            .timing_for(config.bitrate, SAMPLE_POINT)
            .map_err(adapter)?;
        io_step(
            "bit timing",
            io.control_out(REQ_BITTIMING, 0, &encode_bit_timing(&timing)),
        )?;
        if let Some(data_rate) = config.data_bitrate {
            let data_constants = if constants.features & FEATURE_BT_CONST_EXT != 0 {
                let raw = io_step(
                    "extended bit timing constants",
                    io.control_in(REQ_BT_CONST_EXT, 0, 72),
                )?;
                parse_bt_const_ext(&raw).map_err(adapter)?.1
            } else {
                constants
            };
            let data_timing = data_constants.timing_for(data_rate, 75).map_err(adapter)?;
            io_step(
                "data bit timing",
                io.control_out(REQ_DATA_BITTIMING, 0, &encode_bit_timing(&data_timing)),
            )?;
        }
        let mut flags = 0;
        if config.listen_only {
            flags |= FEATURE_LISTEN_ONLY;
        }
        if config.loopback {
            flags |= FEATURE_LOOP_BACK;
        }
        if fd_mode {
            flags |= FEATURE_FD;
        }
        io_step(
            "start",
            io.control_out(REQ_MODE, 0, &encode_mode(MODE_START, flags)),
        )?;
        Ok(GsUsbBus {
            io,
            config,
            device,
            constants,
            fd_mode,
            next_echo: 0,
            frames: VecDeque::new(),
            errors: 0,
        })
    }

    pub fn config(&self) -> GsUsbConfig {
        self.config
    }

    pub fn device(&self) -> DeviceConfig {
        self.device
    }

    pub fn constants(&self) -> BitTimingConst {
        self.constants
    }

    pub fn error_frames(&self) -> u32 {
        self.errors
    }

    pub fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
        if self.config.listen_only {
            return Err(TransportError::Unsupported(
                "this gs_usb device is in listen only mode and never transmits".into(),
            ));
        }
        if frame.fd && !self.fd_mode {
            return Err(TransportError::Unsupported(
                "this gs_usb link was opened without CAN FD".into(),
            ));
        }
        let echo = self.next_echo;
        self.next_echo = (self.next_echo + 1) & 0x00FF_FFFF;
        let bytes = encode_host_frame(echo, frame, self.fd_mode, false);
        io_step("send frame", self.io.bulk_out(&bytes))
    }

    pub fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Frame>, TransportError> {
        if let Some(f) = self.frames.pop_front() {
            return Ok(Some(f));
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1));
            let size = frame_size(self.fd_mode, false);
            let chunk = io_step("read", self.io.bulk_in(size * 8, left))?;
            if let Some(chunk) = chunk {
                for piece in chunk.chunks(size) {
                    if let Some(hf) = parse_host_frame(piece, self.fd_mode, false) {
                        if hf.error {
                            self.errors += 1;
                        } else if hf.is_rx() {
                            self.frames.push_back(hf.frame);
                        }
                    }
                }
                if let Some(f) = self.frames.pop_front() {
                    return Ok(Some(f));
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }
}

impl<I: GsIo> CanBus for GsUsbBus<I> {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        self.send_frame(&Frame::classic(frame.id, &frame.data))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.recv_frame(left)? {
                Some(f) if !f.fd && !f.remote => return Ok(Some(CanFrame::new(f.id, &f.data))),
                Some(_) => continue,
                None => return Ok(None),
            }
        }
    }

    fn describe(&self) -> String {
        let mode = if self.config.listen_only {
            "listen only"
        } else if self.config.loopback {
            "loopback"
        } else {
            "normal"
        };
        let fd = match self.config.data_bitrate {
            Some(d) => format!(", CAN FD data {d} bit/s"),
            None => String::new(),
        };
        format!(
            "gs_usb {} at {} bit/s, {mode}{fd}",
            self.io.describe(),
            self.config.bitrate
        )
    }
}

impl<I: GsIo> Drop for GsUsbBus<I> {
    fn drop(&mut self) {
        let _ = self
            .io
            .control_out(REQ_MODE, 0, &encode_mode(MODE_RESET, 0));
        self.io.close();
    }
}
