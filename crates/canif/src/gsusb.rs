use isotp::CanId;

use crate::slcan_codec::{Frame, dlc_for_len, len_for_dlc};

pub const REQ_HOST_FORMAT: u8 = 0;
pub const REQ_BITTIMING: u8 = 1;
pub const REQ_MODE: u8 = 2;
pub const REQ_BT_CONST: u8 = 4;
pub const REQ_DEVICE_CONFIG: u8 = 5;
pub const REQ_DATA_BITTIMING: u8 = 10;
pub const REQ_BT_CONST_EXT: u8 = 11;

pub const REQ_OUT: u8 = 0x41;
pub const REQ_IN: u8 = 0xC1;

pub const HOST_FORMAT_MAGIC: u32 = 0x0000_BEEF;
pub const RX_ECHO_ID: u32 = 0xFFFF_FFFF;

pub const MODE_RESET: u32 = 0;
pub const MODE_START: u32 = 1;

pub const FEATURE_LISTEN_ONLY: u32 = 1 << 0;
pub const FEATURE_LOOP_BACK: u32 = 1 << 1;
pub const FEATURE_ONE_SHOT: u32 = 1 << 3;
pub const FEATURE_HW_TIMESTAMP: u32 = 1 << 4;
pub const FEATURE_PAD_PACKETS: u32 = 1 << 7;
pub const FEATURE_FD: u32 = 1 << 8;
pub const FEATURE_BT_CONST_EXT: u32 = 1 << 10;

pub const FLAG_FD: u8 = 1 << 1;
pub const FLAG_BRS: u8 = 1 << 2;

pub const CAN_EFF: u32 = 0x8000_0000;
pub const CAN_RTR: u32 = 0x4000_0000;
pub const CAN_ERR: u32 = 0x2000_0000;

pub const KNOWN_DEVICES: &[(u16, u16, &str)] = &[
    (0x1D50, 0x606F, "candleLight"),
    (0x1209, 0x2323, "CANable candlelight"),
    (0x1CBE, 0x0021, "Canable gs_usb"),
    (0x0483, 0x1234, "Cantact gs_usb"),
];

