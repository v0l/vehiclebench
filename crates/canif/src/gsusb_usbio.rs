use std::io;
use std::time::Duration;

use link::{BulkIn, UsbIo};

use crate::gsusb::{REQ_IN, REQ_OUT};
use crate::gsusb_bus::GsIo;

const CONTROL_TIMEOUT: Duration = Duration::from_millis(1000);

pub struct UsbIoGs<U: UsbIo> {
    io: U,
    label: String,
}

impl<U: UsbIo> UsbIoGs<U> {
    pub fn new(io: U, label: impl Into<String>) -> Self {
        UsbIoGs {
            io,
            label: label.into(),
        }
    }
}

fn text(e: io::Error) -> String {
    e.to_string()
}

impl<U: UsbIo> GsIo for UsbIoGs<U> {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
        let index = self.io.interface();
        self.io
            .control_out(REQ_OUT, request, value, index, data, CONTROL_TIMEOUT)
            .map_err(text)
    }

    fn control_in(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, String> {
        let index = self.io.interface();
        self.io
            .control_in(REQ_IN, request, value, index, len, CONTROL_TIMEOUT)
            .map_err(text)
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        self.io.bulk_out(data, CONTROL_TIMEOUT).map_err(text)
    }

    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let packet = self.io.max_packet().max(1);
        let size = max.div_ceil(packet).max(1) * packet;
        let mut buf = vec![0u8; size];
        match self.io.bulk_in(&mut buf, timeout).map_err(text)? {
            BulkIn::Bytes(0) => Ok(None),
            BulkIn::Bytes(n) => {
                buf.truncate(n);
                Ok(Some(buf))
            }
            BulkIn::Gone => Err("the USB device was unplugged".into()),
        }
    }

    fn describe(&self) -> String {
        self.label.clone()
    }

    fn close(&mut self) {
        let _ = self.io.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        out: Vec<(u8, u8, u16, u16, Vec<u8>)>,
        incoming: Vec<u8>,
    }

    impl UsbIo for Fake {
        fn control_out(
            &mut self,
            request_type: u8,
            request: u8,
            value: u16,
            index: u16,
            data: &[u8],
            _t: Duration,
        ) -> io::Result<()> {
            self.out
                .push((request_type, request, value, index, data.to_vec()));
            Ok(())
        }
        fn control_in(
            &mut self,
            _rt: u8,
            _r: u8,
            _v: u16,
            _i: u16,
            len: usize,
            _t: Duration,
        ) -> io::Result<Vec<u8>> {
            Ok(vec![7; len])
        }
        fn bulk_out(&mut self, _d: &[u8], _t: Duration) -> io::Result<()> {
            Ok(())
        }
        fn bulk_in(&mut self, buf: &mut [u8], _t: Duration) -> io::Result<BulkIn> {
            let n = self.incoming.len().min(buf.len());
            buf[..n].copy_from_slice(&self.incoming[..n]);
            Ok(BulkIn::Bytes(n))
        }
        fn interface(&self) -> u16 {
            3
        }
        fn max_packet(&self) -> usize {
            64
        }
        fn close(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn control_requests_use_the_vendor_interface_types_and_the_interface_index() {
        let mut gs = UsbIoGs::new(
            Fake {
                out: Vec::new(),
                incoming: vec![1, 2, 3],
            },
            "fake",
        );
        gs.control_out(2, 0, &[1, 0, 0, 0]).unwrap();
        assert_eq!(gs.io.out, [(0x41, 2, 0, 3, vec![1, 0, 0, 0])]);
        assert_eq!(gs.control_in(4, 0, 40).unwrap().len(), 40);
        assert_eq!(
            gs.bulk_in(20, Duration::from_millis(1)).unwrap(),
            Some(vec![1, 2, 3])
        );
    }
}
