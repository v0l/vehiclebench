use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KwpTiming {
    pub p1_max: Duration,
    pub p2_min: Duration,
    pub p2_max: Duration,
    pub p2_star_max: Duration,
    pub p3_min: Duration,
    pub p3_max: Duration,
    pub p4_min: Duration,
    pub max_pending: Duration,
}

impl Default for KwpTiming {
    fn default() -> Self {
        KwpTiming {
            p1_max: Duration::from_millis(20),
            p2_min: Duration::from_millis(25),
            p2_max: Duration::from_millis(50),
            p2_star_max: Duration::from_millis(5000),
            p3_min: Duration::from_millis(55),
            p3_max: Duration::from_millis(5000),
            p4_min: Duration::from_millis(5),
            max_pending: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitTiming {
    pub w1_max: Duration,
    pub w2_max: Duration,
    pub w3_max: Duration,
    pub w4: Duration,
    pub w4_max: Duration,
    pub w5_min: Duration,
    pub tini_l: Duration,
    pub t_wup: Duration,
    pub five_baud_bit: Duration,
}

impl Default for InitTiming {
    fn default() -> Self {
        InitTiming {
            w1_max: Duration::from_millis(300),
            w2_max: Duration::from_millis(20),
            w3_max: Duration::from_millis(20),
            w4: Duration::from_millis(30),
            w4_max: Duration::from_millis(50),
            w5_min: Duration::from_millis(300),
            tini_l: Duration::from_millis(25),
            t_wup: Duration::from_millis(50),
            five_baud_bit: Duration::from_millis(200),
        }
    }
}

pub const KLINE_BAUD: u32 = 10400;