pub fn known_device(vid: u16, pid: u16) -> Option<&'static str> {
    KNOWN_DEVICES
        .iter()
        .find(|(v, p, _)| *v == vid && *p == pid)
        .map(|(_, _, n)| *n)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceConfig {
    pub channels: u8,
    pub sw_version: u32,
    pub hw_version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitTimingConst {
    pub features: u32,
    pub clock: u32,
    pub tseg1_min: u32,
    pub tseg1_max: u32,
    pub tseg2_min: u32,
    pub tseg2_max: u32,
    pub sjw_max: u32,
    pub brp_min: u32,
    pub brp_max: u32,
    pub brp_inc: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitTiming {
    pub prop_seg: u32,
    pub phase_seg1: u32,
    pub phase_seg2: u32,
    pub sjw: u32,
    pub brp: u32,
}

fn u32_at(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
}

pub fn parse_device_config(bytes: &[u8]) -> Result<DeviceConfig, String> {
    if bytes.len() < 12 {
        return Err(format!(
            "device config is {} bytes, expected 12",
            bytes.len()
        ));
    }
    Ok(DeviceConfig {
        channels: bytes[3].saturating_add(1),
        sw_version: u32_at(bytes, 4),
        hw_version: u32_at(bytes, 8),
    })
}

pub fn parse_bt_const(bytes: &[u8]) -> Result<BitTimingConst, String> {
    if bytes.len() < 40 {
        return Err(format!(
            "bit timing constants are {} bytes, expected 40",
            bytes.len()
        ));
    }
    Ok(BitTimingConst {
        features: u32_at(bytes, 0),
        clock: u32_at(bytes, 4),
        tseg1_min: u32_at(bytes, 8),
        tseg1_max: u32_at(bytes, 12),
        tseg2_min: u32_at(bytes, 16),
        tseg2_max: u32_at(bytes, 20),
        sjw_max: u32_at(bytes, 24),
        brp_min: u32_at(bytes, 28),
        brp_max: u32_at(bytes, 32),
        brp_inc: u32_at(bytes, 36),
    })
}

pub fn parse_bt_const_ext(bytes: &[u8]) -> Result<(BitTimingConst, BitTimingConst), String> {
    if bytes.len() < 72 {
        return Err(format!(
            "extended bit timing constants are {} bytes, expected 72",
            bytes.len()
        ));
    }
    let nominal = parse_bt_const(&bytes[..40])?;
    let data = BitTimingConst {
        features: nominal.features,
        clock: nominal.clock,
        tseg1_min: u32_at(bytes, 40),
        tseg1_max: u32_at(bytes, 44),
        tseg2_min: u32_at(bytes, 48),
        tseg2_max: u32_at(bytes, 52),
        sjw_max: u32_at(bytes, 56),
        brp_min: u32_at(bytes, 60),
        brp_max: u32_at(bytes, 64),
        brp_inc: u32_at(bytes, 68),
    };
    Ok((nominal, data))
}

pub fn encode_bt_const(c: &BitTimingConst) -> Vec<u8> {
    [
        c.features,
        c.clock,
        c.tseg1_min,
        c.tseg1_max,
        c.tseg2_min,
        c.tseg2_max,
        c.sjw_max,
        c.brp_min,
        c.brp_max,
        c.brp_inc,
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect()
}

pub fn encode_device_config(c: &DeviceConfig) -> Vec<u8> {
    let mut out = vec![0, 0, 0, c.channels.saturating_sub(1)];
    out.extend_from_slice(&c.sw_version.to_le_bytes());
    out.extend_from_slice(&c.hw_version.to_le_bytes());
    out
}

pub fn encode_bit_timing(t: &BitTiming) -> Vec<u8> {
    [t.prop_seg, t.phase_seg1, t.phase_seg2, t.sjw, t.brp]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

pub fn parse_bit_timing(bytes: &[u8]) -> Result<BitTiming, String> {
    if bytes.len() < 20 {
        return Err(format!("bit timing is {} bytes, expected 20", bytes.len()));
    }
    Ok(BitTiming {
        prop_seg: u32_at(bytes, 0),
        phase_seg1: u32_at(bytes, 4),
        phase_seg2: u32_at(bytes, 8),
        sjw: u32_at(bytes, 12),
        brp: u32_at(bytes, 16),
    })
}

pub fn encode_mode(mode: u32, flags: u32) -> Vec<u8> {
    let mut out = mode.to_le_bytes().to_vec();
    out.extend_from_slice(&flags.to_le_bytes());
    out
}

pub fn parse_mode(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 8 {
        return Err(format!("mode is {} bytes, expected 8", bytes.len()));
    }
    Ok((u32_at(bytes, 0), u32_at(bytes, 4)))
}

impl BitTimingConst {
    pub fn timing_for(&self, bitrate: u32, sample_percent: u32) -> Result<BitTiming, String> {
        if bitrate == 0 {
            return Err("a CAN bit rate of 0 is not possible".into());
        }
        let step = self.brp_inc.max(1);
        let min_tq = 1 + self.tseg1_min + self.tseg2_min;
        let max_tq = 1 + self.tseg1_max + self.tseg2_max;
        let mut brp = self.brp_min.max(1);
        while brp <= self.brp_max {
            let divisor = u64::from(brp) * u64::from(bitrate);
            if u64::from(self.clock).is_multiple_of(divisor) {
                let tq = (u64::from(self.clock) / divisor) as u32;
                if (min_tq..=max_tq).contains(&tq) && tq <= 80 {
                    let sample = (tq * sample_percent + 50) / 100;
                    let tseg2 = (tq - sample).clamp(self.tseg2_min, self.tseg2_max);
                    if let Some(tseg1) = (tq - 1).checked_sub(tseg2)
                        && (self.tseg1_min..=self.tseg1_max).contains(&tseg1)
                    {
                        return Ok(BitTiming {
                            prop_seg: 0,
                            phase_seg1: tseg1,
                            phase_seg2: tseg2,
                            sjw: tseg2.min(self.sjw_max).max(1),
                            brp,
                        });
                    }
                }
            }
            brp += step;
        }
        Err(format!(
            "the device clock of {} Hz cannot make {} bit/s with its prescaler and segment limits",
            self.clock, bitrate
        ))
    }
}

pub fn frame_size(fd: bool, timestamp: bool) -> usize {
    12 + if fd { 64 } else { 8 } + if timestamp { 4 } else { 0 }
}

pub fn encode_host_frame(echo_id: u32, frame: &Frame, fd_mode: bool, timestamp: bool) -> Vec<u8> {
    let mut can_id = frame.id.raw();
    if frame.id.is_extended() {
        can_id |= CAN_EFF;
    }
    if frame.remote {
        can_id |= CAN_RTR;
    }
    let dlc = if frame.fd {
        dlc_for_len(frame.data.len()).unwrap_or(15)
    } else {
        frame.data.len().min(8) as u8
    };
    let flags = if frame.fd { FLAG_FD | FLAG_BRS } else { 0 };
    let mut out = Vec::with_capacity(frame_size(fd_mode, timestamp));
    out.extend_from_slice(&echo_id.to_le_bytes());
    out.extend_from_slice(&can_id.to_le_bytes());
    out.extend_from_slice(&[dlc, 0, flags, 0]);
    let width = if fd_mode { 64 } else { 8 };
    let mut data = frame.data.clone();
    data.resize(width, 0);
    out.extend_from_slice(&data[..width]);
    if timestamp {
        out.extend_from_slice(&[0; 4]);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFrame {
    pub echo_id: u32,
    pub error: bool,
    pub frame: Frame,
    pub overflow: bool,
}

impl HostFrame {
    pub fn is_rx(&self) -> bool {
        self.echo_id == RX_ECHO_ID
    }
}

pub fn parse_host_frame(bytes: &[u8], fd_mode: bool, timestamp: bool) -> Option<HostFrame> {
    let size = frame_size(fd_mode, timestamp);
    if bytes.len() < size {
        return None;
    }
    let echo_id = u32_at(bytes, 0);
    let can_id = u32_at(bytes, 4);
    let dlc = bytes[8] & 0x0F;
    let flags = bytes[10];
    let fd = flags & FLAG_FD != 0;
    let len = if fd {
        len_for_dlc(dlc)
    } else {
        usize::from(dlc.min(8))
    };
    let width = if fd_mode { 64 } else { 8 };
    if len > width {
        return None;
    }
    let id = if can_id & CAN_EFF != 0 {
        CanId::extended(can_id & 0x1FFF_FFFF)
    } else {
        CanId::standard(can_id & 0x7FF)
    };
    let remote = can_id & CAN_RTR != 0;
    let data = if remote {
        Vec::new()
    } else {
        bytes[12..12 + len].to_vec()
    };
    Some(HostFrame {
        echo_id,
        error: can_id & CAN_ERR != 0,
        overflow: flags & 1 != 0,
        frame: Frame {
            id,
            data,
            fd,
            remote,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANABLE_G431: BitTimingConst = BitTimingConst {
        features: FEATURE_LISTEN_ONLY | FEATURE_LOOP_BACK | FEATURE_FD | FEATURE_BT_CONST_EXT,
        clock: 170_000_000,
        tseg1_min: 1,
        tseg1_max: 256,
        tseg2_min: 1,
        tseg2_max: 128,
        sjw_max: 128,
        brp_min: 1,
        brp_max: 512,
        brp_inc: 1,
    };

    const CANDLELIGHT_F042: BitTimingConst = BitTimingConst {
        features: FEATURE_LISTEN_ONLY | FEATURE_LOOP_BACK,
        clock: 48_000_000,
        tseg1_min: 1,
        tseg1_max: 16,
        tseg2_min: 1,
        tseg2_max: 8,
        sjw_max: 4,
        brp_min: 1,
        brp_max: 1024,
        brp_inc: 1,
    };

    fn rate(c: &BitTimingConst, t: &BitTiming) -> f64 {
        let tq = 1 + t.prop_seg + t.phase_seg1 + t.phase_seg2;
        f64::from(c.clock) / f64::from(t.brp * tq)
    }

    #[test]
    fn bit_timing_comes_from_the_reported_clock() {
        for (c, bitrate) in [
            (&CANABLE_G431, 500_000),
            (&CANABLE_G431, 250_000),
            (&CANABLE_G431, 1_000_000),
            (&CANDLELIGHT_F042, 500_000),
            (&CANDLELIGHT_F042, 125_000),
        ] {
            let t = c.timing_for(bitrate, 87).unwrap();
            assert_eq!(rate(c, &t), f64::from(bitrate), "{t:?}");
            assert!(t.phase_seg1 <= c.tseg1_max && t.phase_seg2 <= c.tseg2_max);
            assert!(t.sjw >= 1 && t.sjw <= t.phase_seg2);
        }
    }

    #[test]
    fn the_g431_at_500k_uses_a_known_split() {
        let t = CANABLE_G431.timing_for(500_000, 87).unwrap();
        assert_eq!(
            t,
            BitTiming {
                prop_seg: 0,
                phase_seg1: 58,
                phase_seg2: 9,
                sjw: 9,
                brp: 5,
            }
        );
    }

    #[test]
    fn a_rate_the_clock_cannot_make_is_an_error() {
        let err = CANDLELIGHT_F042.timing_for(333_333, 87).unwrap_err();
        assert!(err.contains("48000000"), "{err}");
        assert!(CANDLELIGHT_F042.timing_for(0, 87).is_err());
    }

    #[test]
    fn device_structs_round_trip() {
        let bytes = encode_bt_const(&CANABLE_G431);
        assert_eq!(bytes.len(), 40);
        assert_eq!(parse_bt_const(&bytes).unwrap(), CANABLE_G431);
        let cfg = DeviceConfig {
            channels: 1,
            sw_version: 2,
            hw_version: 1,
        };
        assert_eq!(
            parse_device_config(&encode_device_config(&cfg)).unwrap(),
            cfg
        );
        assert!(parse_bt_const(&bytes[..39]).is_err());
        assert_eq!(
            parse_mode(&encode_mode(MODE_START, FEATURE_LISTEN_ONLY)).unwrap(),
            (1, 1)
        );
    }

    #[test]
    fn host_frames_round_trip_classic_and_fd() {
        let classic = Frame::classic(CanId::standard(0x7DF), &[2, 1, 0]);
        let bytes = encode_host_frame(3, &classic, false, false);
        assert_eq!(bytes.len(), 20);
        let back = parse_host_frame(&bytes, false, false).unwrap();
        assert_eq!(back.echo_id, 3);
        assert!(!back.is_rx());
        assert_eq!(back.frame, classic);

        let ext = Frame::classic(CanId::extended(0x18DA10F1), &[1, 2, 3, 4, 5, 6, 7, 8]);
        let bytes = encode_host_frame(RX_ECHO_ID, &ext, false, true);
        assert_eq!(bytes.len(), 24);
        assert!(parse_host_frame(&bytes, false, true).unwrap().is_rx());

        let fd = Frame {
            id: CanId::standard(0x100),
            data: (0..20).collect(),
            fd: true,
            remote: false,
        };
        let bytes = encode_host_frame(1, &fd, true, false);
        assert_eq!(bytes.len(), 76);
        assert_eq!(parse_host_frame(&bytes, true, false).unwrap().frame, fd);
    }

    #[test]
    fn short_and_oversize_frames_are_dropped() {
        assert!(parse_host_frame(&[0; 10], false, false).is_none());
        let mut bytes =
            encode_host_frame(1, &Frame::classic(CanId::standard(1), &[]), false, false);
        bytes[10] = FLAG_FD;
        bytes[8] = 15;
        assert!(parse_host_frame(&bytes, false, false).is_none());
    }

    #[test]
    fn known_boards_are_named() {
        assert_eq!(known_device(0x1D50, 0x606F), Some("candleLight"));
        assert_eq!(known_device(0x1209, 0x2323), Some("CANable candlelight"));
        assert_eq!(known_device(0x0403, 0x6001), None);
    }
}
